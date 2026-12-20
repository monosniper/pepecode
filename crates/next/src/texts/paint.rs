//! Рисование текста: ряды с фонами, подсветкой и подсказками, курсоры, колонки слева, докблоки,
//! подпись строки.

use std::sync::Arc;

use pepe_core::{Cursor, Editor, Inlay};
use pepe_ui::{
    draw::{
        Area, Display, Face, Icon, Item, Size, TextDecorations, Tint,
        code::{
            CURSOR_WIDTH, FILL_ACTIVE, FILL_SELECTED, FOLD, GIT, INLAY_MARGIN, INLAY_PAD, MARK,
            NOTE_MIN, NUMBER_PAD, PLATE_PAD, TEXT_PAD, folded_more, folded_span, note_left, within,
        },
        doc,
    },
    semantic,
};

use super::{grid::Sheet, view::Row};
use crate::{
    exec::input::Source,
    widget::{
        bar::{self, Mark},
        scroll::Bar,
    },
};

/// Область текста, из которой рисуют.
pub(super) struct Pane<'a> {
    pub(super) sheet: Sheet<'a>,
    /// Ряды, уже разложенные видом `Viewport` для этой области; `None` - раскладка здесь.
    pub(super) rows: Option<&'a [Row]>,
    pub(super) decor: &'a TextDecorations,
    /// Курсоры видны.
    pub(super) caret: bool,
    /// Видимость полосы прокрутки; `None` - у текста нет ни полосы, ни отметок.
    pub(super) bar: Option<u32>,
    /// Знак или плашка под указателем.
    pub(super) hot: Option<Source>,
}

impl Pane<'_> {
    /// Весь текст в область `area` списка `out`.
    pub(super) fn paint(&self, area: Area, out: &mut Display) {
        out.part(area, |out| {
            let width = area.width as f32;
            out.fill(
                (0.0, width),
                0,
                area.height,
                self.sheet.look.theme.background,
            );
            let laid;
            let rows = match self.rows {
                Some(rows) => rows,
                None => {
                    laid = self.sheet.rows(area.height);
                    &laid[..]
                }
            };
            let (first, last) = (rows.first(), rows.last());
            let seen = first.map_or(0, |row| row.line)..=last.map_or(0, |row| row.line);
            // Выделения, задевающие видимые строки: начало и конец.
            let selected = (self.sheet.editor.carets())
                .map(|(cursor, anchor)| (cursor.min(anchor), cursor.max(anchor)))
                .filter(|(from, to)| from != to)
                .filter(|(from, to)| from.line <= *seen.end() && to.line >= *seen.start());
            let selected: Vec<(Cursor, Cursor)> = selected.collect();
            for row in rows {
                if self.doc(row.line).is_none() {
                    self.row(row, &selected, width, out);
                }
                self.margin(row, out);
            }
            for row in rows.iter().filter(|row| row.piece == 0) {
                self.docs(row, area, out);
            }
            for row in rows {
                self.note(row, area.width, out);
            }
            if let Some(alpha) = self.bar {
                self.bar((area.width, area.height), alpha, out);
            }
        });
    }

    /// Полоса прокрутки, отметки строки курсора и замечаний; ошибки - поверх предупреждений.
    fn bar(&self, size: (usize, usize), alpha: u32, out: &mut Display) {
        let (look, editor) = (self.sheet.look, self.editor());
        let bar = Bar {
            height: size.1,
            line: self.sheet.grid.line,
            scale: look.scale.ui,
            rows: editor.rows(),
        };
        if let Some(thumb) = bar.thumb(self.sheet.top).filter(|_| alpha > 0) {
            bar::paint(out, look, size, thumb, alpha);
        }
        let mut mark = |line, mark| {
            bar::mark(out, look, size, (editor.row_of(line), editor.rows()), mark);
        };
        mark(editor.cursor().line, Mark::Caret);
        for error in [false, true] {
            for start in self
                .decor
                .starts
                .iter()
                .filter(|start| start.error == error)
            {
                mark(start.line, Mark::Problem { error });
            }
        }
    }

    fn editor(&self) -> &Editor {
        self.sheet.editor
    }

    /// Граница символа `column` ряда от левого края области.
    fn stop(&self, row: &Row, column: usize) -> f32 {
        self.sheet.grid.gutter + row.lead - self.sheet.grid.shift + row.stop(column)
    }

    /// Докблок, который рисуется оформленным на месте строки `line`.
    fn doc(&self, line: usize) -> Option<&pepe_ui::draw::DocBlock> {
        let docs = &self.decor.docs;
        let at = docs.binary_search_by_key(&line, |block| block.head).ok()?;

        self.editor().is_tall(line).then(|| &docs[at])
    }

    /// Ряд без колонок слева: фоны, текст, подчёркивания, подсказки, хвост свёрнутого, курсоры.
    fn row(&self, row: &Row, selected: &[(Cursor, Cursor)], width: f32, out: &mut Display) {
        let (look, grid) = (self.sheet.look, self.sheet.grid);
        let theme = &look.theme;
        let more = folded_more(self.editor(), row.line).filter(|_| row.last);
        self.backgrounds(row, more.as_deref(), width, out);
        self.selections(row, selected, out);
        let left = grid.gutter + row.lead - grid.shift + row.before;
        out.code(&row.laid, (left, row.top), theme.text, self.tint(row));
        self.underlines(row, out);
        for inlay in within(self.editor(), row.line, row.from, row.to) {
            self.inlay(row, inlay, out);
        }
        if let Some(more) = more.filter(|_| self.ends(row)) {
            let line = self.sheet.fonts.lay(Face::Code, &more, look.scale);
            let left = self.stop(row, usize::MAX) + grid.cell;
            out.text(&line, (left, row.top), theme.dim);
        }
        if !self.caret {
            return;
        }
        // У ряда, за которым идёт продолжение, курсор в его конце стоит уже в следующем.
        let shown = row.from..row.from + row.laid.stops().len() - usize::from(!row.last);
        let here = self.editor().carets().map(|(cursor, _)| cursor);
        for cursor in here.filter(|at| at.line == row.line && shown.contains(&at.column)) {
            let left = self.stop(row, cursor.column);
            let thick = (CURSOR_WIDTH * look.scale.ui).round().max(1.0);
            out.fill((left, left + thick), row.top, grid.line, theme.cursor);
        }
    }

    /// Разложен ли в ряду конец строки.
    fn ends(&self, row: &Row) -> bool {
        row.last && self.editor().buffer().line_len(row.line) <= row.to
    }

    /// Фоны под текстом: строка курсора, изменённая строка, плашка свёрнутого с подписью `more`,
    /// найденное, слово-ссылка.
    fn backgrounds(&self, row: &Row, more: Option<&str>, width: f32, out: &mut Display) {
        let (look, grid) = (self.sheet.look, self.sheet.grid);
        let (theme, ui) = (&look.theme, look.scale.ui);
        let (top, height) = (row.top, grid.line);
        if row.line == self.editor().cursor().line {
            out.fill((0.0, width), top, height, theme.current);
        }
        if self.decor.changed.binary_search(&row.line).is_ok() {
            out.fill((grid.gutter, width), top, height, theme.changed);
        }
        if let Some(more) = more {
            let edges = self.sheet.plate(row, more);
            let fill = match self.hot == Some(Source::Plate(row.line)) {
                true => FILL_ACTIVE,
                false => FILL_SELECTED,
            };
            let inset = look.scale.size(1.0);
            let place = (top + inset as i32, height - 2 * inset);
            out.round(edges, place, PLATE_PAD * ui, look.on_text(fill));
        }
        let marks = &self.decor.marks;
        let first = marks.partition_point(|mark| mark.0 < row.line);
        for &(_, from, to) in marks[first..].iter().take_while(|mark| mark.0 == row.line) {
            let edges = (self.stop(row, from), self.stop(row, to));
            out.fill(edges, top, height, theme.found);
        }
        if let Some((_, from, to)) = self.decor.link.filter(|link| link.0 == row.line) {
            let thick = ui.ceil() as usize;
            let under = top + height as i32 - 2 * thick as i32;
            let edges = (self.stop(row, from), self.stop(row, to));
            out.fill(edges, top, height, theme.shown);
            out.fill(edges, under, thick, theme.text);
        }
    }

    /// Выделения ряда: отступ продолжения не выделяется, выделенный перевод строки показан ещё
    /// одной ячейкой.
    fn selections(&self, row: &Row, selected: &[(Cursor, Cursor)], out: &mut Display) {
        let grid = self.sheet.grid;
        let (start, end) = (row.from, if row.last { usize::MAX } else { row.to });
        for &(from, to) in selected {
            if !(from.line..=to.line).contains(&row.line) {
                continue;
            }
            let low = if from.line == row.line {
                from.column
            } else {
                0
            };
            let high = if to.line == row.line {
                to.column
            } else {
                usize::MAX
            };
            if low >= end || high <= start {
                continue;
            }
            let left = match low > start || row.piece > 0 {
                true => self.stop(row, low),
                false => grid.gutter,
            };
            let right = match (high, row.last) {
                (usize::MAX, true) => self.stop(row, usize::MAX) + grid.cell,
                (high, _) => self.stop(row, high),
            };
            let color = self.sheet.look.theme.selection;
            out.fill((left, right), row.top, grid.line, color);
        }
    }

    /// Цвета ряда: участки грамматики с токенами сервера поверх.
    fn tint(&self, row: &Row) -> Option<Tint> {
        let spans = self.decor.tints.as_ref()?.get(row.line)?;
        let buffer = self.editor().buffer();
        let base = match row.from {
            0 => 0,
            from => buffer.line_byte(row.line, from),
        };
        let run = self.decor.tokens.as_deref();
        let run = run.map_or(&[][..], |tokens| semantic::on_line(tokens, row.line));
        let spans = match run {
            [] => Arc::clone(spans),
            run => {
                let column = buffer.line_utf16(row.line, row.from);

                semantic::overlay(spans, run, row.laid.text(), base as u32, column).into()
            }
        };

        Some(Tint { spans, base })
    }

    /// Волны замечаний под строкой; конец за пределом строки - до её конца.
    fn underlines(&self, row: &Row, out: &mut Display) {
        let (theme, grid) = (&self.sheet.look.theme, self.sheet.grid);
        let problems = &self.decor.problems;
        let first = problems.partition_point(|problem| problem.0 < row.line);
        let here = problems[first..].iter().take_while(|it| it.0 == row.line);
        // Ряд задевает место: у ряда, за которым идёт продолжение, его конец - уже следующий ряд.
        let whole = row.piece == 0 && row.last;
        let meets = |from: usize, to: usize| whole || to > row.from && (from < row.to || row.last);
        for &(_, from, to, error) in here.filter(|it| meets(it.1, it.2)) {
            let left = self.stop(row, from);
            let right = self.stop(row, to).min(self.stop(row, usize::MAX));
            out.push(Item::Wave {
                edges: (left, right.max(left + grid.cell)),
                bottom: row.top + grid.line as i32,
                color: if error { theme.error } else { theme.warning },
            });
        }
    }

    /// Плашка подсказки в коде: занимает всё своё место, кроме зазоров, подпись - посередине.
    fn inlay(&self, row: &Row, inlay: &Inlay, out: &mut Display) {
        let (look, grid) = (self.sheet.look, self.sheet.grid);
        let (scale, ui) = (look.scale, look.scale.ui);
        let line = self.sheet.fonts.lay(Face::Inlay, &inlay.label, scale);
        let right = self.stop(row, inlay.at.column);
        let room = inlay.cells() as f32 * grid.cell;
        let pad = INLAY_PAD * ui;
        let width = (room - 2.0 * (INLAY_MARGIN * ui)).max(line.width() + 2.0 * pad);
        let width = width.min(room);
        let left = (right - room + (room - width) / 2.0).round();
        let inset = scale.size(2.0);
        let place = (row.top + inset as i32, grid.line - 2 * inset);
        out.round(
            (left, left + width),
            place,
            pad,
            look.on_text(FILL_SELECTED),
        );
        let text = left + ((width - line.width()) / 2.0).max(0.0);
        let top = scale.centered(Face::Inlay, row.top, grid.line);
        out.text(&line, (text, top), look.theme.dim);
    }

    /// Колонки номеров и знаков поверх уехавшего под них: номер (у строки курсора - цветом
    /// `accent`, слева черта), знак реализаций, знак свёртки. У рядов продолжения их нет.
    fn margin(&self, row: &Row, out: &mut Display) {
        let (look, grid, line) = (self.sheet.look, self.sheet.grid, row.line);
        let (theme, scale, ui) = (&look.theme, look.scale, look.scale.ui);
        let current = line == self.editor().cursor().line;
        let (fill, color) = match current {
            true => (theme.current, theme.accent),
            false => (theme.background, theme.dim),
        };
        out.fill((0.0, grid.gutter), row.top, grid.line, fill);
        if current {
            let thick = scale.size(2.0) as f32;
            out.fill((0.0, thick), row.top, grid.line, theme.accent);
        }
        if row.piece > 0 {
            return;
        }
        let column = self.signs();
        let number = (self.sheet.fonts).lay(Face::Code, &(line + 1).to_string(), scale);
        let left = column - NUMBER_PAD * ui - number.width();
        out.text(&number, (left, row.top), color);
        let lit = [Source::Fold(line), Source::Sign(line)]
            .map(Some)
            .contains(&self.hot);
        // Знак под указателем - на подложке, цветом текста.
        let mut sign = |icon, size: Size, left: f32, room: f32, mut color| {
            if lit {
                let edges = (left, left + room * ui);
                out.round(edges, (row.top, grid.line), 4.0 * ui, theme.active);
                color = theme.text;
            }
            let left = left + (room * ui - scale.icon(size)) / 2.0;
            out.icon(
                icon,
                size,
                (left, scale.icon_top(size, row.top, grid.line)),
                color,
            );
        };
        let contracts = &self.decor.contracts;
        let contract = contracts.binary_search_by_key(&line, |mark| mark.line);
        match (self.decor.method_sign(line), contract) {
            (Some(method), _) => {
                let icon = if method.up {
                    Icon::ImplUp
                } else {
                    Icon::ImplDown
                };
                let color = match method.inherited {
                    true => theme.info,
                    false => theme.success,
                };
                sign(icon, Size::S16, column, MARK, color);
            }
            (None, Ok(_)) => sign(Icon::ImplDown, Size::S16, column, MARK, theme.success),
            (None, Err(_)) => {}
        }
        let foldable = &self.decor.foldable;
        let icon = match folded_span(self.editor(), line) {
            Some(_) => Icon::ChevronRight,
            None if foldable.binary_search_by_key(&line, |fold| fold.0).is_ok() => {
                Icon::ChevronDown
            }
            None => return,
        };
        let left = column + (MARK + GIT) * ui;
        sign(icon, Size::S12, left, FOLD, theme.dim);
    }

    /// Левый край колонок знаков.
    fn signs(&self) -> f32 {
        self.sheet.grid.gutter - (MARK + GIT + FOLD + TEXT_PAD) * self.sheet.look.scale.ui
    }

    /// Оформленный докблок строки ряда и знак его вида: у исходного - книга, у оформленного - код.
    fn docs(&self, row: &Row, area: Area, out: &mut Display) {
        let (look, grid) = (self.sheet.look, self.sheet.grid);
        let docs = &self.decor.docs;
        let Ok(at) = docs.binary_search_by_key(&row.line, |block| block.head) else {
            return;
        };
        let tall = self.doc(row.line);
        // Знак и оформленный блок под указателем - на подложке, знак - цветом текста.
        let lit = self.hot == Some(Source::Doc(row.line));
        if let Some(block) = tall {
            doc::paint(
                out,
                (look, self.sheet.fonts),
                (self.editor(), block),
                (area, row.top),
                (grid.gutter, grid.shift),
                lit,
            );
        }
        debug_assert_eq!(docs[at].head, row.line);
        let (theme, ui) = (&look.theme, look.scale.ui);
        let column = self.signs();
        let color = match lit {
            true => {
                let edges = (column, column + MARK * ui);
                out.round(edges, (row.top, grid.line), 4.0 * ui, theme.active);
                theme.text
            }
            false => theme.dim,
        };
        let icon = tall.map_or(Icon::Book, |_| Icon::Code);
        let left = column + (MARK * ui - look.scale.icon(Size::S12)) / 2.0;
        let top = look.scale.icon_top(Size::S12, row.top, grid.line);
        out.icon(icon, Size::S12, (left, top), color);
    }

    /// Подпись после конца строки, укороченная до полосы прокрутки; при месте меньше `NOTE_MIN`
    /// символов её нет.
    fn note(&self, row: &Row, width: usize, out: &mut Display) {
        let Some((_, text)) = self.decor.note.as_ref().filter(|note| note.0 == row.line) else {
            return;
        };
        if !self.ends(row) || self.doc(row.line).is_some() {
            return;
        }
        let (look, grid) = (self.sheet.look, self.sheet.grid);
        let more = folded_more(self.editor(), row.line);
        let end = self.stop(row, usize::MAX);
        let left = note_left(end, grid.cell, more.as_deref(), look.scale.ui);
        let room = bar::left(width, look.scale) as f32 - left;
        if room < NOTE_MIN * grid.cell {
            return;
        }
        let line = (self.sheet.fonts).fit(Face::Caption, text, room, look.scale);
        let top = look.scale.centered(Face::Caption, row.top, grid.line);
        out.text(&line, (left, top), look.theme.dim);
    }
}

#[cfg(test)]
mod tests {
    //! Текст нарисован так же, как `Painter`: точка в точку, на одном и том же редакторе.

    use std::sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    };

    use pepe_core::{Buffer, Command, Cursor, Editor, Inlay};
    use pepe_ui::{
        draw::{
            Area, Display, DocBlock, Fonts, Look, MethodSign, Raster, Scale, Start,
            TextDecorations, USUAL, doc,
        },
        keys::Labels,
        paint::{Canvas, Painter, Target},
        semantic::Token,
        syntax::{Class, Place},
        theme::Theme,
    };

    use super::{Pane, Sheet};
    use crate::exec::input::Source;
    use crate::exec::view::{Point, Rect};

    const SIZE: (usize, usize) = (620, 340);
    const TEXT: &str = "fn main() {\n    let имя = \"строка\";\n\tтаб\tвнутри\n    a漢e\u{301}🙂b\n\n\
        /// Описание `кода` и **слова**.\n///\n/// - пункт\n/// ```\n/// let a = 1;\n/// ```\n\
        fn other(value: u32) -> u32 {\n    value + 1\n}\nпоследняя строка подлиннее, чтобы её \
        хватило на два-три ряда переноса в узкой области текста и ещё немного за её правый край\n";

    fn at(line: usize, column: usize) -> Cursor {
        Cursor { line, column }
    }

    #[expect(clippy::disallowed_methods, reason = "текст теста - с диска")]
    fn editor(text: &str) -> Editor {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("pepe-next-paint-{}-{number}.txt", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, text).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        Editor::new(buffer)
    }

    /// Всё оформление сразу.
    fn decor() -> TextDecorations {
        let (keyword, string) = (Class(0), Class(1));
        let spans = |line: usize| match line {
            0 => vec![(0, 2, keyword), (3, 7, Class(3))],
            1 => vec![(4, 7, keyword), (17, 31, string)],
            11 => vec![(0, 2, keyword), (16, 19, Class(4))],
            _ => Vec::new(),
        };
        let problem = |line: usize, error| Start {
            line,
            error,
            text: "замечание".into(),
        };
        let sign = |line: usize, up| MethodSign {
            line,
            up,
            inherited: up,
            tip: "знак".into(),
        };

        TextDecorations {
            tints: Some(Arc::new((0..15).map(|line| spans(line).into()).collect())),
            tokens: Some(
                vec![Token {
                    line: 1,
                    start: 8,
                    length: 3,
                    class: Class(6),
                }]
                .into(),
            ),
            marks: Arc::new(vec![(0, 3, 7), (11, 3, 8), (14, 10, 16)]),
            foldable: Arc::new(vec![(0, 2), (11, 13)]),
            contracts: Arc::new(vec![Place { line: 2, column: 1 }]),
            method_signs: Arc::new(vec![sign(0, true), sign(11, false)]),
            link: Some((12, 4, 9)),
            problems: Arc::new(vec![(1, 8, 11, true), (3, 4, 99, false), (14, 70, 90, true)]),
            starts: Arc::new(vec![problem(1, true), problem(3, false), problem(14, true)]),
            note: Some((13, "Автор, вчера: сообщение коммита подлиннее ширины области".into())),
            changed: Arc::new(vec![2, 12]),
            docs: Arc::new(vec![DocBlock {
                head: 5,
                last: 10,
                text: "Описание `кода` и **слова** со [ссылкой](http://a).\n\n- пункт\n\n```\nlet a = 1;\n```"
                    .into(),
            }]),
        }
    }

    struct View {
        theme: Theme,
        scale: Scale,
        caret: bool,
        bar: u32,
        /// Что под указателем, у нас и у `Painter`.
        hot: Option<(Source, Target)>,
    }

    /// Расхождения кадра нашего рисования и `Painter`.
    fn same(editor: &Editor, decor: &TextDecorations, view: &View, name: &str) {
        let View { theme, scale, .. } = *view;
        let area = Area {
            left: 0,
            top: 0,
            width: SIZE.0,
            height: SIZE.1,
        };
        let look = Look {
            theme,
            scale,
            keys: Labels::NONE,
        };
        let fonts = Fonts::new();
        let corner = (editor.left(), editor.top());
        let pane = Pane {
            sheet: Sheet::new(editor, corner, (&look, &fonts), area.width),
            rows: None,
            decor,
            caret: view.caret,
            bar: Some(view.bar),
            hot: view.hot.map(|(source, _)| source),
        };
        let (mut list, mut ours) = (Display::default(), vec![0; SIZE.0 * SIZE.1]);
        pane.paint(area, &mut list);
        Raster::default().draw(&list, (&look, &fonts), &mut ours, SIZE);

        let (mut painter, mut theirs) = (Painter::new(), vec![0; SIZE.0 * SIZE.1]);
        painter.set_theme(theme);
        painter.set_code_zoom(scale.code);
        painter.hover(view.hot.map_or(Target::Nothing, |(_, target)| target));
        let mut canvas = Canvas::new(&mut theirs, SIZE.0, area);
        let parts = (Some(editor), decor, None, None);
        painter.pane(&mut canvas, scale.ui, parts, view.caret);
        if view.bar > 0 {
            painter.bar(&mut canvas, scale.ui, editor, view.bar);
        }
        painter.marks(&mut canvas, scale.ui, editor, decor);

        let off: Vec<(usize, usize)> = (0..ours.len())
            .filter(|&at| ours[at] != theirs[at])
            .map(|at| (at % SIZE.0, at / SIZE.0))
            .collect();
        let (xs, ys) = (off.iter().map(|it| it.0), off.iter().map(|it| it.1));
        assert!(
            off.is_empty(),
            "{name}, {scale:?}: разошлось {}, x {:?}..{:?}, y {:?}..{:?}",
            off.len(),
            xs.clone().min(),
            xs.max(),
            ys.clone().min(),
            ys.max(),
        );
    }

    /// На всех масштабах, в тёмной и светлой теме.
    fn everywhere(
        name: &str,
        text: &str,
        decor: &TextDecorations,
        change: impl Fn(&mut Editor, f32),
    ) {
        for (ui, code) in [(1.0, 1.0), (1.5, 1.0), (2.0, 1.0), (1.25, 1.4)] {
            for theme in [Theme::DARK, Theme::named("light").unwrap()] {
                let mut editor = editor(text);
                let scale = Scale { ui, code };
                change(&mut editor, Fonts::new().cell(scale));
                let view = View {
                    theme,
                    scale,
                    caret: true,
                    bar: 170,
                    hot: None,
                };
                same(&editor, decor, &view, name);
            }
        }
    }

    #[test]
    fn plain_text_is_drawn_as_before() {
        let none = TextDecorations::default();
        everywhere("простой", TEXT, &none, |_, _| {});
        everywhere("дробный верх", TEXT, &none, |editor, _| {
            editor.apply(Command::Scroll(2.37));
        });
        everywhere("сдвиг вбок", TEXT, &none, |editor, _| {
            editor.apply(Command::Shift(5.3));
        });
        let long = format!("{}\n{}", "a漢\tслово ".repeat(60), "x".repeat(400));
        everywhere("далеко вбок", &long, &none, |editor, _| {
            editor.apply(Command::Shift(150.6));
        });
        everywhere(
            "номера шире",
            &"строка\n".repeat(1200),
            &none,
            |editor, _| {
                editor.apply(Command::Scroll(1100.5));
            },
        );
    }

    #[test]
    fn wrapped_text_is_drawn_as_before() {
        everywhere("перенос", TEXT, &decor(), |editor, cell| {
            editor.apply(Command::Wrap((400.0 / cell) as usize));
            let carets = vec![(at(14, 20), at(14, 70)), (at(1, 2), at(3, 5))];
            editor.apply(Command::Carets(carets));
            editor.apply(Command::Scroll(3.5));
        });
    }

    #[test]
    fn selections_and_carets_are_drawn_as_before() {
        let none = TextDecorations::default();
        everywhere("выделение", TEXT, &none, |editor, _| {
            editor.apply(Command::Carets(vec![
                (at(0, 3), at(0, 7)),
                (at(1, 6), at(4, 0)),
                (at(6, 2), at(6, 2)),
            ]));
        });
    }

    #[test]
    fn decorated_text_is_drawn_as_before() {
        everywhere("оформление", TEXT, &decor(), |_, _| {});
        everywhere("свёртка", TEXT, &decor(), |editor, _| {
            editor.apply(Command::Fold(0, 2));
            editor.apply(Command::Fold(11, 13));
        });
        let note = TextDecorations {
            note: Some((0, "подпись свёрнутой строки".into())),
            ..decor()
        };
        everywhere(
            "подпись у свёрнутого",
            TEXT,
            &note,
            |editor, _| {
                editor.apply(Command::Fold(0, 2));
            },
        );
        everywhere("подсказки", TEXT, &decor(), |editor, _| {
            let inlay = |line, column, label: &str| Inlay {
                at: at(line, column),
                label: label.into(),
            };
            editor.apply(Command::Inlays(vec![
                inlay(1, 8, "name:"),
                inlay(3, 5, "w:"),
                inlay(12, 4, "value:"),
                inlay(12, 12, "n:"),
            ]));
            editor.apply(Command::Place {
                cursor: at(12, 12),
                select: false,
            });
        });
    }

    #[test]
    fn mark_under_the_pointer_is_lit_as_before() {
        let mut editor = editor(TEXT);
        editor.apply(Command::Fold(0, 2));
        let decor = decor();
        let signs = decor.contracts.iter().map(|mark| mark.line);
        let signs = signs.map(|line| (Source::Sign(line), Target::Sign(line)));
        let marks = [
            (Source::Fold(0), Target::Fold(0, 2)),
            (Source::Fold(11), Target::Fold(11, 13)),
            (Source::Plate(0), Target::Plate(0, 2)),
        ];
        for hot in signs.chain(marks).map(Some) {
            let view = View {
                theme: Theme::DARK,
                scale: Scale { ui: 1.5, code: 1.0 },
                caret: true,
                bar: 0,
                hot,
            };
            same(&editor, &decor, &view, &format!("{hot:?}"));
        }
    }

    /// Граница и символ под каждой точкой - те же, что находит `Painter` в своём кадре.
    fn located(editor: &Editor, name: &str) {
        let (look, fonts) = (&USUAL, Fonts::new());
        let corner = (editor.left(), editor.top());
        let sheet = Sheet::new(editor, corner, (look, &fonts), SIZE.0);
        let (mut painter, mut points) = (Painter::new(), vec![0; SIZE.0 * SIZE.1]);
        let area = Area {
            left: 0,
            top: 0,
            width: SIZE.0,
            height: SIZE.1,
        };
        let mut canvas = Canvas::new(&mut points, SIZE.0, area);
        let decor = TextDecorations::default();
        painter.pane(&mut canvas, 1.0, (Some(editor), &decor, None, None), true);
        // Область стоит в окне не с угла.
        let place = Rect::new(30.0, 50.0, SIZE.0 as f64, SIZE.1 as f64);
        for y in (0..SIZE.1).step_by(9) {
            for x in (0..SIZE.0).step_by(3) {
                let (x, y) = (x as f64 + 0.5, y as f64);
                let at = Point {
                    x: x + 30.0,
                    y: y + 50.0,
                };
                let ours = (sheet.boundary(at, place), sheet.sign(at, place));
                let theirs = (
                    painter.locate(x, y, SIZE.1, 1.0, editor).unwrap(),
                    painter.cell(x, y, SIZE.1, 1.0, editor).unwrap(),
                );
                assert_eq!(ours, theirs, "{name}: {x} {y}");
            }
        }
    }

    #[test]
    fn point_hits_the_same_sign_as_before() {
        located(&editor(TEXT), "простой");
        let mut wrapped = editor(TEXT);
        wrapped.apply(Command::Wrap(40));
        wrapped.apply(Command::Scroll(2.6));
        located(&wrapped, "перенос");
        let mut shifted = editor(&format!(
            "{}\n{}",
            "a漢\tслово ".repeat(60),
            "x".repeat(400)
        ));
        shifted.apply(Command::Shift(150.6));
        located(&shifted, "сдвиг вбок");
        let mut inlaid = editor(TEXT);
        let inlay = |line, column| Inlay {
            at: at(line, column),
            label: "value:".into(),
        };
        inlaid.apply(Command::Inlays(vec![
            inlay(1, 8),
            inlay(3, 5),
            inlay(12, 4),
        ]));
        inlaid.apply(Command::Fold(5, 10));
        located(&inlaid, "подсказки и свёртка");
    }

    #[test]
    fn rendered_doc_is_drawn_as_before() {
        for (ui, code) in [(1.0, 1.0), (1.5, 1.0), (2.0, 1.2)] {
            let (decor, mut editor, fonts) = (decor(), editor(TEXT), Fonts::new());
            let (scale, block) = (Scale { ui, code }, &decor.docs[0]);
            let rows = doc::rows(&editor, block, SIZE.0, (scale, &fonts));
            let mut painter = Painter::new();
            painter.set_code_zoom(code);
            assert_eq!(rows, painter.doc_rows(&editor, block, SIZE.0, ui));
            let (head, last) = (block.head, block.last);
            editor.apply(Command::Tall { head, last, rows });
            for top in [0.0, 2.4, 4.0] {
                editor.apply(Command::Scroll(top));
                let view = View {
                    theme: Theme::DARK,
                    scale,
                    caret: false,
                    bar: 0,
                    hot: None,
                };
                same(&editor, &decor, &view, "докблок");
            }
        }
    }
}
