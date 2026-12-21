//! Чаты: сообщение, процесс чата, разрешения, перенос и правка стенограмм.

use super::*;

/// Чаты.
impl Talk {
    /// Сообщение `text` в показанную стенограмму уходит её чату: идущему либо запущенному заново
    /// с той же сессией. Из любой другой вкладки начинается новый чат в каталоге проекта: его
    /// стенограмма создаётся и открывается вкладкой, и только когда она открыта, чат
    /// запускается - всё, что он напишет, дописывается к уже прочитанному тексту.
    pub(super) fn tell(&mut self, text: String, cx: &mut Cx<Self>) {
        let Some(home) = chat::home().filter(|_| !text.trim().is_empty()) else {
            return;
        };
        let root = cx.read::<Project>(&()).cloned().unwrap_or_default();
        let shown = cx.read::<ShownFiles>(&()).and_then(|it| it.active());
        if let Some(script) = shown.filter(|path| path.starts_with(&home)).cloned() {
            let text_view = cx.read::<Text>(&script);
            let first = text_view.map(|it| it.snapshot.line(0));
            let named = first.and_then(|first| {
                let named = first.trim_end().strip_prefix(chat::TITLE)?;

                Some(PathBuf::from(named))
            });
            return self.say(script, named.unwrap_or(root), &text, cx);
        }
        let title = format!("{}{}\n", chat::TITLE, root.display());
        let made = Query::new(WorkQueue::FileOps, move |world| {
            world.create_transcript(&home, &title)
        });
        cx.query(made, move |answer| TalkMsg::Made {
            root: root.clone(),
            text: text.clone(),
            answer,
        });
    }

    /// Стенограмма нового чата создана: она открывается, чат ждёт её текста.
    pub(super) fn made(
        &mut self,
        (root, text): (PathBuf, String),
        answer: Answer<Result<PathBuf, String>>,
        cx: &mut Cx<Self>,
    ) {
        let script = match answer {
            Answer::Cached(made) | Answer::Fresh(made) => made,
            Answer::Failed => Err(NOTICE.into()),
        };
        match script {
            Ok(script) => {
                self.waiting.insert(script.clone(), (root, text));
                let how = How {
                    show: true,
                    ..How::default()
                };
                cx.send(TextsMsg::Open {
                    path: script,
                    at: None,
                    how,
                });
            }
            Err(error) => cx.send(StatusMsg::Fail(error)),
        }
    }

    /// Сообщение `text` чату стенограммы `script`; чата нет - он запускается командой из
    /// настроек в каталоге `root`.
    fn say(&mut self, script: PathBuf, root: PathBuf, text: &str, cx: &mut Cx<Self>) {
        let text = text.trim().to_owned();
        let now = cx.now;
        let running = self.chats.get(&()).and_then(|chats| chats.by.get(&script));
        let sub = match running {
            Some(_) => None,
            None => {
                self.opened += 1;
                let number = self.opened;
                let command = cx.read::<ToolCommands>(&()).map(|it| it.claude.clone());
                let session = (script.file_stem().unwrap_or_default())
                    .to_string_lossy()
                    .into_owned();
                let start = ChatStart {
                    command: command.unwrap_or_default(),
                    root,
                    session,
                    transcript: script.clone(),
                };
                let said = move |signal| TalkMsg::Said(number, signal);
                Some((number, cx.subscribe(Converse(start), said)))
            }
        };
        let Some(chats) = self.chats.get_mut(&(), cx) else {
            return;
        };
        if let Some((number, sub)) = sub {
            let chat = Chat {
                number,
                sub,
                turns: 0,
            };
            chats.by.insert(script.clone(), chat);
            cx.send(DiskMsg::Live {
                path: script.clone(),
                live: true,
            });
        }
        let Some(chat) = chats.by.get_mut(&script) else {
            return;
        };
        let id = chat.sub.id();
        cx.notify(&chat.sub, Invalidation::Nothing, move |world| {
            world.send_to_chat(id, &text)
        });
        chat.turns += 1;
        chats.busy(now);
    }

    /// Процесс чата `number` сказал; чата нет - устаревшее, отброшено.
    pub(super) fn said(&mut self, number: u64, signal: ChatEvent, cx: &mut Cx<Self>) {
        let chats = self.chats.get(&());
        let Some(script) = chats.and_then(|it| it.number(number)).cloned() else {
            return;
        };
        let update = match signal {
            ChatEvent::Launched(Ok(())) => return log!("чат Claude: {}", script.display()),
            ChatEvent::Launched(Err(error)) => {
                cx.send(StatusMsg::Fail(error));
                return self.stop(&script, cx);
            }
            ChatEvent::Update(update) => update,
        };
        match update {
            ChatUpdate::Appended(text) => cx.send(TextsMsg::Append { path: script, text }),
            ChatUpdate::FileEdited(path) => cx.send(DiskMsg::Recheck(path)),
            ChatUpdate::PermissionAsked(id, about, input) => {
                log!("Claude просит разрешения: {about}");
                if let Some(chats) = self.chats.get_mut(&(), cx) {
                    let ask = Ask {
                        script,
                        id,
                        about,
                        input,
                    };
                    chats.asks.push_back(ask);
                }
            }
            ChatUpdate::Done => {
                let now = cx.now;
                if let Some(chats) = self.chats.get_mut(&(), cx) {
                    if let Some(chat) = chats.by.get_mut(&script) {
                        chat.turns = chat.turns.saturating_sub(1);
                    }
                    chats.busy(now);
                }
            }
            ChatUpdate::Ended => {
                cx.send(StatusMsg::Show(t(Words::ChatEnded).into()));
                self.stop(&script, cx);
            }
        }
    }

    /// Чат стенограммы `script` останавливается: процесс гаснет с ним, его запросы разрешений
    /// снимаются, стенограмма снова сверяется с диском.
    fn stop(&mut self, script: &Path, cx: &mut Cx<Self>) {
        let now = cx.now;
        let has = self
            .chats
            .get(&())
            .is_some_and(|it| it.by.contains_key(script));
        let Some(chats) = self.chats.get_mut(&(), cx).filter(|_| has) else {
            return;
        };
        chats.by.remove(script);
        chats.asks.retain(|ask| ask.script != script);
        chats.busy(now);
        cx.send(DiskMsg::Live {
            path: script.to_owned(),
            live: false,
        });
    }

    /// Ответ на первый в очереди запрос разрешения.
    pub(super) fn permit(&mut self, allowed: bool, cx: &mut Cx<Self>) {
        let Some(chats) = self.chats.get_mut(&(), cx) else {
            return;
        };
        let Some(ask) = chats.asks.pop_front() else {
            return;
        };
        log!(
            "разрешение Claude ({}): {}",
            ask.about,
            if allowed { "да" } else { "нет" }
        );
        if let Some(chat) = chats.by.get(&ask.script) {
            let (sub, id) = (chat.sub.id(), ask.id);
            let input = allowed.then_some(ask.input);
            cx.notify(&chat.sub, Invalidation::Nothing, move |world| {
                world.answer_permission(sub, &id, input);
            });
        }
    }

    /// Путь `old` переехал в `new`: чаты и запросы стенограмм под ним - по новому пути.
    pub(super) fn moved(&mut self, old: &Path, new: &Path, cx: &mut Cx<Self>) {
        let to = |path: &Path| moved(path, old, new);
        let waits: Vec<PathBuf> = self
            .waiting
            .keys()
            .filter_map(|it| to(it).map(|_| it.clone()))
            .collect();
        for from in waits {
            if let (Some(wait), Some(to)) = (self.waiting.remove(&from), to(&from)) {
                self.waiting.insert(to, wait);
            }
        }
        let under = |chats: &Chats| chats.by.keys().any(|it| to(it).is_some());
        if !self.chats.get(&()).is_some_and(under) {
            return;
        }
        let Some(chats) = self.chats.get_mut(&(), cx) else {
            return;
        };
        let froms: Vec<PathBuf> = chats
            .by
            .keys()
            .filter(|it| to(it).is_some())
            .cloned()
            .collect();
        for from in froms {
            let (Some(chat), Some(to)) = (chats.by.remove(&from), to(&from)) else {
                continue;
            };
            chats.by.insert(to.clone(), chat);
            cx.send(DiskMsg::Live {
                path: from,
                live: false,
            });
            cx.send(DiskMsg::Live {
                path: to,
                live: true,
            });
        }
        for ask in &mut chats.asks {
            if let Some(to) = to(&ask.script) {
                ask.script = to;
            }
        }
    }

    /// Текст стенограммы открылся - ждавший её чат запускается; закрылся - его чат
    /// останавливается, ждавший не начнётся.
    pub(super) fn text_changed(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if cx.read::<Text>(path).is_none() {
            self.waiting.remove(path);
            return self.stop(path, cx);
        }
        if let Some((root, text)) = self.waiting.remove(path) {
            self.say(path.clone(), root, &text, cx);
        }
    }
}
