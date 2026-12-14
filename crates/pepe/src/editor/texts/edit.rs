//! Команды текстам: команда тексту и отказ в ней, ведение области просмотра за курсором,
//! дописывание текста, снимки несохранённых правок.

use std::{path::Path, time::Instant};

use pepe_core::{Command, Cursor, Editor, Snapshot};

use crate::{
    app::{Cx, Fx, Place},
    chrome::notice::msg::NoticeMsg,
    editor::{
        commands::{drag_speed, follow_cursor, reveal},
        texts::Texts,
        texts::msg::{CaretCause, Edge, On, ScrollAfter, TextsMsg},
    },
    keymap::msg::Gesture,
    paint,
    text::{Text, t},
};

/// Область текста для ведения за курсором: масштаб, ширина в пикселях, строк на страницу,
/// ширина символа.
type Room = (f32, usize, usize, f32);

impl Texts {
    /// Команда `command` тексту `on`: отказ - текста нет или номер не нынешний (молча), область
    /// закрыта экраном настроек, правка текста, который не правится (у `At` - с причиной в
    /// строке статуса); иначе строка статуса гаснет, доезд стоит, команда идёт с областью
    /// показанного по `Cx` (у `Peek` - области предпросмотра), сменился курсор показанного -
    /// `Caret`.
    pub(crate) fn edit(
        &mut self,
        on: On,
        command: Command,
        scroll: ScrollAfter,
        cx: &mut Cx,
        fx: &mut Fx<Self>,
    ) {
        let cause = CaretCause::of(&command);
        self.commands(on, vec![(command, scroll)], cause, cx, fx);
    }

    /// Нажатие указателя `clicks`-е подряд в место `at` текста `place` (C27 шаг 29): Alt -
    /// курсор добавлен или убран, второе - слово, третье - строка, иначе курсор (Shift - с
    /// выделением); место нажатия уже на экране - область стоит, кроме слова. Шаг протяжки
    /// (`DragTo`, C27 шаги 31, 32): конец выделения - в место `at`; указатель за краем (`edge`) -
    /// сначала прокрутка в его сторону.
    pub(crate) fn press(&mut self, press: TextsMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        let put = |cursor, select| (Command::Place { cursor, select }, ScrollAfter::Stay);
        let (place, commands) = match press {
            TextsMsg::DragTo { place, at, edge } => {
                if let Some(edge) = edge.filter(|_| place == Place::Pane(false)) {
                    self.edge(edge, cx, fx);
                }
                (place, vec![put(at, true)])
            }
            TextsMsg::Press {
                place,
                at,
                clicks,
                mods,
            } => {
                let commands = match clicks {
                    1 if Gesture::AddCaret.held(mods) => {
                        vec![(Command::ToggleCaret(at), ScrollAfter::Stay)]
                    }
                    1 => vec![put(at, Gesture::Extend.held(mods))],
                    2 => vec![(Command::SelectWord(at), ScrollAfter::Reveal)],
                    _ => {
                        let shown = self.shown.as_deref().and_then(|path| self.get(path));
                        let Some(end) = shown.map(|editor| editor.buffer().line_len(at.line))
                        else {
                            return;
                        };
                        let line = at.line;
                        vec![
                            put(Cursor { line, column: 0 }, false),
                            put(Cursor { line, column: end }, true),
                        ]
                    }
                };
                (place, commands)
            }
            _ => return,
        };
        let on = match place {
            Place::Peek => On::Peek,
            Place::Pane(false) => On::Shown,
            Place::Pane(true) => return,
        };
        self.commands(on, commands, CaretCause::Pointer, cx, fx);
    }

    /// Протяжка у края: показанный текст едет к указателю вниз и вбок со скоростью по расстоянию
    /// до края текста (левый край - за номерами строк, правый - начало полосы прокрутки).
    fn edge(&mut self, edge: Edge, cx: &mut Cx, fx: &mut Fx<Self>) {
        let (pane, scale) = (cx.geometry.pane.0, cx.geometry.scale as f32);
        let cell = cx.measure.cell_width(scale);
        let Some(path) = self.shown.clone() else {
            return;
        };
        let Some(editor) = self.get(&path) else {
            return;
        };
        let width = (pane.right() - pane.left) as usize;
        let numbers =
            width as f64 - paint::text_columns(width, scale, cell, editor) * f64::from(cell);
        let line = paint::line_height(scale) as f64;
        let (x, y) = edge.at;
        let down = drag_speed(y, 0.0, pane.height as f64, line) * edge.seconds;
        let bar = paint::bar_left(width, scale) as f64;
        let right = drag_speed(x, numbers, bar, f64::from(cell)) * edge.seconds;
        if down != 0.0
            && self.run(
                Some(&path),
                Command::Scroll(down),
                ScrollAfter::Stay,
                None,
                fx,
            )
        {
            fx.redraw();
        }
        if right != 0.0 {
            self.slide(&path, right, cx, fx);
        }
    }

    /// Команды `commands` тексту `on` с причиной смены курсора `cause` (см. `edit`).
    fn commands(
        &mut self,
        on: On,
        commands: Vec<(Command, ScrollAfter)>,
        cause: CaretCause,
        cx: &mut Cx,
        fx: &mut Fx<Self>,
    ) {
        let (path, room) = match on {
            On::Shown => (self.shown.clone(), None),
            On::Peek => {
                let scale = cx.geometry.scale as f32;
                let (page, width) = cx.measure.peek_area();
                let room =
                    (page > 0).then(|| (scale, width as usize, page, cx.measure.cell_width(scale)));
                (self.shown.clone(), room)
            }
            On::At { path, revision } => {
                let now = self.get(&path).map(|editor| editor.buffer().revision());
                ((now == Some(revision)).then_some(path), None)
            }
        };
        let Some(path) = path.filter(|path| self.get(path).is_some()) else {
            return;
        };
        let changes = commands.iter().any(|(command, _)| command.changes_text());
        let refusal = match () {
            _ if self.covered => Some(Text::EditInSettings),
            _ if changes && !self.edits(&path) => Some(Text::EditNotEditable),
            _ => None,
        };
        if let Some(refusal) = refusal {
            if changes {
                fx.to(NoticeMsg::Show(t(refusal).into()));
            }
            return;
        }
        fx.to(NoticeMsg::Clear);
        self.stop_scrolling();
        let shown = self.shown.as_ref() == Some(&path);
        let room = room.or_else(|| shown.then(|| self.room(cx)).flatten());
        let mut changed = false;
        for (command, scroll) in commands {
            changed |= self.run(Some(&path), command, scroll, room, fx);
        }
        if changed {
            fx.redraw();
        }
        if shown {
            self.tell_caret(cause, cx, fx);
        }
    }

    /// Область показанного текста по `Cx`; окна нет (тесты без окна) - `None`, вид не следует.
    fn room(&self, cx: &mut Cx) -> Option<Room> {
        let (scale, pane) = (cx.geometry.scale as f32, cx.geometry.pane.0);
        let page = crate::paint::page(pane.height, scale);
        let width = (pane.right() - pane.left) as usize;

        (cx.screen.width > 0).then(|| (scale, width, page, cx.measure.cell_width(scale)))
    }

    /// Команда `command` тексту `path` (`None` - показанному); область просмотра ведётся за
    /// курсором по `follow` в области `room` (`None` - вид не следует); сменился текст -
    /// `Edited`. `true` - что-то изменилось, нужен кадр.
    pub(crate) fn run(
        &mut self,
        path: Option<&Path>,
        command: Command,
        follow: ScrollAfter,
        room: Option<Room>,
        fx: &mut Fx<Self>,
    ) -> bool {
        let Some(path) = path.map(Path::to_owned).or_else(|| self.shown.clone()) else {
            return false;
        };
        let Some(editor) = self.get_mut(&path) else {
            return false;
        };
        let before = editor.state();
        let changed = editor.apply(command);
        let edited = editor.state() != before;
        let page = room.map_or(1, |(_, _, page, _)| page);
        let shift = |editor: &Editor, glide| {
            follow_cursor(
                editor.row_at(editor.cursor()) as f64,
                editor.top(),
                (editor.rows() - 1) as f64,
                page as f64,
                glide,
            )
        };
        let mut glide = None;
        let scrolled = match (follow, room) {
            (ScrollAfter::Stay, _) | (_, None) => false,
            (ScrollAfter::Reveal, Some(_)) => editor.apply(Command::Scroll(shift(editor, 0.0))),
            (ScrollAfter::Glide(lines), Some(_)) => {
                let shift = shift(editor, lines);
                glide = Some(shift);

                shift != 0.0
            }
        };
        // По горизонтали область просмотра встаёт к курсору сразу.
        let slid = match room {
            Some((scale, width, _, cell)) if !matches!(follow, ScrollAfter::Stay) => {
                let columns = paint::text_columns(width, scale, cell, editor);
                let column = paint::cursor_column(editor);
                let shift = reveal(column, column + 1.0, editor.left(), columns);

                editor.apply(Command::Shift(shift))
            }
            _ => false,
        };
        if let Some(shift) = glide {
            self.glide_by(shift, Instant::now());
        }
        if edited {
            self.announce(&[path], fx);
        }

        changed || scrolled || slid
    }

    /// Текст `text` дописывается в конец текста `path`: у показанного вид, в котором был виден
    /// конец, идёт за текстом; курсор и выделение - на местах; `Edited`, видимые строки
    /// сменились - `Caret`.
    pub(super) fn append(&mut self, path: &Path, text: String, cx: &mut Cx, fx: &mut Fx<Self>) {
        let shown = self.shown.as_deref() == Some(path);
        let page = (self.room(cx).filter(|_| shown)).map(|(_, _, page, _)| page as f64);
        let Some(editor) = self.get_mut(path) else {
            return;
        };
        let (last, top) = ((editor.rows() - 1) as f64, editor.top());
        editor.apply(Command::Append(text));
        if let Some(page) = page
            && last < top + page
        {
            let grown = (editor.rows() - 1) as f64;
            editor.apply(Command::Scroll((grown + 1.0 - page - top).max(0.0)));
        }
        self.announce(&[path.to_owned()], fx);
        if shown {
            self.tell_caret(CaretCause::Scroll, cx, fx);
            fx.redraw();
        }
    }

    /// Снимки текстов с несохранёнными правками, которые выбирает `chosen`.
    pub(crate) fn dirty_snapshots(
        &mut self,
        chosen: impl Fn(&Editor) -> bool,
    ) -> Vec<(Snapshot, u64)> {
        (self.list.iter_mut())
            .filter(|editor| editor.is_dirty() && chosen(editor))
            .map(|editor| (editor.snapshot(), editor.state()))
            .collect()
    }
}
