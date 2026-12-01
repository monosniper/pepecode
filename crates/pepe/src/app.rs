use std::{error::Error, num::NonZeroU32, path::PathBuf, thread};

use pepe_core::{Buffer, Command, Editor};
use softbuffer::{Context, Surface};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, KeyEvent, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle},
    keyboard::{Key, NamedKey},
    window::{Theme, Window, WindowId},
};

use crate::paint::{self, Painter};

const WHEEL_LINES: f64 = 3.0;

type Outcome = Result<(), Box<dyn Error>>;
type Loaded = Result<Buffer, String>;

struct App {
    painter: Painter,
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
    editor: Option<Editor>,
    /// Дробный остаток прокрутки в строках.
    wheel: f64,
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
        // Запрос кадра уходит композитору вместе с показом; после `buffer_mut` окно недоступно.
        surface.window().pre_present_notify();
        let mut frame = surface.buffer_mut()?;
        self.painter
            .paint(&mut frame, size.width as usize, scale, self.editor.as_ref());
        frame.present()?;

        Ok(())
    }

    fn scale(&self) -> f32 {
        self.surface
            .as_ref()
            .map_or(1.0, |surface| surface.window().scale_factor() as f32)
    }

    fn command(&mut self, command: Command) {
        if let (Some(editor), Some(surface)) = (&mut self.editor, &self.surface)
            && editor.apply(command)
        {
            surface.window().request_redraw();
        }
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
                self.editor = Some(Editor::new(buffer));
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
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, lines) => f64::from(lines) * WHEEL_LINES,
                    MouseScrollDelta::PixelDelta(pixels) => {
                        pixels.y / paint::line_height(self.scale()) as f64
                    }
                };
                let lines = whole_lines(&mut self.wheel, -lines);
                self.command(Command::Scroll(lines));
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key: Key::Named(key @ (NamedKey::PageDown | NamedKey::PageUp)),
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => {
                let Some(window) = self.surface.as_ref().map(Surface::window) else {
                    return;
                };
                let page = paint::page(
                    window.inner_size().height as usize,
                    window.scale_factor() as f32,
                ) as isize;
                self.command(Command::Scroll(if key == NamedKey::PageDown {
                    page
                } else {
                    -page
                }));
            }
            _ => {}
        }
    }
}

/// Добавляет прокрутку к остатку `rest` и забирает из него целые строки.
fn whole_lines(rest: &mut f64, lines: f64) -> isize {
    *rest += lines;
    let whole = rest.trunc();
    *rest -= whole;

    whole as isize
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
        editor: None,
        wheel: 0.0,
        error: None,
    };
    event_loop.run_app(&mut app)?;

    app.error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_lines_keeps_the_fraction_between_events() {
        let mut rest = 0.0;

        assert_eq!(whole_lines(&mut rest, 0.4), 0);
        assert_eq!(whole_lines(&mut rest, 0.4), 0);
        assert_eq!(whole_lines(&mut rest, 0.4), 1);
        assert_eq!(whole_lines(&mut rest, -1.5), -1);
        assert_eq!(whole_lines(&mut rest, -3.0), -3);
        assert_eq!(whole_lines(&mut rest, 0.2), 0);
        assert!((rest - -0.1).abs() < 1e-9);
    }
}
