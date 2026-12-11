//! Команды вкладок о тексте: команда показанной вкладке с ведением области просмотра за
//! курсором, снимки несохранённых правок. Раскладку и `Painter` приносит маршрутизатор.

use std::time::Instant;

use pepe_core::{Command, Editor, Snapshot};

use crate::{
    editor::{
        Tabs,
        commands::{ScrollAfter, follow_cursor, reveal},
    },
    paint,
};

/// Что сделала команда показанной вкладке.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Applied {
    /// Что-то изменилось: нужен кадр.
    pub(crate) changed: bool,
    pub(crate) moved: bool,
    pub(crate) edited: bool,
}

/// Область текста для ведения за курсором: масштаб, ширина в пикселях, строк на страницу.
pub(crate) type Room = (f32, usize, usize);

impl Tabs {
    /// Команда `command` показанной вкладке; область просмотра ведётся за курсором по
    /// `follow` в области `room` (`None` - окна нет, вид не следует).
    pub(crate) fn run(
        &mut self,
        command: Command,
        follow: ScrollAfter,
        room: Option<Room>,
        painter: &mut paint::Painter,
    ) -> Applied {
        let Some(editor) = self.list.get_mut(self.active) else {
            return Applied::default();
        };
        let (before, caret) = (editor.state(), editor.cursor());
        let changed = editor.apply(command);
        let moved = editor.cursor() != caret;
        let edited = editor.state() != before;
        let page = room.map_or(1, |(_, _, page)| page);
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
            Some((scale, width, _)) if !matches!(follow, ScrollAfter::Stay) => {
                let columns = painter.text_columns(width, scale, editor);
                let column = paint::cursor_column(editor);
                let shift = reveal(column, column + 1.0, editor.left(), columns);

                editor.apply(Command::Shift(shift))
            }
            _ => false,
        };
        if let Some(shift) = glide {
            self.glide_by(shift, Instant::now());
        }

        Applied {
            changed: changed || scrolled || slid,
            moved,
            edited,
        }
    }

    /// Вкладка `index` встаёт на место прошлого открытия `placement`.
    pub(crate) fn place(&mut self, index: usize, placement: &crate::project::places::Placement) {
        if let Some(editor) = self.list.get_mut(index) {
            placement.put(editor);
        }
    }

    /// Текст вкладки `index` целиком заменяется на `text`, курсор - в начало; `false` - вкладка
    /// не текста.
    pub(crate) fn replace_text(&mut self, index: usize, text: String) -> bool {
        let Some(editor) =
            (self.list.get_mut(index)).filter(|editor| editor.buffer().is_supported())
        else {
            return false;
        };
        editor.apply(Command::SelectAll);
        editor.apply(Command::Insert(text));
        let cursor = pepe_core::Cursor { line: 0, column: 0 };
        editor.apply(Command::Place {
            cursor,
            select: false,
        });

        true
    }

    /// Текст `text` дописывается в конец вкладки `index`; при показанной (`page` - строк на
    /// страницу) вид, в котором был виден конец, идёт за текстом.
    pub(crate) fn append(&mut self, index: usize, text: String, page: Option<f64>) {
        let Some(editor) = self.list.get_mut(index) else {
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
    }

    /// Снимки текста вкладок с несохранёнными правками, которые выбирает `chosen`.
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
