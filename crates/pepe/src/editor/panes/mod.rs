//! Раскладка основной области: вкладки в общем ряду (вкладки левой панели - первыми), какая
//! показана и принимает клавиши, панели и их доля, ряды полос вкладок и их прокрутка, протяжка
//! вкладки, раскладка вкладок прошлого сеанса, куда идут клавиши - редактору или дереву.
//! Смена показанного - факт `Shown`. Тексты вкладок - у `Texts`: ряды полос раскладываются по
//! именам файлов вкладок (`Cx.measure`).

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

mod glide;
mod menu;
pub(crate) mod msg;
mod sides;
pub(crate) mod tab_drag;
mod view;

pub(crate) use sides::{SHARE_MIN, Sides};
pub(crate) use tab_drag::{TabDrag, TabDragAnimation, TabDrop};

use crate::app::ask::{PartAnswer, Pending, Ticket};
use crate::app::{Answer, Cx, Fact, Fx, Layer, Layers, Part};
use crate::chrome::notice::msg::NoticeMsg;
use crate::editor::board::{
    Board,
    msg::{BoardAnswer, BoardMsg},
};
use crate::editor::tabs::slot;
use crate::editor::texts::msg::TextsMsg;
use crate::history::msg::HistoryMsg;
use crate::layout::msg::LayoutMsg;
use crate::text::{Phrase, Text, t};
use msg::{Closing, Keys, PanesMsg, PanesResume, Pick};
use pepe_lib::editor::tabs::PathForm;
use pepe_lib::session::places::entry;

/// Вкладки и панели. Порядок, число и показанную меняют только методы владельца.
#[derive(Debug)]
pub(crate) struct Panes {
    /// Файлы вкладок по порядку; вкладки левой панели - первыми.
    pub(super) tabs: Vec<PathBuf>,
    /// Номер показанной вкладки, которая принимает клавиши.
    pub(super) active: usize,
    /// Две панели редактора: где кончается левая, что показано в другой.
    pub(super) sides: Sides,
    /// Верхний видимый ряд вкладок.
    pub(super) top: usize,
    /// Число рядов вкладок на экране своей панели и другой, по раскладке последнего кадра.
    rows: (usize, usize),
    /// Путь пальцев над вкладками, ещё не набравший на ряд.
    pub(super) pending_swipe: f64,
    /// Вкладки во время протяжки: сдвиги соседей и призрак.
    pub(super) tab_animation: TabDragAnimation,
    /// Нажатая мышью вкладка: её можно протянуть.
    pub(super) drag: Option<TabDrag>,
    /// Вкладка прошлого сеанса, которая станет показанной, когда его вкладки откроются.
    pub(super) resumed: Option<PathBuf>,
    /// Вкладки прошлого сеанса по порядку: прочитанная встаёт на своё место среди них.
    pub(super) order: Vec<PathBuf>,
    /// Сколько первых вкладок `order` - в левой панели; `None` - панель была одна.
    pub(super) order_cut: Option<usize>,
    /// Вкладка, показанная в другой панели прошлого сеанса.
    pub(super) order_other: Option<PathBuf>,
    /// Клавиши у панели файлов, а не у редактора.
    pub(super) browsing: bool,
    /// Показ из последнего факта `Shown`: показанная с клавишами и в другой панели, закрыта ли
    /// область экраном настроек.
    announced: (Option<PathBuf>, Option<PathBuf>, bool),
    /// Основная область закрыта экраном настроек (`Cover`).
    covered: bool,
    /// Место курсора показанного текста из последнего факта `Caret`: уход с него - в историю.
    caret: Option<(PathBuf, pepe_core::Cursor)>,
    /// Показ сменился: ряды полосы на ближайшем кадре прокручиваются к показанной вкладке.
    reveal: bool,
    /// Сдвиги вкладок или призрак ещё едут после прошлого кадра.
    gliding: bool,
    /// Открытые меню вкладок: путь вкладки по билету.
    asked: Pending<PathBuf>,
    /// Пути, ждущие записи в буфер обмена: строкой статуса, когда записаны.
    copying: Pending<String>,
}

impl Default for Panes {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: 0,
            sides: Sides::default(),
            top: 0,
            rows: (1, 1),
            pending_swipe: 0.0,
            tab_animation: TabDragAnimation::default(),
            drag: None,
            resumed: None,
            order: Vec::new(),
            order_cut: None,
            order_other: None,
            browsing: false,
            announced: (None, None, false),
            covered: false,
            caret: None,
            reveal: false,
            gliding: false,
            asked: Pending::default(),
            copying: Pending::default(),
        }
    }
}

impl Panes {
    /// Клавиши переходят к панели файлов (`browsing`) или к редактору; `true` - сменилось.
    pub(crate) fn set_browsing(&mut self, browsing: bool) -> bool {
        std::mem::replace(&mut self.browsing, browsing) != browsing
    }

    /// Вкладки прошлого сеанса откроются по порядку и встанут в его раскладку: панели - если
    /// вкладки были в обеих.
    fn resume(&mut self, resume: PanesResume) {
        let PanesResume {
            mut tabs,
            sides,
            shown,
            other,
            share,
        } = resume;
        self.order_cut = (!sides.is_empty() && !tabs.is_empty()).then_some(tabs.len());
        (self.resumed, self.order_other) = (shown, other);
        if let Some(share) = share {
            self.sides.share = share.clamp(SHARE_MIN, 1.0 - SHARE_MIN);
        }
        tabs.extend(sides);
        self.order = tabs;
    }

    /// Часть сеанса: вкладки панелей, показанные, доля левой.
    fn keep(&self) -> Vec<u8> {
        let mut text = Vec::new();
        for (kind, right) in [("tab", false), ("side", true)] {
            let span = self.sides.span(right, self.tabs.len());
            text.extend(self.tabs[span].iter().flat_map(|path| entry(kind, path)));
        }
        for (kind, path) in [("shown", self.shown()), ("other", self.shown_other())] {
            text.extend(path.into_iter().flat_map(|path| entry(kind, path)));
        }
        if self.sides.cut.is_some() {
            text.extend(format!("share {}\n", self.sides.share).into_bytes());
        }

        text
    }

    /// Новая вкладка файла `path`: `aside` - в соседней панели, иначе в своей, на месте из
    /// порядка прошлого сеанса. Номер вкладки.
    fn open_tab(&mut self, path: PathBuf, aside: bool) -> usize {
        let len = self.tabs.len();
        let (at, right) = match aside {
            true => self.sides.aside_slot(self.active, len),
            false => {
                let own = self.sides.own(self.active, len);
                let paths = self.tabs[own.clone()].iter().map(PathBuf::as_path);
                let at = own.start + slot(&self.order, paths, &path);

                (at, self.sides.right(self.active))
            }
        };
        self.tabs.insert(at, path);
        self.sides.opened(&mut self.active, at, right, len);

        at
    }

    /// Путь `old` переехал в `new`: вкладки файлов под ним - по новому пути.
    fn moved(&mut self, old: &Path, new: &Path, fx: &mut Fx<Self>) {
        let mut moved = false;
        for tab in &mut self.tabs {
            if let Some(to) = crate::infra::util::moved(tab, old, new) {
                (*tab, moved) = (to, true);
            }
        }
        if moved {
            self.announce(fx);
        }
    }

    /// Показывает вкладку `index`; `true` - клавиши перешли в другую панель (ряды полос
    /// поменялись местами).
    pub(crate) fn focus_tab(&mut self, index: usize) -> bool {
        let right = self.sides.right(self.active);
        self.sides.focus(&mut self.active, index);
        let crossed = self.sides.cut.is_some() && self.sides.right(self.active) != right;
        if crossed {
            std::mem::swap(&mut self.top, &mut self.sides.other_top);
            self.rows = (self.rows.1, self.rows.0);
        }

        crossed
    }

    /// Вкладка своей панели на `step` дальше по кругу.
    pub(crate) fn cycled(&self, step: isize) -> Option<usize> {
        let own = self.sides.own(self.active, self.tabs.len());
        let count = own.len() as isize;
        let at = (self.active - own.start) as isize + step;

        (count > 0).then(|| own.start + at.rem_euclid(count) as usize)
    }

    /// Убирает вкладку `index`; номер показанной пересчитывается. Файл убранной вкладки.
    pub(crate) fn remove_tab(&mut self, index: usize) -> PathBuf {
        let closed = self.tabs.remove(index);
        let len = self.tabs.len();
        self.sides.closed(&mut self.active, index, len);

        closed
    }

    /// Новая вкладка в конце ряда; показ - фактом `Shown` без мостов его получателей.
    #[cfg(test)]
    pub(crate) fn push(&mut self, path: PathBuf, fx: &mut Fx<Self>) {
        self.tabs.push(path);
        self.publish(fx);
    }

    /// Проект закрывается: вкладок и раскладки прошлого сеанса нет, панель одна, область
    /// открыта.
    fn close_project(&mut self, fx: &mut Fx<Self>) {
        self.tabs.clear();
        (self.active, self.sides.cut, self.top, self.drag) = (0, None, 0, None);
        (self.resumed, self.order_cut, self.order_other) = (None, None, None);
        self.order.clear();
        self.covered = false;
        self.announce(fx);
        fx.redraw();
    }

    /// Вкладки прошлого сеанса читаются в произвольном порядке: каждая прочитанная встаёт в
    /// свою панель, показанные остаются показанными.
    fn regroup(&mut self, fx: &mut Fx<Self>) {
        let Some(cut) = self.order_cut else {
            return;
        };
        let shown = self.shown().map(Path::to_owned);
        let other = (self.order_other.clone()).or_else(|| self.shown_other().map(Path::to_owned));
        let order = &self.order;
        let left = |path: &PathBuf| {
            let rank = order.iter().position(|known| known == path);
            rank.is_none_or(|rank| rank < cut)
        };
        self.tabs.sort_by_key(|path| !left(path));
        let (len, count) = (
            self.tabs.len(),
            self.tabs.iter().filter(|path| left(path)).count(),
        );
        self.sides.cut = Some(count).filter(|&count| count > 0 && count < len);
        self.active = shown.and_then(|path| self.index_of(&path)).unwrap_or(0);
        let span = self.sides.span(!self.sides.right(self.active), len);
        self.sides.other = (other.and_then(|path| self.index_of(&path)))
            .filter(|index| span.contains(index))
            .unwrap_or(span.start);
        self.announce(fx);
    }

    /// Встала новая вкладка: вкладки прошлого сеанса - по панелям, показанная сеанса - показана.
    fn resumed(&mut self, settled: bool, fx: &mut Fx<Self>) {
        if let Some(path) = (self.resumed.clone()).filter(|path| self.index_of(path).is_some()) {
            self.put(&path, (false, true, false), fx);
        }
        self.regroup(fx);
        if settled {
            (self.resumed, self.order_cut, self.order_other) = (None, None, None);
            self.order.clear();
        }
    }
}

impl Panes {
    /// Файлы закрываемых вкладок по порядку, показанные - последними.
    fn closing(&self, closing: Closing) -> Vec<PathBuf> {
        let len = self.tabs.len();
        let closing = match (closing, self.shown()) {
            (Closing::Shown(action), Some(path)) => Closing::Menu {
                path: path.to_owned(),
                action,
            },
            (closing, _) => closing,
        };
        let picked: Vec<usize> = match closing {
            Closing::Active => (self.active < len)
                .then_some(self.active)
                .into_iter()
                .collect(),
            Closing::Tab(path) => self.index_of(&path).into_iter().collect(),
            Closing::Pane => self.sides.own(self.active, len).collect(),
            Closing::Shown(_) => Vec::new(),
            Closing::Menu { path, action } => match self.index_of(&path) {
                Some(index) => (self.sides.own(index, len))
                    .filter(|&other| action.closes(index, other))
                    .collect(),
                None => Vec::new(),
            },
        };
        let shown = [Some(self.active), self.sides.shown_other()];
        let (last, first): (Vec<usize>, Vec<usize>) =
            (picked.into_iter()).partition(|index| shown.contains(&Some(*index)));

        (first.into_iter().chain(last))
            .map(|index| self.tabs[index].clone())
            .collect()
    }

    /// Текст `path` закрыт: его вкладка убрана; была показана - показана соседняя.
    fn closed(&mut self, path: &Path, fx: &mut Fx<Self>) {
        let Some(index) = self.index_of(path) else {
            return;
        };
        self.remove_tab(index);
        self.announce(fx);
        fx.redraw();
    }

    /// Показанная с клавишами и в другой панели.
    fn showing(&self) -> (Option<PathBuf>, Option<PathBuf>) {
        let path = |path: Option<&Path>| path.map(Path::to_owned);

        (path(self.shown()), path(self.shown_other()))
    }

    /// Показ сменился с прошлого факта: `Shown`, ряды - к показанной вкладке на ближайшем кадре.
    fn announce(&mut self, fx: &mut Fx<Self>) {
        if !self.publish(fx) {
            return;
        }
        fx.redraw();
    }

    /// Показ или закрытие области сменились с прошлого факта: `Shown`; `false` - показ не
    /// сменился.
    fn publish(&mut self, fx: &mut Fx<Self>) -> bool {
        let (path, other) = self.showing();
        let moved = (&path, &other) != (&self.announced.0, &self.announced.1);
        if !moved && self.covered == self.announced.2 {
            return false;
        }
        self.announced = (path.clone(), other.clone(), self.covered);
        self.reveal |= moved;
        fx.fact(Fact::Shown {
            path,
            other,
            covered: self.covered,
        });

        moved
    }

    /// Клавиши уходят редактору (`Editor`) или дереву.
    fn focus(&mut self, keys: Keys, fx: &mut Fx<Self>) {
        if self.set_browsing(keys == Keys::Tree) {
            // мост: Т25а
            fx.legacy("мигание", |app| app.parts.blink.restart());
            fx.redraw();
        }
    }

    /// Alt+1 (C29 шаг 13а): без проекта - ничего.
    fn panel_files(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        if cx.root.is_none() {
            return;
        }
        let hidden = cx.split.panel == 0.0;
        if hidden || self.browsing() {
            fx.to(LayoutMsg::FlipPanel);
        }
        // Прячущаяся панель отдаёт клавиши редактору на `Fact::Laid`.
        if hidden || !self.browsing() {
            self.focus(Keys::Tree, fx);
        }
    }

    /// Вкладка по выбору `pick`; нет такой - `None`.
    fn picked(&self, pick: Pick) -> Option<usize> {
        match pick {
            Pick::Path(path) => self.index_of(&path),
            Pick::Cycle(step) => self.cycled(step),
            Pick::Pane(right) => {
                let other = self.sides.shown_other()?;
                let here = self.sides.right(self.active);

                (right != Some(here)).then_some(other)
            }
        }
    }

    /// Показывает вкладку `index`; `record` - уход с прежней пишется в историю. Клавиши уходят в
    /// другую панель вместе с её рядами вкладок; показанный файл закрывает экран настроек.
    fn show(&mut self, index: usize, record: bool, fx: &mut Fx<Self>) {
        if record
            && index != self.active
            && let Some((from, cursor)) =
                (self.caret.clone()).filter(|(from, _)| Some(from.as_path()) == self.shown())
        {
            fx.to(HistoryMsg::Left(from, cursor));
        }
        self.covered = false;
        self.focus_tab(index);
        self.reveal = true;
        self.announce(fx);
        fx.redraw();
    }

    /// Вкладка открытого текста `path`: нет её - встаёт (`aside` - в соседнюю панель); просили в
    /// соседнюю панель, а она в панели клавиш - переезжает; `show` - показывается.
    fn put(&mut self, path: &Path, (aside, show, record): (bool, bool, bool), fx: &mut Fx<Self>) {
        let index = match self.index_of(path) {
            Some(index) => index,
            None => {
                self.open_tab(path.to_owned(), aside);
                return self.put(path, (false, show, record), fx);
            }
        };
        if aside && self.sides.right(index) == self.sides.right(self.active) {
            self.carry(index, None, fx);
        }
        if show && let Some(index) = self.index_of(path) {
            self.show(index, record, fx);
        }
    }
}

impl Panes {
    /// Путь вкладки `path` в виде `form` - в буфер обмена.
    fn copy_path(&mut self, path: Option<PathBuf>, form: PathForm, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(path) = path else {
            return;
        };
        let root = cx.root.as_deref().unwrap_or(Path::new(""));
        let text = form.of(&path, root);
        let (ticket, asker) = fx.ask::<Board>();
        self.copying.wait(ticket, text.clone());
        let lines = false;
        fx.to(BoardMsg::Copy { text, lines, asker });
    }

    /// Ответ `Board` о копии пути: записано - "скопировано", отказ - "буфер занят".
    fn copied(&mut self, ticket: Ticket, answer: BoardAnswer, fx: &mut Fx<Self>) {
        let Some(copied) = self.copying.take(ticket) else {
            return;
        };
        match answer {
            BoardAnswer::Copied => {
                fx.to(NoticeMsg::Done(Phrase::CopiedText(&copied).to_string()));
            }
            BoardAnswer::Refused => fx.to(NoticeMsg::Show(t(Text::ClipboardBusy).into())),
            BoardAnswer::Pasted { .. } => {}
        }
    }
}

impl crate::app::Component for Panes {
    const PART: crate::app::Part = crate::app::Part::Panes;
    type Msg = PanesMsg;
    type Answer = PartAnswer;

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            PanesMsg::TabMenu { index, at } => self.tab_menu(index, at, cx, fx),
            PanesMsg::Answered(ticket, Answer::Board(answer)) => self.copied(ticket, *answer, fx),
            PanesMsg::Answered(ticket, answer) => self.answered(ticket, answer, cx, fx),
            PanesMsg::CopyPath(form) => {
                let shown = self.shown().map(Path::to_owned);
                self.copy_path(shown, form, cx, fx);
            }
            PanesMsg::Switch { pick, record } => {
                if let Some(index) = self.picked(pick) {
                    self.focus(Keys::Editor, fx);
                    self.show(index, record, fx);
                }
            }
            PanesMsg::Put {
                path,
                aside,
                show,
                record,
                settled,
                ..
            } => {
                let fresh = self.index_of(&path).is_none();
                self.put(&path, (aside, show, record), fx);
                if fresh {
                    self.resumed(settled, fx);
                }
            }
            PanesMsg::Focus(keys) => self.focus(keys, fx),
            PanesMsg::PanelFiles => self.panel_files(cx, fx),
            PanesMsg::Keep { asker } => fx.answer(asker, PartAnswer::Part(self.keep())),
            PanesMsg::Resume(resume) => self.resume(resume),
            PanesMsg::Cover(covered) => {
                if covered {
                    self.focus(Keys::Editor, fx);
                }
                self.covered = covered;
                self.announce(fx);
            }
            msg @ (PanesMsg::MoveTab { .. }
            | PanesMsg::PullPanes { .. }
            | PanesMsg::DragTab(_)
            | PanesMsg::ScrollTabs(_)) => self.arrange(msg, cx, fx),
            PanesMsg::Close(closing) => {
                let paths = self.closing(closing);
                if !paths.is_empty() {
                    fx.to(TextsMsg::Close { paths });
                }
            }
        }
    }

    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Frame => self.lay(cx),
            // Панель спрятана: клавиши у дерева уходят редактору.
            Fact::Laid(_) if cx.split.panel == 0.0 && self.browsing() => {
                self.focus(Keys::Editor, fx);
            }
            Fact::Closed { path, .. } => self.closed(path, fx),
            Fact::Moved(old, new) => self.moved(old, new, fx),
            Fact::ProjectClosing => self.close_project(fx),
            Fact::Resynced(state) => {
                self.caret = (state.caret.as_ref()).map(|caret| (caret.path.clone(), caret.caret));
                let gone: Vec<PathBuf> = (self.tabs.iter())
                    .filter(|path| !state.has(path))
                    .cloned()
                    .collect();
                for path in gone {
                    self.closed(&path, fx);
                }
                let new: Vec<PathBuf> = (state.docs.iter())
                    .map(|doc| doc.path.clone())
                    .filter(|path| self.index_of(path).is_none())
                    .collect();
                for path in new {
                    self.open_tab(path, false);
                    self.announce(fx);
                    fx.redraw();
                }
            }
            Fact::Caret(caret) => self.caret = Some((caret.path.clone(), caret.caret)),
            Fact::Reset(part) => {
                self.asked.forget(*part);
                self.copying.forget(*part);
                if *part == Part::Mouse && self.drag.take().is_some_and(|drag| drag.moving) {
                    fx.redraw();
                }
            }
            _ => {}
        }
    }

    fn layers(&self) -> Layers {
        (Layers::default().when(self.drag.is_some(), Layer::Drag))
            .when(self.browsing, Layer::Tree)
            .when(self.is_empty(), Layer::Welcome)
    }

    fn waits_on(&self, part: crate::app::Part) -> bool {
        self.asked.waits_on(part) || self.copying.waits_on(part)
    }

    fn replay(&self, fx: &mut Fx<Self>) {
        let (path, other) = self.showing();
        fx.fact(Fact::Shown {
            path,
            other,
            covered: self.covered,
        });
    }

    /// Шаг доезда вкладок: кадр.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.glide_due()
    }

    /// Нужен кадр: шаг доезда - на его `Fact::Frame`.
    fn on_deadline(&mut self, _: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
        self.gliding = false;
        fx.redraw();
    }

    /// Протяжка вкладки снята; вкладки и панели остаются, показ - тот, что повторит `replay`.
    fn reset_after_panic(&mut self) {
        self.drag = None;
        self.gliding = false;
        (self.asked, self.copying) = (Pending::default(), Pending::default());
        self.tab_animation = TabDragAnimation::default();
        let (path, other) = self.showing();
        self.announced = (path, other, self.covered);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::paint;

    #[test]
    fn reset_after_panic_on_close_keeps_the_tabs_and_their_texts() {
        use crate::app::harness::{Harness, Part, Scene, Step, scenario};
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Panes, Step::Msg("Close"));
            h.key("Ctrl+W");
        };
        let h = scenario!(
            Panes,
            scene: |s: Scene| s.project(&[("a.txt", "а"), ("b.txt", "б")]).open("a.txt").open("b.txt"),
            steps: fall,
        );
        assert_eq!(h.view::<Panes>().len(), 2);
        assert_eq!(h.view::<crate::editor::Texts>().iter().count(), 2);
        h.copies_agree();
    }

    /// Окно без дисплея с вкладками файлов `names` по порядку.
    fn with_tabs(names: &[&str]) -> App {
        let (mut app, _) = crate::app::tests::headless();
        for name in names {
            let dir = crate::infra::util::TempDir::new("panes");
            let path = dir.join(name);
            std::fs::write(&path, name).unwrap();
            let buffer = pepe_core::Buffer::open(&path).unwrap();
            crate::app::tests::add_tab(&mut app, pepe_core::Editor::new(buffer));
        }

        app
    }

    fn names(app: &App) -> Vec<String> {
        (app.parts.panes.tabs.iter())
            .map(|path| crate::infra::util::name(path))
            .collect()
    }

    #[test]
    fn session_tabs_return_to_their_panes_and_carried_tabs_close_their_pane() {
        let mut app = with_tabs(&["c", "a", "b"]);
        let path = |app: &App, index: usize| app.parts.panes.tabs[index].clone();
        app.parts.panes.order = vec![path(&app, 1), path(&app, 2), path(&app, 0)];
        // Слева были a и b, справа c; показана a, в правой - c.
        (app.parts.panes.order_cut, app.parts.panes.order_other) = (Some(2), Some(path(&app, 0)));
        app.parts.panes.active = 1;
        app.within(|parts| &mut parts.panes, |panes, fx| panes.regroup(fx));
        assert_eq!(names(&app), ["a", "b", "c"]);
        assert_eq!(
            (
                app.parts.panes.sides.cut,
                app.parts.panes.active,
                app.parts.panes.sides.other
            ),
            (Some(2), 0, 2)
        );
        // Показанная вкладка уходит в правую панель, слева показана соседка.
        crate::app::tests::carry(&mut app, 0, None);
        assert_eq!(names(&app), ["b", "c", "a"]);
        assert_eq!(
            (
                app.parts.panes.sides.cut,
                app.parts.panes.active,
                app.parts.panes.sides.other
            ),
            (Some(1), 2, 0)
        );
        // Ctrl+Tab листает только свою панель.
        app.pick_tab(msg::Pick::Cycle(1));
        assert_eq!(app.parts.panes.active, 1);
        // Закрыта последняя вкладка левой панели: панель одна.
        app.send(TextsMsg::Drop(vec![path(&app, 0)]));
        assert_eq!(
            (app.parts.panes.sides.cut, names(&app)),
            (None, vec!["c".into(), "a".into()])
        );
        assert_eq!(app.parts.panes.active, 0);
    }

    #[test]
    fn every_tab_move_leaves_the_ghost_with_its_tab_and_the_panes_in_one_state() {
        let state = |app: &App| {
            let ghost = app.parts.panes.tab_animation.ghost.map(|(index, _)| index);
            let shifted = app
                .parts
                .panes
                .tab_animation
                .shifts
                .iter()
                .any(|&shift| shift != (0.0, 0.0));
            let halves = crate::frame::derive::halves(&app.parts).map(|halves| halves.right);
            (
                names(app),
                app.parts.panes.sides.clone(),
                app.parts.panes.active,
                ghost,
                shifted,
                halves,
            )
        };
        // Бросок b на правую половину редактора и перенос b клавишами - одно состояние.
        let mut dropped = with_tabs(&["a", "b", "c"]);
        crate::app::tests::switch(&mut dropped, 1);
        dropped.parts.panes.drag = Some(TabDrag {
            index: 1,
            from: (0.0, 0.0),
            spot: (0.0, 0.0),
            at: (0.0, 0.0),
            moving: true,
            target: Some(TabDrop::Split),
        });
        dropped.parts.panes.tab_animation.ghost = Some((1, (0.0, 0.0)));
        dropped.send(PanesMsg::DragTab(msg::TabDragStep::Drop));
        let mut carried = with_tabs(&["a", "b", "c"]);
        crate::app::tests::switch(&mut carried, 1);
        carried.parts.panes.tab_animation.ghost = Some((1, (0.0, 0.0)));
        crate::app::tests::carry(&mut carried, 1, Some(true));
        assert_eq!(state(&dropped), state(&carried));
        assert_eq!(names(&carried), ["a", "c", "b"]);
        assert_eq!(
            (
                carried.parts.panes.active,
                crate::frame::derive::halves(&carried.parts).map(|h| h.right)
            ),
            (2, Some(true))
        );
        // Призрак брошенной b ещё едет, а a уходит в правую панель: призрак остаётся у b.
        let mut app = with_tabs(&["a", "b", "c"]);
        app.parts.panes.tab_animation.ghost = Some((1, (0.0, 0.0)));
        app.parts.panes.tab_animation.shifts = vec![(4.0, 0.0); 3];
        crate::app::tests::carry(&mut app, 0, None);
        assert_eq!(names(&app), ["b", "c", "a"]);
        assert_eq!(state(&app).3, Some(0));
        assert!(!state(&app).4);
    }

    #[test]
    fn focusing_a_pane_keeps_every_pane_its_tabs_rows_and_shown_tab() {
        let mut app = with_tabs(&["a", "b", "c", "d", "e", "f"]);
        (
            app.parts.panes.sides.cut,
            app.parts.panes.sides.other,
            app.parts.panes.active,
        ) = (Some(3), 5, 1);
        // Левая панель прокручена на ряд и в ней два ряда, правая - на два ряда и их три.
        (app.parts.panes.top, app.parts.panes.sides.other_top) = (1, 2);
        app.parts.panes.rows = (2, 3);
        // Ряды левой и правой панели: верхний ряд, число рядов, показанная вкладка.
        let sides = |app: &App| {
            let rows = app.parts.panes.rows;
            let own = (app.parts.panes.top, rows.0, app.parts.panes.active);
            let other = (
                app.parts.panes.sides.other_top,
                rows.1,
                app.parts.panes.sides.other,
            );
            match app.parts.panes.sides.right(app.parts.panes.active) {
                false => (own, other),
                true => (other, own),
            }
        };
        let before = (names(&app), sides(&app));
        for right in [true, false, false, true, true] {
            app.pick_tab(msg::Pick::Pane(Some(right)));
            assert_eq!(app.parts.panes.sides.right(app.parts.panes.active), right);
            let halves = crate::frame::derive::halves(&app.parts);
            assert_eq!(halves.map(|halves| halves.right), Some(right));
            assert_eq!((names(&app), sides(&app)), before);
        }
    }

    #[test]
    fn dropped_tabs_go_without_a_question_and_the_rest_stay_shown() {
        let mut app = with_tabs(&["a", "b", "c"]);
        let edited = app.parts.panes.tabs[1].clone();
        app.parts.texts[&edited].apply(pepe_core::Command::Insert("x".into()));
        app.parts.panes.active = 2;
        let doomed = [edited.clone(), PathBuf::from("/nowhere")];
        app.send(TextsMsg::Drop(doomed.to_vec()));
        assert_eq!(names(&app), ["a", "c"]);
        assert_eq!(app.parts.panes.active, 1);
    }

    #[test]
    fn any_tab_switch_gives_the_keys_to_the_editor() {
        let mut app = with_tabs(&["a", "b"]);
        app.send(crate::editor::panes::msg::PanesMsg::Focus(
            crate::editor::panes::msg::Keys::Tree,
        ));
        app.pick_tab(msg::Pick::Cycle(1));
        assert_eq!(
            (app.parts.panes.active, app.parts.panes.browsing()),
            (1, false)
        );
        app.send(crate::editor::panes::msg::PanesMsg::Focus(
            crate::editor::panes::msg::Keys::Tree,
        ));
        app.parts.mouse.set_hot(paint::Target::Tab(0, false));
        app.tab();
        assert_eq!(
            (app.parts.panes.active, app.parts.panes.browsing()),
            (0, false)
        );
    }
}
