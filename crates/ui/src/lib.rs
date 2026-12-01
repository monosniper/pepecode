use std::{error::Error, num::NonZeroU32};

use softbuffer::{Context, Surface};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle},
    window::{Theme, Window, WindowId},
};

const BACKGROUND: u32 = 0x0f1216;

type Outcome = Result<(), Box<dyn Error>>;

#[derive(Default)]
struct App {
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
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
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return Ok(());
        };
        surface.resize(width, height)?;
        let mut frame = surface.buffer_mut()?;
        frame.fill(BACKGROUND);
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

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let result = self.open(event_loop);
        self.check(result, event_loop);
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

pub fn run() -> Outcome {
    let mut app = App::default();
    EventLoop::new()?.run_app(&mut app)?;

    app.error.map_or(Ok(()), Err)
}
