//! Тексты у серверов: открытие, правки, закрытие, перенос, ответы серверов о них.

use super::*;

/// Тексты у серверов.
impl Servers {
    /// Открытые тексты, чей сервер - готовый `command` и которых он не знает, - ему.
    pub(super) fn serve_open(&mut self, command: &Program, cx: &mut Cx<Self>) {
        for (path, _, language) in texts(cx) {
            let process = self.processes.get(command);
            if self.command(language.module()) == Some(command)
                && process.is_some_and(|process| !process.sent_texts.contains_key(path))
            {
                self.sync_text(path, cx);
            }
        }
        self.retry(cx);
    }

    /// Готовый сервер узнаёт нынешний текст, и его спрашивают о токенах и структуре.
    pub(super) fn sync_text(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        self.due.remove(path);
        let text = cx.read::<Text>(path);
        let Some((text, language)) = text.and_then(|text| Some((text, server_language(text)?)))
        else {
            return;
        };
        let Some(command) = self.ready(language.module()).map(|(it, _)| it.clone()) else {
            return;
        };
        let Some(process) = self.processes.get_mut(&command, cx) else {
            return;
        };
        process.send(path, (text, language), cx);
        let Some(known_features) = &process.known_features else {
            return;
        };
        let mut asks = Vec::new();
        if !known_features.legend.is_empty() {
            let legend = known_features.legend.clone();
            let tokens = ask::tokens(&process.sub, &text.snapshot, legend);
            asks.push(tokens.in_slot(RequestSlot::for_file("tokens", path)));
        }
        if known_features.features.symbols {
            let outline = ask::symbols(&process.sub, path);
            asks.push(outline.in_slot(RequestSlot::for_file("outline", path)));
        }
        let revision = text.revision();
        for query in asks {
            let file = path.clone();
            cx.query(query, move |answer| {
                let path = file.clone();

                ServersMsg::TextInfoReceived {
                    path,
                    revision,
                    answer,
                }
            });
        }
    }

    /// Процессы, кроме `but`, текста не держат.
    fn close(&mut self, path: &PathBuf, but: Option<&Program>, cx: &mut Cx<Self>) {
        let late = self.due.contains_key(path);
        for command in self.processes.ids() {
            let held = self.processes.get(&command);
            if Some(&command) == but || held.is_none_or(|it| !it.sent_texts.contains_key(path)) {
                continue;
            }
            let Some(process) = self.processes.get_mut(&command, cx) else {
                continue;
            };
            if let Some(sent) = process.sent_texts.remove(path) {
                let invalidation = match sent.unchanged && !late {
                    true => Invalidation::Nothing,
                    false => Invalidation::File(path.clone()),
                };
                process.note(invalidation, DocumentNotice::Close(path.clone()), cx);
            }
        }
    }

    /// Текст сменился, появился или закрыт: новый для сервера уходит сразу, правка - после паузы
    /// набора.
    pub(super) fn changed_text(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let text = cx.read::<Text>(path);
        let language = text.and_then(server_language);
        let but = language.and_then(|it| self.command(it.module()).cloned());
        self.close(path, but.as_ref(), cx);
        let Some((text, language)) = text.zip(language) else {
            return self.forget(path, text.is_some(), cx);
        };
        if self.prepared_for.insert(path.clone(), text.opened) != Some(text.opened) {
            self.prepare(language, cx);
        }
        self.follow(path, cx);
        let Some((_, process)) = self.ready(language.module()) else {
            return;
        };
        if !process.sent_texts.contains_key(path) {
            self.sync_text(path, cx);
            self.retry(cx);
        } else if !process.knows(path, text.revision()) {
            self.due.insert(path.clone(), cx.now + TYPING_DELAY);
        }
    }

    /// Текст закрыт или у него нет языка.
    fn forget(&mut self, path: &PathBuf, open: bool, cx: &mut Cx<Self>) {
        self.due.remove(path);
        self.prepared_for.remove(path);
        for name in ["tokens", "outline"] {
            cx.cancel(RequestSlot::for_file(name, path));
        }
        self.problems.remove(path, cx);
        self.outlines.remove(path, cx);
        self.tokens.remove(path, cx);
        let why = match open {
            true => NoAnswerReason::NoServer,
            false => NoAnswerReason::Stale,
        };
        self.refuse_waiting(|wait| wait.question.path == *path, &why, cx);
    }

    /// Места замечаний и токенов - к нынешнему тексту.
    pub(super) fn follow(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            return;
        };
        let (revision, journal) = (text.revision(), cx.read::<Journal>(path));
        if self
            .problems
            .get(path)
            .is_some_and(|held| held.is_outdated(revision))
            && let Some(held) = self.problems.get_mut(path, cx)
        {
            held.follow(text, journal);
        }
        if self
            .tokens
            .get(path)
            .is_some_and(|it| it.revision != revision)
        {
            let tokens = self.tokens.get_mut(path, cx);
            if !tokens.is_some_and(|tokens| tokens.follow(text, journal)) {
                self.tokens.remove(path, cx);
            }
        }
    }

    /// Сервер рассказал о тексте `revision`.
    pub(super) fn text_info_received(
        &mut self,
        path: PathBuf,
        revision: u64,
        answer: Answer<ServerReply>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Cached(ServerReply(Ok(found))) | Answer::Fresh(ServerReply(Ok(found)))) =
            answer
        else {
            return;
        };
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        match &*found {
            ServerAnswer::Tokens(list) => {
                let tokens = Tokens::new(revision, text, list.clone());
                self.tokens.insert(path.clone(), tokens, cx);
                self.follow(&path, cx);
            }
            ServerAnswer::Symbols(Some(symbols)) => {
                let found = breadcrumbs::symbols(Some((**symbols).clone()), &text.snapshot);
                let (symbols, found) = (symbols.clone(), Arc::new(found));
                let shape = OutlineState(OutlineView {
                    revision,
                    symbols,
                    found,
                });
                self.outlines.insert(path, shape, cx);
            }
            _ => {}
        }
    }
}
