use std::{
    error::Error,
    num::NonZeroU32,
    path::PathBuf,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use pepe_core::{Buffer, Command, Cursor, Editor, Motion};
use softbuffer::{Context, Surface};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalPosition,
    event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy, OwnedDisplayHandle},
    keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey},
    raw_window_handle::{HasDisplayHandle, RawDisplayHandle},
    window::{CursorIcon, Theme, Window, WindowId},
};

use crate::{
    clipboard::Clipboard,
    paint::{self, Painter},
    save,
    scroll::Scroller,
};

const WHEEL_LINES: f64 = 3.0;
/// Во сколько раз текст едет быстрее пальцев на тачпаде.
const TOUCHPAD_SPEED: f64 = 1.5;
/// Наибольший учитываемый интервал между кадрами автопрокрутки, в секундах.
const DRAG_STEP: f64 = 0.05;
/// Время, которое мигающий курсор виден и на которое затем скрыт.
const BLINK: Duration = Duration::from_millis(530);
/// Наибольшее время между нажатиями двойного клика.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// Время после прокрутки, которое полоса прокрутки видна целиком, и время, за которое она гаснет.
const BAR_HOLD: Duration = Duration::from_secs(1);
const BAR_FADE: Duration = Duration::from_millis(200);
/// Текст, который вставляет клавиша Tab.
const INDENT: &str = "    ";
const UNSAVED: &str =
    "есть несохранённые правки: Ctrl+S - сохранить, закрыть ещё раз - выйти без сохранения";
const CLOSING: &str = "окно закроется, когда файл запишется";
const CLIPBOARD_BUSY: &str = "буфер обмена ждёт ответа на прошлую вставку";
const PASTE_DROPPED: &str = "вставка отменена: текст или курсор изменились, пока она шла";

type Outcome = Result<(), Box<dyn Error>>;
/// Состояние текста, курсор и выделение: место, в которое просили вставить текст.
type Place = (u64, Cursor, Option<(Cursor, Cursor)>);

/// Что делать с областью просмотра после команды.
enum Follow {
    /// Не трогать.
    Stay,
    /// Сразу сдвинуть так, чтобы курсор был виден.
    Reveal,
    /// Проехать доездом столько строк вместе с курсором.
    Glide(f64),
}

/// Что делать после запроса закрыть окно или конца записи файла.
#[derive(Debug, PartialEq)]
enum Next {
    Stay,
    /// Начать запись файла.
    Save,
    Exit,
}

/// Запись файла и закрытие окна: следит, чтобы правки не терялись молча.
#[derive(Default)]
struct Guard {
    /// Идёт запись файла.
    saving: bool,
    /// За время записи запрошено ещё одно сохранение.
    resave: bool,
    /// Окно закроется, как только завершится запись.
    quitting: bool,
    /// Показано предупреждение о несохранённых правках.
    warned: bool,
    /// Ошибка последней записи.
    failure: Option<String>,
}

impl Guard {
    /// Запрос сохранения: записи идут по одной, повторный запрос ждёт конца текущей.
    fn save(&mut self) -> Next {
        if std::mem::replace(&mut self.saving, true) {
            self.resave = true;

            Next::Stay
        } else {
            Next::Save
        }
    }

    /// Конец записи с ошибкой `failure`; `dirty` - остались ли несохранённые правки.
    fn saved(&mut self, failure: Option<String>, dirty: bool) -> Next {
        self.saving = false;
        if failure.is_some() {
            // После отказа записи закрытие снова начинается с предупреждения.
            (self.quitting, self.warned) = (false, false);
        }
        self.failure = failure;
        // Правок не осталось - предупреждать не о чем.
        self.warned &= dirty;
        if std::mem::take(&mut self.resave) {
            self.save()
        } else if std::mem::take(&mut self.quitting) {
            self.close(dirty)
        } else {
            Next::Stay
        }
    }

    /// Запрос закрыть окно: идущая запись дожидается, первое закрытие с правками только
    /// предупреждает.
    fn close(&mut self, dirty: bool) -> Next {
        if self.saving {
            self.quitting = true;
        } else if dirty && !self.warned {
            self.warned = true;
        } else {
            return Next::Exit;
        }

        Next::Stay
    }

    /// Действие пользователя: предупреждение гаснет, отложенное закрытие отменяется.
    /// Возвращает, изменилась ли строка статуса.
    fn acted(&mut self) -> bool {
        std::mem::take(&mut self.warned) | std::mem::take(&mut self.quitting)
    }

    /// Сообщение, которое занимает строку статуса целиком.
    fn notice(&self) -> Option<&'static str> {
        if self.quitting {
            Some(CLOSING)
        } else if self.warned {
            Some(UNSAVED)
        } else {
            None
        }
    }
}

/// Результат работы фонового потока.
pub enum Event {
    Loaded(Result<Buffer, String>),
    /// Ответ на запрос вставки: текст, `None`, если вставлять нечего, либо текст ошибки.
    Pasted(Result<Option<String>, String>),
    /// Состояние редактора, записанное на диск, либо текст ошибки.
    Saved(Result<u64, String>),
}

struct App {
    painter: Painter,
    /// Стоит раньше окна: поток буфера обмена останавливается до закрытия дисплея и при панике.
    clipboard: Option<Clipboard>,
    /// Место, куда запрошена вставка, пока на запрос нет ответа.
    pasting: Option<Place>,
    /// Сообщение о буфере обмена в строке статуса до следующего действия.
    notice: Option<String>,
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
    editor: Option<Editor>,
    scroller: Scroller,
    /// Доезд горизонтальной прокрутки колесом, в символах.
    sideways: Scroller,
    /// Верх области просмотра в прошлом кадре: по его смене замечается прокрутка.
    shown: f64,
    /// Время последней прокрутки или ухода указателя с полосы прокрутки; `None`, когда она погасла.
    scrolled: Option<Instant>,
    /// Указатель стоит на полосе прокрутки.
    hovered: bool,
    /// Ползунок взят мышью на столько пикселей ниже своего верха.
    grabbed: Option<f64>,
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
    /// Время и место прошлого нажатия кнопки мыши: по ним распознаётся двойной клик.
    clicked: Option<(Instant, Cursor)>,
    guard: Guard,
    /// Поток, пишущий файл.
    saver: Option<JoinHandle<()>>,
    proxy: EventLoopProxy<Event>,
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
        let RawDisplayHandle::Wayland(display) = event_loop.display_handle()?.as_raw() else {
            return Err("буфер обмена работает только под Wayland".into());
        };
        // SAFETY: соединение с дисплеем живёт до конца цикла событий. Поток буфера обмена
        // останавливается раньше, в `exiting`; если он не остановился, процесс завершается там же,
        // не закрывая дисплей. При панике то же делает `drop` поля `clipboard`, стоящего до окна.
        self.clipboard =
            Some(unsafe { Clipboard::new(display.display.as_ptr(), self.proxy.clone()) });

        Ok(())
    }

    fn draw(&mut self) -> Outcome {
        let now = Instant::now();
        self.caret = caret(self.focused, now - self.blinked);
        let status = self.status();
        if self.sideways.is_gliding() {
            let columns = self.sideways.step(now);
            // Доезд упёрся в край строк.
            if columns != 0.0 && !self.slide(columns) {
                self.sideways.stop();
            }
        }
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
            let lines = self.scroller.step(now);
            // Доезд упёрся в край файла.
            if let Some(editor) = &mut self.editor
                && lines != 0.0
                && !editor.apply(Command::Scroll(lines))
            {
                self.scroller.stop();
            }
        }
        let mut bar = 0;
        if let Some(editor) = &self.editor {
            if std::mem::replace(&mut self.shown, editor.top()) != editor.top() {
                self.scrolled = Some(now);
            }
            let held = self.hovered || self.grabbed.is_some();
            bar = bar_alpha(held, self.scrolled.map(|at| now - at));
            if bar == 0 {
                self.scrolled = None;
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
            &status,
        );
        if let Some(editor) = &self.editor
            && bar != 0
        {
            paint::bar(&mut frame, size.width as usize, scale, editor, bar);
        }
        frame.present()?;
        // Следующий кадр нужен доезду и гаснущей полосе прокрутки.
        if self.scroller.is_gliding() || self.sideways.is_gliding() || (1..255).contains(&bar) {
            surface.window().request_redraw();
        }

        Ok(())
    }

    /// Применяет команду и ведёт область просмотра за курсором. Начатое движение прерывается,
    /// предупреждение в строке статуса гаснет.
    fn act(&mut self, command: Command, follow: Follow) {
        let (Some(surface), Some(editor)) = (&self.surface, &mut self.editor) else {
            return;
        };
        let noticed = self.guard.acted() | self.notice.take().is_some();
        // Команда меняет текст под неподвижным указателем: протяжка, продолженная после неё,
        // выделила бы не то, что пользователь тянул.
        self.dragging = false;
        self.scroller.stop();
        self.sideways.stop();
        self.blinked = Instant::now();
        let changed = editor.apply(command);
        let shift = |glide| {
            follow_cursor(
                editor.cursor().line as f64,
                editor.top(),
                (editor.buffer().line_count() - 1) as f64,
                rows(surface.window()) as f64,
                glide,
            )
        };
        let scrolled = match follow {
            Follow::Stay => false,
            Follow::Reveal => {
                let shift = shift(0.0);

                editor.apply(Command::Scroll(shift))
            }
            Follow::Glide(lines) => {
                let shift = shift(lines);
                self.scroller.push(shift, Instant::now());

                shift != 0.0
            }
        };
        // По горизонтали область просмотра встаёт к курсору сразу.
        let slid = !matches!(follow, Follow::Stay) && {
            let window = surface.window();
            let scale = window.scale_factor() as f32;
            let columns =
                self.painter
                    .text_columns(window.inner_size().width as usize, scale, editor);
            let shift = reveal_column(paint::cursor_column(editor), editor.left(), columns);

            editor.apply(Command::Shift(shift))
        };
        if changed || scrolled || slid || noticed {
            surface.window().request_redraw();
        }
    }

    /// Сдвигает область просмотра по горизонтали на `columns` символов: не левее начала строк
    /// и не правее конца самой длинной видимой строки. Возвращает, сдвинулась ли она.
    fn slide(&mut self, columns: f64) -> bool {
        let (Some(surface), Some(editor)) = (&self.surface, &mut self.editor) else {
            return false;
        };
        let window = surface.window();
        let buffer = editor.buffer();
        let first = editor.top() as usize;
        let longest = (first..buffer.line_count())
            .take(rows(window) + 1)
            .map(|line| buffer.line_len(line))
            .max()
            .unwrap_or(0);
        let visible = self.painter.text_columns(
            window.inner_size().width as usize,
            window.scale_factor() as f32,
            editor,
        );
        let shift = slide(columns, editor.left(), longest as f64 + 1.0 - visible);

        editor.apply(Command::Shift(shift))
    }

    /// Стоит ли указатель на полосе прокрутки.
    fn over_bar(&self) -> bool {
        let (Some(surface), Some(editor)) = (&self.surface, &self.editor) else {
            return false;
        };
        let window = surface.window();
        let (size, scale) = (window.inner_size(), window.scale_factor() as f32);

        self.pointer.x >= paint::bar_left(size.width as usize, scale) as f64
            && (0.0..text_height(window)).contains(&self.pointer.y)
            && paint::thumb(size.height as usize, scale, editor).is_some()
    }

    /// Указатель встал на полосу прокрутки или сошёл с неё: она видна, пока он на ней.
    fn hover(&mut self, hovered: bool) {
        if std::mem::replace(&mut self.hovered, hovered) != hovered
            && let Some(surface) = &self.surface
        {
            let window = surface.window();
            window.set_cursor(if hovered {
                CursorIcon::Default
            } else {
                CursorIcon::Text
            });
            self.scrolled = Some(Instant::now());
            window.request_redraw();
        }
    }

    /// Нажатие на полосе прокрутки: ползунок берётся в месте нажатия, а нажатие мимо него
    /// ставит ползунок серединой под указатель.
    fn grab(&mut self) {
        let (Some(surface), Some(editor)) = (&self.surface, &self.editor) else {
            return;
        };
        let window = surface.window();
        let (height, scale) = (
            window.inner_size().height as usize,
            window.scale_factor() as f32,
        );
        if let Some((top, length)) = paint::thumb(height, scale, editor) {
            let grip = self.pointer.y - top;
            let grip = if (0.0..length).contains(&grip) {
                grip
            } else {
                length / 2.0
            };
            self.grabbed = Some(grip);
            self.scroller.stop();
            self.pull(grip);
        }
    }

    /// Ведёт за указателем ползунок, взятый на `grip` пикселей ниже своего верха.
    fn pull(&mut self, grip: f64) {
        let (Some(surface), Some(editor)) = (&self.surface, &mut self.editor) else {
            return;
        };
        let window = surface.window();
        let lines = paint::thumb_scroll(
            self.pointer.y - grip,
            window.inner_size().height as usize,
            window.scale_factor() as f32,
            editor,
        );
        if editor.apply(Command::Scroll(lines)) {
            window.request_redraw();
        }
    }

    /// Движение курсора с клавиатуры; с Shift тянет выделение.
    fn press(&mut self, motion: Motion) {
        let select = self.modifiers.shift_key();
        self.act(Command::Move { motion, select }, Follow::Reveal);
    }

    /// Страница вниз (`sign` 1) или вверх (-1): курсор и область просмотра вместе.
    fn turn_page(&mut self, sign: isize) {
        if let Some(surface) = &self.surface {
            let lines = sign * rows(surface.window()) as isize;
            let select = self.modifiers.shift_key();
            let motion = Motion::Lines(lines);
            self.act(
                Command::Move { motion, select },
                Follow::Glide(lines as f64),
            );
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

    /// Нажатие кнопки мыши: курсор под указатель, с Shift - с выделением; второе нажатие
    /// в то же место выделяет слово. Возвращает, начинается ли протяжка.
    fn click(&mut self) -> bool {
        let Some(cursor) = self.pointed(self.pointer.y) else {
            self.clicked = None;

            return false;
        };
        let now = Instant::now();
        let double = self
            .clicked
            .replace((now, cursor))
            .is_some_and(|(at, place)| is_double_click(now - at, place, cursor));
        let select = self.modifiers.shift_key();
        match (double, self.under_pointer()) {
            (true, Some(letter)) => self.act(Command::SelectWord(letter), Follow::Reveal),
            // Место клика уже на экране: подтягивание сдвинуло бы текст под указателем, и протяжка
            // тут же выделила бы соседний символ.
            _ => self.act(Command::Place { cursor, select }, Follow::Stay),
        }

        !double
    }

    /// Символ под указателем мыши.
    fn under_pointer(&self) -> Option<Cursor> {
        let window = self.surface.as_ref()?.window();

        self.painter.cell(
            self.pointer.x,
            self.pointer.y,
            window.inner_size().height as usize,
            window.scale_factor() as f32,
            self.editor.as_ref()?,
        )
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

    fn status(&self) -> String {
        match (self.guard.notice().or(self.notice.as_deref()), &self.editor) {
            (Some(notice), _) => format!(" {notice}"),
            (None, Some(editor)) => format!(
                " {}{} · {}:{} · строк: {}{}",
                editor.buffer().path().display(),
                if editor.is_dirty() {
                    " · не сохранён"
                } else {
                    ""
                },
                editor.cursor().line + 1,
                editor.cursor().column + 1,
                editor.buffer().line_count(),
                self.guard
                    .failure
                    .as_ref()
                    .map_or(String::new(), |failure| format!(" · {failure}")),
            ),
            (None, None) => String::new(),
        }
    }

    /// Выполняет решение `Guard`: пишет файл в фоновом потоке или закрывает окно.
    fn follow(&mut self, next: Next, event_loop: &ActiveEventLoop) {
        match (next, &self.editor) {
            (Next::Save, Some(editor)) => {
                let (snapshot, state) = (editor.snapshot(), editor.state());
                let proxy = self.proxy.clone();
                self.saver = Some(thread::spawn(move || {
                    let saved = save::write(&snapshot)
                        .map(|()| state)
                        .map_err(|error| format!("не удалось сохранить: {error}"));
                    // Ошибка отправки означает, что цикл событий уже завершён.
                    let _ = proxy.send_event(Event::Saved(saved));
                }));
            }
            (Next::Exit, _) => event_loop.exit(),
            _ => {}
        }
    }

    /// Ctrl+C, Ctrl+X и Ctrl+V.
    fn exchange(&mut self, letter: char) {
        let (Some(clipboard), Some(editor)) = (&self.clipboard, &self.editor) else {
            return;
        };
        match exchange(letter, self.pasting.is_some(), editor.selection().is_some()) {
            Exchange::Paste => {
                self.pasting = Some((editor.state(), editor.cursor(), editor.selection()));
                clipboard.paste();
            }
            Exchange::Copy { cut } => {
                if let Some(text) = editor.selected_text() {
                    clipboard.copy(text);
                }
                if cut {
                    self.act(Command::Delete(Motion::Left), Follow::Reveal);
                }
            }
            Exchange::Busy => self.say(CLIPBOARD_BUSY.into()),
            Exchange::Nothing => {}
        }
    }

    /// Ответ на запрос вставки. Текст вставляется, только если с момента запроса не изменились
    /// ни текст, ни курсор, ни выделение: иначе он лёг бы не туда, куда его просили.
    fn pasted(&mut self, pasted: Result<Option<String>, String>) {
        let asked = self.pasting.take();
        let now = self
            .editor
            .as_ref()
            .map(|editor| (editor.state(), editor.cursor(), editor.selection()));
        match pasted {
            Ok(Some(text)) if asked == now => self.act(Command::Insert(text), Follow::Reveal),
            Ok(Some(_)) => self.say(PASTE_DROPPED.into()),
            Ok(None) => {}
            Err(error) => self.say(format!("буфер обмена: {error}")),
        }
    }

    fn say(&mut self, notice: String) {
        self.notice = Some(notice);
        self.redraw();
    }

    fn redraw(&self) {
        if let Some(surface) = &self.surface {
            surface.window().request_redraw();
        }
    }

    fn is_dirty(&self) -> bool {
        self.editor.as_ref().is_some_and(Editor::is_dirty)
    }

    fn key(&mut self, event: KeyEvent, event_loop: &ActiveEventLoop) {
        self.clicked = None;
        let (ctrl, shift) = (self.modifiers.control_key(), self.modifiers.shift_key());
        if ctrl && let Some(letter) = shortcut(&event.logical_key, event.physical_key) {
            match letter {
                // Удержание клавиши не ставит запись в очередь повторно.
                's' if !event.repeat && self.editor.is_some() => {
                    let next = self.guard.save();
                    self.follow(next, event_loop);
                }
                'z' if shift => self.act(Command::Redo, Follow::Reveal),
                'z' => self.act(Command::Undo, Follow::Reveal),
                'y' => self.act(Command::Redo, Follow::Reveal),
                'a' => self.act(Command::SelectAll, Follow::Stay),
                'c' | 'x' | 'v' => self.exchange(letter),
                _ => {}
            }

            return;
        }
        match event.logical_key {
            Key::Named(NamedKey::ArrowLeft) if ctrl => self.press(Motion::WordLeft),
            Key::Named(NamedKey::ArrowRight) if ctrl => self.press(Motion::WordRight),
            Key::Named(NamedKey::Home) if ctrl => self.press(Motion::FileStart),
            Key::Named(NamedKey::End) if ctrl => self.press(Motion::FileEnd),
            Key::Named(NamedKey::ArrowLeft) => self.press(Motion::Left),
            Key::Named(NamedKey::ArrowRight) => self.press(Motion::Right),
            Key::Named(NamedKey::ArrowUp) => self.press(Motion::Lines(-1)),
            Key::Named(NamedKey::ArrowDown) => self.press(Motion::Lines(1)),
            Key::Named(NamedKey::Home) => self.press(Motion::LineStart),
            Key::Named(NamedKey::End) => self.press(Motion::LineEnd),
            Key::Named(NamedKey::PageUp) => self.turn_page(-1),
            Key::Named(NamedKey::PageDown) => self.turn_page(1),
            Key::Named(NamedKey::Enter) => self.act(Command::NewLine, Follow::Reveal),
            // Shift+Tab ничего не вставляет.
            Key::Named(NamedKey::Tab) if shift => {}
            Key::Named(NamedKey::Tab) => self.act(Command::Insert(INDENT.into()), Follow::Reveal),
            Key::Named(NamedKey::Backspace) => {
                let motion = if ctrl { Motion::WordLeft } else { Motion::Left };
                self.act(Command::Delete(motion), Follow::Reveal);
            }
            Key::Named(NamedKey::Delete) => {
                let motion = if ctrl {
                    Motion::WordRight
                } else {
                    Motion::Right
                };
                self.act(Command::Delete(motion), Follow::Reveal);
            }
            _ => {
                let modified = ctrl || self.modifiers.alt_key() || self.modifiers.super_key();
                if let Some(text) = event.text
                    && !modified
                    && !text.chars().any(char::is_control)
                {
                    self.act(Command::Type(text.as_str().into()), Follow::Reveal);
                }
            }
        }
    }

    fn check(&mut self, result: Outcome, event_loop: &ActiveEventLoop) {
        if let Err(error) = result {
            self.error.get_or_insert(error);
            event_loop.exit();
        }
    }
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let result = self.open(event_loop);
        self.check(result, event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        match event {
            Event::Loaded(Ok(buffer)) => self.editor = Some(Editor::new(buffer)),
            Event::Loaded(Err(message)) => return self.check(Err(message.into()), event_loop),
            Event::Pasted(pasted) => return self.pasted(pasted),
            Event::Saved(saved) => {
                let failure = saved.as_ref().err().cloned();
                if let (Ok(state), Some(editor)) = (saved, &mut self.editor) {
                    editor.apply(Command::Saved(state));
                }
                let next = self.guard.saved(failure, self.is_dirty());
                self.follow(next, event_loop);
            }
        }
        self.redraw();
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(saver) = self.saver.take() {
            let _ = saver.join();
        }
        if let Some(clipboard) = &mut self.clipboard
            && !clipboard.stop()
        {
            // Поток буфера обмена ещё работает с дисплеем: процесс завершается, не закрывая его.
            if let Some(error) = &self.error {
                eprintln!("pepe: {error}");
            }
            std::process::exit(self.error.is_some().into());
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(surface), Some(_)) = (&self.surface, &self.editor) else {
            return;
        };
        let now = Instant::now();
        let elapsed = now - self.blinked;
        // Время, с которого полоса прокрутки гаснет, если её не держит указатель.
        let fade = self
            .scrolled
            .filter(|_| !self.hovered && self.grabbed.is_none())
            .map(|at| at + BAR_HOLD);
        if caret(self.focused, elapsed) != self.caret || fade.is_some_and(|at| at <= now) {
            surface.window().request_redraw();
        }
        // Пробуждение к следующей смене фазы мигания и к началу угасания полосы прокрутки.
        // Наступившее время не ставится: если кадры не идут, цикл крутился бы без остановки.
        let phases = elapsed.as_millis() / BLINK.as_millis() + 1;
        let blink = self.focused.then(|| self.blinked + BLINK * phases as u32);
        let wake = blink.into_iter().chain(fade.filter(|&at| at > now)).min();
        event_loop.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                let next = self.guard.close(self.is_dirty());
                self.follow(next, event_loop);
                self.redraw();
            }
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
                let scale = window.scale_factor() as f32;
                let sideways = self.modifiers.shift_key();
                match delta {
                    // Колесо вбок двигает по горизонтали; с Shift туда же идёт и обычное колесо.
                    MouseScrollDelta::LineDelta(across, along) => {
                        let (across, along) = if sideways {
                            (across + along, 0.0)
                        } else {
                            (across, along)
                        };
                        if along != 0.0 {
                            self.scroller.push(-f64::from(along) * WHEEL_LINES, now);
                            window.request_redraw();
                        }
                        if across != 0.0 {
                            self.sideways.push(-f64::from(across) * WHEEL_LINES, now);
                            window.request_redraw();
                        }
                    }
                    MouseScrollDelta::PixelDelta(_) if phase == TouchPhase::Ended => {
                        self.scroller.release(now);
                        if self.scroller.is_gliding() {
                            window.request_redraw();
                        }
                    }
                    // Жест идёт по той оси, по которой пальцы сдвинулись дальше.
                    MouseScrollDelta::PixelDelta(pixels) if pixels.x.abs() > pixels.y.abs() => {
                        let cell = f64::from(self.painter.cell_width(scale));
                        self.sideways.stop();
                        if self.slide(-pixels.x * TOUCHPAD_SPEED / cell) {
                            self.redraw();
                        }
                    }
                    MouseScrollDelta::PixelDelta(pixels) => {
                        let lines = -pixels.y * TOUCHPAD_SPEED / paint::line_height(scale) as f64;
                        self.scroller.drag(lines, now);
                        if editor.apply(Command::Scroll(lines)) {
                            window.request_redraw();
                        }
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(event, event_loop);
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                self.blinked = Instant::now();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = position;
                if let Some(grip) = self.grabbed {
                    self.pull(grip);
                } else if !self.dragging {
                    self.hover(self.over_bar());
                }
                self.drag();
                // С этого кадра начинается автопрокрутка, даже если выделение не изменилось.
                if self.drag_speed() != 0.0
                    && let Some(surface) = &self.surface
                {
                    surface.window().request_redraw();
                }
            }
            // Композитор может снять захват указателя, не прислав отпускание кнопки.
            WindowEvent::CursorLeft { .. } => {
                (self.dragging, self.grabbed) = (false, None);
                self.hover(false);
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                let pressed = state == ElementState::Pressed;
                if pressed && self.hovered {
                    self.clicked = None;
                    self.grab();
                } else if self.grabbed.take().is_some() {
                    self.scrolled = Some(Instant::now());
                    self.hover(self.over_bar());
                } else {
                    self.dragging = pressed && self.click();
                }
            }
            _ => {}
        }
    }
}

/// Буква сочетания с Ctrl: латинская буква раскладки, а если клавиша даёт букву другого
/// алфавита - буква, стоящая на этой клавише в QWERTY.
fn shortcut(logical: &Key, physical: PhysicalKey) -> Option<char> {
    let Key::Character(text) = logical else {
        return None;
    };
    let mut letters = text.chars();
    match (letters.next()?, letters.next(), physical) {
        (letter, None, _) if letter.is_ascii_alphabetic() => Some(letter.to_ascii_lowercase()),
        (letter, None, PhysicalKey::Code(code)) if letter.is_alphabetic() => match code {
            KeyCode::KeyA => Some('a'),
            KeyCode::KeyC => Some('c'),
            KeyCode::KeyS => Some('s'),
            KeyCode::KeyV => Some('v'),
            KeyCode::KeyX => Some('x'),
            KeyCode::KeyY => Some('y'),
            KeyCode::KeyZ => Some('z'),
            _ => None,
        },
        _ => None,
    }
}

/// Сдвиг области просмотра шириной `columns` символов с левым краем `left`, после которого
/// символ в позиции `column` виден целиком.
fn reveal_column(column: f64, left: f64, columns: f64) -> f64 {
    if column < left {
        column - left
    } else if column + 1.0 > left + columns {
        column + 1.0 - columns - left
    } else {
        0.0
    }
}

/// Сдвиг области просмотра на `columns` символов от левого края `left` с остановкой на краях:
/// слева - начало строк, справа - `room`. Область, уже стоящая правее `room`, назад не дёргается.
fn slide(columns: f64, left: f64, room: f64) -> f64 {
    (left + columns).clamp(0.0, room.max(left)) - left
}

/// Что делать по Ctrl+C, Ctrl+X или Ctrl+V.
#[derive(Debug, PartialEq)]
enum Exchange {
    Paste,
    /// Скопировать выделение; `cut` - затем удалить его.
    Copy {
        cut: bool,
    },
    /// Сообщить, что буфер обмена занят.
    Busy,
    Nothing,
}

/// Пока на запрос вставки нет ответа (`busy`), поток буфера обмена занят: копирование встало бы
/// в очередь за ним, и вырезание удалило бы текст, не скопировав его.
fn exchange(letter: char, busy: bool, selected: bool) -> Exchange {
    match (letter, busy, selected) {
        ('v', false, _) => Exchange::Paste,
        ('v', true, _) | (_, true, true) => Exchange::Busy,
        (_, false, true) => Exchange::Copy { cut: letter == 'x' },
        (_, _, false) => Exchange::Nothing,
    }
}

/// Второе нажатие спустя `elapsed` после первого: в том же месте и достаточно скоро.
fn is_double_click(elapsed: Duration, first: Cursor, second: Cursor) -> bool {
    first == second && elapsed < DOUBLE_CLICK
}

/// Виден ли курсор спустя `elapsed` после последнего действия с ним:
/// в окне без фокуса он не мигает.
fn caret(focused: bool, elapsed: Duration) -> bool {
    !focused || (elapsed.as_millis() / BLINK.as_millis()).is_multiple_of(2)
}

/// Видимость полосы прокрутки от 0 до 255: полная, пока её держит указатель (`held`)
/// и `BAR_HOLD` после прокрутки, затем гаснет за `BAR_FADE`; `idle` - время с прокрутки.
fn bar_alpha(held: bool, idle: Option<Duration>) -> u32 {
    match idle {
        _ if held => 255,
        None => 0,
        Some(idle) => {
            let faded = idle.saturating_sub(BAR_HOLD).as_secs_f64() / BAR_FADE.as_secs_f64();

            (255.0 * (1.0 - faded.min(1.0))) as u32
        }
    }
}

/// Высота области текста в окне, в пикселях: всё, что выше строки статуса, включая неполную
/// нижнюю строку - по ней можно кликнуть, и автопрокрутка с неё не начинается.
fn text_height(window: &Window) -> f64 {
    paint::text_height(
        window.inner_size().height as usize,
        window.scale_factor() as f32,
    ) as f64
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
fn follow_cursor(line: f64, top: f64, last: f64, rows: f64, glide: f64) -> f64 {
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
    let event_loop = EventLoop::<Event>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let loader = proxy.clone();
    thread::spawn(move || {
        let loaded = Buffer::open(&path).map_err(|error| format!("{}: {error}", path.display()));
        // Ошибка отправки означает, что цикл событий уже завершён.
        let _ = loader.send_event(Event::Loaded(loaded));
    });
    let mut app = App {
        painter: Painter::new(),
        clipboard: None,
        pasting: None,
        notice: None,
        surface: None,
        editor: None,
        scroller: Scroller::new(Instant::now()),
        sideways: Scroller::new(Instant::now()),
        shown: 0.0,
        scrolled: None,
        hovered: false,
        grabbed: None,
        pointer: PhysicalPosition::default(),
        dragging: false,
        dragged: None,
        modifiers: ModifiersState::empty(),
        focused: false,
        blinked: Instant::now(),
        caret: true,
        clicked: None,
        guard: Guard::default(),
        saver: None,
        proxy,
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
        let reveal = |line, top| follow_cursor(line, top, 100.0, 20.0, 0.0);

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
    fn bar_is_shown_while_held_and_fades_after_the_scroll() {
        assert_eq!(bar_alpha(false, None), 0);
        assert_eq!(bar_alpha(true, None), 255);
        assert_eq!(bar_alpha(true, Some(BAR_HOLD * 9)), 255);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD)), 255);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD + BAR_FADE / 2)), 127);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD + BAR_FADE)), 0);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD * 9)), 0);
    }

    #[test]
    fn shortcut_follows_latin_layouts_and_falls_back_to_the_key_place() {
        let key = |text: &str| Key::Character(text.into());
        let code = PhysicalKey::Code;

        assert_eq!(shortcut(&key("s"), code(KeyCode::KeyS)), Some('s'));
        assert_eq!(shortcut(&key("Z"), code(KeyCode::KeyZ)), Some('z'));
        // AZERTY: буква Z стоит на месте W.
        assert_eq!(shortcut(&key("z"), code(KeyCode::KeyW)), Some('z'));
        // Русская раскладка: Ы на месте S.
        assert_eq!(shortcut(&key("ы"), code(KeyCode::KeyS)), Some('s'));
        assert_eq!(shortcut(&key("щ"), code(KeyCode::KeyO)), None);
        assert_eq!(shortcut(&key("м"), code(KeyCode::KeyV)), Some('v'));
        // Dvorak: на месте Z стоит точка с запятой.
        assert_eq!(shortcut(&key(";"), code(KeyCode::KeyZ)), None);
        assert_eq!(
            shortcut(&Key::Named(NamedKey::Enter), code(KeyCode::Enter)),
            None
        );
    }

    #[test]
    fn view_slides_only_as_far_as_the_longest_line_and_the_cursor_need() {
        assert_eq!(slide(5.0, 0.0, 100.0), 5.0);
        assert_eq!(slide(-5.0, 2.0, 100.0), -2.0);
        assert_eq!(slide(50.0, 80.0, 100.0), 20.0);
        // Строки короче окна: вправо некуда.
        assert_eq!(slide(5.0, 0.0, -30.0), 0.0);
        // Область уже правее конца строк (её привёл туда курсор): вправо нельзя, влево можно.
        assert_eq!(slide(5.0, 120.0, 100.0), 0.0);
        assert_eq!(slide(-5.0, 120.0, 100.0), -5.0);

        assert_eq!(reveal_column(3.0, 10.0, 80.0), -7.0);
        assert_eq!(reveal_column(10.0, 10.0, 80.0), 0.0);
        assert_eq!(reveal_column(89.0, 10.0, 80.0), 0.0);
        assert_eq!(reveal_column(90.0, 10.0, 80.0), 1.0);
        assert_eq!(reveal_column(0.0, 10.5, 80.0), -10.5);
    }

    #[test]
    fn busy_clipboard_neither_copies_nor_cuts() {
        assert_eq!(exchange('v', false, false), Exchange::Paste);
        assert_eq!(exchange('v', false, true), Exchange::Paste);
        assert_eq!(exchange('c', false, true), Exchange::Copy { cut: false });
        assert_eq!(exchange('x', false, true), Exchange::Copy { cut: true });
        assert_eq!(exchange('x', false, false), Exchange::Nothing);
        assert_eq!(exchange('x', true, true), Exchange::Busy);
        assert_eq!(exchange('c', true, true), Exchange::Busy);
        assert_eq!(exchange('v', true, false), Exchange::Busy);
        assert_eq!(exchange('c', true, false), Exchange::Nothing);
    }

    #[test]
    fn double_click_needs_the_same_place_and_a_short_pause() {
        let place = |column| Cursor { line: 3, column };

        assert!(is_double_click(
            Duration::from_millis(100),
            place(5),
            place(5)
        ));
        assert!(!is_double_click(
            Duration::from_millis(100),
            place(5),
            place(6)
        ));
        assert!(!is_double_click(DOUBLE_CLICK, place(5), place(5)));
    }

    fn failure() -> Option<String> {
        Some("отказ".into())
    }

    #[test]
    fn close_warns_once_about_unsaved_edits() {
        let mut guard = Guard::default();

        assert_eq!(guard.close(false), Next::Exit);
        assert_eq!(guard.close(true), Next::Stay);
        assert_eq!(guard.notice(), Some(UNSAVED));
        assert_eq!(guard.close(true), Next::Exit);
        // Действие между закрытиями возвращает предупреждение.
        let mut guard = Guard::default();
        guard.close(true);
        assert!(guard.acted());
        assert_eq!(guard.notice(), None);
        assert_eq!(guard.close(true), Next::Stay);
    }

    #[test]
    fn saves_run_one_at_a_time() {
        let mut guard = Guard::default();

        assert_eq!(guard.save(), Next::Save);
        assert_eq!(guard.save(), Next::Stay);
        assert_eq!(guard.save(), Next::Stay);
        assert_eq!(guard.saved(None, true), Next::Save);
        assert_eq!(guard.saved(None, false), Next::Stay);
        assert_eq!(guard.save(), Next::Save);
    }

    #[test]
    fn close_waits_for_a_running_save() {
        let mut guard = Guard::default();
        guard.save();

        assert_eq!(guard.close(true), Next::Stay);
        assert_eq!(guard.notice(), Some(CLOSING));
        assert_eq!(guard.close(true), Next::Stay);
        assert_eq!(guard.saved(None, false), Next::Exit);
        // Закрыть, сохранить по подсказке: после удачной записи предупреждение гаснет,
        // а во время ожидания закрытия показано именно ожидание.
        let mut guard = Guard::default();
        guard.close(true);
        guard.save();
        assert_eq!(guard.saved(None, false), Next::Stay);
        assert_eq!(guard.notice(), None);
        guard.close(true);
        guard.close(true);
        guard.save();
        guard.close(true);
        assert_eq!(guard.notice(), Some(CLOSING));
        // Правки, сделанные после снимка, не теряются: вместо выхода - предупреждение.
        let mut guard = Guard::default();
        guard.save();
        guard.close(true);
        assert_eq!(guard.saved(None, true), Next::Stay);
        assert_eq!(guard.notice(), Some(UNSAVED));
        // Повторный Ctrl+S перед закрытием: выход только после второй записи.
        let mut guard = Guard::default();
        guard.save();
        guard.save();
        guard.close(true);
        assert_eq!(guard.saved(None, true), Next::Save);
        assert_eq!(guard.saved(None, false), Next::Exit);
        // Действие пользователя отменяет отложенное закрытие.
        let mut guard = Guard::default();
        guard.save();
        guard.close(true);
        assert!(guard.acted());
        assert_eq!(guard.saved(None, false), Next::Stay);
    }

    #[test]
    fn failed_save_never_lets_the_window_close_silently() {
        // Закрыть, сохранить по подсказке, отказ записи: следующее закрытие предупреждает заново.
        let mut guard = Guard::default();
        guard.close(true);
        guard.save();
        assert_eq!(guard.saved(failure(), true), Next::Stay);
        assert_eq!(guard.close(true), Next::Stay);
        assert_eq!(guard.notice(), Some(UNSAVED));
        // Закрытие во время записи, отказ: окно остаётся, предупреждение впереди.
        let mut guard = Guard::default();
        guard.save();
        guard.close(true);
        assert_eq!(guard.saved(failure(), true), Next::Stay);
        assert_eq!(guard.notice(), None);
        assert_eq!(guard.failure, failure());
        assert_eq!(guard.close(true), Next::Stay);
        // Старая ошибка не заслоняет предупреждение и гаснет после удачной записи.
        assert_eq!(guard.notice(), Some(UNSAVED));
        guard.save();
        guard.saved(None, false);
        assert_eq!(guard.failure, None);
    }

    #[test]
    fn follow_keeps_the_line_in_place_when_a_page_turns() {
        // Курсор и область просмотра сдвинулись на страницу: докручивать нечего.
        assert_eq!(follow_cursor(35.0, 10.0, 100.0, 20.0, 20.0), 20.0);
        // Курсор был за окном: доезд приводит к нему.
        assert_eq!(follow_cursor(80.0, 10.0, 100.0, 20.0, 20.0), 51.0);
    }

    #[test]
    fn follow_stops_the_page_at_the_file_edges() {
        assert_eq!(follow_cursor(100.0, 95.0, 100.0, 20.0, 20.0), 5.0);
        assert_eq!(follow_cursor(0.0, 2.0, 100.0, 20.0, -20.0), -2.0);
        // Область просмотра в конце файла, курсор далеко выше: страница вниз приводит к курсору.
        assert_eq!(follow_cursor(55.0, 999.0, 999.0, 45.0, 45.0), -944.0);
        // Область просмотра в начале файла, курсор далеко ниже: страница вверх приводит к курсору.
        assert_eq!(follow_cursor(455.0, 10.0, 999.0, 45.0, -45.0), 401.0);
    }
}
