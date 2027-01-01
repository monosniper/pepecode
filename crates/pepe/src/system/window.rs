//! Окно: передаёт события `winit` циклу, исполняет его просьбы и показывает кадр через
//! `softbuffer`.

use std::{
    env,
    error::Error,
    ffi::OsString,
    io,
    num::NonZeroU32,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
};

use pepe_core::visible_path;

use pepe_lib::{
    infra::{clipboard::StopOutcome, log, panics, process},
    keymap::key_press::KeyPress,
    platform,
    updates::{Installation, app_id, app_version::AppVersion},
};
use pepe_ui::{
    draw::PixelRect,
    text::{Phrase, UiText, t},
};
use softbuffer::{Context, Surface};
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle},
    platform::wayland::WindowAttributesExtWayland,
    raw_window_handle::{HasDisplayHandle, RawDisplayHandle},
    window::{Window, WindowId},
};

use super::{
    RealSystem, WakeFn,
    store::SavedWindow,
    window_loop::{ImeRequest, WindowLoop},
};
use crate::exec::{
    Exec, WindowOp,
    view::{Project, WindowView},
};

type LoopError = Box<dyn Error>;

/// Передаёт исполнителю то, что собрала фоновая работа запуска.
pub type ApplyFn = Box<dyn FnOnce(&mut Exec) + Send>;

/// Фоновая работа запуска; получает масштаб экрана.
pub type StartupTask = Box<dyn FnOnce(f64) -> ApplyFn + Send>;

/// Аргументы команды `pepe`, с которыми перезапущенный редактор откроет то же окно.
pub type RestartArgumentsFn = Box<dyn Fn(&Exec) -> Vec<OsString>>;

struct WindowApp<F> {
    root: PathBuf,
    /// Что исполнить первым; `None` - уже исполнено.
    on_start: Option<F>,
    system: Arc<RealSystem>,
    wake: WakeFn,
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
    window_loop: Option<WindowLoop>,
    /// Фоновые работы запуска. Они начинаются, когда окно открыто.
    startup_tasks: Vec<StartupTask>,
    startup_results: (Sender<ApplyFn>, Receiver<ApplyFn>),
    error: Option<LoopError>,
    /// Чем открыть это окно снова.
    restart_arguments: RestartArgumentsFn,
    /// Команда, которой процесс заменит себя, когда окно закрыто; `None` - завершится.
    restart: Option<Command>,
    /// Проект, имя которого показано в заголовке окна.
    title_project: Option<PathBuf>,
}

pub(crate) fn title(root: &Path) -> String {
    title_of(root, app_id(), &AppVersion::current())
}

/// Заголовок окна проекта `root`. У отделённой сборки из исходников в нём пометка и коммит.
fn title_of(root: &Path, app_id: &str, version: &AppVersion) -> String {
    let app = match (app_id, &version.commit) {
        ("pepe", _) => "PepeCode".into(),
        (_, Some(commit)) => format!("PepeCode dev {commit}"),
        (_, None) => "PepeCode dev".into(),
    };
    match root.file_name() {
        Some(name) => format!("{} - {app}", visible_path(name)),
        None => app,
    }
}

/// Просит о чём-то окно. Если композитор этого не умеет, пишет в журнал.
fn apply_window_op(window: &Window, op: WindowOp) {
    match op {
        WindowOp::DragMove => {
            if let Err(error) = window.drag_window() {
                log!("перенос окна не начался: {error}");
            }
        }
        WindowOp::DragResize(direction) => {
            if let Err(error) = window.drag_resize_window(direction) {
                log!("протяжка края окна не началась: {error}");
            }
        }
        WindowOp::Minimize => window.set_minimized(true),
        WindowOp::ToggleMaximize => window.set_maximized(!window.is_maximized()),
    }
}

fn apply_ime_request(window: &Window, request: ImeRequest) {
    match request {
        ImeRequest::Allow(is_allowed) => window.set_ime_allowed(is_allowed),
        ImeRequest::Caret(rect) => window.set_ime_cursor_area(
            PhysicalPosition::new(rect.x, rect.y),
            PhysicalSize::new(rect.width, rect.height),
        ),
    }
}

/// Команда, которая открывает редактор снова: `pepe` установки, а её ссылка ведёт на поставленную
/// версию. Свой файл не годится: это прежняя версия. У сборки из исходников - команда запуска.
fn restart_command(arguments: Vec<OsString>) -> Command {
    let program = match Installation::of_running_program() {
        Some(installation) => installation.link().into(),
        None => env::args_os().next().unwrap_or_default(),
    };
    let mut command = process::command(program);
    command.args(super::launch::restart_arguments(arguments));
    log::pass_debug(&mut command);

    command
}

/// Запускает `restart` на месте этого процесса. Возвращается, только если это не удалось.
fn replace_process(restart: &mut Command) -> io::Error {
    log!("перезапуск: {restart:?}");
    log::flush();
    let error = platform::replace_process(restart);
    log!("перезапуск не удался: {error}");

    error
}

/// Прямоугольник кадра для композитора; `None` - он пустой.
fn damaged_rect(part: PixelRect) -> Option<softbuffer::Rect> {
    Some(softbuffer::Rect {
        x: part.left as u32,
        y: part.top as u32,
        width: NonZeroU32::new(part.width as u32)?,
        height: NonZeroU32::new(part.height as u32)?,
    })
}

impl<F: FnOnce(&mut Exec)> WindowApp<F> {
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Result<(), LoopError> {
        let Some(on_start) = self.on_start.take() else {
            return Ok(());
        };
        let attributes = Window::default_attributes()
            .with_title(title(&self.root))
            // Идентификатор окна должен совпадать с именем ярлыка.
            .with_name(app_id(), app_id())
            // Рамку и заголовок окна рисует редактор сам.
            .with_decorations(false);
        // Окно открывается таким, каким его закрыли.
        let attributes = match self.system.saved_window() {
            Some(SavedWindow::Maximized) => attributes.with_maximized(true),
            Some(SavedWindow::Size(width, height)) => {
                attributes.with_inner_size(PhysicalSize::new(width, height))
            }
            None => attributes,
        };
        let window = event_loop.create_window(attributes)?;
        let size = window.inner_size();
        let view = WindowView {
            width: f64::from(size.width),
            height: f64::from(size.height),
            scale: window.scale_factor(),
            maximized: window.is_maximized(),
            focused: window.has_focus(),
        };
        let context = Context::new(event_loop.owned_display_handle())?;
        self.surface = Some(Surface::new(&context, window)?);
        let RawDisplayHandle::Wayland(display) = event_loop.display_handle()?.as_raw() else {
            return Err(Phrase::ClipboardNeeds("Wayland".into()).to_string().into());
        };
        // SAFETY: соединение с дисплеем живёт до конца цикла событий, а поток буфера обмена
        // останавливается раньше, в `exiting`. Если он там не остановился, сразу завершается весь
        // процесс. При панике поток останавливает `drop` буфера.
        unsafe { self.system.clipboard().attach(display.display.as_ptr()) };
        let (root, wake) = (std::mem::take(&mut self.root), self.wake.clone());
        let mut window_loop = WindowLoop::new(self.system.clone(), root, view, wake);
        on_start(&mut window_loop.exec);
        self.window_loop = Some(window_loop);
        for task in self.startup_tasks.drain(..) {
            let (results, wake) = (self.startup_results.0.clone(), self.wake.clone());
            panics::spawn("запуск", move || {
                // Ошибка значит, что цикла событий уже нет.
                let _ = results.send(task(view.scale));
                wake();
            });
        }

        Ok(())
    }

    /// Рисует кадр исполнителя в окно.
    fn draw(&mut self) -> Result<(), LoopError> {
        let (Some(surface), Some(window_loop)) = (&mut self.surface, &mut self.window_loop) else {
            return Ok(());
        };
        window_loop.frame();
        let size = surface.window().inner_size();
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return Ok(());
        };
        surface.resize(width, height)?;
        // Запрос следующего кадра уходит композитору вместе с показом этого. Вызвать надо сейчас:
        // пока жив `buffer`, окно недоступно.
        surface.window().pre_present_notify();
        let mut buffer = surface.buffer_mut()?;
        let size = (size.width as usize, size.height as usize);
        let age = usize::from(buffer.age());
        let damage = window_loop.exec.redraw(&mut buffer, size, age);
        // Кадр без изменений тоже отправляется: на отправку композитор отвечает, когда рисовать
        // следующий.
        let damage: Vec<_> = damage.into_iter().filter_map(damaged_rect).collect();
        buffer.present_with_damage(&damage)?;

        Ok(())
    }

    /// Исполняет `handle` и ловит паники: событие, на котором запаниковало, пропускается, а после
    /// нескольких паник подряд редактор закрывается. Ошибка окна тоже его закрывает.
    fn with_panic_guard(
        &mut self,
        event_loop: &ActiveEventLoop,
        handle: impl FnOnce(&mut Self) -> Result<(), LoopError>,
    ) {
        match panics::catch(|| handle(self)) {
            Some(Ok(())) => {}
            Some(Err(error)) => {
                self.error = Some(error);
                event_loop.exit();
            }
            None => match &mut self.window_loop {
                Some(window_loop) => window_loop.exec.handle_internal_panic(),
                None => {
                    self.error = Some(t(UiText::InternalError).into());
                    event_loop.exit();
                }
            },
        }
    }

    /// Исполняет просьбы, с которыми цикл засыпает.
    fn apply_window_requests(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(surface), Some(window_loop)) = (&self.surface, &mut self.window_loop) else {
            return;
        };
        let requests = window_loop.prepare_sleep();
        if requests.exit {
            return event_loop.exit();
        }
        // Запоминаем показанный проект сами: прежний заголовок Wayland не сообщает.
        let root = window_loop
            .exec
            .read::<Project>(&())
            .cloned()
            .unwrap_or_default();
        if self.title_project.as_ref() != Some(&root) {
            surface.window().set_title(&title(&root));
            self.title_project = Some(root);
        }
        if let Some(cursor_icon) = requests.cursor_icon {
            surface.window().set_cursor(cursor_icon);
        }
        for op in requests.window {
            apply_window_op(surface.window(), op);
        }
        for request in requests.ime {
            apply_ime_request(surface.window(), request);
        }
        if requests.redraw {
            surface.window().request_redraw();
        }
        let sleep_until = requests.sleep_until;
        event_loop.set_control_flow(sleep_until.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

impl<F: FnOnce(&mut Exec)> ApplicationHandler<()> for WindowApp<F> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.with_panic_guard(event_loop, |app| app.open(event_loop));
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, (): ()) {
        self.with_panic_guard(event_loop, |app| {
            let Some(window_loop) = &mut app.window_loop else {
                return Ok(());
            };
            window_loop.receive_background();
            while let Ok(apply) = app.startup_results.1.try_recv() {
                apply(&mut window_loop.exec);
            }

            Ok(())
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        self.with_panic_guard(event_loop, |app| {
            let Some(window_loop) = &mut app.window_loop else {
                return Ok(());
            };
            match event {
                WindowEvent::RedrawRequested => return app.draw(),
                WindowEvent::KeyboardInput { event, .. } => {
                    if event.state == ElementState::Pressed {
                        window_loop.key(&KeyPress::new(&event, window_loop.mods()));
                    }
                }
                event => {
                    let window = app.surface.as_ref().map(Surface::window);
                    window_loop.event(&event, window.is_some_and(Window::is_maximized));
                }
            }

            Ok(())
        });
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.with_panic_guard(event_loop, |app| {
            app.apply_window_requests(event_loop);

            Ok(())
        });
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        let exec = self
            .window_loop
            .as_ref()
            .map(|window_loop| &window_loop.exec);
        self.restart = exec
            .filter(|exec| exec.should_restart() && self.error.is_none())
            .map(|exec| restart_command((self.restart_arguments)(exec)));
        self.window_loop.iter_mut().for_each(WindowLoop::shut_down);
        self.system.close();
        if self.system.clipboard().stop() == StopOutcome::TimedOut {
            log!("поток буфера обмена не остановился: процесс завершается без него");
            if let Some(restart) = &mut self.restart {
                replace_process(restart);
            }
            log::flush();
            // Сюда приходят и тогда, когда перезапуск не удался.
            let has_failed = self.error.is_some() || self.restart.is_some();
            std::process::exit(has_failed.into());
        }
    }
}

/// Открывает окно проекта `root` и работает, пока его не закроют. `on_start` исполняется первым,
/// `startup_tasks` - в фоне после открытия окна. `state` - каталог состояния. Если просили
/// перезапуск, не возвращается: на месте процесса редактор запускается снова с
/// `restart_arguments`.
pub fn run(
    root: PathBuf,
    state: Option<PathBuf>,
    startup_tasks: Vec<StartupTask>,
    on_start: impl FnOnce(&mut Exec),
    restart_arguments: RestartArgumentsFn,
) -> Result<(), LoopError> {
    let event_loop = EventLoop::new()?;
    let proxy = event_loop.create_proxy();
    let wake: WakeFn = Arc::new(move || {
        // Ошибка значит, что цикла событий уже нет.
        let _ = proxy.send_event(());
    });
    let mut app = WindowApp {
        root,
        on_start: Some(on_start),
        system: Arc::new(RealSystem::new(state, wake.clone())),
        wake,
        surface: None,
        window_loop: None,
        startup_tasks,
        startup_results: mpsc::channel(),
        error: None,
        restart_arguments,
        restart: None,
        title_project: None,
    };
    let result = event_loop.run_app(&mut app);
    if let Some(error) = app.error.take() {
        return Err(error);
    }
    result?;
    if let Some(mut restart) = app.restart.take() {
        // Окно закрывается до запуска нового.
        drop(app);

        return Err(replace_process(&mut restart).into());
    }
    match app
        .window_loop
        .is_some_and(|window_loop| window_loop.exec.has_crashed())
    {
        true => Err(t(UiText::InternalError).into()),
        false => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_marks_a_separate_source_build() {
        let version = AppVersion {
            number: "1.0.0".into(),
            commit: Some("0123abc".into()),
            release_date: None,
        };
        let title = |root: &str, id| title_of(Path::new(root), id, &version);
        assert_eq!(title("/src/проект", "pepe"), "проект - PepeCode");
        assert_eq!(title("", "pepe"), "PepeCode");
        assert_eq!(title("", "pepe-dev"), "PepeCode dev 0123abc");
        let version = AppVersion {
            commit: None,
            ..version
        };
        let title = title_of(Path::new("/a"), "pepe-dev", &version);
        assert_eq!(title, "a - PepeCode dev");
    }
}
