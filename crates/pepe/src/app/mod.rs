//! Окно и цикл событий: разбор событий фоновых потоков и окна по модулям, граница паник,
//! сроки пробуждения, запуск.

mod event;
mod state;

pub(crate) use event::finished;
pub use event::{Event, Proxy};
pub(crate) use state::{App, BLINK, EMPTY, Outcome, PANEL_WIDTH, Pasting, Place};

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

use crate::text::{Text, t};
use crate::{
    chrome::{settings, status},
    editor::frame,
    files::save_and_close,
    infra::{clipboard::Clipboard, proxy::Closed},
    paint::{self, Zone},
    project::{self, session},
};
use frame::{BAR_HOLD, caret};
use save_and_close::Next;
use status::Work;

impl App {
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Outcome {
        let attributes = Window::default_attributes()
            .with_title(self.title())
            // Идентификатор окна совпадает с именем ярлыка `pepe.desktop`.
            .with_name("pepe", "pepe")
            // Рамку и заголовок окна рисует редактор сам.
            .with_decorations(false);
        let attributes = session::kept_window(attributes);
        let window = event_loop.create_window(attributes)?;
        window.set_cursor(CursorIcon::Text);
        // Файлы меняют и другие программы: ядро сообщает об изменениях каталогов проекта.
        let proxy = self.proxy.map(|changed| match changed {
            Ok((paths, lost)) => Event::Disk(paths, lost),
            Err(failed) => Event::Failed(failed),
        });
        match crate::platform::Watcher::start(proxy) {
            Ok(mut watcher) => {
                watcher.watch(self.tree.root());
                self.watcher = Some(watcher);
            }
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
            if let Some(Ok(picture)) = path.map(|path| crate::viewers::picture::open(&path)) {
                // Ошибка отправки означает, что цикл событий уже завершён.
                let _ = proxy.send_event(Event::Favicon(picture));
            }
        });
        let context = Context::new(event_loop.owned_display_handle())?;
        self.surface = Some(Surface::new(&context, window)?);
        let RawDisplayHandle::Wayland(display) = event_loop.display_handle()?.as_raw() else {
            return Err(t(Text::WaylandOnly).into());
        };
        // SAFETY: соединение с дисплеем живёт до конца цикла событий. Поток буфера обмена
        // останавливается раньше, в `exiting`; если он не остановился, процесс завершается там же,
        // не закрывая дисплей. При панике то же делает `drop` поля `clipboard`, стоящего до окна.
        self.clipboard = Some(unsafe {
            Clipboard::new(display.display.as_ptr(), self.proxy.map(Event::Pasted))
        });

        Ok(())
    }

    /// Срабатывают наступившие сроки (проверка после набора, правка языковому серверу, подсказка
    /// о слове, подсказка под указателем); возвращает ближайший оставшийся: к нему цикл событий проснётся.
    fn timers(&mut self) -> Option<Instant> {
        let now = Instant::now();
        if self.hint.linger_at.is_some_and(|at| at <= now) {
            self.hint.linger_at = None;
            self.lingered();
        }
        let (ripe, check) = self.checks.ripe(now);
        if !ripe.is_empty() {
            self.check_due(ripe);
        }
        if self.find.grep.due.is_some_and(|at| at <= now) {
            self.find.grep.due = None;
            self.grep_due();
        }
        if self.talk.retext_at.is_some_and(|at| at <= now) {
            self.retext();
        }
        if self.tip_due.is_some_and(|at| at <= now) {
            self.tip_due = None;
            self.redraw();
        }
        let told = self.settle_servers(now);
        let unfold = self.unfold_due(now);
        let hint = self.told_due(now);

        (self.hint.linger_at.into_iter())
            .chain(hint)
            .chain(check)
            .chain(told)
            .chain(self.find.grep.due)
            .chain(self.talk.retext_at)
            .chain(unfold)
            .chain(self.tip_due)
            .min()
    }

    pub(crate) fn fail_on(&mut self, result: Outcome, event_loop: &ActiveEventLoop) {
        if let Err(error) = result {
            self.error.get_or_insert(error);
            event_loop.exit();
        }
    }
}

/// Каждая точка входа цикла событий - через границу паник `bounded`.
impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.bounded(event_loop, |app| {
            let result = app.open(event_loop);
            app.fail_on(result, event_loop);
        });
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        self.bounded(event_loop, |app| app.on_user_event(event_loop, event));
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.bounded(event_loop, |app| app.on_exiting());
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.bounded(event_loop, |app| app.on_about_to_wait(event_loop));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        self.bounded(event_loop, |app| app.on_window_event(event_loop, event));
    }
}

impl App {
    /// Граница паник цикла событий: `handle` - обработка события. Паника пропускает событие:
    /// контекст - в журнал, правки - в аварийное сохранение, в строку статуса - сообщение
    /// `guard::NOTICE`, работа идёт дальше; третья за 10 с - выход.
    fn bounded(&mut self, event_loop: &ActiveEventLoop, handle: impl FnOnce(&mut App)) {
        if !self.boundary(handle) {
            event_loop.exit();
        }
    }

    /// См. `bounded`; `false` - сработал предохранитель, пора выходить.
    pub(crate) fn boundary(&mut self, handle: impl FnOnce(&mut App)) -> bool {
        if crate::infra::guard::catch(|| handle(self)).is_some() {
            return true;
        }
        let file = self
            .shown_tab()
            .map(|editor| editor.buffer().path().to_owned());
        log!(
            "событие пропущено: проект {}, файл {}",
            self.tree.root().display(),
            file.map_or("нет".into(), |file| file.display().to_string())
        );
        // Паника внутри спасения не мешает остальному.
        crate::infra::guard::catch(|| self.rescue());
        if self.fuse.trip(Instant::now()) {
            log!("три паники за 10 с: выход");
            self.error
                .get_or_insert_with(|| t(Text::PanicSeries).into());
            return false;
        }
        self.fail(crate::infra::guard::NOTICE.into());

        true
    }

    fn on_user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        self.session.touched = true;
        let done = finished(&event);
        if done.is_some_and(|done| self.busy.finish(done)) {
            self.redraw();
        }
        if done == Some(Work::Saving) && !self.setup.pending.is_empty() {
            let pending = std::mem::take(&mut self.setup.pending);
            self.store_all(pending);
        }
        match event {
            Event::Loaded(Ok(buffer)) => self.show(buffer),
            Event::Listed(dir, Ok(entries), _) => {
                // Каталог свернули, пока он читался: дерево не изменилось.
                let Some(unread) = self.tree.list(&dir, entries) else {
                    return;
                };
                for dir in unread {
                    self.list(dir, true);
                }
                // Показанный каталог отслеживается: его изменения сразу попадают в дерево.
                self.watch(&dir);
                self.unfold();
                // Строк могло стать меньше, чем над областью просмотра дерева.
                self.tree_glide.stop();
                self.tree.scroll(0.0, self.tree_page());
                self.seek_in_tree();
            }
            Event::Loaded(Err((path, message))) => return self.not_loaded(&path, message),
            Event::Listed(_, Err(message), _) | Event::Failed(message) => {
                return self.fail(message);
            }
            Event::Pasted(pasted) => return self.pasted(pasted),
            Event::Recent(recent) => self.session.recent = recent,
            Event::Chosen(chosen) => return self.chosen(chosen),
            Event::Found(id, found) => return self.found(id, found),
            Event::Ranked(id, files) => return self.ranked(id, files),
            Event::PlaceLines(id, lines) => return self.place_lines(id, lines),
            Event::Grepped(id, lines, more, guess) => return self.grepped(id, lines, more, guess),
            Event::Checked(checked) => return self.checked(checked),
            Event::Informed(id, info) => return self.informed(id, info),
            Event::Files(root, files, cut) => return self.files(&root, files, cut),
            Event::Blamed(path, asked, lines) => return self.blamed(path, asked, lines),
            Event::Resumed(resume) => return self.resume(resume),
            Event::Tuned(written) => {
                self.tuned(written);
                if let Some(only) = self.setup.save_after.take() {
                    self.follow(Next::Save(only), event_loop);
                }
                return;
            }
            Event::Parented(file, interface, parent) => {
                return self.parented(file, interface, parent);
            }
            Event::Chats(chats) => return self.listed(chats),
            Event::Chat(script, told) => return self.chatted(&script, told),
            Event::Launched(script, launch) => return self.launched(script, launch),
            Event::Provided(module, command) => return self.provided(module, command),
            Event::Served(id, message) => return self.served(id, message),
            Event::Stopped(id) => return self.stopped(id),
            Event::Branches(names) => return self.branched(names),
            Event::Heads(head, locals) => return self.headed(head, locals),
            Event::Switched(switched) => return self.switched(switched),
            Event::Step(step) => self.review.viewing = self.review.viewing.map(|_| step),
            Event::Viewed(Ok((root, base, label))) => {
                self.review.viewing = None;
                self.redraw();
                return self.launch(root, base, Some(label));
            }
            Event::Viewed(Err(error)) => {
                self.review.viewing = None;
                return self.fail(error);
            }
            Event::Connected(report) => {
                self.setup.report = report.lines().map(str::to_owned).collect()
            }
            Event::Reviewed(hits) => return self.reviewed(hits),
            Event::Changed(path, lines) => return self.marked(path, lines),
            Event::Stamped(path, stamp) => return self.stamped(path, stamp),
            Event::Pictured(path, pictured) => return self.pictured(path, pictured),
            Event::PdfOpened(path, opened) => return self.pdf_opened(path, opened),
            Event::PdfPage(path, job, picture) => return self.pdf_page(&path, job, picture),
            Event::ArchiveOpened(path, format) => return self.archive_opened(path, format),
            Event::ArchiveListed(path, listing, target) => {
                return self.archive_listed(&path, listing, target);
            }
            Event::Unpacked(path, done, next) => return self.unpacked(path, done, next),
            Event::Preview(path, ready) => return self.previewed(path, ready),
            Event::Video(path, frame, info) => return self.video(path, frame, info),
            Event::Disk(paths, lost) => return self.disk_changed(paths, lost),
            Event::Rechecked(path, state, outcome) => return self.rechecked(path, state, outcome),
            Event::Restored(Ok(buffer), state, stamp) => {
                return self.reloaded(buffer, state, stamp, true);
            }
            Event::Restored(Err(error), ..) => return self.fail(error),
            Event::Favicon(picture) => {
                self.painter.favicon(picture);
                return self.redraw();
            }
            Event::Filed(Ok(filed)) => return self.filed(filed),
            Event::Filed(Err(error)) => return self.refused(error),
            Event::Colored(path, revision, colored) => {
                return self.colored(path, revision, colored);
            }
            Event::Rescued(root, found) => return self.rescued_found(&root, found),
            Event::Fallen(thread) => {
                log!("паника фонового потока {thread}");
                return self.fail(crate::infra::guard::NOTICE.into());
            }
            Event::Saved(saved) => {
                let failure = self.saved(saved);
                let failed = failure.is_some();
                let next = self.guard.saved(failure, self.is_dirty());
                self.follow(next, event_loop);
                self.close_saved(failed);
            }
        }
        self.redraw();
    }

    fn on_exiting(&mut self) {
        self.session.chooser.close();
        if let Some(saver) = self.saver.take() {
            let _ = saver.join();
        }
        self.finish_tuning();
        if let Some(clipboard) = &mut self.clipboard
            && !clipboard.stop()
        {
            // Поток буфера обмена ещё работает с дисплеем: процесс завершается, не закрывая его.
            if let Some(error) = &self.error {
                eprintln!("pepe: {error}");
                log!("завершение с ошибкой: {error}");
            }
            log!("поток буфера обмена не остановился: процесс завершается без него");
            crate::infra::log::flush();
            std::process::exit(self.error.is_some().into());
        }
    }

    fn on_about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.keep(session::Keep::Later);
        // Отложенная проверка состояния будит цикл один раз, когда выйдет её срок.
        let due = self
            .session
            .keep_due
            .then(|| self.session.kept_at + session::KEEP);
        let due = due.into_iter().chain(self.timers()).min();
        // Знак фоновой работы вращается, пока она идёт, что бы ни было на экране.
        self.busy.since = match self.busy.is_empty() {
            true => None,
            false => self.busy.since.or(Some(Instant::now())),
        };
        let spin = self.spin();
        if let (Some((frame, _)), Some(surface)) = (spin, &self.surface)
            && self.busy.spun != Some(frame)
        {
            surface.window().request_redraw();
        }
        let spin = spin.map(|(_, next)| next);
        // Анимация картинки: кадр сменился - нужен кадр окна; проснуться к следующей смене.
        let shown = self.shown_tab();
        let frame = shown.and_then(|editor| self.frame_now(editor.buffer().path()));
        if let (Some((frame, _)), Some(surface)) = (frame, &self.surface)
            && self.viewers.frame_due(frame)
        {
            surface.window().request_redraw();
        }
        let animation = frame.map(|(_, left)| Instant::now() + left);
        let spin = spin.into_iter().chain(animation).min();
        let now = Instant::now();
        // Время, с которого полоса прокрутки текста гаснет, если её не держит указатель.
        let text = self
            .shown_tab()
            .is_some_and(|editor| editor.buffer().is_supported());
        let fade = (self.scrolled.filter(|_| text))
            .filter(|_| !self.mouse.hovered && self.mouse.grabbed.is_none())
            .map(|at| at + BAR_HOLD);
        let drawn = self.caret_drawn();
        let shown = drawn && caret(self.focused, now - self.blinked);
        if let Some(surface) = &self.surface
            && (shown != self.caret || fade.is_some_and(|at| at <= now))
        {
            surface.window().request_redraw();
        }
        let blinked = (drawn && self.focused).then_some(self.blinked);
        let wake = wake(now, blinked, fade, spin.into_iter().chain(due).min());
        event_loop.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn on_window_event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        self.session.touched |= event != WindowEvent::RedrawRequested;
        // Нажатие клавиши или кнопки и колесо гасят подсказку о переходе.
        let pressed = match &event {
            WindowEvent::KeyboardInput { event, .. } => event.state == ElementState::Pressed,
            WindowEvent::MouseInput { state, .. } => *state == ElementState::Pressed,
            WindowEvent::MouseWheel { .. } => true,
            _ => false,
        };
        if pressed {
            self.hush();
        }
        match event {
            WindowEvent::CloseRequested => {
                let next = self.guard.close(self.is_dirty());
                self.follow(next, event_loop);
                self.redraw();
            }
            WindowEvent::RedrawRequested => {
                let scrolling = self.drag_scroll(Instant::now());
                let rolling = self.tree_drag_scroll(Instant::now());
                let result = self.draw();
                self.fail_on(result, event_loop);
                // После кадра: элемент под указателем - по только что собранной карте, место
                // в тексте - по нарисованным строкам, папка броска - по прокрученному дереву.
                self.point();
                self.aim();
                self.drag();
                if rolling {
                    self.pull_tree();
                }
                if (scrolling || rolling)
                    && let Some(surface) = &self.surface
                {
                    surface.window().request_redraw();
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => self.wheel_event(delta, phase),
            WindowEvent::PinchGesture { delta, phase, .. } => self.pinch(delta, phase),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(event, event_loop);
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.mouse.modifiers = modifiers.state();
                self.point_link();
            }
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                self.blinked = Instant::now();
                if focused {
                    self.sync();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if self.mouse.pane_sizing {
                    self.pull_panes(position.x);
                }
                if self.surface.is_none() {
                    return;
                }
                self.pull_borders(position);
                self.head_pull(position);
                self.mouse.window = position;
                self.hush_moved();
                self.point();
                self.pull_tab();
                self.pull_tree();
                if let Some(grip) = self.mouse.grabbed {
                    self.pull(grip);
                } else if !self.mouse.dragging {
                    self.hover(self.over_bar());
                    self.aim();
                    self.point_link();
                    self.point_problem();
                    self.linger();
                }
                self.peek_drag();
                self.input_pull();
                self.picture_pull();
                self.drag();
                // С этого кадра начинается автопрокрутка, даже если выделение не изменилось.
                if self.drag_speed() != (0.0, 0.0)
                    && let Some(surface) = &self.surface
                {
                    surface.window().request_redraw();
                }
            }
            // Композитор может снять захват указателя, не прислав отпускание кнопки.
            WindowEvent::CursorLeft { .. } => {
                // Указатель вне окна: после кадра под ним ничего нет.
                self.mouse.window = winit::dpi::PhysicalPosition::new(-1.0, -1.0);
                self.cancel_tab_drag();
                self.cancel_tree_drag();
                self.left_release();
                self.hover(false);
                // Подсветка гаснет, когда указатель ушёл из окна.
                if self.mouse.hot != paint::Target::Nothing {
                    (self.mouse.zone, self.mouse.hot) = (Zone::Pane, paint::Target::Nothing);
                    self.painter.hover(self.mouse.hot);
                    self.redraw();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: button @ (MouseButton::Back | MouseButton::Forward),
                ..
            } => self.travel(button == MouseButton::Back),
            // Правая кнопка в другой панели отдаёт ей клавиши; меню вкладки или текста - уже в ней.
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } if self.mouse.zone == Zone::Other => {
                self.refocus(event_loop);
                if self.mouse.zone != Zone::Other {
                    self.right_press();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } => self.right_press(),
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => self.toggling(|app| app.left_press(event_loop)),
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => self.left_release(),
            _ => {}
        }
    }
}

/// Время пробуждения цикла: следующая смена фазы мигания курсора, мигающего с `blinked`,
/// начало угасания полосы прокрутки `fade` и ближайший срок `other`. Наступившее время
/// мигания и угасания не ставится: если кадры не идут, цикл крутился бы без остановки.
pub(crate) fn wake(
    now: Instant,
    blinked: Option<Instant>,
    fade: Option<Instant>,
    other: Option<Instant>,
) -> Option<Instant> {
    let blink = blinked.map(|blinked| {
        let phases = (now - blinked).as_millis() / BLINK.as_millis() + 1;

        blinked + BLINK * phases as u32
    });

    blink
        .into_iter()
        .chain(fade.filter(|&at| at > now))
        .chain(other)
        .min()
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
        None => (project::last(), None),
    };
    // Настройки читаются до создания окна: первый кадр рисуется уже в выбранной теме.
    let (settings, problems) = settings::load();
    for problem in &problems {
        log!("{problem}");
    }
    let event_loop = EventLoop::<Event>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let mut app = App::new(
        settings,
        Proxy::new(move |event| proxy.send_event(event).map_err(|_| Closed)),
    );
    app.review.base = base;
    app.review.label = label;
    app.notice = problems.into_iter().next();
    if let Some(root) = root {
        app.switch_project(root);
        app.review(false);
    }
    crate::infra::guard::report_to(app.proxy.map(Event::Fallen));
    app.recall();
    if let Some(file) = file {
        app.open_file(file);
    }
    event_loop.run_app(&mut app)?;

    app.error.map_or(Ok(()), Err)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    use pepe_core::Buffer;
    use pepe_core::Cursor;
    use pepe_core::Editor;
    use pepe_core::Tree;

    /// Окно без дисплея: события фоновых потоков приходят в возвращённую очередь.
    pub(crate) fn headless() -> (App, std::sync::mpsc::Receiver<Event>) {
        let (sender, events) = std::sync::mpsc::channel();
        let proxy = Proxy::new(move |event| sender.send(event).map_err(|_| Closed));

        (App::new(settings::Settings::default(), proxy), events)
    }

    /// Окно без дисплея с вкладкой файла `name` с текстом `text`.
    pub(crate) fn with_tab(name: &str, text: &str) -> (App, std::sync::mpsc::Receiver<Event>) {
        let dir = crate::infra::util::TempDir::new("app");
        let path = dir.join(name);
        fs::write(&path, text).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        let (mut app, events) = headless();
        app.tabs.push(Editor::new(buffer));

        (app, events)
    }

    pub(crate) fn text(app: &App) -> String {
        let buffer = app.tabs[app.active].buffer();
        (0..buffer.line_count())
            .map(|line| buffer.line(line, 0..buffer.line_len(line)).into_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn boundary_skips_a_panicking_event_and_the_third_in_a_row_exits() {
        let (mut app, _events) = headless();
        assert!(app.boundary(|app| app.say("событие".into())));
        assert_eq!(app.notice.as_deref(), Some("событие"));
        assert!(app.boundary(|_| panic!("первая")));
        assert_eq!(app.notice.as_deref(), Some(crate::infra::guard::NOTICE));
        // Редактор работает дальше: следующее событие обрабатывается.
        assert!(app.boundary(|app| app.say("дальше".into())));
        assert_eq!(app.notice.as_deref(), Some("дальше"));
        assert!(app.boundary(|_| panic!("вторая")));
        assert!(app.error.is_none());
        assert!(!app.boundary(|_| panic!("третья")));
        assert!(app.error.is_some());
    }

    #[test]
    fn project_switch_forgets_search_and_files() {
        let (mut app, _events) = headless();
        let (old, new) = (PathBuf::from("/old"), PathBuf::from("/new"));
        app.tree = Tree::new(old.clone());
        app.files(&old, vec!["a.php".into()], false);
        assert_eq!(app.find.files.len(), 1);
        app.find.listing = true;
        let start = Cursor { line: 0, column: 0 };
        app.find.peek_at = Some((old.join("a.php"), start, start));
        let ranked = app.find.ranked;
        app.find.forget_project();
        app.tree = Tree::new(new.clone());
        assert!(app.find.files.is_empty() && app.find.hits.is_empty());
        assert!(!app.find.listing && app.find.peek_at.is_none());
        assert!(app.find.ranked > ranked);
        // Список прежнего проекта, дочитанный после смены, отбрасывается.
        app.files(&old, vec!["a.php".into()], false);
        assert!(app.find.files.is_empty());
        app.files(&new, vec!["b.php".into()], false);
        assert_eq!(*app.find.files, ["b.php"]);
    }

    #[test]
    fn preview_is_parsed_only_when_shown() {
        let (mut app, _events) = with_tab("shown.md", "# a");
        let path = app.tabs[0].buffer().path().to_owned();
        app.viewers.set_preview(false);
        app.text_changed(0);
        assert!(
            app.known
                .get(&path)
                .is_none_or(|parsed| parsed.preview_asked.is_none())
        );
        app.viewers.set_preview(true);
        app.ask_preview();
        let revision = app.tabs[0].buffer().revision();
        assert_eq!(app.known[&path].preview_asked, Some(revision));
    }
}
