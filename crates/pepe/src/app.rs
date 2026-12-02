use std::{
    error::Error,
    num::NonZeroU32,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use pepe_core::{Buffer, Command, Cursor, Editor, Motion};
use softbuffer::{Context, Surface};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalPosition,
    event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle},
    keyboard::{Key, ModifiersState, NamedKey},
    window::{CursorIcon, Theme, Window, WindowId},
};

use crate::{
    paint::{self, Painter},
    scroll::Scroller,
};

const WHEEL_LINES: f64 = 3.0;
/// Во сколько раз текст едет быстрее пальцев на тачпаде.
const TOUCHPAD_SPEED: f64 = 1.5;
/// Наибольший учитываемый интервал между кадрами автопрокрутки, в секундах.
const DRAG_STEP: f64 = 0.05;
/// Время, которое мигающий курсор виден и на которое затем скрыт.
const BLINK: Duration = Duration::from_millis(530);

type Outcome = Result<(), Box<dyn Error>>;
type Loaded = Result<Buffer, String>;

struct App {
    painter: Painter,
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
    editor: Option<Editor>,
    scroller: Scroller,
    pointer: PhysicalPosition<f64>,
    /// Левая кнопка мыши зажата после нажатия в тексте.
    dragging: bool,
    /// Время прошлого шага автопрокрутки при протяжке; `None`, пока она не идёт.
    dragged: Option<Instant>,
    modifiers: ModifiersState,
    focused: bool,
    /// Время последнего действия с курсором: от него отсчитывается мигание.
    blinked: Instant,
    /// Виден ли курсор по расчёту последнего кадра.
    caret: bool,
    error: Option<Box<dyn Error>>,
}

impl App {
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Outcome {
        let attributes = Window::default_attributes()
            .with_title("PepeCode")
            .with_theme(Some(Theme::Dark));
        let window = event_loop.create_window(attributes)?;
        window.set_cursor(CursorIcon::Text);
        let context = Context::new(event_loop.owned_display_handle())?;
        self.surface = Some(Surface::new(&context, window)?);

        Ok(())
    }

    fn draw(&mut self) -> Outcome {
        self.caret = caret(self.focused, self.blinked.elapsed());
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
        self.painter.paint(
            &mut frame,
            size.width as usize,
            scale,
            self.editor.as_ref(),
            self.caret,
        );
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
        self.blinked = Instant::now();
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

    /// Движение курсора с клавиатуры; с Shift тянет выделение.
    fn press(&mut self, motion: Motion) {
        let select = self.modifiers.shift_key();
        self.move_cursor(Command::Move { motion, select }, 0.0);
    }

    /// Страница вниз (`sign` 1) или вверх (-1): курсор и область просмотра вместе.
    fn turn_page(&mut self, sign: isize) {
        if let Some(surface) = &self.surface {
            let lines = sign * rows(surface.window()) as isize;
            let select = self.modifiers.shift_key();
            let motion = Motion::Lines(lines);
            self.move_cursor(Command::Move { motion, select }, lines as f64);
        }
    }

    /// Место в тексте под указателем мыши, стоящим на высоте `y`.
    fn pointed(&self, y: f64) -> Option<Cursor> {
        let window = self.surface.as_ref()?.window();

        self.painter.locate(
            self.pointer.x,
            y,
            window.inner_size().height as usize,
            window.scale_factor() as f32,
            self.editor.as_ref()?,
        )
    }

    /// Нажатие кнопки мыши: курсор под указатель, с Shift - с выделением.
    /// Возвращает, попало ли нажатие в текст.
    fn click(&mut self) -> bool {
        let Some(cursor) = self.pointed(self.pointer.y) else {
            return false;
        };
        let select = self.modifiers.shift_key();
        self.move_cursor(Command::Place { cursor, select }, 0.0);

        true
    }

    /// Протяжка: выделение тянется до указателя; указатель за краем текста считается стоящим
    /// на крайней целой строке. Область просмотра не двигается, это дело `drag_scroll`.
    fn drag(&mut self) {
        let (Some(surface), true) = (&self.surface, self.dragging) else {
            return;
        };
        let y = self
            .pointer
            .y
            .clamp(0.0, text_height(surface.window()) - 1.0);
        if let (Some(cursor), Some(editor)) = (self.pointed(y), &mut self.editor) {
            let select = true;
            if editor.apply(Command::Place { cursor, select }) {
                self.blinked = Instant::now();
                surface.window().request_redraw();
            }
        }
    }

    /// Скорость автопрокрутки в строках в секунду: не ноль, пока при протяжке указатель стоит
    /// за краем текста.
    fn drag_speed(&self) -> f64 {
        match &self.surface {
            Some(surface) if self.dragging => {
                let window = surface.window();
                let line_height = paint::line_height(window.scale_factor() as f32) as f64;

                drag_speed(self.pointer.y, text_height(window), line_height)
            }
            _ => 0.0,
        }
    }

    /// Шаг автопрокрутки: область просмотра едет в сторону указателя.
    /// Возвращает, нужен ли следующий кадр.
    fn drag_scroll(&mut self, now: Instant) -> bool {
        let speed = self.drag_speed();
        let (Some(editor), true) = (&mut self.editor, speed != 0.0) else {
            self.dragged = None;

            return false;
        };
        // Первый шаг только запоминает время: путь считается от него.
        let Some(before) = self.dragged.replace(now) else {
            return true;
        };
        let elapsed = (now - before).as_secs_f64().min(DRAG_STEP);

        editor.apply(Command::Scroll(speed * elapsed))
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

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(surface), Some(_)) = (&self.surface, &self.editor) else {
            return;
        };
        let elapsed = self.blinked.elapsed();
        if caret(self.focused, elapsed) != self.caret {
            surface.window().request_redraw();
        }
        event_loop.set_control_flow(if self.focused {
            // Пробуждение к следующей смене фазы мигания.
            let phases = elapsed.as_millis() / BLINK.as_millis() + 1;

            ControlFlow::WaitUntil(self.blinked + BLINK * phases as u32)
        } else {
            ControlFlow::Wait
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => {
                let scrolling = self.drag_scroll(Instant::now());
                let result = self.draw();
                self.check(result, event_loop);
                // После кадра: место под указателем ищется по нарисованным строкам.
                self.drag();
                if scrolling && let Some(surface) = &self.surface {
                    surface.window().request_redraw();
                }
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
            } => {
                let ctrl = self.modifiers.control_key();
                match key {
                    NamedKey::ArrowLeft if ctrl => self.press(Motion::WordLeft),
                    NamedKey::ArrowRight if ctrl => self.press(Motion::WordRight),
                    NamedKey::Home if ctrl => self.press(Motion::FileStart),
                    NamedKey::End if ctrl => self.press(Motion::FileEnd),
                    NamedKey::ArrowLeft => self.press(Motion::Left),
                    NamedKey::ArrowRight => self.press(Motion::Right),
                    NamedKey::ArrowUp => self.press(Motion::Lines(-1)),
                    NamedKey::ArrowDown => self.press(Motion::Lines(1)),
                    NamedKey::Home => self.press(Motion::LineStart),
                    NamedKey::End => self.press(Motion::LineEnd),
                    NamedKey::PageUp => self.turn_page(-1),
                    NamedKey::PageDown => self.turn_page(1),
                    _ => {}
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                self.blinked = Instant::now();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = position;
                self.drag();
                // С этого кадра начинается автопрокрутка, даже если выделение не изменилось.
                if self.drag_speed() != 0.0
                    && let Some(surface) = &self.surface
                {
                    surface.window().request_redraw();
                }
            }
            // Композитор может снять захват указателя, не прислав отпускание кнопки.
            WindowEvent::CursorLeft { .. } => self.dragging = false,
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => self.dragging = state == ElementState::Pressed && self.click(),
            _ => {}
        }
    }
}

/// Виден ли курсор спустя `elapsed` после последнего действия с ним:
/// в окне без фокуса он не мигает.
fn caret(focused: bool, elapsed: Duration) -> bool {
    !focused || (elapsed.as_millis() / BLINK.as_millis()).is_multiple_of(2)
}

/// Высота целых строк текста в окне, в пикселях.
fn text_height(window: &Window) -> f64 {
    (rows(window) * paint::line_height(window.scale_factor() as f32)) as f64
}

/// Скорость автопрокрутки в строках в секунду для указателя на высоте `y` при тексте высотой
/// `height`: ноль внутри текста, за краем растёт с расстоянием до него.
fn drag_speed(y: f64, height: f64, line_height: f64) -> f64 {
    let over = if y < 0.0 { y } else { (y - height).max(0.0) };
    if over == 0.0 {
        return 0.0;
    }

    (10.0 + over.abs() / line_height * 15.0)
        .min(300.0)
        .copysign(over)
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
        dragging: false,
        dragged: None,
        modifiers: ModifiersState::empty(),
        focused: false,
        blinked: Instant::now(),
        caret: true,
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
    fn drag_speed_grows_with_the_distance_beyond_the_text() {
        let speed = |y| drag_speed(y, 660.0, 22.0);

        assert_eq!(speed(0.0), 0.0);
        assert_eq!(speed(659.0), 0.0);
        assert_eq!(speed(660.0), 0.0);
        assert_eq!(speed(682.0), 25.0);
        assert_eq!(speed(-22.0), -25.0);
        assert_eq!(speed(-44.0), -40.0);
        assert_eq!(speed(1e6), 300.0);
    }

    #[test]
    fn caret_blinks_only_in_a_focused_window() {
        assert!(caret(true, Duration::ZERO));
        assert!(caret(true, BLINK - Duration::from_millis(1)));
        assert!(!caret(true, BLINK));
        assert!(caret(true, BLINK * 2));
        assert!(caret(false, BLINK));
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
