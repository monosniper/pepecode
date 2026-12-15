//! Окно и цикл событий: разбор событий фоновых потоков и окна по модулям, граница паник,
//! сроки пробуждения, запуск.

pub(crate) mod ask;
pub(crate) mod component;
mod effect;
mod event;
pub(crate) mod frame;
#[cfg(test)]
pub(crate) mod harness;
mod input;
mod measure;
mod parts;
#[cfg(test)]
mod replay;
mod requests;
mod route;
mod state;

pub(crate) use component::{Component, Cx, Fx, Silent, clock, screen};
pub(crate) use effect::{Fact, InputKind, Keep, Layer, Layers, PaintOp, Reply, WindowOp};
pub(crate) use measure::Place;
use parts::Kit;
pub(crate) use parts::{Answer, Msg, Part, Parts};

pub use event::{ChromeEvent, Event, ProjectEvent, Proxy};
pub(crate) use state::{App, EMPTY, Outcome};

use std::{fs, path::PathBuf, time::Instant};

use softbuffer::{Context, Surface};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    platform::wayland::WindowAttributesExtWayland,
    raw_window_handle::{HasDisplayHandle, RawDisplayHandle},
    window::{CursorIcon, Window, WindowId},
};

use crate::editor::pointer::msg::Button;
use crate::files::Files;
use crate::text::{Text, t};
use crate::{files::disk::msg::DiskMsg, infra::proxy::EventLoopClosed, session};
#[cfg(test)]
use crate::{layout::Layout, search::Search, vcs::Vcs};
use pepe_lib::{config::settings, keymap::pressed::Pressed, platform, session::projects};

impl App {
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Outcome {
        let attributes = Window::default_attributes()
            .with_title(component::Has::<Files>::part(&self.parts).title())
            // Идентификатор окна совпадает с именем ярлыка `pepe.desktop`.
            .with_name("pepe", "pepe")
            // Рамку и заголовок окна рисует редактор сам.
            .with_decorations(false);
        let attributes = session::state::kept_window(attributes);
        let window = event_loop.create_window(attributes)?;
        window.set_cursor(CursorIcon::Text);
        // Файлы меняют и другие программы: ядро сообщает `Disk` об изменениях каталогов проекта.
        let proxy = self.proxy.map(|changed| match changed {
            Ok((changes, lost)) => Event::Reply(Msg::Disk(DiskMsg::Changes { changes, lost })),
            Err(failed) => Event::Chrome(ChromeEvent::Failed(failed)),
        });
        match crate::platform::Watcher::start(proxy) {
            Ok(watcher) => self.send(crate::files::msg::FilesMsg::Watch(watcher)),
            Err(error) => log!("слежка за диском не запущена: {error}"),
        }
        // Значок заголовка - установленный значок приложения из темы значков пользователя.
        let (proxy, size) = (
            self.proxy.clone(),
            // С запасом: значок рисуется и в заголовке, и крупно на пустом редакторе, а
            // уменьшение усредняет участки - большой источник даёт чёткий край.
            if window.scale_factor() > 1.5 {
                512
            } else {
                256
            },
        );
        crate::infra::guard::spawn("значок окна", move || {
            let path = format!("icons/hicolor/{size}x{size}/apps/pepe.png");
            let path = crate::platform::data_home().map(|data| data.join(path));
            // Без установленного значка заголовок остаётся без него.
            if let Some(Ok(picture)) = path.map(|path| pepe_lib::viewers::picture::open(&path)) {
                // Ошибка отправки означает, что цикл событий уже завершён.
                let _ = proxy.send_event(Event::Chrome(ChromeEvent::Favicon(picture)));
            }
        });
        // Запасные шрифты системы (эмодзи, CJK) собираются в фоне: до их готовности такие знаки
        // рисуются заглушкой, запуск их не ждёт.
        let proxy = self.proxy.clone();
        crate::infra::guard::spawn("шрифты системы", move || {
            let started = std::time::Instant::now();
            let fonts = crate::platform::system_fonts();
            log!("шрифты системы: {} за {:?}", fonts.len(), started.elapsed());
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Chrome(ChromeEvent::Fonts(fonts)));
        });
        let context = Context::new(event_loop.owned_display_handle())?;
        self.surface = Some(Surface::new(&context, window)?);
        let RawDisplayHandle::Wayland(display) = event_loop.display_handle()?.as_raw() else {
            return Err(t(Text::WaylandOnly).into());
        };
        // SAFETY: соединение с дисплеем живёт до конца цикла событий. Поток буфера обмена
        // останавливается раньше, в `exiting`; если он не остановился, процесс завершается там же,
        // не закрывая дисплей. При панике то же делает `drop` буфера `Board`: `parts` стоят до окна.
        let board = component::Has::<crate::editor::board::Board>::part(&self.parts);
        unsafe { board.link().attach(display.display.as_ptr()) };

        Ok(())
    }

    pub(crate) fn fail_on(&mut self, result: Outcome, event_loop: &ActiveEventLoop) {
        if let Err(error) = result {
            self.fuse.fail(error);
            event_loop.exit();
        }
    }
}

/// Каждая точка входа цикла событий - через границу паник `handle_guarded`.
impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.handle_guarded(event_loop, |app| {
            let result = app.open(event_loop);
            app.fail_on(result, event_loop);
        });
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        self.handle_guarded(event_loop, |app| app.on_user_event(event));
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.handle_guarded(event_loop, |app| app.on_exiting());
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.handle_guarded(event_loop, |app| app.on_about_to_wait(event_loop));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        self.handle_guarded(event_loop, |app| app.on_window_event(event_loop, event));
    }
}

impl App {
    /// Граница паник цикла событий: `handle` - обработка события. Паника пропускает событие:
    /// контекст - в журнал, правки - в аварийное сохранение, в строку статуса - сообщение
    /// `guard::NOTICE`, работа идёт дальше; третья за 10 с - выход.
    fn handle_guarded(&mut self, event_loop: &ActiveEventLoop, handle: impl FnOnce(&mut App)) {
        // Ошибка ставится и паникой компонента: череда паник завершает цикл.
        if !self.boundary(handle) || self.fuse.tripped() || self.fuse.leaving() {
            event_loop.exit();
        }
    }

    /// См. `handle_guarded`; `false` - сработал предохранитель, пора выходить.
    pub(crate) fn boundary(&mut self, handle: impl FnOnce(&mut App)) -> bool {
        self.fuse.event_began();
        if crate::infra::guard::catch(|| handle(self)).is_some() {
            return true;
        }
        let file = self
            .parts
            .texts
            .shown()
            .map(|editor| editor.buffer().path().to_owned());
        log!(
            "событие пропущено: проект {}, файл {}",
            component::Has::<Files>::part(&self.parts)
                .tree()
                .root()
                .display(),
            file.map_or("нет".into(), |file| file.display().to_string())
        );
        #[cfg(not(test))]
        let mark = component::Mark;
        #[cfg(test)]
        let mark = harness::opened(None);
        let replay = self.fell(vec![component::Fallen::OUTSIDE], mark);
        if replay.is_empty() {
            return false;
        }
        crate::infra::guard::catch(|| self.run(replay));

        true
    }

    fn on_user_event(&mut self, event: Event) {
        match event {
            Event::Project(event) => self.on_project(event),
            Event::Chrome(event) => self.on_chrome(event),
            Event::Reply(msg) => self.send(msg),
        }
    }

    fn on_exiting(&mut self) {
        self.fuse.join_threads();
        self.send(crate::files::disk::msg::DiskMsg::Flush);
        if !component::Has::<crate::editor::board::Board>::part(&self.parts)
            .link()
            .stop()
        {
            // Поток буфера обмена ещё работает с дисплеем: процесс завершается, не закрывая его.
            if let Some(error) = self.fuse.error() {
                eprintln!("pepe: {error}");
                log!("завершение с ошибкой: {error}");
            }
            log!("поток буфера обмена не остановился: процесс завершается без него");
            crate::infra::log::flush();
            std::process::exit(self.fuse.tripped().into());
        }
    }

    fn on_about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Цикл спит до ближайшего срока компонентов.
        let wake = self.deadlines(Instant::now());
        event_loop.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn on_window_event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.close_window(),
            WindowEvent::RedrawRequested => {
                let result = self.draw();
                self.fail_on(result, event_loop);
                // После кадра: элемент под указателем - по только что собранной карте.
                self.point();
                self.update_cursor_icon();
            }
            WindowEvent::MouseWheel { delta, phase, .. } => self.roll(delta, phase),
            WindowEvent::PinchGesture { delta, phase, .. } => self.pinch(delta, phase),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(&Pressed::new(&event, self.parts.mouse.mods()));
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers(pepe_lib::keymap::pressed::mods(modifiers.state()));
                self.tell_pointer(false);
            }
            WindowEvent::Focused(focused) => {
                self.parts.blink.focus(focused);
                self.focused(focused);
            }
            WindowEvent::CursorMoved { position, .. } => self.pointer((position.x, position.y)),
            // Композитор может снять захват указателя, не прислав отпускание кнопки.
            WindowEvent::CursorLeft { .. } => {
                // Указатель вне окна: после кадра под ним ничего нет; протяжки кончились там,
                // где он был последним.
                let last = self.parts.mouse.window();
                self.parts
                    .mouse
                    .moved_to(winit::dpi::PhysicalPosition::new(-1.0, -1.0));
                if self.parts.mouse.take_tab_press() {
                    let cancel = crate::editor::panes::msg::TabDragStep::Cancel;
                    self.send(crate::editor::panes::msg::PanesMsg::DragTab(cancel));
                }
                self.send(crate::files::msg::FilesMsg::CancelDrag);
                self.release((last.x, last.y), Button::Left);
                self.hover(false);
                // Подсветка гаснет, когда указатель ушёл из окна.
                if self.parts.mouse.forget_hot() {
                    self.painter.hover(self.parts.mouse.hovered_target());
                    self.redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Right => Button::Right,
                    MouseButton::Middle => Button::Middle,
                    MouseButton::Back => Button::Back,
                    MouseButton::Forward => Button::Forward,
                    MouseButton::Other(_) => return,
                };
                let at = (self.parts.mouse.window().x, self.parts.mouse.window().y);
                match state {
                    ElementState::Pressed => self.press(at, button),
                    ElementState::Released => self.release(at, button),
                }
            }
            _ => {}
        }
    }
}

/// Открывает окно с проектом: `path` - его каталог либо файл, тогда проект - каталог файла.
/// Без пути окно открывается со стартовым экраном. `base` - ревизия git, от которой окно
/// показывает изменения.
pub fn run(path: Option<PathBuf>, base: Option<String>, label: Option<String>) -> Outcome {
    let (root, file) = match path {
        Some(path) => {
            let path =
                fs::canonicalize(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            match path.parent() {
                Some(parent) if !path.is_dir() => (Some(parent.to_owned()), Some(path)),
                _ => (Some(path), None),
            }
        }
        // Запуск без пути открывает проект, с которым работали последним.
        None => (projects::last(platform::state().as_deref()), None),
    };
    // Настройки читаются до создания окна: первый кадр рисуется уже в выбранной теме.
    let (settings, problems) = settings::load(settings::path().as_deref());
    for problem in &problems {
        log!("{problem}");
    }
    let event_loop = EventLoop::<Event>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let mut app = App::new(
        settings,
        settings::path(),
        crate::platform::state(),
        Proxy::new(move |event| proxy.send_event(event).map_err(|_| EventLoopClosed)),
        (base, label),
    );
    if let Some(problem) = problems.into_iter().next() {
        app.send(crate::chrome::notice::msg::NoticeMsg::Show(problem));
    }
    if let Some(root) = root {
        app.send(crate::files::msg::FilesMsg::OpenProject(root));
        app.send(crate::vcs::msg::VcsMsg::Review { list: false });
    }
    crate::infra::guard::report_to(
        app.proxy
            .map(|value| Event::Chrome(ChromeEvent::ThreadPanicked(value))),
    );
    app.project(crate::session::msg::SessionMsg::Recall);
    if let Some(path) = file {
        let how = crate::editor::texts::msg::How::default();
        app.send(crate::editor::texts::msg::TextsMsg::Open {
            path,
            at: None,
            how,
        });
    }
    event_loop.run_app(&mut app)?;

    app.fuse.into_outcome()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    impl App {
        /// Сообщение `message` сервера с номером запуска `id` - `Servers`, как из его потока.
        pub(crate) fn server_replied(&mut self, id: u64, message: serde_json::Value) {
            self.send(crate::lsp::msg::ServersMsg::Reply { id, message });
        }
    }

    use crate::chrome::notice::msg::NoticeMsg;
    use pepe_core::Buffer;
    use pepe_core::Editor;

    /// Отметка заказчика `part` для работы в `Busy`.
    pub(crate) fn by(part: Part) -> ask::By {
        ask::by(part)
    }

    /// Сообщение строки статуса.
    pub(crate) fn notice(app: &App) -> Option<&str> {
        component::Has::<crate::chrome::notice::Notice>::part(&app.parts).text()
    }

    /// Записанное в буфер обмена.
    pub(crate) fn clipboard(app: &App) -> Option<&str> {
        component::Has::<crate::editor::board::Board>::part(&app.parts).text()
    }

    impl App {
        /// Команда показанному тексту, как от клавиши: отложенное закрытие окна отменяется; при
        /// окошке поиска по проекту - тексту в области предпросмотра.
        pub(crate) fn edit_shown(
            &mut self,
            command: pepe_core::Command,
            scroll: crate::editor::texts::msg::ScrollAfter,
        ) {
            use crate::editor::texts::msg::{On, TextsMsg};
            self.acted();
            let on = match self.parts.prompt.grepping() {
                true => On::Peek,
                false => On::Shown,
            };
            self.send(TextsMsg::Apply {
                on,
                command,
                scroll,
            });
        }
    }

    /// Проект с корнем `root` открыт, как после выбора папки.
    pub(crate) fn open_project(app: &mut App, root: std::path::PathBuf) {
        app.send(crate::files::msg::FilesMsg::OpenProject(root));
    }

    /// Дерево файлов для чтения.
    pub(crate) fn files(app: &App) -> &Files {
        component::Has::<Files>::part(&app.parts)
    }

    /// Хранимая раскладка окна.
    pub(crate) fn split(app: &App) -> crate::layout::msg::Split {
        component::Has::<Layout>::part(&app.parts).split()
    }

    /// Поиск для чтения.
    pub(crate) fn search(app: &App) -> &Search {
        component::Has::<Search>::part(&app.parts)
    }

    /// Просмотр ветки и сведения git для чтения.
    pub(crate) fn review(app: &App) -> &Vcs {
        component::Has::<Vcs>::part(&app.parts)
    }

    /// Строка ввода и списки для чтения.
    pub(crate) fn prompt(app: &App) -> &crate::search::prompt::Prompt {
        component::Has::<crate::search::prompt::Prompt>::part(&app.parts)
    }

    /// Набранное в строке ввода (`Prompt::type_in`) уходит спросившему, как после набора.
    pub(crate) fn retyped(app: &mut App) {
        app.within(|parts| &mut parts.prompt, |prompt, fx| prompt.retyped(fx));
    }

    /// Окно без дисплея: события фоновых потоков приходят в возвращённую очередь.
    pub(crate) fn headless() -> (App, std::sync::mpsc::Receiver<Event>) {
        let (sender, events) = std::sync::mpsc::channel();
        let proxy = Proxy::new(move |event| sender.send(event).map_err(|_| EventLoopClosed));

        // Настройки и состояние теста - во временном каталоге, не у пользователя.
        let dir = std::env::temp_dir().join(format!("pepe-headless-{}", std::process::id()));
        let (file, state) = (Some(dir.join("settings.conf")), Some(dir.join("state")));

        (
            App::new(
                settings::Settings::default(),
                file,
                state,
                proxy,
                (None, None),
            ),
            events,
        )
    }

    /// Окно без дисплея с вкладкой файла `name` с текстом `text`.
    pub(crate) fn with_tab(name: &str, text: &str) -> (App, std::sync::mpsc::Receiver<Event>) {
        let dir = crate::infra::util::TempDir::new("app");
        let path = dir.join(name);
        fs::write(&path, text).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        let (mut app, events) = headless();
        add_tab(&mut app, Editor::new(buffer));

        (app, events)
    }

    /// Каталог `dir` дерева прочитан со строками `entries`: ответ на идущее чтение (без него -
    /// на начатое молча) пришёл с этими строками; знак работы чтения остаётся, настоящий ответ
    /// потока устареет.
    pub(crate) fn listed(app: &mut App, dir: &std::path::Path, entries: Vec<pepe_core::Entry>) {
        use crate::files::msg::FilesMsg;
        let dir = dir.to_path_buf();
        if files(app).reading(&dir).is_none() {
            let quiet = true;
            app.send(FilesMsg::List {
                dir: dir.clone(),
                quiet,
            });
        }
        let seq = files(app).reading(&dir).expect("чтение каталога начато");
        app.send(FilesMsg::Listed {
            dir,
            seq,
            entries: Ok(entries),
            loud: false,
        });
    }

    /// Нажатие `pressed` тем же путём, что событие окна `KeyboardInput`.
    pub(crate) fn deliver(app: &mut App, pressed: &Pressed) {
        app.key(pressed);
    }

    /// Выбрана строка `row` видимого списка щелчком (без неё - выбранная).
    pub(crate) fn choose_row(app: &mut App, row: Option<usize>) {
        match row {
            Some(row) => app.send(crate::chrome::popup::msg::PopupMsg::Press {
                spot: crate::paint::PopupSpot::Row(row),
                aside: false,
            }),
            None => app.within(
                |parts| &mut parts.popup,
                |popup, fx| popup.choose(None, false, fx),
            ),
        }
    }

    /// Открытое окошко для отрисовки, пути - от пустого корня.
    pub(crate) fn modal(app: &App) -> Option<crate::chrome::popup::modal::View> {
        app.parts.popup.modal_view(std::path::Path::new(""))
    }

    /// Нажатие в открытом окошке у места `spot`.
    pub(crate) fn modal_press(app: &mut App, spot: crate::paint::ModalSpot) {
        app.send(crate::chrome::popup::msg::PopupMsg::ModalPress(spot));
    }

    /// Открытый список снят без выбора, как Esc.
    pub(crate) fn close_list(app: &mut App) {
        app.send(crate::chrome::popup::msg::PopupMsg::Close);
    }

    /// Список старого пути `menu` (дополнение, места, кодировки, исправления) вместо открытого.
    pub(crate) fn open_list(app: &mut App, menu: crate::chrome::popup::menu::Menu) {
        app.within(|parts| &mut parts.popup, |popup, fx| popup.open(menu, fx));
    }

    /// Правая кнопка по месту `target` зоны `zone`.
    pub(crate) fn right_click(
        app: &mut App,
        zone: crate::paint::Zone,
        target: crate::paint::Target,
    ) {
        app.parts.mouse.set_zone(zone);
        app.parts.mouse.set_hot(target);
        app.right_press();
    }

    /// Ждёт ответов потока поиска в файле и отдаёт их приложению, пока не придёт ответ
    /// последнего поиска.
    pub(crate) fn found(app: &mut App, events: &std::sync::mpsc::Receiver<Event>) {
        use crate::search::msg::SearchMsg;
        loop {
            let event = events.recv_timeout(std::time::Duration::from_secs(20));
            if let Event::Reply(Msg::Search(SearchMsg::Found {
                id,
                revision,
                found,
            })) = event.expect("ответ поиска")
            {
                let last = component::Has::<Search>::part(&app.parts).searching(id);
                app.send(SearchMsg::Found {
                    id,
                    revision,
                    found,
                });
                if last {
                    return;
                }
            }
        }
    }

    /// Щелчок по кодировке первой вкладки в строке статуса: её текст - держателям копий, меню.
    pub(crate) fn click_encoding(app: &mut App) {
        opened(app, 0);
        app.send(crate::files::disk::msg::DiskMsg::EncodingMenu);
    }

    /// Запись файлов `paths`, как "сохранить" окошка: ответы потока записи - `Disk`, пока не
    /// придёт итог.
    pub(crate) fn save(
        app: &mut App,
        events: &std::sync::mpsc::Receiver<Event>,
        paths: Vec<std::path::PathBuf>,
    ) {
        app.send(crate::guard::msg::GuardMsg::Save(Some(paths)));
        written(app, events);
    }

    /// Ответы идущей записи файлов - `Disk`, пока не придёт итог.
    pub(crate) fn written(app: &mut App, events: &std::sync::mpsc::Receiver<Event>) {
        use crate::files::disk::msg::DiskMsg;
        loop {
            let event = events.recv_timeout(std::time::Duration::from_secs(5));
            if let Event::Reply(Msg::Disk(msg)) = event.expect("ответ записи") {
                let last = matches!(msg, DiskMsg::Written(_));
                app.send(msg);
                if last {
                    return;
                }
            }
        }
    }

    /// Ждёт, пока поток "сервер языка" пришлёт команду сервера, и отдаёт её приложению.
    pub(crate) fn command_ready(app: &mut App, events: &std::sync::mpsc::Receiver<Event>) {
        let wait = std::time::Duration::from_secs(20);
        loop {
            match events.recv_timeout(wait).expect("команда сервера") {
                Event::Reply(
                    msg @ crate::app::Msg::Servers(crate::lsp::msg::ServersMsg::Provided { .. }),
                ) => {
                    return app.send(msg);
                }
                _ => continue,
            }
        }
    }

    /// Нажатие сочетания на раскладке US: `"Ctrl+D"`, `"Shift+Enter"`, `"F3"`.
    pub(crate) fn press(app: &mut App, stroke: &str) {
        deliver(app, &pepe_lib::keymap::pressed::press::pressed(stroke));
    }

    /// Принимает ответы потоков, пока не придёт итог работы `FileOps` с диском (не проверка
    /// мест).
    pub(crate) fn files_done(app: &mut App, events: &std::sync::mpsc::Receiver<Event>) {
        use crate::files::file_ops::msg::FileOpsMsg;
        use pepe_lib::files::file_undo::FileOpResult;
        let wait = std::time::Duration::from_secs(20);
        while let Ok(event) = events.recv_timeout(wait) {
            let last = matches!(
                &event,
                Event::Reply(Msg::FileOps(FileOpsMsg::Done(done)))
                    if !matches!(done, Ok(FileOpResult::DestinationsChecked(_)))
            );
            if let Event::Reply(msg) = event {
                app.send(msg);
            }
            if last {
                return;
            }
        }
        panic!("итога нет");
    }

    /// Нажатие сочетания на русской раскладке: `"Ctrl+С"`, `"Alt+О"`.
    pub(crate) fn press_ru(app: &mut App, stroke: &str) {
        deliver(app, &pepe_lib::keymap::pressed::press::pressed_ru(stroke));
    }

    /// Чтение состояния для тестов клавиш (`keymap/today.rs`): только чтение, запись в
    /// тестах идёт нажатиями и методами `App`.
    impl App {
        /// Файл, номер текста и курсор показанной вкладки.
        pub(crate) fn shown_at(&self) -> Option<(PathBuf, u64, pepe_core::Cursor)> {
            let editor = self.parts.texts.shown()?;
            let buffer = editor.buffer();

            Some((buffer.path().to_owned(), buffer.revision(), editor.cursor()))
        }

        /// Наблюдаемое состояние окна: имя и значение по порядку.
        pub(crate) fn observed(&self) -> Vec<(&'static str, String)> {
            let texts = self.parts.texts.ordered(self.parts.panes.tabs());
            let tabs = (texts.into_iter().enumerate())
                .map(|(index, editor)| {
                    let name = editor.buffer().path().file_name().unwrap_or_default();
                    let mut name = name.to_string_lossy().into_owned();
                    for (on, sign) in [
                        (index == self.parts.panes.active(), '*'),
                        (editor.is_dirty(), '+'),
                        (self.parts.panes.sides().right(index), '>'),
                    ] {
                        if on {
                            name.push(sign);
                        }
                    }
                    name
                })
                .collect::<Vec<_>>();
            let shown = self.parts.texts.shown();
            let text = shown.map(|editor| {
                let buffer = editor.buffer();
                let lines = (0..buffer.line_count())
                    .map(|line| buffer.line(line, 0..buffer.line_len(line)).into_owned());
                format!("{:?}", lines.collect::<Vec<_>>().join("\n"))
            });
            let carets = shown.map(|editor| {
                let at = |cursor: pepe_core::Cursor| format!("{}:{}", cursor.line, cursor.column);
                let carets = editor.carets().map(|(from, to)| match from == to {
                    true => at(from),
                    false => format!("{}-{}", at(from), at(to)),
                });
                carets.collect::<Vec<_>>().join(" ")
            });
            let prompt = self.parts.prompt.line().map(|prompt| {
                let replace = prompt.with().map(|with| format!(" -> {with:?}"));
                format!(
                    "{} {:?}{} {:?} замена в фокусе {}",
                    prompt.ask.label(),
                    prompt.field.text,
                    replace.unwrap_or_default(),
                    component::Has::<Search>::part(&self.parts).switches(),
                    prompt.on_replace,
                )
            });
            let hits = (!self.parts.prompt.hits().is_empty()).then(|| {
                let (count, hit) = (self.parts.prompt.hits().len(), self.parts.prompt.hit());
                format!(
                    "{count} строк, выбрана {hit}, в панели {}",
                    self.parts.prompt.listing()
                )
            });
            let menu = self.parts.popup.menu().map(|menu| {
                let first = menu.all.first().map(|item| item.text.as_str());
                format!(
                    "{:?} из {} строк, выбрана {}, фильтр {:?}",
                    first.unwrap_or_default(),
                    menu.count(),
                    menu.picked,
                    menu.filter
                )
            });
            let root = component::Has::<Files>::part(&self.parts).tree().root();
            let modal = self.parts.popup.modal_view(root).map(|view| {
                let checks = view.checks.iter().map(|(_, _, on)| *on).collect::<Vec<_>>();
                format!("{:?} {:?} {checks:?}", view.title, view.focus)
            });
            let question = self.parts.disk.question().map(|question| {
                let focus = question.focus(self.parts.disk.answer_at());
                format!("{:?} кнопка {focus}", question.title)
            });
            let tree = component::Has::<Files>::part(&self.parts).tree();
            let tree = format!(
                "клавиши {}, строк {}, выбрана {:?}, отмечено {}",
                self.parts.panes.browsing(),
                tree.nodes().len(),
                tree.selected(),
                tree.marked().len()
            );
            let busy = crate::app::component::Has::<crate::chrome::busy::Busy>::part(&self.parts)
                .shown()
                .map(|(work, _)| format!("{work:?}"));
            let zoom = (
                component::Has::<Layout>::part(&self.parts).split().zoom,
                self.parts.config.settings().code_size(),
                (screen(&self.surface))
                    .and_then(|window| crate::frame::derive::zoom_spot(&self.parts, window))
                    .map(|spot| spot.zoom.scale),
            );
            let signature = shown.and_then(|editor| {
                let hints =
                    crate::app::component::Has::<crate::lang::hints::Hints>::part(&self.parts);
                let tip = hints.signature_tip(editor.buffer().path())?;
                Some(format!("{} {}", tip.0, tip.2))
            });
            let archive = (self.parts.panes.shown())
                .and_then(|path| self.parts.viewers.archive(path))
                .map(|view| view.unpacking);
            let some = |value: Option<String>| value.unwrap_or_default();

            vec![
                ("вкладки", tabs.join(" ")),
                ("текст", some(text)),
                ("курсоры", some(carets)),
                ("строка", some(prompt)),
                ("список", some(hits)),
                ("меню", some(menu)),
                ("окошко", some(modal)),
                ("вопрос", some(question)),
                (
                    "настройки",
                    format!(
                        "{:?}",
                        crate::frame::derive::setup_place(&self.parts)
                            .map(|(section, row, _)| (section, row))
                    ),
                ),
                ("дерево", tree),
                (
                    "статус",
                    component::Has::<crate::chrome::notice::Notice>::part(&self.parts)
                        .text()
                        .unwrap_or_default()
                        .to_owned(),
                ),
                ("работа", some(busy)),
                (
                    "перенос",
                    crate::frame::derive::wrapped(&self.parts).to_string(),
                ),
                ("масштаб", format!("{zoom:?}")),
                ("подсказка", some(signature)),
                (
                    "панель",
                    format!(
                        "{} {}",
                        component::Has::<Layout>::part(&self.parts).split().panel,
                        crate::frame::derive::previewed(&self.parts)
                    ),
                ),
                (
                    "авторы",
                    component::Has::<Vcs>::part(&self.parts)
                        .blaming()
                        .to_string(),
                ),
                ("распаковка", format!("{archive:?}")),
                ("выход", self.fuse.leaving().to_string()),
            ]
        }
    }

    /// Текст файла настроек на диске, как перечитанный вкладкой: `Config` применяет его.
    pub(crate) fn settings_on_disk(app: &mut App, text: &str) {
        app.within(
            |parts| &mut parts.config,
            |config, fx| config.took_from_disk(text, fx),
        );
    }

    /// Текст вкладки `index`.
    pub(crate) fn tab(app: &App, index: usize) -> &Editor {
        &app.parts.texts[&app.parts.panes[index]]
    }

    pub(crate) fn tab_mut(app: &mut App, index: usize) -> &mut Editor {
        let path = app.parts.panes[index].to_owned();

        &mut app.parts.texts[&path]
    }

    /// Поток чтения ответил прочитанным `buffer` на открытие, о котором уже попросили.
    pub(crate) fn loaded(app: &mut App, buffer: pepe_core::Buffer) {
        let path = buffer.path().to_owned();
        let read = Ok((buffer, None));
        app.send(crate::editor::texts::msg::TextsMsg::Loaded { path, read });
    }

    /// Файл `buffer` открыт и прочитан, как из дерева, без записи в историю.
    pub(crate) fn open_read(app: &mut App, buffer: pepe_core::Buffer) {
        use crate::editor::texts::msg::{How, TextsMsg};
        let how = How {
            record: false,
            ..How::default()
        };
        let path = buffer.path().to_owned();
        app.send(TextsMsg::Open {
            path,
            at: None,
            how,
        });
        loaded(app, buffer);
    }

    /// Новая вкладка `editor` в конце ряда.
    pub(crate) fn add_tab(app: &mut App, editor: Editor) {
        let path = app.parts.texts.push(editor);
        app.within(|parts| &mut parts.panes, |panes, fx| panes.push(path, fx));
    }

    /// Текст вкладки `index` - держателям копий, как после открытия: `Opened`.
    pub(crate) fn opened(app: &mut App, index: usize) {
        let path = tab(app, index).buffer().path().to_owned();
        app.within(
            |parts| &mut parts.texts,
            |texts, fx| texts.tell_opened(&path, fx),
        );
    }

    /// Правки текста вкладки `index` мимо команды - держателям копий: `Edited`.
    pub(crate) fn edited(app: &mut App, index: usize) {
        let path = [tab(app, index).buffer().path().to_owned()];
        app.within(
            |parts| &mut parts.texts,
            |texts, fx| texts.announce(&path, fx),
        );
    }

    /// В конце первой строки вкладки 0 вставлена строка: держателям копий - `Edited`.
    pub(crate) fn insert_line(app: &mut App) {
        tab_mut(app, 0).apply(pepe_core::Command::Place {
            cursor: pepe_core::Cursor { line: 0, column: 5 },
            select: false,
        });
        app.parts
            .texts
            .apply(app.parts.panes.get(0), pepe_core::Command::NewLine);
        edited(app, 0);
    }

    /// Ждёт цвета своего потока подсветки и отдаёт их `Parse`.
    pub(crate) fn highlighted(app: &mut App, events: &std::sync::mpsc::Receiver<Event>) {
        let wait = std::time::Duration::from_secs(10);
        while let Ok(event) = events.recv_timeout(wait) {
            if let Event::Reply(
                msg @ Msg::Parse(crate::lang::parse::msg::ParseMsg::Highlighted(..)),
            ) = event
            {
                return app.send(msg);
            }
        }
        panic!("нет цветов подсветки");
    }

    /// Пользователь выбрал вкладку `index`, как щелчком.
    pub(crate) fn switch(app: &mut App, index: usize) {
        let path = app.parts.panes[index].to_owned();
        let pick = crate::editor::panes::msg::Pick::Path(path);
        app.send(crate::editor::panes::msg::PanesMsg::Switch { pick, record: true });
    }

    /// Вкладка `index` - в другую панель (`to` - в правую или левую, `None` - в соседнюю).
    pub(crate) fn carry(app: &mut App, index: usize, to: Option<bool>) {
        let path = Some(tab(app, index).buffer().path().to_owned());
        app.send(crate::editor::panes::msg::PanesMsg::MoveTab { path, to });
    }

    pub(crate) fn text(app: &App) -> String {
        let buffer = tab(app, app.parts.panes.active()).buffer();
        (0..buffer.line_count())
            .map(|line| buffer.line(line, 0..buffer.line_len(line)).into_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn boundary_skips_a_panicking_event_and_the_third_in_a_row_exits() {
        let (mut app, _events) = headless();
        assert!(app.boundary(|app| app.send(NoticeMsg::Show("событие".into()))));
        assert_eq!(notice(&app), Some("событие"));
        assert!(app.boundary(|_| panic!("первая")));
        assert_eq!(notice(&app), Some(crate::infra::guard::NOTICE));
        // Редактор работает дальше: следующее событие обрабатывается.
        assert!(app.boundary(|app| app.send(NoticeMsg::Show("дальше".into()))));
        assert_eq!(notice(&app), Some("дальше"));
        assert!(app.boundary(|_| panic!("вторая")));
        assert!(!app.fuse.tripped());
        assert!(!app.boundary(|_| panic!("третья")));
        assert!(app.fuse.tripped());
    }
}
