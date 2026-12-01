use std::{error::Error, num::NonZeroU32, path::PathBuf, thread};

use pepe_core::Buffer;
use softbuffer::{Context, Surface};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle},
    window::{Theme, Window, WindowId},
};

use crate::paint::Painter;

type Outcome = Result<(), Box<dyn Error>>;
type Loaded = Result<Buffer, String>;

struct App {
    painter: Painter,
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
    buffer: Option<Buffer>,
    error: Option<Box<dyn Error>>,
}

impl App {
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Outcome {
        let attributes = Window::default_attributes()
            .with_title("PepeCode")
            .with_theme(Some(Theme::Dark));
        let window = event_loop.create_window(attributes)?;
        let context = Context::new(event_loop.owned_display_handle())?;
        self.surface = Some(Surface::new(&context, window)?);

        Ok(())
    }

    fn draw(&mut self) -> Outcome {
        let Some(surface) = &mut self.surface else {
            return Ok(());
        };
        let size = surface.window().inner_size();
        let scale = surface.window().scale_factor() as f32;
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return Ok(());
        };
        surface.resize(width, height)?;
        let mut frame = surface.buffer_mut()?;
        self.painter
            .paint(&mut frame, size.width as usize, scale, self.buffer.as_ref());
        frame.present()?;

        Ok(())
    }

    fn check(&mut self, result: Outcome, event_loop: &ActiveEventLoop) {
        if let Err(error) = result {
            self.error.get_or_insert(error);
            event_loop.exit();
        }
    }
}

impl ApplicationHandler<Loaded> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let result = self.open(event_loop);
        self.check(result, event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, loaded: Loaded) {
        match loaded {
            Ok(buffer) => {
                self.buffer = Some(buffer);
                if let Some(surface) = &self.surface {
                    surface.window().request_redraw();
                }
            }
            Err(message) => self.check(Err(message.into()), event_loop),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => {
                let result = self.draw();
                self.check(result, event_loop);
            }
            _ => {}
        }
    }
}

pub fn run(path: PathBuf) -> Outcome {
    let event_loop = EventLoop::<Loaded>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    thread::spawn(move || {
        let loaded = Buffer::open(&path).map_err(|error| format!("{}: {error}", path.display()));
        // Ошибка отправки означает, что цикл событий уже завершён.
        let _ = proxy.send_event(loaded);
    });
    let mut app = App {
        painter: Painter::new(),
        surface: None,
        buffer: None,
        error: None,
    };
    event_loop.run_app(&mut app)?;

    app.error.map_or(Ok(()), Err)
}
