//! Окно: события `winit` - циклу, его просьбы - окну, кадр - в буфер `softbuffer`.

use std::{
    error::Error,
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
};

use pepe_lib::{
    infra::{clipboard::StopOutcome, log, panics},
    keymap::key_press::KeyPress,
};
use pepe_ui::text::{UiText, t};
use softbuffer::{Context, Surface};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle},
    platform::wayland::WindowAttributesExtWayland,
    raw_window_handle::{HasDisplayHandle, RawDisplayHandle},
    window::{Window, WindowId},
};

use super::{RealSystem, WakeFn, store::SavedWindow, window_loop::WindowLoop};
use crate::exec::{
    Exec, WindowOp,
    view::{Project, WindowView},
};

type Failure = Box<dyn Error>;

/// Что сделать исполнителю с собранным в фоне.
pub type ApplyFn = Box<dyn FnOnce(&mut Exec) + Send>;

/// Фоновая работа запуска при масштабе экрана.
pub type StartupTask = Box<dyn FnOnce(f64) -> ApplyFn + Send>;

/// Окно и то, что в нём открыть.
struct WindowApp<F> {
    root: PathBuf,
    /// Начало работы; `None` - уже начата.
    on_start: Option<F>,
    system: Arc<RealSystem>,
    wake: WakeFn,
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
    window_loop: Option<WindowLoop>,
    /// Фоновые работы запуска: их начинает открытие окна.
    startup_tasks: Vec<StartupTask>,
    startup_results: (Sender<ApplyFn>, Receiver<ApplyFn>),
    error: Option<Failure>,
    /// Проект, имя которого в заголовке окна.
    title_project: Option<PathBuf>,
}

/// Заголовок окна проекта `root`.
pub(crate) fn title(root: &Path) -> String {
    match root.file_name() {
        Some(name) => format!("{} - PepeCode", name.to_string_lossy()),
        None => "PepeCode".into(),
    }
}

/// Просит окно; композитор, который так не умеет, - строка журнала.
fn apply_window_op(window: &Window, op: WindowOp) {
    match op {
        WindowOp::DragMove => {
            if let Err(error) = window.drag_window() {
                log!("перенос окна не начался: {error}");
            }
        }
        WindowOp::DragResize(side) => {
            if let Err(error) = window.drag_resize_window(side) {
                log!("протяжка края окна не началась: {error}");
            }
        }
        WindowOp::Minimize => window.set_minimized(true),
        WindowOp::ToggleMaximize => window.set_maximized(!window.is_maximized()),
    }
}

impl<F: FnOnce(&mut Exec)> WindowApp<F> {
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Result<(), Failure> {
        let Some(begin) = self.on_start.take() else {
            return Ok(());
        };
        let attributes = Window::default_attributes()
            .with_title(title(&self.root))
            // Идентификатор окна совпадает с именем ярлыка.
            .with_name("pepe", "pepe")
            // Рамку и заголовок окна рисует редактор сам.
            .with_decorations(false);
        // Окно встаёт таким, каким его закрыли.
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
            return Err(t(UiText::WaylandOnly).into());
        };
        // SAFETY: соединение с дисплеем живёт до конца цикла событий, а поток буфера обмена
        // останавливается раньше, в `exiting`; не остановился - процесс там же и кончается. При
        // панике то же делает `drop` буфера.
        unsafe { self.system.clipboard().attach(display.display.as_ptr()) };
        let (root, wake) = (std::mem::take(&mut self.root), self.wake.clone());
        let mut cycle = WindowLoop::new(self.system.clone(), root, view, wake);
        begin(&mut cycle.exec);
        self.window_loop = Some(cycle);
        for work in self.startup_tasks.drain(..) {
            let (collected, wake) = (self.startup_results.0.clone(), self.wake.clone());
            panics::spawn("запуск", move || {
                // Цикла нет: собранное не нужно.
                let _ = collected.send(work(view.scale));
                wake();
            });
        }

        Ok(())
    }

    /// Кадр исполнителя - в окно.
    fn draw(&mut self) -> Result<(), Failure> {
        let (Some(surface), Some(cycle)) = (&mut self.surface, &mut self.window_loop) else {
            return Ok(());
        };
        cycle.frame();
        let size = surface.window().inner_size();
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return Ok(());
        };
        surface.resize(width, height)?;
        // Запрос кадра уходит композитору вместе с показом; после `buffer_mut` окно недоступно.
        surface.window().pre_present_notify();
        let mut buffer = surface.buffer_mut()?;
        let size = (size.width as usize, size.height as usize);
        cycle.exec.raster(&mut buffer, size);
        buffer.present()?;

        Ok(())
    }

    /// Событие `handle` за границей паник: запаниковавшее пропущено, несколько паник подряд -
    /// выход; ошибка окна - выход с ней.
    fn with_panic_guard(
        &mut self,
        event_loop: &ActiveEventLoop,
        handle: impl FnOnce(&mut Self) -> Result<(), Failure>,
    ) {
        match panics::catch(|| handle(self)) {
            Some(Ok(())) => {}
            Some(Err(error)) => {
                self.error = Some(error);
                event_loop.exit();
            }
            None => match &mut self.window_loop {
                Some(cycle) => cycle.exec.handle_internal_panic(),
                None => {
                    self.error = Some(t(UiText::InternalError).into());
                    event_loop.exit();
                }
            },
        }
    }

    /// Просьбы цикла перед сном - окну.
    fn apply_window_requests(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(surface), Some(cycle)) = (&self.surface, &mut self.window_loop) else {
            return;
        };
        let asks = cycle.prepare_sleep();
        if asks.exit {
            return event_loop.exit();
        }
        // Заголовок - за корнем проекта; спросить его у окна нельзя: Wayland не отвечает.
        let root = cycle.exec.read::<Project>(&()).cloned().unwrap_or_default();
        if self.title_project.as_ref() != Some(&root) {
            surface.window().set_title(&title(&root));
            self.title_project = Some(root);
        }
        if let Some(cursor_icon) = asks.cursor_icon {
            surface.window().set_cursor(cursor_icon);
        }
        for op in asks.window {
            apply_window_op(surface.window(), op);
        }
        if asks.redraw {
            surface.window().request_redraw();
        }
        let until = asks.sleep_until;
        event_loop.set_control_flow(until.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

impl<F: FnOnce(&mut Exec)> ApplicationHandler<()> for WindowApp<F> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.with_panic_guard(event_loop, |desk| desk.open(event_loop));
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, (): ()) {
        self.with_panic_guard(event_loop, |desk| {
            let Some(cycle) = &mut desk.window_loop else {
                return Ok(());
            };
            cycle.receive_background();
            while let Ok(then) = desk.startup_results.1.try_recv() {
                then(&mut cycle.exec);
            }

            Ok(())
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        self.with_panic_guard(event_loop, |desk| {
            let Some(cycle) = &mut desk.window_loop else {
                return Ok(());
            };
            match event {
                WindowEvent::RedrawRequested => return desk.draw(),
                WindowEvent::KeyboardInput { event, .. } => {
                    if event.state == ElementState::Pressed {
                        cycle.key(&KeyPress::new(&event, cycle.mods()));
                    }
                }
                event => {
                    let window = desk.surface.as_ref().map(Surface::window);
                    cycle.event(&event, window.is_some_and(Window::is_maximized));
                }
            }

            Ok(())
        });
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.with_panic_guard(event_loop, |desk| {
            desk.apply_window_requests(event_loop);

            Ok(())
        });
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.window_loop.iter_mut().for_each(WindowLoop::shut_down);
        self.system.close();
        if self.system.clipboard().stop() == StopOutcome::TimedOut {
            log!("поток буфера обмена не остановился: процесс завершается без него");
            log::flush();
            std::process::exit(self.error.is_some().into());
        }
    }
}

/// Открывает окно проекта `root` и работает, пока его не закроют; `begin` - первое, что делает
/// исполнитель, `late` - что собирается в фоне. `state` - каталог состояния.
pub fn run(
    root: PathBuf,
    state: Option<PathBuf>,
    late: Vec<StartupTask>,
    begin: impl FnOnce(&mut Exec),
) -> Result<(), Failure> {
    let event_loop = EventLoop::new()?;
    let proxy = event_loop.create_proxy();
    let wake: WakeFn = Arc::new(move || {
        // Цикла нет: будить некого.
        let _ = proxy.send_event(());
    });
    let mut desk = WindowApp {
        root,
        on_start: Some(begin),
        system: Arc::new(RealSystem::new(state, wake.clone())),
        wake,
        surface: None,
        window_loop: None,
        startup_tasks: late,
        startup_results: mpsc::channel(),
        error: None,
        title_project: None,
    };
    let ran = event_loop.run_app(&mut desk);
    if let Some(error) = desk.error {
        return Err(error);
    }
    ran?;
    match desk
        .window_loop
        .is_some_and(|cycle| cycle.exec.has_crashed())
    {
        true => Err(t(UiText::InternalError).into()),
        false => Ok(()),
    }
}
