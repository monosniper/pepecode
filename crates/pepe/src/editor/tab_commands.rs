//! Команды вкладок: новая вкладка на своём месте, показ и закрытие, ряды полосы, прокрутка,
//! протяжка вкладок, ожидающие записи и прошлый сеанс.

use std::path::{Path, PathBuf};

use pepe_core::Editor;

use crate::editor::{Tabs, panes::TabDrag, tabs::slot};

impl Tabs {
    /// Файл `path` не открылся: в соседнюю панель его больше не ждут.
    pub(crate) fn forget_aside(&mut self, path: &Path) {
        self.panes.aside.take_if(|aside| aside == path);
    }

    /// Файл `path` просили в соседнюю панель; просьба снята.
    pub(crate) fn take_aside(&mut self, path: &Path) -> bool {
        self.panes.aside.take_if(|aside| aside == path).is_some()
    }

    /// Новая вкладка `editor`: в соседней панели, если её туда просили, иначе в своей, на
    /// месте из порядка прошлого сеанса. Номер вкладки.
    pub(crate) fn open_tab(&mut self, editor: Editor) -> usize {
        let path = editor.buffer().path().to_owned();
        let len = self.list.len();
        let (at, right) = match self.panes.aside.as_deref() == Some(&path) {
            true => {
                self.panes.aside = None;
                self.panes.aside_slot(self.active, len)
            }
            false => {
                let own = self.panes.own(self.active, len);
                let paths = self.list[own.clone()].iter();
                let paths = paths.map(|editor| editor.buffer().path());
                let at = own.start + slot(&self.order, paths, &path);

                (at, self.panes.right(self.active))
            }
        };
        self.list.insert(at, editor);
        self.panes.opened(&mut self.active, at, right, len);

        at
    }

    /// Вкладка, которая была показана в прошлом сеансе, если она уже открыта.
    pub(crate) fn resumed_index(&self) -> Option<usize> {
        self.resumed.as_ref().and_then(|shown| self.index_of(shown))
    }

    /// Вкладки прошлого сеанса открыты: его порядок больше не нужен.
    pub(crate) fn forget_resume(&mut self) {
        self.resumed = None;
        self.order.clear();
        (self.order_cut, self.order_other) = (None, None);
    }

    /// Показывает вкладку `index`; `true` - клавиши перешли в другую панель (ряды полос
    /// поменялись местами).
    pub(crate) fn focus_tab(&mut self, index: usize) -> bool {
        let right = self.panes.right(self.active);
        self.panes.focus(&mut self.active, index);
        let crossed = self.panes.cut.is_some() && self.panes.right(self.active) != right;
        if crossed {
            std::mem::swap(&mut self.top, &mut self.panes.other_top);
        }

        crossed
    }

    /// Вкладка своей панели на `step` дальше по кругу.
    pub(crate) fn cycled(&self, step: isize) -> Option<usize> {
        let own = self.panes.own(self.active, self.list.len());
        let count = own.len() as isize;
        let at = (self.active - own.start) as isize + step;

        (count > 0).then(|| own.start + at.rem_euclid(count) as usize)
    }

    /// Вкладки, ждущие записи, чтобы закрыться.
    pub(crate) fn take_closing(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.closing)
    }

    /// Вкладки `paths` закроются после записи.
    pub(crate) fn close_after(&mut self, paths: Vec<PathBuf>) {
        self.closing = paths;
    }

    /// Убирает вкладку `index`; номер показанной пересчитывается.
    pub(crate) fn remove_tab(&mut self, index: usize) -> Editor {
        let closed = self.list.remove(index);
        let len = self.list.len();
        self.panes.closed(&mut self.active, index, len);

        closed
    }

    /// Прокрутка текста останавливается: доезд, вбок и цель.
    pub(crate) fn stop_scrolling(&mut self) {
        self.scroller.stop();
        self.horizontal_scroller.stop();
        self.scroll_target = None;
    }

    /// Показана другая вкладка: прокрутка полосы считается от неё.
    pub(crate) fn shown_changed(&mut self) {
        self.shown = self.list.get(self.active).map_or(0.0, Editor::top);
        self.scrolled = None;
    }

    /// Вкладки, ждавшие записи, больше не ждут: начата правка.
    pub(crate) fn clear_closing(&mut self) {
        self.closing.clear();
    }

    /// Текст доезжает на `shift` строк, начиная с `now`.
    pub(crate) fn glide_by(&mut self, shift: f64, now: std::time::Instant) {
        self.scroller.push(shift, now);
    }

    /// Колесо мыши над текстом: `along` строк вдоль, `across` вбок; с `sideways` (Shift) всё
    /// вбок. `true` - текст поехал.
    pub(crate) fn wheel_lines(
        &mut self,
        across: f32,
        along: f32,
        sideways: bool,
        now: std::time::Instant,
    ) -> bool {
        let lines = crate::editor::scroll::WHEEL_LINES;
        let (across, along) = match sideways {
            true => (across + along, 0.0),
            false => (across, along),
        };
        if along != 0.0 {
            self.glide_by(-f64::from(along) * lines, now);
        }
        if across != 0.0 {
            self.glide_across(-f64::from(across) * lines, now);
        }

        along != 0.0 || across != 0.0
    }

    /// Текст доезжает вбок на `shift` колонок, начиная с `now`.
    pub(crate) fn glide_across(&mut self, shift: f64, now: std::time::Instant) {
        self.horizontal_scroller.push(shift, now);
    }

    /// Доезд текста останавливается.
    pub(crate) fn stop_glide(&mut self) {
        self.scroller.stop();
    }

    /// Доезд текста вбок останавливается.
    pub(crate) fn stop_glide_across(&mut self) {
        self.horizontal_scroller.stop();
    }

    /// Полосу прокрутки тронули к `now`: она видна и угасает от этого времени.
    pub(crate) fn bar_touched(&mut self, now: std::time::Instant) {
        self.scrolled = Some(now);
    }

    /// Пальцы на тачпаде над вкладкой `tab` к `now`; `true` - текст сдвинулся.
    pub(crate) fn wheel_text(
        &mut self,
        tab: usize,
        wheel: crate::editor::scroll::WheelInput,
        now: std::time::Instant,
    ) -> bool {
        let editor = &mut self.list[tab];
        let scroll = |lines| editor.apply(pepe_core::Command::Scroll(lines));

        self.scroller.feed(wheel, now, scroll)
    }

    /// Перенос строк файла `path` включён или выключен.
    pub(crate) fn set_wrap(&mut self, path: PathBuf, on: bool) {
        self.wrapped.insert(path, on);
    }

    /// Верхний ряд полосы своей панели - `top`; `true` - сдвинулся.
    pub(crate) fn set_top(&mut self, top: usize) -> bool {
        std::mem::replace(&mut self.top, top) != top
    }

    /// Протяжка вкладки.
    pub(crate) fn set_tab_drag(&mut self, drag: Option<TabDrag>) {
        self.drag = drag;
    }

    /// Протяжка вкладки кончилась: какой она была.
    pub(crate) fn take_tab_drag(&mut self) -> Option<TabDrag> {
        self.drag.take()
    }

    /// Путь пальцев по полосе `lines`; столько целых рядов набралось.
    pub(crate) fn swipe(&mut self, lines: f64) -> f64 {
        self.pending_swipe += lines;
        let rows = self.pending_swipe.trunc();
        self.pending_swipe -= rows;

        rows
    }

    /// Пальцы отпущены: путь по полосе забыт.
    pub(crate) fn swipe_end(&mut self) {
        self.pending_swipe = 0.0;
    }
}
