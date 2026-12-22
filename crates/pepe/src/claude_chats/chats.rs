//! Чаты: сообщение, процесс чата, разрешения, перенос и правка стенограмм.

use super::*;

/// Чаты.
impl ClaudeChats {
    /// Сообщение `text` в показанную стенограмму уходит её чату: идущему либо запущенному заново
    /// с той же сессией. Из любой другой вкладки начинается новый чат в каталоге проекта: его
    /// стенограмма создаётся и открывается вкладкой, и только когда она открыта, чат
    /// запускается - всё, что он напишет, дописывается к уже прочитанному тексту.
    pub(super) fn send_message(&mut self, text: String, cx: &mut Cx<Self>) {
        let Some(home) = chat::transcripts_dir().filter(|_| !text.trim().is_empty()) else {
            return;
        };
        let root = cx.read::<Project>(&()).cloned().unwrap_or_default();
        let shown = cx.read::<ShownFiles>(&()).and_then(|it| it.active());
        if let Some(transcript) = shown.filter(|path| path.starts_with(&home)).cloned() {
            let text_view = cx.read::<Text>(&transcript);
            let first = text_view.map(|it| it.snapshot.line(0));
            let named = first.and_then(|first| {
                let named = first.trim_end().strip_prefix(chat::TITLE)?;

                Some(PathBuf::from(named))
            });
            return self.send_to_transcript(transcript, named.unwrap_or(root), &text, cx);
        }
        let title = format!("{}{}\n", chat::TITLE, root.display());
        let made = Query::new(WorkQueue::FileOps, move |system| {
            system.create_transcript(&home, &title)
        });
        cx.query(made, move |answer| ClaudeChatsMsg::TranscriptCreated {
            root: root.clone(),
            text: text.clone(),
            answer,
        });
    }

    /// Стенограмма нового чата создана: она открывается, чат ждёт её текста.
    pub(super) fn transcript_created(
        &mut self,
        (root, text): (PathBuf, String),
        answer: Answer<Result<PathBuf, String>>,
        cx: &mut Cx<Self>,
    ) {
        let transcript = match answer {
            Answer::Cached(made) | Answer::Fresh(made) => made,
            Answer::Failed => Err(NOTICE.into()),
        };
        match transcript {
            Ok(transcript) => {
                self.pending_chats.insert(transcript.clone(), (root, text));
                let how = OpenParams {
                    show: true,
                    ..OpenParams::default()
                };
                cx.send(TextsMsg::Open {
                    path: transcript,
                    at: None,
                    how,
                });
            }
            Err(error) => cx.send(StatusMsg::Fail(error)),
        }
    }

    /// Сообщение `text` чату стенограммы `transcript`; чата нет - он запускается командой из
    /// настроек в каталоге `root`.
    fn send_to_transcript(
        &mut self,
        transcript: PathBuf,
        root: PathBuf,
        text: &str,
        cx: &mut Cx<Self>,
    ) {
        let text = text.trim().to_owned();
        let now = cx.now;
        let running = self
            .chats
            .get(&())
            .and_then(|chats| chats.by_transcript.get(&transcript));
        let sub = match running {
            Some(_) => None,
            None => {
                self.opened += 1;
                let number = self.opened;
                let command = cx.read::<ToolCommands>(&()).map(|it| it.claude.clone());
                let session = (transcript.file_stem().unwrap_or_default())
                    .to_string_lossy()
                    .into_owned();
                let start = ChatStart {
                    command: command.unwrap_or_default(),
                    root,
                    session,
                    transcript: transcript.clone(),
                };
                let said = move |signal| ClaudeChatsMsg::ProcessEvent(number, signal);
                Some((number, cx.subscribe(ChatSubscription(start), said)))
            }
        };
        let Some(chats) = self.chats.get_mut(&(), cx) else {
            return;
        };
        if let Some((number, sub)) = sub {
            let chat = Chat {
                number,
                sub,
                pending_turns: 0,
            };
            chats.by_transcript.insert(transcript.clone(), chat);
            cx.send(DiskMsg::ChatTranscript {
                path: transcript.clone(),
                live: true,
            });
        }
        let Some(chat) = chats.by_transcript.get_mut(&transcript) else {
            return;
        };
        let id = chat.sub.id();
        cx.notify(&chat.sub, Invalidation::Nothing, move |system| {
            system.send_to_chat(id, &text)
        });
        chat.pending_turns += 1;
        chats.update_busy(now);
    }

    /// Процесс чата `number` сказал; чата нет - устаревшее, отброшено.
    pub(super) fn handle_signal(&mut self, number: u64, signal: ChatEvent, cx: &mut Cx<Self>) {
        let chats = self.chats.get(&());
        let Some(transcript) = chats
            .and_then(|it| it.transcript_by_number(number))
            .cloned()
        else {
            return;
        };
        let update = match signal {
            ChatEvent::Launched(Ok(())) => return log!("чат Claude: {}", transcript.display()),
            ChatEvent::Launched(Err(error)) => {
                cx.send(StatusMsg::Fail(error));
                return self.stop(&transcript, cx);
            }
            ChatEvent::Update(update) => update,
        };
        match update {
            ChatUpdate::Appended(text) => cx.send(TextsMsg::Append {
                path: transcript,
                text,
            }),
            ChatUpdate::FileEdited(path) => cx.send(DiskMsg::Recheck(path)),
            ChatUpdate::PermissionAsked(id, about, input) => {
                log!("Claude просит разрешения: {about}");
                if let Some(chats) = self.chats.get_mut(&(), cx) {
                    let ask = PermissionAsk {
                        transcript,
                        id,
                        description: about,
                        input,
                    };
                    chats.permission_asks.push_back(ask);
                }
            }
            ChatUpdate::Done => {
                let now = cx.now;
                if let Some(chats) = self.chats.get_mut(&(), cx) {
                    if let Some(chat) = chats.by_transcript.get_mut(&transcript) {
                        chat.pending_turns = chat.pending_turns.saturating_sub(1);
                    }
                    chats.update_busy(now);
                }
            }
            ChatUpdate::Ended => {
                cx.send(StatusMsg::Show(t(UiText::ChatEnded).into()));
                self.stop(&transcript, cx);
            }
        }
    }

    /// Чат стенограммы `transcript` останавливается вместе со своим процессом, его запросы разрешений
    /// отменяются, стенограмма снова проверяется на диске.
    fn stop(&mut self, transcript: &Path, cx: &mut Cx<Self>) {
        let now = cx.now;
        let has = self
            .chats
            .get(&())
            .is_some_and(|it| it.by_transcript.contains_key(transcript));
        let Some(chats) = self.chats.get_mut(&(), cx).filter(|_| has) else {
            return;
        };
        chats.by_transcript.remove(transcript);
        chats
            .permission_asks
            .retain(|ask| ask.transcript != transcript);
        chats.update_busy(now);
        cx.send(DiskMsg::ChatTranscript {
            path: transcript.to_owned(),
            live: false,
        });
    }

    /// Ответ на первый в очереди запрос разрешения.
    pub(super) fn answer_permission(&mut self, allowed: bool, cx: &mut Cx<Self>) {
        let Some(chats) = self.chats.get_mut(&(), cx) else {
            return;
        };
        let Some(ask) = chats.permission_asks.pop_front() else {
            return;
        };
        log!(
            "разрешение Claude ({}): {}",
            ask.description,
            if allowed { "да" } else { "нет" }
        );
        if let Some(chat) = chats.by_transcript.get(&ask.transcript) {
            let (sub, id) = (chat.sub.id(), ask.id);
            let input = allowed.then_some(ask.input);
            cx.notify(&chat.sub, Invalidation::Nothing, move |system| {
                system.answer_permission(sub, &id, input);
            });
        }
    }

    /// Путь `old` переехал в `new`: чаты и запросы стенограмм под ним - по новому пути.
    pub(super) fn moved(&mut self, old: &Path, new: &Path, cx: &mut Cx<Self>) {
        let to = |path: &Path| path_after_move(path, old, new);
        let waits: Vec<PathBuf> = self
            .pending_chats
            .keys()
            .filter_map(|it| to(it).map(|_| it.clone()))
            .collect();
        for from in waits {
            if let (Some(wait), Some(to)) = (self.pending_chats.remove(&from), to(&from)) {
                self.pending_chats.insert(to, wait);
            }
        }
        let under = |chats: &RunningChats| chats.by_transcript.keys().any(|it| to(it).is_some());
        if !self.chats.get(&()).is_some_and(under) {
            return;
        }
        let Some(chats) = self.chats.get_mut(&(), cx) else {
            return;
        };
        let froms: Vec<PathBuf> = chats
            .by_transcript
            .keys()
            .filter(|it| to(it).is_some())
            .cloned()
            .collect();
        for from in froms {
            let (Some(chat), Some(to)) = (chats.by_transcript.remove(&from), to(&from)) else {
                continue;
            };
            chats.by_transcript.insert(to.clone(), chat);
            cx.send(DiskMsg::ChatTranscript {
                path: from,
                live: false,
            });
            cx.send(DiskMsg::ChatTranscript {
                path: to,
                live: true,
            });
        }
        for ask in &mut chats.permission_asks {
            if let Some(to) = to(&ask.transcript) {
                ask.transcript = to;
            }
        }
    }

    /// Текст стенограммы открылся - ждавший её чат запускается; закрылся - его чат
    /// останавливается, ждавший не начнётся.
    pub(super) fn text_changed(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if cx.read::<Text>(path).is_none() {
            self.pending_chats.remove(path);
            return self.stop(path, cx);
        }
        if let Some((root, text)) = self.pending_chats.remove(path) {
            self.send_to_transcript(path.clone(), root, &text, cx);
        }
    }
}
