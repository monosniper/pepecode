//! Сообщает серверам об открытии, правках и закрытии текстов и принимает от них токены и
//! структуру этих текстов.

use pepe_core::Snapshot;

use super::*;

impl Servers {
    /// Отправляет готовому серверу `command` открытые тексты его языков, которых он ещё не знает.
    pub(super) fn send_open_texts(&mut self, command: &Program, cx: &mut Cx<Self>) {
        for (path, _, language) in parsed_texts(cx) {
            let process = self.processes.get(command);
            if self.command(language.module()) == Some(command)
                && process.is_some_and(|process| !process.sent_texts.contains_key(path))
            {
                self.sync_text(path, cx);
            }
        }
        self.retry_waiting(cx);
    }

    /// Отправляет готовому серверу нынешний текст и спрашивает о токенах и структуре.
    pub(super) fn sync_text(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        self.typing_deadlines.remove(path);
        let text = cx.read::<Text>(path);
        let Some((text, language)) = text.and_then(|text| Some((text, server_language(text)?)))
        else {
            return;
        };
        let Some(command) = self
            .ready_process(language.module())
            .map(|(command, _)| command.clone())
        else {
            return;
        };
        let Some(process) = self.processes.get_mut(&command, cx) else {
            return;
        };
        process.send(path, (text, language), cx);
        let Some(known_features) = &process.known_features else {
            return;
        };
        let mut queries = Vec::new();
        if !known_features.legend.is_empty() {
            let legend = known_features.legend.clone();
            let tokens = ask::tokens(&process.subscription, &text.snapshot, legend);
            queries.push(tokens.in_slot(RequestSlot::for_file("tokens", path)));
        }
        if known_features.features.symbols {
            let outline = ask::symbols(&process.subscription, path);
            queries.push(outline.in_slot(RequestSlot::for_file("outline", path)));
        }
        for query in queries {
            let (file, snapshot) = (path.clone(), text.snapshot.clone());
            cx.query(query, move |answer| {
                let (path, snapshot) = (file.clone(), snapshot.clone());

                ServersMsg::TextInfoReceived {
                    path,
                    snapshot,
                    answer,
                }
            });
        }
    }

    /// Текст записан: серверы, которые этого ждут, узнают о записи после последней правки.
    pub(super) fn text_saved(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if self.typing_deadlines.contains_key(path) {
            self.sync_text(path, cx);
        }
        let Some(snapshot) = cx.read::<Text>(path).map(|text| text.snapshot.clone()) else {
            return;
        };
        for command in self.processes.ids() {
            let Some(process) = self.processes.get(&command) else {
                continue;
            };
            let known_features =
                (process.known_features.as_ref()).filter(|_| process.sent_texts.contains_key(path));
            if let Some(save) = known_features.and_then(|known| known.features.save) {
                let notice = DocumentNotice::Save {
                    path: path.clone(),
                    text: save.includes_text.then(|| snapshot.clone()),
                };
                process.notify(Invalidation::Nothing, notice, cx);
            }
        }
    }

    /// Закрывает текст у всех процессов, кроме `kept_server`.
    fn close(&mut self, path: &PathBuf, kept_server: Option<&Program>, cx: &mut Cx<Self>) {
        let has_pending_edit = self.typing_deadlines.contains_key(path);
        for command in self.processes.ids() {
            let process = self.processes.get(&command);
            if Some(&command) == kept_server
                || process.is_none_or(|process| !process.sent_texts.contains_key(path))
            {
                continue;
            }
            let Some(process) = self.processes.get_mut(&command, cx) else {
                continue;
            };
            if let Some(sent) = process.sent_texts.remove(path) {
                let invalidation = match sent.unchanged && !has_pending_edit {
                    true => Invalidation::Nothing,
                    false => Invalidation::File(path.clone()),
                };
                process.notify(invalidation, DocumentNotice::Close(path.clone()), cx);
            }
        }
    }

    /// Текст сменился, появился или закрыт. Новый для сервера текст отправляется сразу, правка -
    /// после паузы набора.
    pub(super) fn text_changed(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let text = cx.read::<Text>(path);
        let language = text.and_then(server_language);
        let current_server = language.and_then(|language| self.command(language.module()).cloned());
        self.close(path, current_server.as_ref(), cx);
        let Some((text, language)) = text.zip(language) else {
            return self.forget(path, text.is_some(), cx);
        };
        if self.prepared_for.insert(path.clone(), text.opening_id) != Some(text.opening_id) {
            self.prepare(language, cx);
        }
        self.follow(path, cx);
        let Some((_, process)) = self.ready_process(language.module()) else {
            return;
        };
        if !process.sent_texts.contains_key(path) {
            self.sync_text(path, cx);
            self.retry_waiting(cx);
        } else if !process.knows_revision(path, text.revision()) {
            self.typing_deadlines
                .insert(path.clone(), cx.now + TYPING_DELAY);
        }
    }

    /// Текст закрыт или у него нет языка: забывает всё о нём и отказывает ждущим вопросам.
    fn forget(&mut self, path: &PathBuf, is_open: bool, cx: &mut Cx<Self>) {
        self.typing_deadlines.remove(path);
        self.prepared_for.remove(path);
        for name in ["tokens", "outline"] {
            cx.cancel(RequestSlot::for_file(name, path));
        }
        self.problems.remove(path, cx);
        self.outlines.remove(path, cx);
        self.tokens.remove(path, cx);
        let reason = match is_open {
            true => NoAnswerReason::NoServer,
            false => NoAnswerReason::Stale,
        };
        self.refuse_waiting(
            |waiting_question| waiting_question.question.path == *path,
            &reason,
            cx,
        );
    }

    /// Сдвигает места замечаний и токенов к нынешнему тексту.
    pub(super) fn follow(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            return;
        };
        let (revision, journal) = (text.revision(), cx.read::<Journal>(path));
        if self
            .problems
            .get(path)
            .is_some_and(|problems| problems.is_outdated(revision))
            && let Some(problems) = self.problems.get_mut(path, cx)
        {
            problems.follow(text, journal);
        }
        if self
            .tokens
            .get(path)
            .is_some_and(|tokens| tokens.revision != revision)
        {
            let tokens = self.tokens.get_mut(path, cx);
            if !tokens.is_some_and(|tokens| tokens.try_follow(text, journal)) {
                self.tokens.remove(path, cx);
            }
        }
    }

    /// Сохраняет токены или структуру из ответа сервера; `snapshot` - текст, о котором его
    /// спросили.
    pub(super) fn text_info_received(
        &mut self,
        path: PathBuf,
        snapshot: Snapshot,
        answer: Answer<ServerReply>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Cached(ServerReply(Ok(server_answer)))
        | Answer::Fresh(ServerReply(Ok(server_answer)))) = answer
        else {
            return;
        };
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        match &*server_answer {
            ServerAnswer::Tokens(received_tokens) => {
                let tokens = Tokens::new(snapshot.revision(), text, received_tokens.clone());
                self.tokens.insert(path.clone(), tokens, cx);
                self.follow(&path, cx);
            }
            ServerAnswer::Symbols(Some(symbols)) => {
                let flat_symbols = breadcrumbs::symbols(Some((**symbols).clone()), &snapshot);
                let (symbols, flat_symbols) = (symbols.clone(), Arc::new(flat_symbols));
                let outline = OutlineState(OutlineView {
                    revision: snapshot.revision(),
                    symbols,
                    flat_symbols,
                });
                self.outlines.insert(path, outline, cx);
            }
            _ => {}
        }
    }
}
