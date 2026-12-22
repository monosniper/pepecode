//! Команды и процессы серверов: поиск, запуск, ход работы, конец.

use super::*;

/// Сервер: команда от готовности до запуска.
impl Servers {
    /// Команда сервера модуля, если она готова и сервер у языка есть.
    pub(super) fn command(&self, module: usize) -> Option<&Program> {
        let command = self.modules.get(&module)?.command.as_ref()?;

        (!command.is_empty()).then_some(command)
    }

    /// Процесс, который готов к вопросам о текстах модуля.
    pub(super) fn ready(&self, module: usize) -> Option<(&Program, &RunningServer)> {
        let command = self.command(module)?;
        let process = self.processes.get(command)?;

        process
            .known_features
            .is_some()
            .then_some((command, process))
    }

    pub(super) fn stage(&mut self, module: usize, stage: ServerStage, cx: &mut Cx<Self>) {
        if let Some(it) = self.modules.get_mut(&module, cx) {
            it.stage = stage;
        }
    }

    /// Сервер языка готовится: команда известна - запуск; сервер, который ставит редактор, - с
    /// разрешения `Requirements`; остальные ищет система.
    pub(super) fn prepare(&mut self, language: Language, cx: &mut Cx<Self>) {
        let module = language.module();
        let on = cx.read::<Languages>(&()).is_some_and(|on| on.has(language));
        let Some(tools) = cx.read::<ToolCommands>(&()).filter(|_| on) else {
            return;
        };
        if self.modules.get(&module).is_none() {
            let made = LanguageModule {
                config: tools.servers[module].clone(),
                command: None,
                stage: ServerStage::Idle,
            };
            self.modules.insert(module, made, cx);
        }
        let known = self.modules.get(&module);
        let Some(known) = known.filter(|known| known.stage == ServerStage::Idle) else {
            return;
        };
        if let Some(command) = known.command.clone() {
            return self.start(command, module, cx);
        }
        match registry::entry(module, &tools.servers) {
            Some(entry) if entry.install == Install::Nothing => self.provide(module, cx),
            Some(_) => {
                self.stage(module, ServerStage::AwaitingPermission, cx);
                let question = RequirementQuestion::Server(language);
                cx.ask::<Requirements>(question, slot(module), move |said| {
                    ServersMsg::RequirementAnswered(module, said)
                });
            }
            None => {
                if let Some(it) = self.modules.get_mut(&module, cx) {
                    it.command = Some(Program::new());
                }
            }
        }
    }

    /// Команда сервера модуля находится или ставится.
    pub(super) fn provide(&mut self, module: usize, cx: &mut Cx<Self>) {
        let custom = cx.read::<ToolCommands>(&()).map(|tools| &tools.servers);
        let Some(entry) = custom.and_then(|custom| registry::entry(module, custom)) else {
            return;
        };
        self.stage(module, ServerStage::Providing, cx);
        let find = Query::new(WorkQueue::Programs, move |system| {
            system.find_or_install_server(&entry)
        });
        cx.query(
            find.in_slot(slot(module))
                .indicator(WorkIndicator::InstallingServer),
            move |command| ServersMsg::ProgramFound(module, command),
        );
    }

    pub(super) fn allowed(
        &mut self,
        module: usize,
        said: Reply<RequirementAnswer>,
        cx: &mut Cx<Self>,
    ) {
        if self
            .modules
            .get(&module)
            .is_none_or(|it| it.stage != ServerStage::AwaitingPermission)
        {
            return;
        }
        self.stage(module, ServerStage::Idle, cx);
        match said {
            Reply::Answered(RequirementAnswer::Present | RequirementAnswer::Installed) => {
                self.provide(module, cx);
            }
            // `Requirements` сброшен: ответа нет, а сервер нужен.
            Reply::ServiceReset => self.prepare(Language::TABLE[module].0, cx),
            _ => self.give_up(module, &NoAnswerReason::NotReady, cx),
        }
    }

    pub(super) fn provided(
        &mut self,
        module: usize,
        command: Answer<Result<Vec<OsString>, String>>,
        cx: &mut Cx<Self>,
    ) {
        let command = match command {
            Answer::Cached(command) | Answer::Fresh(command) => command,
            Answer::Failed => Err(NOTICE.into()),
        };
        match command {
            Ok(command) => {
                if let Some(it) = self.modules.get_mut(&module, cx) {
                    (it.command, it.stage) = (Some(command.clone()), ServerStage::Idle);
                }
                self.start(command, module, cx);
            }
            Err(error) => {
                self.stage(module, ServerStage::Deferred, cx);
                cx.send(StatusMsg::Fail(error));
                self.give_up(module, &NoAnswerReason::NotReady, cx);
            }
        }
    }

    /// Запускает сервер; уже запущенный узнаёт тексты модуля.
    pub(super) fn start(&mut self, command: Program, module: usize, cx: &mut Cx<Self>) {
        let on = cx.read::<Languages>(&());
        let on = on.is_some_and(|on| on.has(Language::TABLE[module].0));
        if command.is_empty() || !on {
            return;
        }
        if self.processes.get(&command).is_some() {
            return self.serve_open(&command, cx);
        }
        let Some(root) = cx.read::<Project>(&()).cloned() else {
            return;
        };
        let custom = cx.read::<ToolCommands>(&()).filter(|_| self.review);
        let entry = custom.and_then(|it| registry::entry(module, &it.servers));
        let start = ServerStart {
            root,
            command: command.clone(),
            options: entry.and_then(|entry| entry.review),
        };
        let name = command.clone();
        let sub = cx.subscribe(ServerSubscription(start), move |it| {
            ServersMsg::ProcessEvent(name.clone(), it)
        });
        let process = RunningServer {
            sub,
            started: cx.now,
            known_features: None,
            indexing: ServerProgress::default(),
            busy: None,
            percent: None,
            sent_texts: BTreeMap::new(),
        };
        self.processes.insert(command, process, cx);
    }

    /// Серверы языков открытых текстов.
    pub(super) fn prepare_all(&mut self, cx: &mut Cx<Self>) {
        let mut languages: Vec<Language> = texts(cx).map(|(.., language)| language).collect();
        languages.sort();
        languages.dedup_by_key(|language| language.module());
        for language in languages {
            self.prepare(language, cx);
        }
    }

    /// Сменились включённые языки или команды: команды по прежним записям забыты, процессы, не
    /// нужные включённым языкам, остановлены.
    pub(super) fn settings_changed(&mut self, cx: &mut Cx<Self>) {
        let Some((on, tools)) = cx.read::<Languages>(&()).zip(cx.read::<ToolCommands>(&())) else {
            return;
        };
        for module in self.modules.ids() {
            let other = |it: &LanguageModule| it.config != tools.servers[module];
            if self.modules.get(&module).is_some_and(other) {
                cx.cancel(slot(module));
                self.modules.remove(&module, cx);
            }
        }
        let used: BTreeSet<Program> = self
            .modules
            .iter()
            .filter(|&(&module, _)| on.has(Language::TABLE[module].0))
            .filter_map(|(_, it)| it.command.clone())
            .collect();
        for command in self.processes.ids() {
            if !used.contains(&command) {
                self.remove_process(&command, cx);
            }
        }
        self.prepare_all(cx);
        // Вопрос о месте, который ждал прежней команды, ждёт новой.
        self.retry(cx);
    }

    /// Процесса нет: его замечания забыты.
    pub(super) fn remove_process(
        &mut self,
        command: &Program,
        cx: &mut Cx<Self>,
    ) -> Option<RunningServer> {
        let process = self.processes.remove(command, cx)?;
        let server = process.sub.id();
        for path in self.problems.ids() {
            if self
                .problems
                .get(&path)
                .is_some_and(|held| held.has_server(server))
            {
                let held = self.problems.get_mut(&path, cx);
                if !held.is_some_and(|held| held.remove_problems(server)) {
                    self.problems.remove(&path, cx);
                }
            }
        }

        Some(process)
    }

    /// Процесс кончился или не начал работу: живший долго поднят снова, остальные ждут просьбы.
    pub(super) fn process_exited(
        &mut self,
        command: &Program,
        failure: Option<String>,
        cx: &mut Cx<Self>,
    ) {
        let Some(process) = self.remove_process(command, cx) else {
            return;
        };
        if failure.is_none() && cx.now.saturating_duration_since(process.started) >= SHORT_LIFE {
            self.prepare_all(cx);
            return cx.send(StatusMsg::Show(t(UiText::ServerRestarted).into()));
        }
        for module in self.modules.ids() {
            if self.command(module) == Some(command) {
                self.stage(module, ServerStage::Deferred, cx);
                self.give_up(module, &NoAnswerReason::Died, cx);
            }
        }
        let stopped = || restart_hint(t(UiText::ServerStopped), cx);
        let failure = failure.unwrap_or_else(stopped);
        cx.send(StatusMsg::Fail(failure));
    }

    pub(super) fn handle_signal(
        &mut self,
        command: Program,
        signal: ServerEvent,
        cx: &mut Cx<Self>,
    ) {
        match signal {
            ServerEvent::Ready(known_features) => {
                if let Some(process) = self.processes.get_mut(&command, cx) {
                    process.known_features = Some(known_features);
                }
                self.serve_open(&command, cx);
            }
            ServerEvent::InitializeFailed(words) => {
                let failure = restart_hint(&words, cx);
                self.process_exited(&command, Some(failure), cx);
            }
            ServerEvent::NotStarted(error) => self.process_exited(&command, Some(error), cx),
            ServerEvent::Exited => self.process_exited(&command, None, cx),
            ServerEvent::Progress(kind, token, done) => {
                self.progress(&command, (kind, token, done), cx);
            }
            ServerEvent::Problems {
                path,
                revision,
                problems,
            } => {
                let Some(server) = self.processes.get(&command).map(|it| it.sub.id()) else {
                    return;
                };
                if self.problems.get(&path).is_none() {
                    self.problems
                        .insert(path.clone(), FileProblems::default(), cx);
                }
                let held = self.problems.get_mut(&path, cx);
                if !held.is_some_and(|held| held.replace_problems(server, revision, problems)) {
                    self.problems.remove(&path, cx);
                }
                self.follow(&path, cx);
            }
        }
    }

    /// Ход работы сервера; первое чтение проекта кончилось - ждавшие его вопросы уходят.
    pub(super) fn progress(
        &mut self,
        command: &Program,
        (kind, token, done): (Progress, String, Option<u64>),
        cx: &mut Cx<Self>,
    ) {
        let now = cx.now;
        let Some(process) = self.processes.get_mut(command, cx) else {
            return;
        };
        let scanning = process.is_indexing();
        let update = process.indexing.note(Some(kind));
        process.indexing.note_share(Some(&kind), token, done);
        let busy = process.indexing.busy();
        process.busy = busy.then(|| process.busy.unwrap_or(now));
        let share = process.indexing.share().or(process.percent);
        process.percent = share.filter(|_| busy);
        if update == ProgressUpdate::Changed && scanning && !process.is_indexing() {
            self.retry(cx);
        }
    }
}
