//! Вопросы серверам. Готовому серверу вопрос передаётся от имени спросившего, при неготовом ждёт;
//! если ответить некому или текст другой, спросивший получает отказ.

use pepe_lib::lsp::rename::RenameTarget;

use super::*;

/// Ответ спросившему о тексте `revision` из ответа `answer` сервера. `is_text_recent` - то же, что в
/// `TextAnswer`.
fn response(revision: u64, is_text_recent: bool, answer: Answer<ServerReply>) -> ServerResponse {
    let text_answer = |answer| TextAnswer {
        revision,
        is_text_recent,
        answer,
    };
    match answer {
        Answer::Cached(ServerReply(Ok(found))) => ServerResponse::Cached(text_answer(found)),
        Answer::Fresh(ServerReply(Ok(found))) => ServerResponse::Fresh(text_answer(found)),
        Answer::Cached(ServerReply(Err(error))) | Answer::Fresh(ServerReply(Err(error))) => {
            ServerResponse::Refused(NoAnswerReason::Failed(error))
        }
        Answer::Failed => ServerResponse::Refused(NoAnswerReason::Died),
    }
}

impl Servers {
    /// Принимает вопрос; просьба пользователя запускает и сервер, отложенный до неё.
    pub(super) fn accept_question(
        &mut self,
        question: ServerQuestion,
        responder: Responder<Self>,
        cx: &mut Cx<Self>,
    ) {
        let text = cx.read::<Text>(&question.path);
        if question.kind.starts_server()
            && let Some(language) = text.and_then(server_language)
        {
            let module = language.module();
            if self
                .modules
                .get(&module)
                .is_some_and(|language_module| language_module.stage == ServerStage::Deferred)
            {
                self.set_stage(module, ServerStage::Idle, cx);
            }
        }
        let asked_at = cx.now;
        self.ask_or_wait(question, responder, asked_at, cx);
    }

    /// Передаёт вопрос серверу от имени спросившего. Если сервер не готов, вопрос ждёт; если
    /// ответить некому или текст другой, спросивший получает отказ.
    pub(super) fn ask_or_wait(
        &mut self,
        mut question: ServerQuestion,
        responder: Responder<Self>,
        asked_at: Instant,
        cx: &mut Cx<Self>,
    ) {
        let Some(text) = cx.read::<Text>(&question.path) else {
            return refuse(responder, NoAnswerReason::Stale, cx);
        };
        let language = server_language(text);
        let starts_server = question.kind.starts_server();
        let server_overrides = cx.read::<ToolCommands>(&()).map(|tools| &tools.servers);
        let server_entry =
            |language: Language| registry::entry(language.module(), server_overrides?);
        let Some(language) = language.filter(|&language| server_entry(language).is_some()) else {
            if let Some(language) = language.filter(|_| starts_server) {
                let message = Phrase::NoServerFor(shown(language.id()));
                cx.tell(UiText::LanguageServers, message);
            }

            return refuse(responder, NoAnswerReason::NoServer, cx);
        };
        if cx.views().project().is_none() {
            if matches!(question.kind, QuestionKind::Locations(..)) {
                cx.refuse(UiText::NoProject);
            }

            return refuse(responder, NoAnswerReason::NoProject, cx);
        }
        let module = language.module();
        // Подсказки в коде ждут, пока сервер узнает текст, а иерархии типов текст не нужен.
        let waits_for_text = matches!(question.kind, QuestionKind::Inlays(_));
        let needs_current_text =
            !waits_for_text && !matches!(question.kind, QuestionKind::TypeHierarchy(_));
        if needs_current_text && question.revision != text.revision() {
            return refuse(responder, NoAnswerReason::Stale, cx);
        }
        let can_answer = |process: &RunningServer| {
            // Просили ещё до готовности сервера: читать проект он, может быть, только начнёт.
            let awaits_reading = starts_server && process.may_start_reading(asked_at);
            let is_reading = process.is_indexing() || awaits_reading;

            !(question.kind.needs_indexed_project() && is_reading)
        };
        let ready_server = self
            .ready_process(module)
            .filter(|(_, process)| can_answer(process));
        let ready_server = ready_server.filter(|(_, process)| {
            !waits_for_text || process.knows_revision(&question.path, text.revision())
        });
        let Some(command) = ready_server.map(|(command, _)| command.clone()) else {
            if starts_server {
                self.prepare(language, cx);
            }
            if !(waits_for_text || starts_server) || !self.is_expected(module) {
                return refuse(responder, NoAnswerReason::NotReady, cx);
            }
            if let Some(waiting_questions) = self.waiting_questions.get_mut(&(), cx) {
                waiting_questions.0.push(WaitingQuestion {
                    question,
                    responder,
                    asked_at,
                    module,
                });
            }
            return;
        };
        let Some(process) = self.processes.get_mut(&command, cx) else {
            return;
        };
        let known_features = process.known_features.as_ref();
        if let Some(reason) = known_features
            .and_then(|known_features| question.kind.refusal(&known_features.features))
        {
            return refuse(responder, reason, cx);
        }
        // Пока сервер не запустился, о возможности форматировать часть файла не знал и спросивший.
        if let QuestionKind::Format { lines, .. } = &mut question.kind
            && known_features.is_some_and(|it| !it.features.formats_ranges)
        {
            *lines = None;
        }
        let revision = text.revision();
        let is_word_renamed = matches!(question.kind, QuestionKind::PrepareRename(_))
            && known_features.is_some_and(|it| !it.features.prepare_rename);
        if is_word_renamed {
            let rename_target = Arc::new(ServerAnswer::RenameTarget(RenameTarget::Word));
            let answer = ServerResponse::Fresh(TextAnswer {
                revision,
                is_text_recent: false,
                answer: rename_target,
            });
            return cx.answer(responder, Reply::Answered(answer));
        }
        if needs_current_text {
            process.send(&question.path, (text, language), cx);
        }
        // Правки всех файлов сервер считает по их нынешним текстам.
        if matches!(question.kind, QuestionKind::Rename { .. }) {
            let texts: Vec<_> = parsed_texts(cx).collect();
            for (path, text, language) in texts {
                if language.module() == module {
                    process.send(path, (text, language), cx);
                }
            }
        }
        let is_text_recent = process.is_text_recent(&question.path, cx.now);
        let query = ask::query(&process.subscription, &text.snapshot, question.kind);
        cx.answer_with_query(responder, query, move |answer| {
            response(revision, is_text_recent, answer)
        });
    }

    /// Спрашивает готовый сервер о символах проекта. Не ждёт: когда сервер станет готов, видно по
    /// `ServerActivity`, и вопрос задают снова.
    pub(super) fn ask_project_symbols(
        &mut self,
        question: ProjectSymbolsQuestion,
        responder: Responder<Self>,
        cx: &mut Cx<Self>,
    ) {
        let process = self.processes.get(&question.server);
        let known_features = process.and_then(|process| process.known_features.as_ref());
        let Some((process, known_features)) = process.zip(known_features) else {
            return refuse(responder, NoAnswerReason::NotReady, cx);
        };
        if !known_features.features.project_symbols {
            return refuse(responder, NoAnswerReason::Unable, cx);
        }
        let query = ask::project_symbols(&process.subscription, question.typed_text);
        cx.answer_with_query(responder, query, |answer| response(0, false, answer));
    }

    /// Задаёт ждущие вопросы ещё раз; те, на которые сервер не готов ответить, ждут дальше.
    pub(super) fn retry_waiting(&mut self, cx: &mut Cx<Self>) {
        if self
            .waiting_questions
            .get(&())
            .is_none_or(|waiting_questions| waiting_questions.0.is_empty())
        {
            return;
        }
        let waiting_questions = self.waiting_questions.get_mut(&(), cx);
        for waiting_question in waiting_questions
            .map(|waiting_questions| std::mem::take(&mut waiting_questions.0))
            .unwrap_or_default()
        {
            self.ask_or_wait(
                waiting_question.question,
                waiting_question.responder,
                waiting_question.asked_at,
                cx,
            );
        }
    }

    /// Отказывает ждущим вопросам, для которых верно `is_matching`.
    pub(super) fn refuse_waiting(
        &mut self,
        is_matching: impl Fn(&WaitingQuestion) -> bool,
        reason: &NoAnswerReason,
        cx: &mut Cx<Self>,
    ) {
        if !self
            .waiting_questions
            .get(&())
            .is_some_and(|waiting_questions| waiting_questions.0.iter().any(&is_matching))
        {
            return;
        }
        let Some(waiting_questions) = self.waiting_questions.get_mut(&(), cx) else {
            return;
        };
        for waiting_question in waiting_questions
            .0
            .extract_if(.., |waiting_question| is_matching(waiting_question))
        {
            refuse(waiting_question.responder, reason.clone(), cx);
        }
    }

    /// Отказывает вопросам, которые ждали сервера модуля: его не будет.
    pub(super) fn refuse_module(
        &mut self,
        module: usize,
        reason: &NoAnswerReason,
        cx: &mut Cx<Self>,
    ) {
        self.refuse_waiting(
            |waiting_question| waiting_question.module == module,
            reason,
            cx,
        );
    }

    /// Есть ли смысл ждать сервера модуля: он готовится или уже запущен.
    pub(super) fn is_expected(&self, module: usize) -> bool {
        let stage = self
            .modules
            .get(&module)
            .map(|language_module| language_module.stage);
        let command = self.command(module);

        matches!(
            stage,
            Some(ServerStage::AwaitingPrograms | ServerStage::Providing)
        ) || command.is_some_and(|command| self.processes.get(command).is_some())
    }
}
