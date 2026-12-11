//! Маршрутизация команд редактору: правка, прокрутка, переходы, перенос строк, раскладка, поле ввода.

use std::path::{Path, PathBuf};

use pepe_core::{Command, Cursor};
use pepe_ui::keys::Mods;
use softbuffer::Surface;
use winit::{
    dpi::PhysicalPosition,
    event::{MouseScrollDelta, TouchPhase},
    keyboard::{KeyCode, PhysicalKey},
};

use crate::{
    app::App,
    editor::{
        commands::{ScrollAfter, slide},
        jump::{JumpOptions, JumpTarget, landing_top},
        layout::{
            BLAME_MAX, BLAME_MIN, PANEL_MIN, Screen, layout, other_layout, pane, rows, scale,
        },
        scroll::{WheelInput, wheel_of},
    },
    keymap::pressed::Pressed,
    paint,
    paint::Target,
    search::prompt::PromptKind,
    viewers,
};

impl App {
    /// `apply` там, где итог не нужен: движения курсора и клавиши правки, отказ которых молчит.
    pub(crate) fn apply_silently(&mut self, command: Command, follow: ScrollAfter) {
        let _ = self.apply(command, follow);
    }

    /// Правится ли текст показанной вкладки: есть вкладка текста (не стенограмма чата), нет
    /// экрана настроек и вопроса о файле - ответ на него о нынешнем тексте.
    pub(crate) fn editable(&self) -> bool {
        let Some(editor) = self.parts.texts.at(self.parts.panes.shown()) else {
            return false;
        };
        let path = editor.buffer().path();

        !self.parts.chrome.setup_shown()
            && self.question().is_none()
            && !crate::chat::chats::is_script(path)
            && viewers::ViewKind::of(path).edits_text()
    }

    /// Строк на страницу: в предпросмотре поиска по проекту - его высота, иначе - редактора.
    pub(crate) fn page_rows(&mut self) -> Option<usize> {
        let view = self.peek_view();
        self.page_rows_in(view)
    }

    /// Строк на страницу при уже найденной области предпросмотра `view`.
    pub(crate) fn page_rows_in(&self, view: Option<(usize, usize)>) -> Option<usize> {
        view.map(|view| view.0).or_else(|| {
            let window = self.surface.as_ref()?.window();
            Some(rows(window, self.split))
        })
    }

    /// Применяет команду к показанной вкладке и ведёт область просмотра за курсором. Начатое
    /// движение прерывается, предупреждение в строке статуса гаснет. Возвращает, изменился
    /// ли текст.
    #[must_use]
    pub(crate) fn apply(&mut self, command: Command, follow: ScrollAfter) -> bool {
        // Под модалкой настроек текст не правится и не движется.
        if self.parts.chrome.setup_shown() || (command.changes_text() && !self.editable()) {
            return false;
        }
        // В предпросмотре поиска по проекту курсор следует за областью предпросмотра.
        let view = self.peek_view();
        let page = self.page_rows_in(view).unwrap_or(1);
        // Без окна (в тестах) команда применяется без следования области просмотра.
        let window = self.surface.as_ref().map(Surface::window);
        if self.parts.texts.at(self.parts.panes.shown()).is_none() {
            return false;
        }
        let noticed = self.parts.guard.acted() | self.parts.notice.clear();
        self.parts.guard.clear_closing();
        // Команда меняет текст под неподвижным указателем: протяжка, продолженная после неё,
        // выделила бы не то, что пользователь тянул.
        self.parts.mouse.stop_dragging();
        self.parts.texts.stop_scrolling();
        self.parts.blink.restart();
        let room = window.map(|window| {
            let width = view.map_or(pane(window, self.split).width, |view| view.1);
            (scale(window, self.split), width, page)
        });
        let applied = self.parts.texts.run(
            self.parts.panes.shown(),
            command,
            follow,
            room,
            &mut self.painter,
        );
        if let Some(window) = window
            && (applied.changed || noticed)
        {
            window.request_redraw();
        }
        if applied.edited {
            self.text_changed(self.parts.panes.active());
            self.find_edited();
        }
        if applied.edited || applied.moved {
            self.signature_moved();
        }

        applied.edited
    }

    /// Сдвигает область просмотра вкладки `tab` по горизонтали на `columns` символов: не левее
    /// начала строк и не правее конца самой длинной строки файла. Возвращает, сдвинулась ли она.
    pub(crate) fn slide(&mut self, tab: usize, columns: f64) -> bool {
        let Some((area, scale)) = self.sheet(tab) else {
            return false;
        };
        let Some(editor) = self.parts.texts.at(self.parts.panes.get(tab)) else {
            return false;
        };
        let longest = editor.buffer().longest_line();
        let visible = self.painter.text_columns(area.width, scale, editor);
        let shift = slide(columns, editor.left(), longest as f64 - visible);

        self.parts
            .texts
            .apply(self.parts.panes.get(tab), Command::Shift(shift))
    }
}

impl App {
    /// Показывает файл `path`, а в нём ставит курсор на место `place`.
    pub(crate) fn go(&mut self, path: PathBuf, place: Option<Cursor>) {
        self.go_to(path, place, JumpOptions::default());
    }

    /// Показывает файл `path` с курсором на месте `place` из ответа языкового сервера.
    pub(crate) fn go_served(&mut self, path: PathBuf, place: Cursor) {
        let how = JumpOptions {
            utf16: true,
            ..JumpOptions::default()
        };
        self.go_to(path, Some(place), how);
    }

    /// Открыть файл и перейти к месту - единственная точка: история, место курсора, соседняя
    /// панель, клавиши редактору. Недоделанный прежний переход (файл ещё читается) забывается.
    pub(crate) fn go_to(&mut self, path: PathBuf, place: Option<Cursor>, how: JumpOptions) {
        if !how.skip_history {
            self.trace();
        }
        self.parts.history.aim(place.map(|cursor| JumpTarget {
            path: path.clone(),
            cursor,
            utf16: how.utf16,
        }));
        self.parts.panes.ask_aside(how.aside.then(|| path.clone()));
        self.focus(false);
        match self.parts.panes.index_of(&path) {
            Some(index) => {
                let index = self.aside_open(index);
                match how.skip_history {
                    true => self.show_tab(index),
                    false => self.switch_tab(index),
                }
                self.place_caret_at_target();
            }
            None => {
                if how.skip_history {
                    self.parts.history.skip(path.clone());
                }
                self.load(path, None);
            }
        }
    }

    /// Ставит курсор на место, ради которого открывали показанный файл.
    pub(crate) fn place_caret_at_target(&mut self) {
        let Some(editor) = self.parts.texts.at(self.parts.panes.shown()) else {
            return;
        };
        let shown = editor.buffer().path();
        let Some(landing) = self.parts.history.take_target(shown) else {
            return;
        };
        let cursor = match landing.utf16 {
            true => crate::lsp::cursor(editor.buffer(), landing.cursor.line, landing.cursor.column),
            false => landing.cursor,
        };
        self.put(cursor, None, true);
    }

    /// Переход к месту показанного файла (отметка ошибки, F7, крошки, поиск в файле): уход
    /// записывается в историю, курсор встаёт на `start`, а с `end` - выделяет до него. С
    /// `center` строка места встаёт в середину экрана, без него - только если её не видно.
    pub(crate) fn reach(&mut self, start: Cursor, end: Option<Cursor>, center: bool) {
        self.trace();
        self.put(start, end, center);
    }

    pub(crate) fn put(&mut self, start: Cursor, end: Option<Cursor>, center: bool) {
        let place = |cursor, select| Command::Place { cursor, select };
        match end {
            Some(end) => {
                self.apply_silently(place(start, false), ScrollAfter::Stay);
                self.apply_silently(place(end, true), ScrollAfter::Reveal);
            }
            None => self.apply_silently(place(start, false), ScrollAfter::Reveal),
        }
        let active = self.parts.panes.active();
        if let (Some(surface), Some(editor)) = (
            &self.surface,
            self.parts.texts.at(self.parts.panes.get(active)),
        ) {
            let page = crate::editor::layout::rows(surface.window(), self.split);
            let row = editor.row_at(editor.cursor());
            if let Some(top) = landing_top(row, editor.rows(), page, editor.top(), center) {
                let shift = top - editor.top();
                self.parts
                    .texts
                    .apply(self.parts.panes.get(active), Command::Scroll(shift));
                self.redraw();
            }
        }
    }

    /// Запоминает показанное место, чтобы к нему можно было вернуться.
    pub(crate) fn trace(&mut self) {
        // Переходы предпросмотра поиска по проекту и шаги поиска в файле в историю не
        // попадают: поиск в файле записывает место, с которого начался.
        if self.parts.prompt.grepping() || self.parts.prompt.asking(&[PromptKind::Find]) {
            return;
        }
        if let Some(editor) = self.parts.texts.at(self.parts.panes.shown()) {
            let place = (editor.buffer().path().to_owned(), editor.cursor());
            self.parts.history.record(place);
        }
    }

    /// Кнопки мыши "назад" и "вперёд", Alt+влево и Alt+вправо: возвращает к прошлому месту
    /// (`backward`) или к тому, с которого вернулись.
    pub(crate) fn go_back_or_forward(&mut self, backward: bool) {
        let here = self
            .parts
            .texts
            .at(self.parts.panes.shown())
            .map(|editor| (editor.buffer().path().to_owned(), editor.cursor()));
        let Some((path, cursor)) = self.parts.history.step(backward, here) else {
            return;
        };
        let how = JumpOptions {
            skip_history: true,
            ..JumpOptions::default()
        };
        self.go_to(path, Some(cursor), how);
    }
}

impl App {
    /// Перед кадром: строки вкладки `index` переносятся по ширине области `width`, если перенос
    /// у неё включён, иначе не переносятся.
    pub(crate) fn lay_wrap(&mut self, index: usize, width: usize, scale: f32) {
        let Some(editor) = self.parts.texts.at(self.parts.panes.get(index)) else {
            return;
        };
        let on =
            (self.parts.texts).wraps(editor.buffer().path(), self.parts.chrome.settings().wrap);
        // Ячейка справа остаётся курсору в конце ряда.
        let columns = match on {
            true => (self.painter.text_columns(width, scale, editor) as usize - 1).max(1),
            false => 0,
        };
        if editor.wrap_width() != columns {
            self.parts
                .texts
                .apply(self.parts.panes.get(index), Command::Wrap(columns));
        }
    }

    /// Alt+Z по месту клавиши; `true` - клавиша взята.
    pub(crate) fn wrap_key(&mut self, pressed: &Pressed) -> bool {
        let alt = pressed.mods.has(Mods::ALT)
            && !pressed.mods.has(Mods::CTRL)
            && !pressed.mods.has(Mods::SHIFT);
        if !alt
            || pressed.physical != PhysicalKey::Code(KeyCode::KeyZ)
            || self.parts.texts.at(self.parts.panes.shown()).is_none()
        {
            return false;
        }
        self.toggle_wrap();

        true
    }

    /// Перенос строк показанной вкладки включается или выключается; помнится в сеансе.
    pub(crate) fn toggle_wrap(&mut self) {
        let Some(path) = self.parts.panes.shown().map(Path::to_owned) else {
            return;
        };
        let on = self
            .parts
            .texts
            .wraps(&path, self.parts.chrome.settings().wrap);
        self.parts.texts.set_wrap(path, !on);
        self.parts.session.touch();
        self.redraw();
    }

    /// Переносятся ли строки показанной вкладки.
    pub(crate) fn shown_wraps(&self) -> bool {
        (self.parts.panes.shown())
            .is_some_and(|path| (self.parts.texts).wraps(path, self.parts.chrome.settings().wrap))
    }
}

impl App {
    /// Граница панели файлов, колонки авторов или предпросмотра идёт за указателем.
    pub(crate) fn pull_borders(&mut self, position: PhysicalPosition<f64>) {
        let Some(surface) = &self.surface else {
            return;
        };
        let window = surface.window();
        if self.parts.mouse.resizing() {
            let scale = scale(window, self.split);
            let half = window.inner_size().width as f32 / scale / 2.0;
            let width = paint::panel_width(position.x, scale);
            self.split.panel = width.min(half).max(PANEL_MIN);
            window.request_redraw();
        }
        if self.parts.mouse.blame_sizing() {
            let scale = f64::from(scale(window, self.split));
            let left = layout(window, self.split).blame.left as f64;
            let width = (((position.x - left) / scale) as f32).clamp(BLAME_MIN, BLAME_MAX);
            (self.split.blame_width, self.split.blame) = (width, width);
            window.request_redraw();
        }
        // Граница предпросмотра Markdown идёт за указателем: от 15 до 85% места.
        if self.parts.mouse.sizing() {
            let layout = layout(window, self.split);
            let (left, right) = (
                layout.pane.left as f64,
                (layout.preview.left + layout.preview.width) as f64,
            );
            let share = ((right - position.x) / (right - left).max(1.0)) as f32;
            self.split.share = share.clamp(0.15, 0.85);
            window.request_redraw();
        }
    }

    /// Область редактора и масштаб при нынешнем размере окна; `None` - окна ещё нет.
    pub(crate) fn pane_frame(&self) -> Option<(paint::Area, f32)> {
        self.sheet(self.parts.panes.active())
    }

    /// Область редактора панели, в которой показана вкладка `tab`, и масштаб; `None` - окна
    /// нет или вкладка не показана.
    pub(crate) fn sheet(&self, tab: usize) -> Option<(paint::Area, f32)> {
        let window = self.screen()?;
        let area = match tab == self.parts.panes.active() {
            true => pane(window, self.split),
            false if self.parts.panes.sides().shown_other() == Some(tab) => {
                other_layout(window, self.split)?.pane
            }
            false => return None,
        };

        Some((area, scale(window, self.split)))
    }
}

impl App {
    /// Окно кадра; `None` - окна ещё нет.
    pub(crate) fn screen(&self) -> Option<Screen> {
        let screen = self.surface.as_ref().map(|surface| surface.window().into());
        #[cfg(test)]
        let screen = (screen.or(self.split.screen)).or_else(crate::app::harness::layout_screen);

        screen
    }
}

impl App {
    /// Событие колеса или тачпада в строках при нынешнем масштабе.
    pub(crate) fn wheel(&self, delta: MouseScrollDelta, phase: TouchPhase) -> WheelInput {
        wheel_of(delta, phase, self.line_px())
    }
}

impl App {
    /// Символ открытой строки ввода (или поля поиска вкладки "Клавиши") в поле `id` у
    /// указателя: по месту поля в карте кадра, за краями поля - ближайший.
    pub(crate) fn field_point(&mut self, id: usize) -> Option<usize> {
        let spot = self.painter.field_spot(id)?;
        let scale = self.pane_frame()?.1;
        let field = (self.parts.chrome.keys_field())
            .or_else(|| Some(self.parts.prompt.line()?.field(id)))?;
        let input = field.input();
        let point = (self.parts.mouse.window().x, self.parts.mouse.window().y);

        self.painter.field_hit(scale, spot, input, point)
    }

    /// Нажатие в поле ввода: курсор под указатель (с Shift - выделение до него), второе
    /// нажатие подряд выделяет слово, третье - всё. `true` - нажатие досталось полю.
    pub(crate) fn input_click(&mut self) -> bool {
        let Target::Field(id) = self.parts.mouse.hovered_target() else {
            return false;
        };
        let Some(at) = self.field_point(id) else {
            return false;
        };
        let count = self.parts.mouse.input_press(id, at);
        let extend = self.parts.mouse.modifiers().shift_key();
        if !self.parts.chrome.keys_field_press(at, count, extend) {
            self.parts.prompt.press_field(id, at, count, extend);
        }
        // Клавиши - у поля, а не у текста редактора или предпросмотра.
        self.parts.search.unfocus_peek();
        self.find_keys(false);
        self.redraw();

        true
    }

    /// Указатель двинулся при зажатой кнопке в поле ввода: выделение тянется за ним.
    pub(crate) fn input_pull(&mut self) {
        let Some(id) = self.parts.mouse.input_drag() else {
            return;
        };
        if let Some(at) = self.field_point(id)
            && (self.parts.chrome.keys_field_pull(at) || self.parts.prompt.pull_field(id, at))
        {
            self.redraw();
        }
    }
}
