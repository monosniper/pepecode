//! Открытый текст: правки, прокрутка, место под точкой и его виды.

use std::{path::PathBuf, time::Instant};

use pepe_core::{Buffer, Command, Cursor, Editor};

use super::{
    Texts,
    grid::Sheet,
    journal::Chain,
    view::{Caret, CaretView, Journal, JournalView, Text, TextView, Viewport, ViewportView},
};
use crate::{
    config::view::{Languages, Wraps},
    disk::msg::DiskMsg,
    exec::{
        Cx, Reader, Seen, View,
        input::{Act, Context},
        view::{Area, AreaKind, AreaView, Glide, Keys, Point, Rect},
    },
    panes::view::text_area,
    world::DiskStamp,
};

/// Действия текста; первое - только при нескольких курсорах.
const ACTS: &[Act] = &[
    Act::Cancel,
    Act::Enter,
    Act::Left,
    Act::Right,
    Act::Up,
    Act::Down,
    Act::PageDown,
    Act::Backspace,
    Act::Undo,
    Act::Redo,
    Act::Save,
    Act::SelectNext,
    Act::Fixes,
];

pub(super) struct Open {
    editor: Editor,
    /// Добавка к верху текста, в рядах; начинается в пределах текста.
    glide: Option<Glide>,
    disk: Option<DiskStamp>,
    journal: Chain,
    /// Первая ревизия: у прежних открытий файла все меньше.
    opened: u64,
    /// Ревизия, с которой идёт история правок.
    loaded: u64,
    /// Открыт только ради предпросмотра.
    pub(super) temporary: bool,
    pub(super) again: Option<Again>,
}

/// Просьба записать ещё раз, пока файл пишется.
#[derive(Clone, Copy)]
pub(super) struct Again {
    /// Поверх чужого.
    pub(super) over: bool,
    /// Версия `Writing`, при которой просили: другая - другая запись.
    pub(super) during: u64,
}

impl Open {
    pub(super) fn new(buffer: Buffer, disk: Option<DiskStamp>, temporary: bool) -> Self {
        let opened = buffer.revision();

        Open {
            editor: Editor::new(buffer),
            glide: None,
            disk,
            journal: Chain::new(opened),
            opened,
            loaded: opened,
            temporary,
            again: None,
        }
    }

    pub(super) fn editor(&self) -> &Editor {
        &self.editor
    }

    pub(super) fn glide(&self) -> Option<Glide> {
        self.glide
    }

    /// Нынешней ли истории правок принадлежит `revision`.
    pub(super) fn owns(&self, revision: u64) -> bool {
        revision >= self.loaded
    }

    /// Доезд прерван на нарисованном в `now`.
    pub(super) fn stop(&mut self, now: Instant) {
        if let Some(glide) = self.glide.take() {
            self.editor.apply(Command::Scroll(glide.left(now)));
        }
    }

    /// Нынешний текст - на диск.
    pub(super) fn write(&mut self, over: bool, cx: &mut Cx<Texts>) {
        let (state, snapshot) = (self.editor.state(), self.editor.snapshot());
        cx.to(DiskMsg::Write {
            snapshot,
            state,
            over,
        });
    }

    /// Содержимое, которое при отметке `disk` совпадало с файлом.
    pub(super) fn synced(&mut self, command: Command, disk: Option<DiskStamp>) {
        self.apply(command);
        self.disk = disk;
    }

    /// Прочитанное с диска вместо текста: история правок - заново.
    pub(super) fn reload(&mut self, buffer: Buffer, disk: Option<DiskStamp>) {
        self.synced(Command::Reload(buffer), disk);
        self.loaded = self.editor.buffer().revision();
    }

    /// Несколько ли курсоров.
    fn many(&self) -> bool {
        self.editor.carets().nth(1).is_some()
    }

    /// Команда тексту; правка - в журнал.
    pub(super) fn apply(&mut self, command: Command) {
        let before = self.editor.buffer().revision();
        self.editor.apply(command);
        let (top, last) = (self.editor.top(), self.editor.rows() as f64 - 1.0);
        if let Some(glide) = &mut self.glide {
            glide.shift = (top + glide.shift).clamp(0.0, last) - top;
        }
        let buffer = self.editor.buffer();
        let after = buffer.revision();
        if after == before {
            return;
        }
        match buffer.changes_since(before) {
            Some(changes) => self.journal.push(changes.copied(), after),
            None => self.journal = Chain::new(after),
        }
    }

    /// Прокрутка ведёт курсор на экран из `page` рядов.
    pub(super) fn reveal(&mut self, page: f64) {
        let row = self.editor.row_at(self.editor.cursor()) as f64;
        let top = self.editor.top();
        let shift = if row < top {
            row - top
        } else {
            (row + 1.0 - page - top).max(0.0)
        };
        if shift != 0.0 {
            self.editor.apply(Command::Scroll(shift));
        }
    }

    /// Доезд на `rows` рядов от места, нарисованного в `now`.
    pub(super) fn scroll(&mut self, rows: f64, now: Instant) {
        let drawn = self.drawn(now);
        self.editor.apply(Command::Scroll(rows));
        let shift = drawn - self.editor.top();
        self.glide = (shift != 0.0).then_some(Glide { shift, start: now });
    }

    /// Верх, нарисованный в `now`.
    pub(super) fn drawn(&self, now: Instant) -> f64 {
        self.editor.top() + self.glide.map_or(0.0, |glide| glide.left(now))
    }

    /// Граница символов под точкой `at` области `place` в `now`.
    pub(super) fn locate(&self, at: Point, place: Rect, now: Instant, seen: &Seen) -> Cursor {
        self.sheet(place, seen).boundary(at, place, self.drawn(now))
    }

    /// Символ под точкой `at` области `place` в `now`.
    pub(super) fn sign(&self, at: Point, place: Rect, now: Instant, seen: &Seen) -> Cursor {
        self.sheet(place, seen).sign(at, place, self.drawn(now))
    }

    /// Ширина переноса в области `place`: ячейка справа остаётся курсору в конце ряда; ноль -
    /// строки не переносятся.
    pub(super) fn columns(&self, place: Rect, seen: &Seen) -> usize {
        match seen.see::<Wraps>(&()) {
            Some(true) => (self.sheet(place, seen).grid.columns(place.width) - 1).max(1),
            _ => 0,
        }
    }

    pub(super) fn sheet<'a>(&'a self, place: Rect, seen: &Seen<'a>) -> Sheet<'a> {
        let width = place.area().width;

        Sheet::new(&self.editor, (seen.look(), seen.fonts()), width)
    }
}

impl View<Text> for Open {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> TextView {
        let snapshot = self.editor.buffer().snapshot();

        TextView {
            opened: self.opened,
            loaded: self.loaded,
            state: self.editor.state(),
            temporary: self.temporary,
            dirty: self.editor.is_dirty(),
            disk: self.disk,
            language: seen
                .see::<Languages>(&())
                .and_then(|languages| languages.of(path)),
            snapshot,
        }
    }
}

impl View<Viewport> for Open {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> ViewportView {
        let place = seen.place(&text_area(path.clone()));
        let area = place
            .map_or(Rect::default(), |(_, place)| place.rect)
            .area();
        let sheet = Sheet::new(&self.editor, (seen.look(), seen.fonts()), area.width);

        ViewportView {
            top: self.editor.top(),
            left: self.editor.left(),
            glide: self.glide,
            rows: sheet.rows(self.editor.top(), area.height),
            grid: sheet.grid,
        }
    }
}

impl View<Caret> for Open {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> CaretView {
        CaretView {
            cursor: self.editor.cursor(),
            selection: self.editor.selection(),
        }
    }
}

impl View<Journal> for Open {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> JournalView {
        JournalView(self.journal.clone())
    }
}

impl View<Area> for Open {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> AreaView {
        AreaView {
            keys: Some(Keys {
                context: Context::Editor,
                text: true,
            }),
            acts: if self.many() { ACTS } else { &ACTS[1..] },
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}
