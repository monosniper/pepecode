//! Подготовка сервера языка: вопрос `Need`, команда, запуск.

use super::*;

impl Servers {
    /// Сервер модуля `module` готовится или ждёт Ctrl+B: открытие файла его не запускает.
    fn waits(&self, module: usize) -> bool {
        self.providing.contains(&module) || self.deferred_start.contains(&module)
    }

    /// Сервер языка `language` готовится (C9 шаг 1): без проекта, у выключенного языка, уже
    /// готовящегося или ждущего Ctrl+B - ничего; команда известна - запуск; сервер, который
    /// ставит редактор, - по ответу `Need`; иначе - свой поток "сервер языка".
    pub(super) fn prepare(&mut self, language: Language, cx: &Cx, fx: &mut Fx<Servers>) {
        let module = language.module();
        if cx.root.is_none() || !cx.settings.languages[module] || self.waits(module) {
            return;
        }
        if let Some(command) = self.provided.get(&module).cloned() {
            return self.serve(&command, module, cx, fx);
        }
        let entry = registry::entry(module, &cx.settings.servers);
        match &entry {
            Some(entry) if entry.install != registry::Install::Nothing => self.need(language, fx),
            _ => self.provide_command(module, Err(entry), fx),
        }
    }

    /// Сервер модуля `module` готовится в потоке "сервер языка": команда известна (`Ok` -
    /// остановившийся сервер запускается заново) или находится либо ставится по записи
    /// реестра (`Err`, знак подготовки); итог - `Provided`.
    pub(super) fn provide_command(
        &mut self,
        module: usize,
        command: Result<lsp::Program, Option<registry::Entry>>,
        fx: &mut Fx<Servers>,
    ) {
        if command.is_err() {
            self.providing.insert(module);
            fx.to(BusyMsg::Begin {
                work: BackgroundWork::Providing,
                by: fx.by(),
            });
        }
        #[cfg(test)]
        let command = crate::app::harness::fake::command(module).map_or(command, Ok);
        let job = move || {
            let command = match command {
                Ok(command) => Ok(Some(command)),
                Err(entry) => entry.map(|entry| registry::provide(&entry)).transpose(),
            };

            ServersMsg::Provided { module, command }
        };
        let command = Err(crate::infra::guard::NOTICE.into());
        fx.background(
            PROVIDE_THREAD,
            job,
            ServersMsg::Provided { module, command },
        );
    }
    /// Запускает сервер модуля `module` командой `command` (C9 шаг 5): пустая команда, уже
    /// запущенный, выключенный язык, нет проекта - ничего; вывод процесса читает поток
    /// "языковой сервер", `Initialize` ждёт ответа; не запустился - строка статуса.
    pub(super) fn serve(
        &mut self,
        command: &[std::ffi::OsString],
        module: usize,
        cx: &Cx,
        fx: &mut Fx<Servers>,
    ) {
        let Some(root) = cx.root.clone() else {
            return;
        };
        if command.is_empty()
            || self.services.contains_key(command)
            || !cx.settings.languages[module]
        {
            return;
        }
        // В окне просмотра открыт чужой код: настройки сервера для него - из записи реестра.
        let options = (self.review)
            .then(|| registry::entry(module, &cx.settings.servers))
            .flatten()
            .and_then(|entry| entry.review);
        log!("запуск языкового сервера: {}", lsp::shown(command));
        self.launched += 1;
        let (mut server, listen) = match Server::start(command, &root, self.launched) {
            Ok(started) => started,
            Err(error) => return fx.to(crate::chrome::notice::msg::NoticeMsg::Fail(error)),
        };
        let asked = server
            .request::<lsp_types::request::Initialize>(lsp::initialize::params(&root, options));
        let lost = ServersMsg::Stopped { id: server.id };
        let service = Service {
            server,
            ready: false,
            asked: HashMap::from([(asked, PendingRequest::Start)]),
            opened: HashMap::new(),
            indexing: Default::default(),
            legend: Vec::new(),
            abilities: Default::default(),
            started: cx.now,
        };
        self.services.insert(command.to_vec(), service);
        fx.stream(SERVER_THREAD, listen, lost, crate::app::Keep::Detach);
    }
}

impl Servers {
    /// Сервер языка `language` ставит редактор: можно ли его готовить - вопрос `Need`; о его
    /// модуле уже спрошено - ничего.
    fn need(&mut self, language: Language, fx: &mut Fx<Self>) {
        let module = language.module();
        if self.needing.asks().any(|&asked| asked == module) {
            return;
        }
        let (ticket, asker) = fx.ask::<Need>();
        self.needing.wait(ticket, module);
        fx.to(NeedMsg::Server { language, asker });
    }

    /// Ответ `Need`: можно - сервер модуля готовится в потоке "сервер языка" (находится или
    /// ставится), команда приходит `Provided`; отказ - модуль не ждёт, следующее открытие
    /// файла спросит снова.
    pub(super) fn need_answered(
        &mut self,
        ticket: Ticket,
        answer: Answer,
        cx: &Cx,
        fx: &mut Fx<Self>,
    ) {
        let Some(module) = self.needing.take(ticket) else {
            return;
        };
        let Answer::Need(answer) = answer else {
            return;
        };
        let (NeedAnswer::Present | NeedAnswer::Installed) = *answer else {
            return;
        };
        if self.waits(module)
            || self.provided.contains_key(&module)
            || !cx.settings.languages[module]
        {
            return;
        }
        let entry = registry::entry(module, &cx.settings.servers);
        self.provide_command(module, Err(entry), fx);
    }
}

/// Потоки в трассе: подготовка команды сервера и чтение работающего сервера.
const PROVIDE_THREAD: &str = "сервер языка";
const SERVER_THREAD: &str = "языковой сервер";
