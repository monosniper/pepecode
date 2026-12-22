//! Вопросы серверам: кому рано - ждут, некому или не о чем - отказ, остальные - серверу от имени
//! спросившего.

use super::*;

/// Вопросы.
impl Servers {
    /// Просьба о местах поднимает и сервер, который ждал её.
    pub(super) fn asked(
        &mut self,
        question: ServerQuestion,
        responder: Responder<Self>,
        cx: &mut Cx<Self>,
    ) {
        let text = cx.read::<Text>(&question.path);
        if let (QuestionKind::Locations(..), Some(language)) =
            (&question.kind, text.and_then(server_language))
        {
            let module = language.module();
            if self
                .modules
                .get(&module)
                .is_some_and(|it| it.stage == ServerStage::Deferred)
            {
                self.stage(module, ServerStage::Idle, cx);
            }
        }
        let since = cx.now;
        self.ask_or_wait(question, responder, since, cx);
    }

    /// Вопрос - серверу от имени спросившего; рано - ждёт; некому или не о чем - отказ.
    pub(super) fn ask_or_wait(
        &mut self,
        question: ServerQuestion,
        responder: Responder<Self>,
        since: Instant,
        cx: &mut Cx<Self>,
    ) {
        let Some(text) = cx.read::<Text>(&question.path) else {
            return refuse(responder, NoAnswerReason::Stale, cx);
        };
        let language = server_language(text);
        let places = matches!(question.kind, QuestionKind::Locations(..));
        let custom = cx.read::<ToolCommands>(&()).map(|tools| &tools.servers);
        let entry = |language: Language| registry::entry(language.module(), custom?);
        let Some(language) = language.filter(|&language| entry(language).is_some()) else {
            if let Some(language) = language.filter(|_| places) {
                let none = Phrase::NoServerFor(&language.id()).to_string();
                cx.send(StatusMsg::Show(none));
            }

            return refuse(responder, NoAnswerReason::NoServer, cx);
        };
        let module = language.module();
        // Подсказки в коде - о тексте, который сервер узнал, иерархия - о проекте.
        let waits = matches!(question.kind, QuestionKind::Inlays(_));
        let about = !waits && !matches!(question.kind, QuestionKind::TypeHierarchy(_));
        if about && question.revision != text.revision() {
            return refuse(responder, NoAnswerReason::Stale, cx);
        }
        let able = |process: &RunningServer| {
            !(question.kind.needs_indexed_project() && process.is_indexing())
        };
        let ready = self.ready(module).filter(|(_, process)| able(process));
        let ready = ready.filter(|(_, it)| !waits || it.knows(&question.path, text.revision()));
        let Some(command) = ready.map(|(command, _)| command.clone()) else {
            if places {
                self.prepare(language, cx);
            }
            if !(waits || places) || !self.is_expected(module) {
                return refuse(responder, NoAnswerReason::NotReady, cx);
            }
            if let Some(waiting) = self.waiting.get_mut(&(), cx) {
                waiting.0.push(WaitingQuestion {
                    question,
                    responder,
                    since,
                    module,
                });
            }
            return;
        };
        let Some(process) = self.processes.get_mut(&command, cx) else {
            return;
        };
        let known_features = process.known_features.as_ref();
        if let Some(why) = known_features.and_then(|it| question.kind.refusal(&it.features)) {
            return refuse(responder, why, cx);
        }
        if about {
            process.send(&question.path, (text, language), cx);
        }
        let revision = text.revision();
        let query = ask::query(&process.sub, &text.snapshot, question.kind);
        cx.answer_with_query(responder, query, move |answer| {
            let said = |found| TextAnswer { revision, found };
            match answer {
                Answer::Cached(ServerReply(Ok(found))) => ServerResponse::Cached(said(found)),
                Answer::Fresh(ServerReply(Ok(found))) => ServerResponse::Fresh(said(found)),
                Answer::Cached(ServerReply(Err(words)))
                | Answer::Fresh(ServerReply(Err(words))) => {
                    ServerResponse::Refused(NoAnswerReason::Failed(words))
                }
                Answer::Failed => ServerResponse::Refused(NoAnswerReason::Died),
            }
        });
    }

    /// Ждущие вопросы заданы ещё раз: кому рано - ждёт дальше.
    pub(super) fn retry(&mut self, cx: &mut Cx<Self>) {
        if self
            .waiting
            .get(&())
            .is_none_or(|waiting| waiting.0.is_empty())
        {
            return;
        }
        let waiting = self.waiting.get_mut(&(), cx);
        for wait in waiting
            .map(|it| std::mem::take(&mut it.0))
            .unwrap_or_default()
        {
            self.ask_or_wait(wait.question, wait.responder, wait.since, cx);
        }
    }

    /// Отказ ждущим, о которых `gone`.
    pub(super) fn refuse_waiting(
        &mut self,
        gone: impl Fn(&WaitingQuestion) -> bool,
        why: &NoAnswerReason,
        cx: &mut Cx<Self>,
    ) {
        if !self
            .waiting
            .get(&())
            .is_some_and(|it| it.0.iter().any(&gone))
        {
            return;
        }
        let Some(waiting) = self.waiting.get_mut(&(), cx) else {
            return;
        };
        for wait in waiting.0.extract_if(.., |wait| gone(wait)) {
            refuse(wait.responder, why.clone(), cx);
        }
    }

    /// Сервера модуля не будет: ждавшим его - отказ.
    pub(super) fn give_up(&mut self, module: usize, why: &NoAnswerReason, cx: &mut Cx<Self>) {
        self.refuse_waiting(|wait| wait.module == module, why, cx);
    }

    /// Готовится ли сервер модуля или уже запущен: есть чего ждать.
    pub(super) fn is_expected(&self, module: usize) -> bool {
        let stage = self.modules.get(&module).map(|it| it.stage);
        let command = self.command(module);

        matches!(
            stage,
            Some(ServerStage::AwaitingPermission | ServerStage::Providing)
        ) || command.is_some_and(|it| self.processes.get(it).is_some())
    }
}
