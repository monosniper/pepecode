//! Панели и вкладки: что показано и кто в редакторе принимает клавиши, ряды вкладок и их
//! протяжка, меню вкладки, пустой редактор.

mod band;
mod drag;
mod menu;
pub mod msg;
mod places;
mod sides;
mod strip;
pub mod view;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::Cursor;
use pepe_lib::{
    editor::scroll::wheel_of,
    infra::util::{located, name},
    platform,
};
use pepe_ui::draw::{
    self, Display, Look,
    pen::{EmptyPlace, Pen, Tab as Drawn, tab_cross},
};

use crate::{
    exec::{
        Component, Cx, Due, Family, Frames, KeyRef, Part, Reply, Seen, Tracked, feeds,
        input::{Act, Button, Cursor as Pointer, Input, Source, Tip, TipText, Under},
        view::{Area, AreaId, AreaRef, EDITOR, Place, PlaceId, Point, Project, Rect, Stack},
    },
    layout::view::Favicon,
    popup::msg::Picked,
    search::view::searching,
    texts::{
        msg::TextsMsg,
        view::{Caret, Text},
    },
    widget::scroll::Whole,
};
use drag::{Ghost, Held, Shift};
use msg::{Order, PanesEvent, PanesMsg};
use sides::Sides;
use view::{Islands, Landing, Shown, Tabs, strip};

/// Протягиваемая вкладка над окном.
const GHOST: AreaRef = AreaRef {
    part: Part::Panes,
    area: AreaId::Ghost,
};

const GLIDE_DEADLINE: &str = "доезд вкладок";

/// Вкладка файла; место её в ряду - у панелей.
struct Tab {
    /// Какое это открытие файла: по нему вкладка узнаёт переименованный текст.
    opened: u64,
    /// Поставлена туда, куда просили.
    placed: bool,
    shift: Shift,
}

impl Tab {
    fn new(opened: u64) -> Self {
        Tab {
            opened,
            placed: false,
            shift: Shift::default(),
        }
    }
}

/// Полоса вкладок панели.
struct Band;

pub struct Panes {
    sides: Tracked<Sides>,
    tabs: Tracked<Tab>,
    bands: Tracked<Band>,
    ghost: Tracked<Ghost>,
    held: Option<Held>,
    wheel: Whole,
    /// Порядок вкладок прошлого сеанса, пока его тексты читаются.
    order: Option<Order>,
}

feeds! { Panes {
    sides: Sides[id: ()] => {
        Shown(id),
        Tabs(id),
        Islands(id),
        Area(AreaRef { part: Part::Panes, area: AreaId::Editor }),
    }
    tabs: Tab[path: PathBuf] => {
        Place(PlaceId { area: AreaRef { part: Part::Texts, area: AreaId::Text(path) }, by: EDITOR }),
    }
    bands: Band[right: bool] => {
        Area(AreaRef { part: Part::Panes, area: AreaId::Strip { right } }),
        Place(PlaceId { area: AreaRef { part: Part::Panes, area: AreaId::Strip { right } }, by: EDITOR }),
    }
    ghost: Ghost[id: ()] => {
        Landing(id),
        Area(GHOST),
        Place(PlaceId { area: GHOST, by: GHOST }),
    }
} }

impl Default for Panes {
    fn default() -> Self {
        Panes {
            sides: Tracked::starting([((), Sides::default())]),
            tabs: Tracked::default(),
            bands: Tracked::starting([(false, Band), (true, Band)]),
            ghost: Tracked::default(),
            held: None,
            wheel: Whole::default(),
            order: None,
        }
    }
}

impl Panes {
    /// Вкладки - по открытым текстам: закрытого нет, переименованного - под новым именем на
    /// прежнем месте, появившегося - заведена.
    fn follow(&mut self, cx: &mut Cx<Self>) {
        let shown = |panes: &Self| panes.sides.get(&()).map(|sides| sides.shown.clone());
        let before = shown(self);
        let texts: BTreeMap<u64, &PathBuf> = cx
            .ids::<Text>()
            .filter_map(|path| Some((cx.see::<Text>(path)?.opened, path)))
            .collect();
        let mut stale: Vec<(PathBuf, Option<&PathBuf>)> = self
            .tabs
            .iter()
            .map(|(path, tab)| (path.clone(), texts.get(&tab.opened).copied()))
            .filter(|(path, now)| *now != Some(path))
            .collect();
        // Закрытые прежде: их имя мог занять переименованный.
        stale.sort_by_key(|(_, now)| now.is_some());
        for (path, now) in stale {
            // Вкладка - после места в ряду: оборванное сводится заново целиком.
            if let Some(sides) = self.sides.get_mut(&(), cx) {
                match now {
                    Some(now) => sides.rename(&path, now),
                    None => sides.close(&path),
                }
            }
            match now {
                Some(now) => {
                    self.tabs.rename(&path, now.clone(), cx);
                    self.renamed(&path, now, cx);
                }
                None => {
                    self.tabs.remove(&path, cx);
                    self.forget(&path, cx);
                }
            }
        }
        let mut added = Vec::new();
        for (opened, path) in texts {
            if self.tabs.get(path).is_some() {
                continue;
            }
            if let Some(sides) = self.sides.get_mut(&(), cx) {
                sides.add(path.clone());
            }
            let mut tab = Tab::new(opened);
            // Вкладку прошлого сеанса ставит его порядок.
            tab.placed =
                (self.order.iter()).any(|order| order.rows.iter().flatten().any(|it| it == path));
            self.tabs.insert(path.clone(), tab, cx);
            added.push(path.clone());
        }
        // Вкладки сеанса встают перед показанной: ряды - снова к ней.
        let mut regrouped = false;
        if let Some(order) = &self.order
            && !added.is_empty()
            && let Some(sides) = self.sides.get_mut(&(), cx)
        {
            sides.regroup(order, &added);
            regrouped = true;
        }
        if shown(self) != before || regrouped {
            cx.to(PanesMsg::Reveal);
        }
    }

    /// Файл активной панели.
    fn shown(&self) -> Option<PathBuf> {
        self.sides.get(&())?.active().cloned()
    }

    #[cfg(test)]
    pub(crate) fn opened(&self) -> Vec<(PathBuf, u64)> {
        let tabs = self.tabs.iter();

        tabs.map(|(path, tab)| (path.clone(), tab.opened)).collect()
    }

    /// Вкладки панелей по порядку.
    #[cfg(test)]
    pub(crate) fn rows(&self) -> [Vec<PathBuf>; 2] {
        (self.sides.get(&())).map_or(Default::default(), |sides| sides.rows.clone())
    }

    /// Место, с которого уходят: файл активной панели и курсор в нём.
    fn here(&self, cx: &Cx<Self>) -> Option<(PathBuf, Cursor)> {
        let path = self.shown()?;
        let cursor = cx.see::<Caret>(&path)?.cursor;

        Some((path, cursor))
    }

    /// Пользователь выбирает вкладку или панель: сменился активный файл - он ушёл с прежнего.
    fn go(&mut self, cx: &mut Cx<Self>, step: impl FnOnce(&mut Sides)) {
        let here = self.here(cx);
        let Some(sides) = self.sides.get_mut(&(), cx) else {
            return;
        };
        step(sides);
        let now = sides.active();
        if let Some((path, cursor)) = here.filter(|(path, _)| Some(path) != now) {
            let searching = searching(&cx.seen());
            cx.emit(PanesEvent::Left {
                from: (path, cursor),
                searching,
            });
            cx.to(PanesMsg::Reveal);
        }
    }

    fn put(&mut self, path: PathBuf, aside: bool, (show, stay): (bool, bool), cx: &mut Cx<Self>) {
        let Some(placed) = self.tabs.get(&path).map(|tab| tab.placed) else {
            return;
        };
        let here = |sides: &Sides| {
            sides
                .find(&path)
                .is_some_and(|(side, _)| side == sides.own())
        };
        if placed && aside && self.sides.get(&()).is_some_and(here) {
            self.carry(&path, None, cx);
        }
        if let Some(sides) = self.sides.get_mut(&(), cx) {
            if !placed {
                sides.put(&path, aside);
            }
            if show {
                sides.show(&path);
            }
        }
        if !placed && let Some(tab) = self.tabs.get_mut(&path, cx) {
            tab.placed = true;
        }
        if show {
            cx.to(PanesMsg::Reveal);
            if !stay {
                cx.focus(EDITOR);
            }
        }
    }

    /// Вкладка `path` уходит в другую панель (`to` - в правую или левую, `None` - в соседнюю);
    /// переносить некуда - ничего.
    fn carry(&mut self, path: &PathBuf, to: Option<bool>, cx: &mut Cx<Self>) {
        if self
            .sides
            .get_mut(&(), cx)
            .is_some_and(|sides| sides.carry(path, to))
        {
            self.settle(cx);
            cx.to(PanesMsg::Reveal);
            cx.focus(EDITOR);
        }
    }

    /// Место пустого редактора и его частей; есть вкладка или нет проекта - `None`.
    fn empty(&self, pen: &Pen, seen: &Seen) -> Option<(draw::Area, EmptyPlace)> {
        let project = seen.see::<Project>(&())?;
        let none = self.sides.get(&())?.rows[0].is_empty();
        let island = seen.see::<Islands>(&())?.0[0]?;
        let there = none && !project.as_os_str().is_empty();

        there.then(|| (island.text, EmptyPlace::new(pen, island.text)))
    }
}

/// Клавиши - у редактора, у предпросмотра рядом с текстом (у main выделение в нём клавиш у
/// редактора не отнимает) или у строки ввода, взявшей их у них, а не у панели рядом.
fn focused(seen: &Seen) -> bool {
    let stack = seen.see::<Stack>(&());

    stack.is_none_or(|stack| *stack.ground() == EDITOR || stack.ground().part == Part::Preview)
}

impl Component for Panes {
    const PART: Part = Part::Panes;
    const WATCHES: &'static [Family] = &[Family::Text, Family::Rooms, Family::Style];
    type Msg = PanesMsg;
    type Event = PanesEvent;

    fn handle(&mut self, msg: PanesMsg, cx: &mut Cx<Self>) {
        match msg {
            PanesMsg::Put {
                path,
                aside,
                show,
                stay,
                settled,
            } => {
                self.put(path, aside, (show, stay), cx);
                if settled {
                    self.order = None;
                }
            }
            PanesMsg::Resume(order) => self.order = Some(order),
            PanesMsg::Close(action) => {
                if let Some(path) = self.shown() {
                    self.close(&path, action, cx);
                }
            }
            PanesMsg::SaveShown => {
                if let Some(path) = self.shown() {
                    let (paths, over) = (vec![path], false);
                    cx.to(TextsMsg::Save { paths, over });
                }
            }
            PanesMsg::Side { right } => {
                let other = |sides: &Sides| !sides.alone() && sides.right != right;
                if self.sides.get(&()).is_some_and(other) {
                    self.go(cx, |sides| sides.select(right));
                    cx.focus(EDITOR);
                }
            }
            PanesMsg::Cycle(step) => {
                if let Some(path) = self.sides.get(&()).and_then(|it| it.cycled(step)) {
                    self.go(cx, |sides| sides.show(&path));
                    cx.focus(EDITOR);
                }
            }
            PanesMsg::Carry { right } => {
                if let Some(path) = self.shown() {
                    self.carry(&path, Some(right), cx);
                }
            }
            PanesMsg::CopyPath(form) => {
                if let Some(path) = self.shown() {
                    Self::copy_path(&path, form, cx);
                }
            }
            PanesMsg::Picked { opened, answer } => {
                if let Reply::Answered(Picked::Item { item, .. }) = answer {
                    self.picked(opened, item, cx);
                }
            }
            PanesMsg::Reveal => self.roll(0, true, cx),
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match (area, input) {
            (
                AreaId::Editor,
                Input::Activate(AreaRef {
                    area: AreaId::Text(path),
                    ..
                }),
            ) => self.go(cx, |sides| sides.show(&path)),
            (
                AreaId::Strip { right },
                Input::Pointer {
                    at, button, source, ..
                },
            ) => self.press(*right, (at, source), button, cx),
            (
                AreaId::Editor,
                Input::Pointer {
                    at,
                    button: Button::Right,
                    source: Source::Around,
                    ..
                },
            ) => self.around(at, cx),
            (AreaId::Strip { .. }, Input::Drag { at, .. }) => self.pull(at, cx),
            (AreaId::Strip { .. }, Input::Drop { .. }) => self.release(false, cx),
            (AreaId::Strip { .. }, Input::Cancel(_)) => self.release(true, cx),
            // Листаются ряды панели с клавишами.
            (AreaId::Strip { right }, Input::Wheel { delta, phase, .. }) => {
                let own = self.sides.get(&()).is_some_and(|it| it.right == *right);
                let wheel = wheel_of(delta, phase, cx.look().line() as f64);
                if own {
                    let rows = self.wheel.wheel(wheel);
                    self.roll(rows, false, cx);
                }
            }
            _ => {}
        }
    }

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        match key {
            KeyRef::Rooms(()) | KeyRef::Style(()) => self.roll(0, false, cx),
            _ => self.follow(cx),
        }
    }

    fn under(&self, area: &AreaId, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        let hand = |act, source| Under {
            act,
            source,
            cursor: Pointer::Pointer,
            ..Under::default()
        };
        match area {
            AreaId::Strip { right } => {
                let band = strip(*right);
                let place = seen.place(&band)?.1.rect;
                let point = (at.x - place.x, at.y - place.y);
                let mut tabs = self.laid(*right, now, seen).into_iter().rev();
                let Some((index, path, rect)) = tabs.find(|(.., rect)| rect.contains(point)) else {
                    return Some(Under::default());
                };
                let cross = tab_cross(rect, seen.look().scale.ui).contains(point);
                let spot = Rect::new(
                    place.x + f64::from(rect.left),
                    place.y + f64::from(rect.top),
                    rect.width.into(),
                    rect.height as f64,
                );
                // Нажатую вкладку повели - подсказки нет.
                let pulled = self.held.as_ref().is_some_and(|held| held.from != at);
                let tip = (!cross && !pulled).then(|| {
                    let root = seen.see::<Project>(&()).map_or(Path::new(""), |root| root);
                    let home = platform::home().unwrap_or_default();
                    let text = TipText::Text(located(path, root, &home).into());

                    Tip { text, spot }
                });
                let source = Source::Tab {
                    right: *right,
                    index,
                    cross,
                };

                Some(Under {
                    menu: Some(Act::Menu),
                    spot: (index, usize::from(cross)),
                    tip,
                    ..hand(None, source)
                })
            }
            AreaId::Editor => {
                let mut out = Display::default();
                let (look, fonts) = (seen.look(), seen.fonts());
                let pen = Pen {
                    out: &mut out,
                    look,
                    fonts,
                };
                // Поле вокруг текста: правая кнопка - меню показанного текста, как у main.
                let Some((area, place)) = self.empty(&pen, seen) else {
                    return Some(Under {
                        menu: Some(Act::Menu),
                        source: Source::Around,
                        ..Under::default()
                    });
                };
                let at = (at.x - area.left as f64, at.y - area.top as f64);

                Some(match place.under(at) {
                    Some(act) => hand(Some(Act::Key(act)), Source::Empty(act)),
                    None if place.logo.contains(at) => Under {
                        source: Source::Logo,
                        ..Under::default()
                    },
                    None => Under::default(),
                })
            }
            _ => None,
        }
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        now: Instant,
        look: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        let fonts = seen.fonts();
        let pen = &mut Pen { out, look, fonts };
        match area {
            AreaId::Strip { right } => {
                let Some(sides) = self.sides.get(&()) else {
                    return;
                };
                let shown = sides.shown[usize::from(*right)].as_ref();
                let hot = seen.hot(&strip(*right));
                let tabs = self.laid(*right, now, seen);
                let names: Vec<String> = tabs.iter().map(|(_, path, _)| name(path)).collect();
                let tabs = tabs.iter().zip(&names).map(|(&(at, path, rect), name)| {
                    let lit = match hot {
                        Some(Source::Tab { index, cross, .. }) if index == at => Some(cross),
                        _ => None,
                    };

                    Drawn {
                        shown: shown == Some(path),
                        lit: lit.is_some(),
                        closing: lit == Some(true),
                        ..Self::drawn(path, name, rect, seen)
                    }
                });
                let tabs: Vec<Drawn> = tabs.collect();
                let focused = *right == sides.right && focused(seen);
                let area = rect.area();
                pen.part(area, |pen| pen.tabs(area, &tabs, focused));
            }
            AreaId::Editor => {
                if let Some((area, place)) = self.empty(pen, seen) {
                    let (lit, calm) = match seen.hot(&EDITOR) {
                        Some(Source::Empty(act)) => (Some(act), true),
                        hot => (None, hot != Some(Source::Logo)),
                    };
                    let logo = seen.see::<Favicon>(&()).map(|icon| (&*icon.0, calm));
                    pen.part(area, |pen| place.paint(pen, lit, logo));
                }
            }
            AreaId::Ghost => {
                if let Some(ghost) = self.ghost.get(&()) {
                    let rect = pepe_ui::draw::base::Rect {
                        left: rect.x as f32,
                        top: (rect.y as f32).round() as i32,
                        width: rect.width as f32,
                        height: rect.height as usize,
                    };
                    let name = name(&ghost.path);
                    pen.tab_ghost(Drawn {
                        shown: true,
                        ..Self::drawn(&ghost.path, &name, rect, seen)
                    });
                }
            }
            _ => {}
        }
    }

    /// Доезды соседей и отпущенной вкладки.
    fn next_deadline(&self, now: Instant, seen: &Seen) -> Option<Due> {
        let at = self.moving(now).chain(self.landed(seen)).min()?;
        let (frames, why) = (Frames::Until, GLIDE_DEADLINE);

        Some(Due { at, frames, why })
    }

    /// Отпущенная вкладка на месте: дальше её рисует полоса.
    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self.landed(&cx.seen()).is_some_and(|at| at <= cx.now) {
            self.ghost.remove(&(), cx);
        }
    }

    /// Вкладки и показанное остаются, протяжка отменена.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Panes {
            sides: std::mem::take(&mut self.sides),
            tabs: std::mem::take(&mut self.tabs),
            ..Panes::default()
        };
        self.settle(cx);
    }
}
