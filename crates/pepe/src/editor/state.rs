//! Состояние вкладок: открытые файлы, показанная, раскладка по панелям, ряды полосы вкладок,
//! прокрутка текста и раскладка вкладок прошлого сеанса.

use crate::app::ask::Never;
use std::{
    collections::HashMap,
    ops::Deref,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Command, Editor, Encoding};

use crate::editor::{
    panes::{Panes, SHARE_MIN, TabDrag, TabDragAnimation},
    scroll::Scroller,
};

/// Открытые вкладки. Редакторы вкладок доступны срезом; порядок, число и показанную меняют
/// только методы владельца.
#[derive(Debug)]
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

    /// Верхний видимый ряд вкладок своей панели.
    pub(crate) fn top(&self) -> usize {
        self.top
    }

    /// Вкладки во время протяжки и после неё.
    pub(crate) fn tab_animation(&self) -> &TabDragAnimation {
        &self.tab_animation
    }

    /// Нажатая мышью вкладка.
    pub(crate) fn tab_drag(&self) -> Option<&TabDrag> {
        self.drag.as_ref()
    }

    /// Время последней прокрутки; `None` - полоса прокрутки погасла.
    pub(crate) fn scrolled(&self) -> Option<Instant> {
        self.scrolled
    }

    /// Идёт доезд прокрутки текста.
    pub(crate) fn gliding(&self) -> bool {
        self.scroller.is_animating() || self.horizontal_scroller.is_animating()
    }

    /// Вкладка, которую листают доезды: показанная другой панели или с клавишами.
    pub(crate) fn rolled(&mut self) -> usize {
        // Доезды листают вкладку, которую начали листать; её панель закрылась - доезды стоят.
        if self.scroll_target.is_some() && self.scroll_target != self.panes.shown_other() {
            self.set_scroll_target(None);
        }

        self.scroll_target.unwrap_or(self.active)
    }

    /// Шаг доездов прокрутки к `now`: вбок на столько колонок, сколько даёт `slide` (`room` -
    /// сколько колонок вкладки `rolled` за краем), вниз - по строкам. Затем время прокрутки
    /// для полосы: она видна, пока её держит указатель (`held`), и гаснет через `BAR_HOLD`;
    /// `alpha` - непрозрачность полосы при этом времени.
    pub(crate) fn glide(
        &mut self,
        now: Instant,
        (rolled, room): (usize, Option<f64>),
        (held, text): (bool, bool),
        alpha: impl Fn(bool, Option<std::time::Duration>) -> u32,
    ) {
        let editor = &mut self.list;
        self.horizontal_scroller.animate(now, |columns| {
            let (Some(editor), Some(room)) = (editor.get_mut(rolled), room) else {
                return false;
            };
            let shift = crate::editor::commands::slide(columns, editor.left(), room);

            editor.apply(Command::Shift(shift))
        });
        let mut editor = self.list.get_mut(rolled);
        self.scroller.animate(now, |lines| {
            (editor.as_deref_mut()).is_some_and(|editor| editor.apply(Command::Scroll(lines)))
        });
        if let Some(editor) = self.list.get(self.active)
            && std::mem::replace(&mut self.shown, editor.top()) != editor.top()
        {
            self.scrolled = Some(now);
        }
        if self.list.get(self.active).is_none()
            || alpha(held, self.scrolled.map(|at| now - at)) == 0
        {
            self.scrolled = None;
        }
        // Полоса начинает гаснуть через `BAR_HOLD` после прокрутки, если её не держит указатель;
        // кадры угасания просит сам кадр.
        self.fade_due = (self.scrolled)
            .filter(|_| text && !held)
            .map(|at| at + crate::app::frame::BAR_HOLD)
            .filter(|&at| at > now);
    }
    #[cfg(test)]
    pub(crate) fn put(&mut self, index: usize, editor: Editor) {
        self.list[index] = editor;
    }

    /// Команда `command` вкладке `index`; `true` - она что-то изменила.
    pub(crate) fn apply(&mut self, index: usize, command: Command) -> bool {
        (self.list.get_mut(index)).is_some_and(|editor| editor.apply(command))
    }

    /// Команда `command` показанной вкладке; `true` - она что-то изменила.
    pub(crate) fn apply_shown(&mut self, command: Command) -> bool {
        (self.list.get_mut(self.active)).is_some_and(|editor| editor.apply(command))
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

    /// Замены вхождений строки `line` показанного файла: места и тексты.
    pub(crate) fn swaps_in_line(
        &self,
        (query, with): (&pepe_core::Query, &str),
        line: usize,
    ) -> Vec<(pepe_core::Cursor, pepe_core::Cursor, String)> {
        let Some(editor) = self.shown() else {
            return Vec::new();
        };
        let buffer = editor.buffer();
        let text = buffer.line(line, 0..buffer.line_len(line));
        let at = |column| pepe_core::Cursor { line, column };

        (query.swaps(&text, with).into_iter())
            .map(|(start, end, swap)| (at(start), at(end), swap))
            .collect()
    }

    /// Строки кода мест `places` из текста открытых вкладок; `None` - файл не открыт или
    /// строки в нём нет.
    pub(crate) fn known_lines(
        &self,
        places: &[(std::path::PathBuf, pepe_core::Cursor)],
    ) -> Vec<Option<String>> {
        (places.iter())
            .map(|(file, place)| {
                let buffer = self.get(self.index_of(file)?)?.buffer();
                (place.line < buffer.line_count()).then(|| {
                    buffer
                        .line(place.line, 0..buffer.line_len(place.line))
                        .into_owned()
                })
            })
            .collect()
    }
}

/// Имя срока в трассе.
const FADE_DEADLINE: &str = "угасание полосы прокрутки";

impl crate::app::Component for Tabs {
    const PART: crate::app::Part = crate::app::Part::Tabs;
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {
        msg.never()
    }

    fn on_fact(
        &mut self,
        _: &crate::app::Fact,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    /// Начало угасания полосы прокрутки.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.fade_due.map(|at| (at, FADE_DEADLINE))
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        self.fade_due = None;
        fx.redraw();
    }

    /// Протяжка вкладки и доезды останавливаются; тексты вкладок остаются.
    fn reset_after_panic(&mut self) {
        (self.drag, self.scroll_target, self.fade_due) = (None, None, None);
        self.tab_animation = TabDragAnimation::default();
        self.scroller.stop();
        self.horizontal_scroller.stop();
    }
}
