use std::{error::Error, num::NonZeroU32, path::PathBuf, thread, time::Instant};

use pepe_core::{Buffer, Command, Editor, Motion};
use softbuffer::{Context, Surface};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalPosition,
    event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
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
    pointer: PhysicalPosition<f64>,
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

    /// Двигает курсор и ведёт за ним область просмотра: `glide` строк доездом вместе с курсором,
    /// без доезда - сразу. Начатое движение прерывается.
    fn move_cursor(&mut self, command: Command, glide: f64) {
        let (Some(surface), Some(editor)) = (&self.surface, &mut self.editor) else {
            return;
        };
        self.scroller.stop();
        let moved = editor.apply(command);
        let shift = follow(
            editor.cursor().line as f64,
            editor.top(),
            (editor.buffer().line_count() - 1) as f64,
            rows(surface.window()) as f64,
            glide,
        );
        let scrolled = if glide == 0.0 {
            editor.apply(Command::Scroll(shift))
        } else {
            self.scroller.push(shift, Instant::now());

            shift != 0.0
        };
        if moved || scrolled {
            surface.window().request_redraw();
        }
    }

    /// Страница вниз (`sign` 1) или вверх (-1): курсор и область просмотра вместе.
    fn turn_page(&mut self, sign: isize) {
        if let Some(surface) = &self.surface {
            let lines = sign * rows(surface.window()) as isize;
            self.move_cursor(Command::Move(Motion::Lines(lines)), lines as f64);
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
                        logical_key: Key::Named(key),
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => match key {
                NamedKey::ArrowLeft => self.move_cursor(Command::Move(Motion::Left), 0.0),
                NamedKey::ArrowRight => self.move_cursor(Command::Move(Motion::Right), 0.0),
                NamedKey::ArrowUp => self.move_cursor(Command::Move(Motion::Lines(-1)), 0.0),
                NamedKey::ArrowDown => self.move_cursor(Command::Move(Motion::Lines(1)), 0.0),
                NamedKey::Home => self.move_cursor(Command::Move(Motion::LineStart), 0.0),
                NamedKey::End => self.move_cursor(Command::Move(Motion::LineEnd), 0.0),
                NamedKey::PageUp => self.turn_page(-1),
                NamedKey::PageDown => self.turn_page(1),
                _ => {}
            },
            WindowEvent::CursorMoved { position, .. } => self.pointer = position,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let (Some(surface), Some(editor)) = (&self.surface, &self.editor) else {
                    return;
                };
                let window = surface.window();
                if let Some(cursor) = self.painter.locate(
                    self.pointer.x,
                    self.pointer.y,
                    window.inner_size().height as usize,
                    window.scale_factor() as f32,
                    editor,
                ) {
                    self.move_cursor(Command::Place(cursor), 0.0);
                }
            }
            _ => {}
        }
    }
}

/// Число строк текста, целиком помещающихся в окно.
fn rows(window: &Window) -> usize {
    paint::page(
        window.inner_size().height as usize,
        window.scale_factor() as f32,
    )
}

/// Сдвиг области просмотра из `rows` строк с верхом `top`: на `glide` строк, но не дальше
/// границ файла (последняя строка - `last`), и ещё настолько, чтобы строка `line` была видна целиком.
fn follow(line: f64, top: f64, last: f64, rows: f64, glide: f64) -> f64 {
    let target = (top + glide).clamp(0.0, last);
    let reveal = if line < target {
        line - target
    } else if line + 1.0 > target + rows {
        line + 1.0 - rows - target
    } else {
        0.0
    };

    target + reveal - top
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
        pointer: PhysicalPosition::default(),
        error: None,
    };
    event_loop.run_app(&mut app)?;

    app.error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_scrolls_only_as_far_as_the_line_needs() {
        let reveal = |line, top| follow(line, top, 100.0, 20.0, 0.0);

        assert_eq!(reveal(5.0, 10.0), -5.0);
        assert_eq!(reveal(10.0, 10.0), 0.0);
        assert_eq!(reveal(29.0, 10.0), 0.0);
        assert_eq!(reveal(30.0, 10.0), 1.0);
        assert_eq!(reveal(10.0, 10.5), -0.5);
        assert_eq!(reveal(30.0, 10.5), 0.5);
    }

    #[test]
    fn follow_keeps_the_line_in_place_when_a_page_turns() {
        // Курсор и область просмотра сдвинулись на страницу: докручивать нечего.
        assert_eq!(follow(35.0, 10.0, 100.0, 20.0, 20.0), 20.0);
        // Курсор был за окном: доезд приводит к нему.
        assert_eq!(follow(80.0, 10.0, 100.0, 20.0, 20.0), 51.0);
    }

    #[test]
    fn follow_stops_the_page_at_the_file_edges() {
        assert_eq!(follow(100.0, 95.0, 100.0, 20.0, 20.0), 5.0);
        assert_eq!(follow(0.0, 2.0, 100.0, 20.0, -20.0), -2.0);
        // Область просмотра в конце файла, курсор далеко выше: страница вниз приводит к курсору.
        assert_eq!(follow(55.0, 999.0, 999.0, 45.0, 45.0), -944.0);
        // Область просмотра в начале файла, курсор далеко ниже: страница вверх приводит к курсору.
        assert_eq!(follow(455.0, 10.0, 999.0, 45.0, -45.0), 401.0);
    }
}
