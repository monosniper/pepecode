//! Панели и вкладки: что показано и кто в редакторе принимает клавиши, ряды вкладок и их
//! протяжка, меню вкладки, пустой редактор.

mod drag;
pub mod msg;
mod sides;
mod strip;
pub mod view;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Cursor, is_outside_project};
use pepe_lib::{
    editor::{
        scroll::wheel_of,
        tabs::{CloseAction, PathForm, TabAction},
    },
    infra::util::{located, name},
    platform,
};
use pepe_ui::{
    draw::base::{self, Island, flag_of},
    draw::{
        self, Display, Look,
        pen::{CRUMBS, EmptyPlace, Pen, Tab as Drawn, tab_cross},
    },
    text::Phrase,
};

use crate::{
    exec::{
        Component, Cx, Due, Family, Frames, KeyRef, Part, Reader, Reply, Seen, Tracked, View,
        feeds,
        input::{Act, Button, Cursor as Pointer, Grab, Input, Source, Tip, TipText, Under},
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, EDITOR, Origin, Place, PlaceId, PlaceView,
            Point, Project, Rect, Stack,
        },
        work::Slot,
    },
    files::view::flagged,
    hints::view::Crumbs,
    layout::view::{Favicon, Rooms},
    popup::{
        Popup,
        msg::{Anchor, Ask, Item, Listing, Picked},
    },
    preview::view::Aside,
    search::view::searching,
    status::msg::StatusMsg,
    texts::{
        msg::TextsMsg,
        view::{Caret, Text},
    },
    vcs::view::{Authors, authors_width, names},
    widget::scroll::Whole,
};
use drag::{Ghost, Held, Shift};
use msg::{Order, PanesEvent, PanesMsg};
use sides::Sides;
use strip::{Strip, page};
use view::{Islands, IslandsView, Landing, Shown, ShownView, Tabs, TabsView, strip, text_area};

/// Протягиваемая вкладка над окном.
const GHOST: AreaRef = AreaRef {
    part: Part::Panes,
    area: AreaId::Ghost,
};

const GLIDE_DEADLINE: &str = "доезд вкладок";

/// Место вопроса меню вкладки.
const MENU: Slot = Slot::new("tab menu");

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

impl View<Shown> for Sides {
    fn view(&self, (): &(), _: &mut Reader) -> ShownView {
        ShownView {
            shown: self.shown.clone(),
            right: self.right,
        }
    }
}

impl View<Tabs> for Sides {
    fn view(&self, (): &(), _: &mut Reader) -> TabsView {
        TabsView {
            rows: self.rows.clone(),
            tops: self.tops,
        }
    }
}

impl View<Islands> for Sides {
    fn view(&self, (): &(), seen: &mut Reader) -> IslandsView {
        let editor = seen.place(&EDITOR).map(|(_, place)| place.rect.area());
        let Some((editor, rooms)) = editor.zip(seen.see::<Rooms>(&())) else {
            return IslandsView::default();
        };
        let (look, fonts) = (seen.look(), seen.fonts());
        let island = |side: usize| {
            let column = rooms.columns[side];
            let area = draw::Area {
                left: column.left,
                width: column.width,
                ..editor
            };
            let rows = page(&self.rows[side], column.width, look, fonts);
            let mut island = Island::new(area, look.scale.ui, rows);
            // Колонка авторов строк показанного - слева от текста.
            let authors = self.shown[side]
                .as_ref()
                .and_then(|it| seen.see::<Authors>(it));
            if let Some(authors) = authors {
                let width = authors_width(*authors, look.scale.ui, column.width);
                island.text.left += width;
                island.text.width -= width;
            }

            (side == 0 || column.width > 0).then_some(island)
        };
        let mut islands = [0, 1].map(island);
        // Предпросмотр справа от текста активной панели.
        let active = usize::from(self.right);
        let aside = seen.see::<Aside>(&()).cloned().flatten();
        let place = aside.zip(islands[active]).map(|(aside, island)| {
            let (cut, place, gap) = base::aside(island, aside.share, aside.apart, look.scale.ui);
            islands[active] = Some(cut);
            (place, gap)
        });
        // Полоса крошек показанного - внизу острова под текстом и колонкой авторов.
        for (side, island) in islands.iter_mut().enumerate() {
            let crumbs = self.shown[side]
                .as_ref()
                .and_then(|it| seen.see::<Crumbs>(it));
            if let (Some(island), Some(_)) = (island, crumbs) {
                let height = look.scale.size(CRUMBS).min(island.text.height);
                island.text.height -= height;
            }
        }

        IslandsView(islands, place)
    }
}

impl View<Area> for Sides {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            active: self.active().cloned().map(text_area),
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}

impl View<Place> for Tab {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> PlaceView {
        let is = |it: &Option<PathBuf>| it.as_ref() == Some(path);
        let side = (seen.see::<Shown>(&())).and_then(|shown| shown.shown.iter().position(is));
        let island = side
            .zip(seen.see::<Islands>(&()))
            .and_then(|(side, islands)| islands.0[side]);
        let text = island.map(|island| Rect::from(island.text));

        text.unwrap_or_default().into()
    }
}

impl View<Area> for Band {
    fn view(&self, _: &bool, _: &mut Reader) -> AreaView {
        AreaView::plain(AreaKind::Pane)
    }
}

impl View<Place> for Band {
    fn view(&self, right: &bool, seen: &mut Reader) -> PlaceView {
        let island = (seen.see::<Islands>(&())).and_then(|islands| islands.0[usize::from(*right)]);
        let tabs = island.map(|island| Rect::from(island.tabs));

        tabs.unwrap_or_default().into()
    }
}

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

    /// Закрывает вкладки по пункту `action` вкладки `path`.
    fn close(&self, path: &PathBuf, action: CloseAction, cx: &mut Cx<Self>) {
        let paths = (self.sides.get(&())).map_or_else(Vec::new, |it| it.closing(path, action));
        if !paths.is_empty() {
            cx.to(TextsMsg::Close { paths });
        }
    }

    /// Путь вкладки `path` в виде `form` - в буфер обмена.
    fn copy_path(path: &Path, form: PathForm, cx: &mut Cx<Self>) {
        let root = cx.see::<Project>(&()).map_or(Path::new(""), |root| root);
        let text = form.of(path, root);
        cx.to(StatusMsg::Done(Phrase::CopiedText(&text).to_string()));
        cx.copy(text);
    }

    /// Ряды полос под их ширину: свои прокручены на `shift`, а с `show` виден ряд показанной; у
    /// другой панели он виден всегда.
    fn roll(&mut self, shift: isize, show: bool, cx: &mut Cx<Self>) {
        let Some(sides) = self.sides.get(&()) else {
            return;
        };
        let strips = self.strips(&cx.seen());
        let mut tops = sides.tops;
        for (side, strip) in strips.iter().enumerate() {
            let (Some(strip), own) = (strip, side == sides.own()) else {
                continue;
            };
            let shown = sides.shown[side].as_ref();
            let at = shown.and_then(|path| sides.rows[side].iter().position(|it| it == path));
            let shift = if own { shift } else { 0 };
            tops[side] = strip.rolled(shift, at.filter(|_| show || !own));
        }
        if tops != sides.tops
            && let Some(sides) = self.sides.get_mut(&(), cx)
        {
            sides.tops = tops;
        }
    }

    /// Вкладка `at` полосы `right`.
    fn tab(&self, right: bool, at: usize) -> Option<PathBuf> {
        let sides = self.sides.get(&())?;

        sides.rows[usize::from(right)].get(at).cloned()
    }

    /// Нажатие в полосе вкладок: клавиши - её панели. Вкладка показывается, и её можно понести;
    /// знак закрытия закрывает, правая кнопка открывает меню.
    fn press(
        &mut self,
        right: bool,
        (at, source): (Point, Source),
        button: Button,
        cx: &mut Cx<Self>,
    ) {
        let Source::Tab { index, cross, .. } = source else {
            self.go(cx, |sides| sides.select(right));
            return cx.focus(EDITOR);
        };
        let Some(path) = self.tab(right, index) else {
            return;
        };
        match button {
            Button::Left if cross => {
                self.go(cx, |sides| sides.select(right));
                self.close(&path, CloseAction::This, cx);
            }
            Button::Left => {
                self.take(path.clone(), at, cx);
                self.go(cx, |sides| sides.show(&path));
                cx.grab(Grab::Carry);
            }
            Button::Right => {
                self.go(cx, |sides| sides.select(right));
                self.menu(&path, right, (at, source), cx);
            }
            _ => return,
        }
        cx.focus(EDITOR);
    }

    /// Правая кнопка на поле редактора в точке `at`: клавиши - панели под ней, меню - её текста.
    fn around(&mut self, at: Point, cx: &mut Cx<Self>) {
        let right = cx.see::<Rooms>(&()).is_some_and(|rooms| {
            let column = rooms.columns[1];

            column.width > 0 && at.x >= column.left as f64
        });
        self.go(cx, |sides| sides.select(right));
        cx.focus(EDITOR);
        if let Some(path) = self.shown() {
            cx.to(TextsMsg::Menu { path, at });
        }
    }

    fn menu(&self, path: &PathBuf, right: bool, (at, source): (Point, Source), cx: &mut Cx<Self>) {
        let Some(opened) = self.tabs.get(path).map(|tab| tab.opened) else {
            return;
        };
        let item = |action: &TabAction| {
            let (text, key) = action.label(right);

            Item {
                text: text.into(),
                key: Some(key),
                ..Item::default()
            }
        };
        let act = Act::Menu;
        let listing = Listing {
            origin: Some(Origin { act, source }),
            anchor: Anchor::Point(at),
            items: TabAction::ALL.iter().map(item).collect(),
            tall: false,
            places: None,
        };
        cx.ask::<Popup>(Ask::Menu(listing), MENU, move |answer| PanesMsg::Picked {
            opened,
            answer,
        });
    }

    /// Выбран пункт меню вкладки `opened`, если она ещё открыта.
    fn picked(&mut self, opened: u64, item: usize, cx: &mut Cx<Self>) {
        let tab = self.tabs.iter().find(|(_, tab)| tab.opened == opened);
        let path = tab.map(|(path, _)| path.clone());
        let Some((path, action)) = path.zip(TabAction::ALL.get(item)) else {
            return;
        };
        match *action {
            TabAction::Carry => self.carry(&path, None, cx),
            TabAction::Path(form) => Self::copy_path(&path, form, cx),
            TabAction::Close | TabAction::Others | TabAction::Right | TabAction::All => {
                if let Some(action) = action.close() {
                    self.close(&path, action, cx);
                }
            }
        }
    }

    /// Вкладки полосы `right` на экране в `now`: номер в ряду и место от угла полосы.
    fn laid(
        &self,
        right: bool,
        now: Instant,
        seen: &Seen,
    ) -> Vec<(usize, &PathBuf, pepe_ui::draw::base::Rect)> {
        let side = usize::from(right);
        let strip: Option<Strip> = self.strips(seen).into_iter().nth(side).flatten();
        let Some((strip, sides)) = strip.zip(self.sides.get(&())) else {
            return Vec::new();
        };
        let hidden = self.ghost.get(&()).map(|ghost| &ghost.path);
        let row = sides.rows[side].iter().enumerate();
        let row = row.filter(|(_, path)| Some(*path) != hidden);

        row.filter_map(|(at, path)| {
            let shift = self.tabs.get(path)?.shift.at(now);

            Some((at, path, strip.rect(at, shift)?))
        })
        .collect()
    }

    /// Вкладка `path` для рисования на месте `rect`.
    fn drawn<'a>(
        path: &'a Path,
        name: &'a str,
        rect: pepe_ui::draw::base::Rect,
        seen: &Seen<'a>,
    ) -> Drawn<'a> {
        let root = seen.see::<Project>(&()).map_or(Path::new(""), |root| root);

        Drawn {
            name,
            rect,
            dirty: (seen.see::<Text>(&path.to_owned())).is_some_and(|text| text.dirty),
            outside: is_outside_project(path, root),
            tint: names(seen).map(|names| (path, names)),
            flagged: flag_of(flagged(seen), path, false),
            shown: false,
            lit: false,
            closing: false,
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
