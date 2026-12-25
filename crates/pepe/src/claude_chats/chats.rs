//! Отправляет сообщения чатам, запускает и останавливает их процессы, отвечает на запросы
//! разрешений и следит за переносом стенограмм.

use super::*;

/// Сессия чата стенограммы `transcript`: из второй строки, а если там её нет, имя файла.
fn session(transcript: &PathBuf, cx: &Cx<ClaudeChats>) -> String {
    let line = cx
        .read::<Text>(transcript)
        .filter(|text| text.snapshot.line_count() > 1)
        .map(|text| text.snapshot.line(1));
    let session = line.as_deref().and_then(chat::session_of);
    let file_name = || {
        let name = transcript.file_stem().unwrap_or_default();

        name.to_string_lossy().into_owned()
    };

    session.map_or_else(file_name, str::to_owned)
}

impl ClaudeChats {
    /// Отправляет сообщение `text`. Если показана стенограмма, его получает её чат, при
    /// необходимости запущенный заново с той же сессией. Из другой вкладки начинается новый чат в
    /// каталоге проекта, а без него - показанного файла: сначала создаётся и открывается его стенограмма, потом запускается
    /// процесс, чтобы его ответы дописывались к уже открытому тексту.
    pub(super) fn send_message(&mut self, text: String, cx: &mut Cx<Self>) {
        let Some(dir) = chat::transcripts_dir().filter(|_| !text.trim().is_empty()) else {
            return;
        };
        let shown_path = cx
            .read::<ShownFiles>(&())
            .and_then(|shown_files| shown_files.active());
        let file_folder = || shown_path.and_then(|path| path.parent());
        let root = (cx.views().project().map(PathBuf::as_path))
            .or_else(file_folder)
            .map(Path::to_owned)
            .unwrap_or_default();
        if let Some(transcript) = shown_path.filter(|path| path.starts_with(&dir)).cloned() {
            let text_view = cx.read::<Text>(&transcript);
            let first_line = text_view.map(|text| text.snapshot.line(0));
            let title_root = first_line.and_then(|first_line| {
                let title_path = first_line.trim_end().strip_prefix(chat::TITLE)?;

                Some(PathBuf::from(title_path))
            });
            return self.send_to_transcript(transcript, title_root.unwrap_or(root), &text, cx);
        }
        let title = format!("{}{}", chat::TITLE, root.display());
        let query = Query::new(WorkQueue::FileOps, move |system| {
            system.create_transcript(&dir, &title)
        });
        cx.query(query, move |answer| ClaudeChatsMsg::TranscriptCreated {
            root: root.clone(),
            text: text.clone(),
            answer,
        });
    }

    /// Открывает созданную стенограмму нового чата; сам чат запустится, когда откроется её текст.
    pub(super) fn transcript_created(
        &mut self,
        (root, text): (PathBuf, String),
        answer: Answer<Result<PathBuf, String>>,
        cx: &mut Cx<Self>,
    ) {
        let transcript = match answer {
            Answer::Cached(created_chat) | Answer::Fresh(created_chat) => created_chat,
            Answer::Failed => Err(internal_error().into()),
        };
        match transcript {
            Ok(transcript) => {
                self.pending_chats.insert(transcript.clone(), (root, text));
                let params = OpenParams {
                    show: true,
                    ..OpenParams::default()
                };
                cx.send(TextsMsg::Open {
                    path: transcript,
                    at: None,
                    params,
                });
            }
            Err(error) => cx.send(StatusMsg::Fail(error)),
        }
    }

    /// Отправляет сообщение `text` чату стенограммы `transcript`. Если чат не идёт, запускает его
    /// командой из настроек в каталоге `root`.
    fn send_to_transcript(
        &mut self,
        transcript: PathBuf,
        root: PathBuf,
        text: &str,
        cx: &mut Cx<Self>,
    ) {
        let text = text.trim().to_owned();
        let now = cx.now;
        let running_chat = self
            .chats
            .get(&())
            .and_then(|chats| chats.by_transcript.get(&transcript));
        let new_chat = match running_chat {
            Some(_) => None,
            None => {
                self.opened_count += 1;
                let number = self.opened_count;
                let command = cx
                    .read::<ToolCommands>(&())
                    .map(|tools| tools.claude.clone());
                let session = session(&transcript, cx);
                let chat_start = ChatStart {
                    command: command.unwrap_or_default(),
                    root,
                    session,
                    transcript: transcript.clone(),
                };
                let to_msg = move |event| ClaudeChatsMsg::ProcessEvent(number, event);
                Some((number, cx.subscribe(ChatSubscription(chat_start), to_msg)))
            }
        };
        let Some(chats) = self.chats.get_mut(&(), cx) else {
            return;
        };
        if let Some((number, subscription)) = new_chat {
            let chat = Chat {
                number,
                subscription,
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
        let chat_id = chat.subscription.id();
        cx.notify(&chat.subscription, Invalidation::Nothing, move |system| {
            system.send_to_chat(chat_id, &text)
        });
        chat.pending_turns += 1;
        chats.update_busy(now);
    }

    /// Обрабатывает событие процесса чата `number`; события остановленных чатов отбрасываются.
    pub(super) fn handle_process_event(
        &mut self,
        number: u64,
        event: ChatEvent,
        cx: &mut Cx<Self>,
    ) {
        let chats = self.chats.get(&());
        let Some(transcript) = chats
            .and_then(|chats| chats.transcript_by_number(number))
            .cloned()
        else {
            return;
        };
        let update = match event {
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
            ChatUpdate::PermissionAsked(id, description, input) => {
                log!("Claude просит разрешения: {description}");
                if let Some(chats) = self.chats.get_mut(&(), cx) {
                    let permission = PendingPermission {
                        transcript,
                        id,
                        description,
                        input,
                    };
                    chats.pending_permissions.push_back(permission);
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

    /// Останавливает чат стенограммы `transcript` и его процесс и отменяет его запросы разрешений.
    /// Изменения стенограммы на диске снова отслеживаются.
    fn stop(&mut self, transcript: &Path, cx: &mut Cx<Self>) {
        let now = cx.now;
        let has_chat = self
            .chats
            .get(&())
            .is_some_and(|chats| chats.by_transcript.contains_key(transcript));
        let Some(chats) = self.chats.get_mut(&(), cx).filter(|_| has_chat) else {
            return;
        };
        chats.by_transcript.remove(transcript);
        chats
            .pending_permissions
            .retain(|permission| permission.transcript != transcript);
        chats.update_busy(now);
        cx.send(DiskMsg::ChatTranscript {
            path: transcript.to_owned(),
            live: false,
        });
    }

    /// Отвечает на первый в очереди запрос разрешения.
    pub(super) fn answer_permission(&mut self, is_allowed: bool, cx: &mut Cx<Self>) {
        let Some(chats) = self.chats.get_mut(&(), cx) else {
            return;
        };
        let Some(permission) = chats.pending_permissions.pop_front() else {
            return;
        };
        log!(
            "разрешение Claude ({}): {}",
            permission.description,
            if is_allowed { "да" } else { "нет" }
        );
        if let Some(chat) = chats.by_transcript.get(&permission.transcript) {
            let (chat_id, request_id) = (chat.subscription.id(), permission.id);
            let input = is_allowed.then_some(permission.input);
            cx.notify(&chat.subscription, Invalidation::Nothing, move |system| {
                system.answer_permission(chat_id, &request_id, input);
            });
        }
    }

    /// Путь `old` переехал в `new`: переводит чаты и запросы затронутых стенограмм на новый путь.
    pub(super) fn transcripts_moved(&mut self, old: &Path, new: &Path, cx: &mut Cx<Self>) {
        let path_after = |path: &Path| path_after_move(path, old, new);
        let pending_paths: Vec<PathBuf> = self
            .pending_chats
            .keys()
            .filter_map(|path| path_after(path).map(|_| path.clone()))
            .collect();
        for old_path in pending_paths {
            if let (Some(pending_chat), Some(new_path)) =
                (self.pending_chats.remove(&old_path), path_after(&old_path))
            {
                self.pending_chats.insert(new_path, pending_chat);
            }
        }
        let has_moved = |chats: &RunningChats| {
            (chats.by_transcript.keys()).any(|path| path_after(path).is_some())
        };
        if !self.chats.get(&()).is_some_and(has_moved) {
            return;
        }
        let Some(chats) = self.chats.get_mut(&(), cx) else {
            return;
        };
        let old_paths: Vec<PathBuf> = chats
            .by_transcript
            .keys()
            .filter(|path| path_after(path).is_some())
            .cloned()
            .collect();
        for old_path in old_paths {
            let (Some(chat), Some(new_path)) =
                (chats.by_transcript.remove(&old_path), path_after(&old_path))
            else {
                continue;
            };
            chats.by_transcript.insert(new_path.clone(), chat);
            cx.send(DiskMsg::ChatTranscript {
                path: old_path,
                live: false,
            });
            cx.send(DiskMsg::ChatTranscript {
                path: new_path,
                live: true,
            });
        }
        for permission in &mut chats.pending_permissions {
            if let Some(new_path) = path_after(&permission.transcript) {
                permission.transcript = new_path;
            }
        }
    }

    /// Когда текст стенограммы открылся, запускает ждавший её чат, а когда закрылся, останавливает
    /// чат или отменяет ещё не начатый.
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
