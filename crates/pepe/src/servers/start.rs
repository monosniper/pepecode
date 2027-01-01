//! Ищет команды серверов, запускает их процессы и следит за ходом их работы и завершением.

use super::*;
use pepe_lib::infra::failure::Failure;

impl Servers {
    /// Команда сервера модуля, если она готова и сервер у языка есть.
    pub(super) fn command(&self, module: usize) -> Option<&Program> {
        let command = self.modules.get(&module)?.command.as_ref()?;

        (!command.is_empty()).then_some(command)
    }

    /// Процесс, который готов к вопросам о текстах модуля.
    pub(super) fn ready_process(&self, module: usize) -> Option<(&Program, &RunningServer)> {
        let command = self.command(module)?;
        let process = self.processes.get(command)?;

        process
            .known_features
            .is_some()
            .then_some((command, process))
    }

    pub(super) fn set_stage(&mut self, module: usize, stage: ServerStage, cx: &mut Cx<Self>) {
        if let Some(language_module) = self.modules.get_mut(&module, cx) {
            language_module.stage = stage;
        }
    }

    /// Готовит сервер языка; без проекта серверы не нужны. Если команда известна, запускает её; о
    /// сервере, который ставит редактор, сначала спрашивает `Requirements`, есть ли чем его ставить;
    /// остальные ищет в системе.
    pub(super) fn prepare(&mut self, language: Language, cx: &mut Cx<Self>) {
        if cx.views().project().is_none() {
            return;
        }
        let module = language.module();
        let is_enabled =
            (cx.read::<Languages>(&())).is_some_and(|languages| languages.has(language));
        let Some(tools) = cx.read::<ToolCommands>(&()).filter(|_| is_enabled) else {
            return;
        };
        if self.modules.get(&module).is_none() {
            let new_module = LanguageModule {
                config: tools.servers[module].clone(),
                command: None,
                stage: ServerStage::Idle,
            };
            self.modules.insert(module, new_module, cx);
        }
        let language_module = self.modules.get(&module);
        let Some(language_module) =
            language_module.filter(|language_module| language_module.stage == ServerStage::Idle)
        else {
            return;
        };
        if let Some(command) = language_module.command.clone() {
            return self.start(command, module, cx);
        }
        match registry::entry(module, &tools.servers) {
            Some(entry) if entry.install == Install::Nothing => self.find_program(module, cx),
            Some(_) => {
                self.set_stage(module, ServerStage::AwaitingPrograms, cx);
                let question = RequirementQuestion::Server(language);
                cx.ask::<Requirements>(question, request_slot(module), move |reply| {
                    ServersMsg::RequirementAnswered(module, reply)
                });
            }
            None => {
                if let Some(language_module) = self.modules.get_mut(&module, cx) {
                    language_module.command = Some(Program::new());
                }
            }
        }
    }

    /// Ищет команду сервера модуля или устанавливает его.
    pub(super) fn find_program(&mut self, module: usize, cx: &mut Cx<Self>) {
        let server_overrides = cx.read::<ToolCommands>(&()).map(|tools| &tools.servers);
        let Some(entry) =
            server_overrides.and_then(|server_overrides| registry::entry(module, server_overrides))
        else {
            return;
        };
        let Some(root) = cx.read::<Project>(&()).cloned() else {
            return;
        };
        self.set_stage(module, ServerStage::Providing, cx);
        let query = Query::cancellable(WorkQueue::Programs, move |system, cancel_token| {
            system.find_or_install_server(&entry, &root, &|| cancel_token.is_needed())
        });
        cx.query(
            query
                .in_slot(request_slot(module))
                .shown(UiText::WorkProviding, WorkRank::Requested),
            move |command| ServersMsg::ProgramFound(module, command),
        );
    }

    pub(super) fn requirement_answered(
        &mut self,
        module: usize,
        reply: Reply<RequirementAnswer>,
        cx: &mut Cx<Self>,
    ) {
        if self
            .modules
            .get(&module)
            .is_none_or(|language_module| language_module.stage != ServerStage::AwaitingPrograms)
        {
            return;
        }
        self.set_stage(module, ServerStage::Idle, cx);
        match reply {
            Reply::Answered(RequirementAnswer::Present | RequirementAnswer::Installed) => {
                self.find_program(module, cx);
            }
            // `Requirements` сброшен и не ответит, а сервер всё ещё нужен.
            Reply::ServiceReset => self.prepare(Language::TABLE[module].0, cx),
            _ => self.refuse_module(module, &NoAnswerReason::NotReady, cx),
        }
    }

    pub(super) fn program_found(
        &mut self,
        module: usize,
        command: Answer<Result<Vec<OsString>, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let command = match command {
            Answer::Cached(command) | Answer::Fresh(command) => command,
            Answer::Failed => Err(UiText::InternalError.into()),
        };
        match command {
            Ok(command) => {
                if let Some(language_module) = self.modules.get_mut(&module, cx) {
                    (language_module.command, language_module.stage) =
                        (Some(command.clone()), ServerStage::Idle);
                }
                self.start(command, module, cx);
            }
            Err(error) => {
                self.set_stage(module, ServerStage::Deferred, cx);
                cx.tell_failure(UiText::LanguageServers, error);
                self.refuse_module(module, &NoAnswerReason::NotReady, cx);
            }
        }
    }

    /// Запускает сервер; уже запущенному отправляет открытые тексты.
    pub(super) fn start(&mut self, command: Program, module: usize, cx: &mut Cx<Self>) {
        let languages = cx.read::<Languages>(&());
        let is_enabled =
            languages.is_some_and(|languages| languages.has(Language::TABLE[module].0));
        if command.is_empty() || !is_enabled {
            return;
        }
        if self.processes.get(&command).is_some() {
            return self.send_open_texts(&command, cx);
        }
        let Some(root) = cx.read::<Project>(&()).cloned() else {
            return;
        };
        let tools = cx.read::<ToolCommands>(&()).filter(|_| self.review);
        let entry = tools.and_then(|tools| registry::entry(module, &tools.servers));
        let server_start = ServerStart {
            root,
            command: command.clone(),
            options: entry.and_then(|entry| entry.review),
            background_works: Language::TABLE[module].0.background_works(),
        };
        let event_command = command.clone();
        let subscription = cx.subscribe(ServerSubscription(server_start), move |event| {
            ServersMsg::ProcessEvent(event_command.clone(), event)
        });
        let process = RunningServer {
            subscription,
            started_at: cx.now,
            known_features: None,
            indexing: ServerProgress::default(),
            awaiting_work_since: None,
            busy: None,
            work_descriptions: BTreeMap::new(),
            sent_texts: BTreeMap::new(),
        };
        self.processes.insert(command, process, cx);
    }

    /// Останавливает все серверы и готовит нужные открытым текстам заново.
    pub(super) fn restart(&mut self, cx: &mut Cx<Self>) {
        for command in self.processes.ids() {
            self.remove_process(&command, cx);
        }
        for module in self.modules.ids() {
            let is_deferred = |it: &LanguageModule| it.stage == ServerStage::Deferred;
            if self.modules.get(&module).is_some_and(is_deferred) {
                self.set_stage(module, ServerStage::Idle, cx);
            }
        }
        self.prepare_all(cx);
    }

    /// Готовит серверы языков всех открытых текстов.
    pub(super) fn prepare_all(&mut self, cx: &mut Cx<Self>) {
        let mut languages: Vec<Language> =
            parsed_texts(cx).map(|(.., language)| language).collect();
        languages.sort();
        languages.dedup_by_key(|language| language.module());
        for language in languages {
            self.prepare(language, cx);
        }
    }

    /// Если сменились включённые языки или команды, забывает команды, найденные по прежним настройкам, и
    /// останавливает процессы, которые включённым языкам не нужны.
    pub(super) fn settings_changed(&mut self, cx: &mut Cx<Self>) {
        let Some((languages, tools)) = cx.read::<Languages>(&()).zip(cx.read::<ToolCommands>(&()))
        else {
            return;
        };
        let settings = (
            languages.enabled_modules().clone(),
            Arc::clone(&tools.servers),
        );
        if self.applied_settings.as_ref() == Some(&settings) {
            return;
        }
        self.applied_settings = Some(settings);
        for module in self.modules.ids() {
            let is_changed =
                |language_module: &LanguageModule| language_module.config != tools.servers[module];
            if self.modules.get(&module).is_some_and(is_changed) {
                cx.cancel(request_slot(module));
                self.modules.remove(&module, cx);
            }
        }
        let used_commands: BTreeSet<Program> = self
            .modules
            .iter()
            .filter(|&(&module, _)| languages.has(Language::TABLE[module].0))
            .filter_map(|(_, language_module)| language_module.command.clone())
            .collect();
        for command in self.processes.ids() {
            if !used_commands.contains(&command) {
                self.remove_process(&command, cx);
            }
        }
        self.prepare_all(cx);
        // Вопрос о местах, который ждал прежней команды, теперь ждёт новой.
        self.retry_waiting(cx);
    }

    /// Убирает процесс вместе с его замечаниями.
    pub(super) fn remove_process(
        &mut self,
        command: &Program,
        cx: &mut Cx<Self>,
    ) -> Option<RunningServer> {
        let process = self.processes.remove(command, cx)?;
        let server = process.subscription.id();
        for path in self.problems.ids() {
            if self
                .problems
                .get(&path)
                .is_some_and(|problems| problems.has_server(server))
            {
                let problems = self.problems.get_mut(&path, cx);
                if problems.is_none_or(|problems| {
                    problems.remove_problems(server);
                    problems.is_empty()
                }) {
                    self.problems.remove(&path, cx);
                }
            }
        }

        Some(process)
    }

    /// Процесс завершился или не начал работу. Проработавший долго запускается снова, остальные
    /// откладываются до просьбы.
    pub(super) fn process_exited(
        &mut self,
        command: &Program,
        failure: Option<Failure>,
        cx: &mut Cx<Self>,
    ) {
        let Some(process) = self.remove_process(command, cx) else {
            return;
        };
        if failure.is_none() && cx.now.saturating_duration_since(process.started_at) >= SHORT_LIFE {
            self.prepare_all(cx);
            return cx.tell(UiText::LanguageServers, UiText::ServerRestarted);
        }
        for module in self.modules.ids() {
            if self.command(module) == Some(command) {
                self.set_stage(module, ServerStage::Deferred, cx);
                self.refuse_module(module, &NoAnswerReason::Died, cx);
            }
        }
        let default_message = || restart_hint(UiText::ServerStopped.into(), cx);
        let failure = failure.unwrap_or_else(default_message);
        cx.tell_failure(UiText::LanguageServers, failure);
    }

    pub(super) fn handle_server_event(
        &mut self,
        command: Program,
        event: ServerEvent,
        cx: &mut Cx<Self>,
    ) {
        match event {
            ServerEvent::Ready(known_features) => {
                // Без таких просьб ждать начала чтения некому, и лишний раз поток не будят.
                let waiting_questions = self.waiting_questions.get(&());
                let has_waiting = waiting_questions.is_some_and(|waiting_questions| {
                    (waiting_questions.0.iter())
                        .any(|waiting| self.command(waiting.module) == Some(&command))
                });
                let now = cx.now;
                if let Some(process) = self.processes.get_mut(&command, cx) {
                    process.known_features = Some(known_features);
                    process.awaiting_work_since = has_waiting.then_some(now);
                }
                self.send_open_texts(&command, cx);
            }
            ServerEvent::InitializeFailed(error) => {
                let failure = restart_hint(error, cx);
                self.process_exited(&command, Some(failure), cx);
            }
            ServerEvent::NotStarted(error) => self.process_exited(&command, Some(error), cx),
            ServerEvent::Exited => self.process_exited(&command, None, cx),
            ServerEvent::Progress(kind, token, percent) => {
                self.progress(&command, (kind, token, percent), cx);
            }
            ServerEvent::WorkDescription {
                token,
                title,
                message,
            } => {
                if let Some(process) = self.processes.get_mut(&command, cx) {
                    let description = process.work_descriptions.entry(token).or_default();
                    // Название приходит один раз, с началом работы.
                    if let Some(title) = title {
                        description.0 = title;
                    }
                    description.1 = message.unwrap_or_default();
                }
            }
            ServerEvent::Problems {
                path,
                revision,
                problems,
            } => {
                let Some(server) = self
                    .processes
                    .get(&command)
                    .map(|process| process.subscription.id())
                else {
                    return;
                };
                if self.problems.get(&path).is_none() {
                    self.problems
                        .insert(path.clone(), FileProblems::default(), cx);
                }
                let file_problems = self.problems.get_mut(&path, cx);
                if file_problems.is_none_or(|file_problems| {
                    file_problems.replace_problems(server, revision, problems);
                    file_problems.is_empty()
                }) {
                    self.problems.remove(&path, cx);
                }
                self.follow(&path, cx);
            }
        }
    }

    /// Учитывает ход работы сервера; когда первое чтение проекта кончилось, задаёт ждавшие его
    /// вопросы.
    pub(super) fn progress(
        &mut self,
        command: &Program,
        (progress, token, percent): (Progress, String, Option<u64>),
        cx: &mut Cx<Self>,
    ) {
        let now = cx.now;
        let Some(process) = self.processes.get_mut(command, cx) else {
            return;
        };
        let was_indexing = process.is_indexing();
        process.awaiting_work_since = None;
        if progress == Progress::End {
            process.work_descriptions.remove(&token);
        }
        let update = process.indexing.note(progress, token, percent);
        let busy = process.indexing.busy();
        process.busy = busy.then(|| process.busy.unwrap_or(now));
        if update == ProgressUpdate::Changed && was_indexing && !process.is_indexing() {
            self.retry_waiting(cx);
        }
    }
}
