//! Маршрутизация команд редактору: правка, прокрутка, переходы, перенос строк, раскладка, поле ввода.

use std::path::Path;

use pepe_core::Command;
use pepe_ui::keys::Mods;
use softbuffer::Surface;
use winit::{
    dpi::PhysicalPosition,
    event::{MouseScrollDelta, TouchPhase},
    keyboard::{KeyCode, PhysicalKey},
};

use crate::{
    app::{App, command, screen},
    editor::{
        commands::{ScrollAfter, slide},
        panes::msg::{PanesMsg, Pick},
        scroll::{WheelInput, wheel_of},
        texts::msg::{Aim, How, TextsMsg},
    },
    frame::derive::{self, layout, pane, rows, scale},
    keymap::pressed::Pressed,
    layout::msg::{LayoutMsg, Sizing},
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
        let Some(editor) = self.parts.texts.shown() else {
            return false;
        };
        let path = editor.buffer().path();

        !self.parts.chrome.setup_shown()
            && self.question().is_none()
            && !crate::chat::chats::is_script(path)
            && viewers::ViewKind::of(path).edits_text()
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
        let page = view.map(|view| view.0).or_else(|| {
            let window = self.surface.as_ref()?.window();
            Some(rows(&self.parts, window))
        });
        let page = page.unwrap_or(1);
        // Без окна (в тестах) команда применяется без следования области просмотра.
        let window = self.surface.as_ref().map(Surface::window);
        if self.parts.texts.shown().is_none() {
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
            let width = view.map_or(pane(&self.parts, window).width, |view| view.1);
            let scale = scale(&self.parts, window);
            (scale, width, page, self.painter.cell_width(scale))
        });
        let applied = command!(self.texts, |texts, fx| texts.run(command, follow, room, fx));
        let applied = applied.unwrap_or_default();
        if applied.changed || noticed {
            self.redraw();
        }
        if applied.edited {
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
        let Some((area, scale)) = derive::sheet(&self.parts, screen(&self.surface), tab) else {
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
    /// Действие пользователя старого пути ввода (переход, выбор вкладки): отложенное закрытие
    /// окна отменяется.
    pub(crate) fn acted(&mut self) {
        if self.parts.guard.acted() {
            self.redraw();
        }
    }

    /// Уход с показанного места пишется в историю: переходы предпросмотра поиска по проекту и
    /// шаги поиска в файле в неё не попадают (поиск в файле записывает место, с которого
    /// начался).
    pub(crate) fn records(&self) -> bool {
        !self.parts.prompt.grepping() && !self.parts.prompt.asking(&[PromptKind::Find])
    }

    /// Пользователь выбрал вкладку `pick` (Ctrl+Tab, Ctrl+1/2, щелчок): отложенное закрытие
    /// окна отменяется.
    pub(crate) fn pick_tab(&mut self, pick: Pick) {
        self.acted();
        let record = self.records();
        self.send(PanesMsg::Switch { pick, record });
    }

    /// Кнопки мыши "назад" и "вперёд", Alt+влево и Alt+вправо: возвращает к прошлому месту
    /// (`backward`) или к тому, с которого вернулись.
    pub(crate) fn go_back_or_forward(&mut self, backward: bool) {
        let here = self
            .parts
            .texts
            .shown()
            .map(|editor| (editor.buffer().path().to_owned(), editor.cursor()));
        let Some((path, cursor)) = self.parts.history.step(backward, here) else {
            return;
        };
        self.acted();
        let at = Some(Aim::center(cursor, false));
        self.send(TextsMsg::Open {
            path,
            at,
            how: How::quiet(),
        });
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
            (self.parts.texts).wraps(editor.buffer().path(), self.parts.config.settings().wrap);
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
            || self.parts.texts.shown().is_none()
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
            .wraps(&path, self.parts.config.settings().wrap);
        self.parts.texts.set_wrap(path, !on);
        self.parts.session.touch();
        self.redraw();
    }

    /// Переносятся ли строки показанной вкладки.
    pub(crate) fn shown_wraps(&self) -> bool {
        (self.parts.panes.shown())
            .is_some_and(|path| (self.parts.texts).wraps(path, self.parts.config.settings().wrap))
    }
}

impl App {
    /// Граница панели файлов, колонки авторов или предпросмотра идёт за указателем.
    pub(crate) fn pull_borders(&mut self, position: PhysicalPosition<f64>) {
        let Some(surface) = &self.surface else {
            return;
        };
        let left = layout(&self.parts, surface.window()).blame.left as f64;
        if self.parts.mouse.resizing() {
            self.send(LayoutMsg::Pull {
                sizing: Sizing::Panel,
                at: position.x,
            });
        }
        if self.parts.mouse.blame_sizing() {
            self.send(LayoutMsg::Pull {
                sizing: Sizing::Blame,
                at: position.x - left,
            });
        }
        if self.parts.mouse.sizing() {
            self.send(LayoutMsg::Pull {
                sizing: Sizing::Preview,
                at: position.x,
            });
        }
    }
}

impl App {
    /// Событие колеса или тачпада в строках при нынешнем масштабе.
    pub(crate) fn wheel(&self, delta: MouseScrollDelta, phase: TouchPhase) -> WheelInput {
        wheel_of(
            delta,
            phase,
            derive::line_px(&self.parts, screen(&self.surface)),
        )
    }
}

impl App {
    /// Символ открытой строки ввода (или поля поиска вкладки "Клавиши") в поле `id` у
    /// указателя: по месту поля в карте кадра, за краями поля - ближайший.
    pub(crate) fn field_point(&mut self, id: usize) -> Option<usize> {
        let spot = self.painter.field_spot(id)?;
        let scale = scale(&self.parts, screen(&self.surface)?);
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
