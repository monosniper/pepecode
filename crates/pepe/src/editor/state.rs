//! Состояние вкладок: открытые файлы, показанная, раскладка по панелям, ряды полосы вкладок,
//! прокрутка текста и раскладка вкладок прошлого сеанса.

use std::{
    collections::HashMap,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Editor, Encoding};

use crate::editor::{
    panes::{Panes, SHARE_MIN, TabDrag, TabDragAnimation},
    scroll::Scroller,
};

/// Открытые вкладки. Редакторы вкладок доступны срезом; порядок, число и показанную меняют
/// только методы владельца.
pub(crate) struct Tabs {
    /// Открытые файлы в порядке вкладок; вкладки левой панели - первыми.
    pub(super) list: Vec<Editor>,
    /// Номер показанной вкладки, которая принимает клавиши.
    pub(super) active: usize,
    /// Две панели редактора: где кончается левая, что показано в другой.
    pub(super) panes: Panes,
    /// Верхний видимый ряд вкладок.
    pub(super) top: usize,
    /// Путь пальцев над вкладками, ещё не набравший на ряд.
    pub(super) pending_swipe: f64,
    /// Вкладки во время протяжки: сдвиги соседей и призрак.
    pub(super) tab_animation: TabDragAnimation,
    /// Нажатая мышью вкладка: её можно протянуть.
    pub(super) drag: Option<TabDrag>,
    /// Доезд вертикальной прокрутки текста.
    pub(super) scroller: Scroller,
    /// Доезд горизонтальной прокрутки колесом, в символах.
    pub(super) horizontal_scroller: Scroller,
    /// Показанная вкладка другой панели, которую листают доезды `scroller` и `horizontal_scroller`;
    /// `None` - вкладка с клавишами.
    pub(super) scroll_target: Option<usize>,
    /// Верх области просмотра в прошлом кадре: по его смене замечается прокрутка.
    pub(super) shown: f64,
    /// Время последней прокрутки или ухода указателя с полосы прокрутки; `None`, когда она погасла.
    pub(super) scrolled: Option<Instant>,
    /// Когда нужен кадр угасания полосы прокрутки.
    pub(super) fade_due: Option<Instant>,
    /// Вкладка прошлого сеанса, которая станет показанной, когда его вкладки откроются.
    pub(super) resumed: Option<PathBuf>,
    /// Вкладки прошлого сеанса по порядку: прочитанная встаёт на своё место среди них.
    pub(super) order: Vec<PathBuf>,
    /// Сколько первых вкладок `order` - в левой панели; `None` - панель была одна.
    pub(super) order_cut: Option<usize>,
    /// Вкладка, показанная в другой панели прошлого сеанса.
    pub(super) order_other: Option<PathBuf>,
    /// Кодировки вкладок прошлого сеанса: файл читается в ней.
    pub(super) encodings: HashMap<PathBuf, Encoding>,
    /// Вкладки, которые закроются после записи их файлов.
    pub(super) closing: Vec<PathBuf>,
    /// Переносятся ли строки вкладок, у которых перенос переключали.
    pub(super) wrapped: HashMap<PathBuf, bool>,
}

impl Default for Tabs {
    fn default() -> Self {
        Self {
            list: Vec::new(),
            active: 0,
            panes: Panes::default(),
            top: 0,
            pending_swipe: 0.0,
            tab_animation: TabDragAnimation::default(),
            drag: None,
            scroller: Scroller::new(Instant::now()),
            horizontal_scroller: Scroller::new(Instant::now()),
            scroll_target: None,
            shown: 0.0,
            scrolled: None,
            fade_due: None,
            resumed: None,
            order: Vec::new(),
            order_cut: None,
            order_other: None,
            encodings: HashMap::new(),
            closing: Vec::new(),
            wrapped: HashMap::new(),
        }
    }
}

impl Deref for Tabs {
    type Target = [Editor];

    fn deref(&self) -> &[Editor] {
        &self.list
    }
}

impl DerefMut for Tabs {
    fn deref_mut(&mut self) -> &mut [Editor] {
        &mut self.list
    }
}

/// Раскладка вкладок прошлого сеанса.
pub(crate) struct SavedTabLayout {
    /// Вкладка, которая станет показанной, когда вкладки откроются.
    pub(crate) shown: Option<PathBuf>,
    /// Сколько первых вкладок - в левой панели; `None` - панель была одна.
    pub(crate) cut: Option<usize>,
    /// Вкладка, показанная в другой панели.
    pub(crate) other: Option<PathBuf>,
    /// Доля левой панели.
    pub(crate) share: Option<f32>,
    /// Кодировки вкладок.
    pub(crate) encodings: HashMap<PathBuf, Encoding>,
}

impl Tabs {
    /// Вкладки `order` прошлого сеанса откроются по порядку и встанут в раскладку `layout`.
    pub(crate) fn resume(&mut self, order: Vec<PathBuf>, layout: SavedTabLayout) {
        self.resumed = layout.shown;
        self.order_cut = layout.cut;
        self.order_other = layout.other;
        if let Some(share) = layout.share {
            self.panes.share = share.clamp(SHARE_MIN, 1.0 - SHARE_MIN);
        }
        self.order = order;
        self.encodings = layout.encodings;
    }

    /// Кодировка, в которой открывается файл `path` вкладки прошлого сеанса; забывается.
    pub(crate) fn resumed_encoding(&mut self, path: &Path) -> Option<Encoding> {
        self.encodings.remove(path)
    }

    /// Номер показанной вкладки, которая принимает клавиши.
    pub(crate) fn active(&self) -> usize {
        self.active
    }

    pub(crate) fn panes(&self) -> &Panes {
        &self.panes
    }

    /// Показанная вкладка для правки.
    pub(crate) fn shown_mut(&mut self) -> Option<&mut Editor> {
        self.list.get_mut(self.active)
    }

    /// Вкладки файлов `paths` закроются, когда их файлы запишутся.
    pub(crate) fn close_after_save(&mut self, paths: &[PathBuf]) {
        self.closing.extend(paths.iter().cloned());
    }

    /// Вкладок нет: панель одна, показанная - первая.
    pub(crate) fn reset_panes(&mut self) {
        (self.active, self.panes.cut) = (0, None);
    }

    #[cfg(test)]
    pub(crate) fn push(&mut self, editor: Editor) {
        self.list.push(editor);
    }

    #[cfg(test)]
    pub(crate) fn pop(&mut self) {
        self.list.pop();
    }

    /// Показанная вкладка.
    pub(crate) fn shown(&self) -> Option<&Editor> {
        self.get(self.active())
    }
    /// Путь файла показанной вкладки.
    pub(crate) fn shown_path(&self) -> Option<&std::path::Path> {
        Some(self.shown()?.buffer().path())
    }
    pub(crate) fn any_dirty(&self) -> bool {
        self.iter().any(Editor::is_dirty)
    }
    pub(crate) fn index_of(&self, path: &std::path::Path) -> Option<usize> {
        self.iter()
            .position(|editor| editor.buffer().path() == path)
    }
}

impl crate::app::Component for Tabs {
    fn name(&self) -> &'static str {
        "tabs"
    }

    /// Начало угасания полосы прокрутки.
    fn next_deadline(&self) -> Option<Instant> {
        self.fade_due
    }

    fn on_deadline(&mut self, _: Instant, fx: &mut crate::app::Effects) {
        self.fade_due = None;
        fx.redraw();
    }

    /// Протяжка вкладки и доезды останавливаются; тексты вкладок остаются.
    fn reset_after_panic(&mut self, fx: &mut crate::app::Effects) {
        (self.drag, self.scroll_target, self.fade_due) = (None, None, None);
        self.tab_animation = TabDragAnimation::default();
        self.scroller.stop();
        self.horizontal_scroller.stop();
        fx.redraw();
    }
}
