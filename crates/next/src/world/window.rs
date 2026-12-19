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
    infra::{guard, log},
    keymap::pressed::Pressed,
};
use pepe_ui::text::{Text, t};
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

use super::{Edge, Wake, cycle::Cycle, store::Kept};
use crate::exec::{
    Exec, WindowOp,
    view::{Project, WindowView},
};

type Failure = Box<dyn Error>;

/// Что сделать исполнителю с собранным в фоне.
pub type Then = Box<dyn FnOnce(&mut Exec) + Send>;

/// Фоновая работа запуска при масштабе экрана.
pub type Late = Box<dyn FnOnce(f64) -> Then + Send>;

/// Окно и то, что в нём открыть.
struct Desk<F> {
    root: PathBuf,
    /// Начало работы; `None` - уже начата.
    begin: Option<F>,
    edge: Arc<Edge>,
    wake: Wake,
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
    cycle: Option<Cycle>,
    /// Фоновые работы запуска: их начинает открытие окна.
    late: Vec<Late>,
    collected: (Sender<Then>, Receiver<Then>),
    failed: Option<Failure>,
    /// Проект, имя которого в заголовке окна.
    titled: Option<PathBuf>,
}

/// Заголовок окна проекта `root`.
pub(crate) fn title(root: &Path) -> String {
    match root.file_name() {
        Some(name) => format!("{} - PepeCode", name.to_string_lossy()),
        None => "PepeCode".into(),
    }
}

/// Просит окно; композитор, который так не умеет, - строка журнала.
fn ask(window: &Window, op: WindowOp) {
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

impl<F: FnOnce(&mut Exec)> Desk<F> {
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Result<(), Failure> {
        let Some(begin) = self.begin.take() else {
            return Ok(());
        };
        let attributes = Window::default_attributes()
            .with_title(title(&self.root))
            // Идентификатор окна совпадает с именем ярлыка.
            .with_name("pepe-next", "pepe-next")
            // Рамку и заголовок окна рисует редактор сам.
            .with_decorations(false);
        // Окно встаёт таким, каким его закрыли.
        let attributes = match self.edge.kept_window() {
            Some(Kept::Maximized) => attributes.with_maximized(true),
            Some(Kept::Size(width, height)) => {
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
            return Err(t(Text::WaylandOnly).into());
        };
        // SAFETY: соединение с дисплеем живёт до конца цикла событий, а поток буфера обмена
        // останавливается раньше, в `exiting`; не остановился - процесс там же и кончается. При
        // панике то же делает `drop` буфера.
        unsafe { self.edge.clipboard().attach(display.display.as_ptr()) };
        let (root, wake) = (std::mem::take(&mut self.root), self.wake.clone());
        let mut cycle = Cycle::new(self.edge.clone(), root, view, wake);
        begin(&mut cycle.exec);
        self.cycle = Some(cycle);
        for work in self.late.drain(..) {
            let (collected, wake) = (self.collected.0.clone(), self.wake.clone());
            guard::spawn("запуск", move || {
                // Цикла нет: собранное не нужно.
                let _ = collected.send(work(view.scale));
                wake();
            });
        }

        Ok(())
    }

    /// Кадр исполнителя - в окно.
    fn draw(&mut self) -> Result<(), Failure> {
        let (Some(surface), Some(cycle)) = (&mut self.surface, &mut self.cycle) else {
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
        buffer.fill(0);
        let size = (size.width as usize, size.height as usize);
        cycle.exec.raster(&mut buffer, size);
        buffer.present()?;

        Ok(())
    }

    /// Событие `handle` за границей паник: упавшее пропущено, череда - выход; ошибка окна -
    /// выход с ней.
    fn guarded(
        &mut self,
        event_loop: &ActiveEventLoop,
        handle: impl FnOnce(&mut Self) -> Result<(), Failure>,
    ) {
        match guard::catch(|| handle(self)) {
            Some(Ok(())) => {}
            Some(Err(error)) => {
                self.failed = Some(error);
                event_loop.exit();
            }
            None => match &mut self.cycle {
                Some(cycle) => cycle.exec.stumbled(),
                None => {
                    self.failed = Some(t(Text::InternalError).into());
                    event_loop.exit();
                }
            },
        }
    }

    /// Просьбы цикла перед сном - окну.
    fn rest(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(surface), Some(cycle)) = (&self.surface, &mut self.cycle) else {
            return;
        };
        let asks = cycle.rest();
        if asks.exit {
            return event_loop.exit();
        }
        // Заголовок - за корнем проекта; спросить его у окна нельзя: Wayland не отвечает.
        let root = cycle.exec.see::<Project>(&()).cloned().unwrap_or_default();
        if self.titled.as_ref() != Some(&root) {
            surface.window().set_title(&title(&root));
            self.titled = Some(root);
        }
        if let Some(cursor) = asks.cursor {
            surface.window().set_cursor(cursor);
        }
        for op in asks.window {
            ask(surface.window(), op);
        }
        if asks.redraw {
            surface.window().request_redraw();
        }
        let until = asks.until;
        event_loop.set_control_flow(until.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

impl<F: FnOnce(&mut Exec)> ApplicationHandler<()> for Desk<F> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.guarded(event_loop, |desk| desk.open(event_loop));
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, (): ()) {
        self.guarded(event_loop, |desk| {
            let Some(cycle) = &mut desk.cycle else {
                return Ok(());
            };
            cycle.news();
            while let Ok(then) = desk.collected.1.try_recv() {
                then(&mut cycle.exec);
            }

            Ok(())
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        self.guarded(event_loop, |desk| {
            let Some(cycle) = &mut desk.cycle else {
                return Ok(());
            };
            match event {
                WindowEvent::RedrawRequested => return desk.draw(),
                WindowEvent::KeyboardInput { event, .. } => {
                    if event.state == ElementState::Pressed {
                        cycle.key(&Pressed::new(&event, cycle.mods()));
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
        self.guarded(event_loop, |desk| {
            desk.rest(event_loop);

            Ok(())
        });
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.cycle.iter_mut().for_each(Cycle::end);
        self.edge.close();
        if !self.edge.clipboard().stop() {
            log!("поток буфера обмена не остановился: процесс завершается без него");
            log::flush();
            std::process::exit(self.failed.is_some().into());
        }
    }
}

/// Открывает окно проекта `root` и работает, пока его не закроют; `begin` - первое, что делает
/// исполнитель, `late` - что собирается в фоне. `state` - каталог состояния.
pub fn run(
    root: PathBuf,
    state: Option<PathBuf>,
    late: Vec<Late>,
    begin: impl FnOnce(&mut Exec),
) -> Result<(), Failure> {
    let event_loop = EventLoop::new()?;
    let proxy = event_loop.create_proxy();
    let wake: Wake = Arc::new(move || {
        // Цикла нет: будить некого.
        let _ = proxy.send_event(());
    });
    let mut desk = Desk {
        root,
        begin: Some(begin),
        edge: Arc::new(Edge::new(state, wake.clone())),
        wake,
        surface: None,
        cycle: None,
        late,
        collected: mpsc::channel(),
        failed: None,
        titled: None,
    };
    let ran = event_loop.run_app(&mut desk);
    if let Some(error) = desk.failed {
        return Err(error);
    }
    ran?;
    match desk.cycle.is_some_and(|cycle| cycle.exec.crashed()) {
        true => Err(t(Text::InternalError).into()),
        false => Ok(()),
    }
}
