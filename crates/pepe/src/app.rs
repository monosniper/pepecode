use std::{error::Error, num::NonZeroU32, path::PathBuf, thread, time::Instant};

use pepe_core::{Buffer, Command, Editor};
use softbuffer::{Context, Surface};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, KeyEvent, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle},
    keyboard::{Key, NamedKey},
    window::{Theme, Window, WindowId},
};

use crate::{
    paint::{self, Painter},
    scroll::Scroller,
};

const WHEEL_LINES: f64 = 3.0;
/// Во сколько раз текст едет быстрее пальцев на тачпаде.
const TOUCHPAD_SPEED: f64 = 1.5;

type Outcome = Result<(), Box<dyn Error>>;
type Loaded = Result<Buffer, String>;

struct App {
    painter: Painter,
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
    editor: Option<Editor>,
    scroller: Scroller,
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
        if self.scroller.is_gliding() {
            let lines = self.scroller.step(Instant::now());
            // Доезд упёрся в край файла.
            if let Some(editor) = &mut self.editor
                && lines != 0.0
                && !editor.apply(Command::Scroll(lines))
            {
                self.scroller.stop();
            }
        }
        surface.resize(width, height)?;
        // Запрос кадра уходит композитору вместе с показом; после `buffer_mut` окно недоступно.
        surface.window().pre_present_notify();
        let mut frame = surface.buffer_mut()?;
        self.painter
            .paint(&mut frame, size.width as usize, scale, self.editor.as_ref());
        frame.present()?;
        if self.scroller.is_gliding() {
            surface.window().request_redraw();
        }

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
            WindowEvent::MouseWheel { delta, phase, .. } => {
                let (Some(surface), Some(editor)) = (&self.surface, &mut self.editor) else {
                    return;
                };
                let (window, now) = (surface.window(), Instant::now());
                match delta {
                    MouseScrollDelta::LineDelta(_, lines) if lines != 0.0 => {
                        self.scroller.push(-f64::from(lines) * WHEEL_LINES, now);
                        window.request_redraw();
                    }
                    MouseScrollDelta::LineDelta(..) => {}
                    MouseScrollDelta::PixelDelta(_) if phase == TouchPhase::Ended => {
                        self.scroller.release(now);
                        if self.scroller.is_gliding() {
                            window.request_redraw();
                        }
                    }
                    MouseScrollDelta::PixelDelta(pixels) => {
                        let lines = -pixels.y * TOUCHPAD_SPEED
                            / paint::line_height(window.scale_factor() as f32) as f64;
                        self.scroller.drag(lines, now);
                        if editor.apply(Command::Scroll(lines)) {
                            window.request_redraw();
                        }
                    }
                }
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
                let (Some(surface), Some(_)) = (&self.surface, &self.editor) else {
                    return;
                };
                let window = surface.window();
                let page = paint::page(
                    window.inner_size().height as usize,
                    window.scale_factor() as f32,
                ) as f64;
                self.scroller.push(
                    if key == NamedKey::PageDown {
                        page
                    } else {
                        -page
                    },
                    Instant::now(),
                );
                window.request_redraw();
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
        editor: None,
        scroller: Scroller::new(Instant::now()),
        error: None,
    };
    event_loop.run_app(&mut app)?;

    app.error.map_or(Ok(()), Err)
}
