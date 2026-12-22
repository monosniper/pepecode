//! Панели и вкладки: что показано и у кого в редакторе фокус, ряды вкладок и их
//! перетаскивание, меню вкладки, пустой редактор.

mod drag;
mod menu;
pub mod msg;
mod places;
mod state;
mod tab_bar;
mod tab_bar_layout;
pub mod view;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Instant,
};

use drag::{DraggedTab, PressedTab, TabShift};
use msg::{PanesEvent, PanesMsg, TabOrder};
use pepe_core::TextPosition;
use pepe_lib::{
    editor::scroll::wheel_of,
    infra::util::{display_path, name},
    platform,
};
use pepe_ui::draw::{
    self, DrawList, UiStyle,
    parts::{NoFilesLayout, Painter, Tab, tab_cross},
};
use state::PanesState;
use view::{NewPanePreview, PaneRects, ShownFiles, Tabs, tab_bar_area};

use crate::{
    exec::{
        Component, ComponentId, Cx, Deadline, RedrawNeed, Reply, TrackedMap, ViewId, ViewReader,
        ViewTypeId,
        input::{Action, Button, CursorIcon, HitInfo, HitSpot, Input, TooltipContent, TooltipText},
        view::{Area, AreaId, AreaKey, EDITOR, Place, PlaceId, Point, Project, Rect, Stack},
        views_from_state,
    },
    layout::view::Favicon,
    popup::msg::PopupAnswer,
    search::view::is_searching,
    texts::{
        msg::TextsMsg,
        view::{Caret, Text},
    },
    widget::scroll::RowScroll,
};

/// Перетаскиваемая вкладка над окном.
const DRAGGED_TAB_AREA: AreaKey = AreaKey {
    component: ComponentId::Panes,
    area: AreaId::DragPreview,
};

const TAB_MOVE_DEADLINE: &str = "движение вкладок";

/// Вкладка файла; место её в ряду - у панелей.
struct TabState {
    /// Какое это открытие файла: по нему вкладка узнаёт переименованный текст.
    opened: u64,
    /// Поставлена туда, куда просили.
    is_placed: bool,
    shift: TabShift,
}

impl TabState {
    fn new(opened: u64) -> Self {
        TabState {
            opened,
            is_placed: false,
            shift: TabShift::default(),
        }
    }
}

/// Полоса вкладок панели.
struct TabBar;

pub struct Panes {
    state: TrackedMap<PanesState>,
    tabs: TrackedMap<TabState>,
    tab_bars: TrackedMap<TabBar>,
    dragged_tab: TrackedMap<DraggedTab>,
    pressed_tab: Option<PressedTab>,
    wheel: RowScroll,
    /// Порядок вкладок прошлого сеанса, пока его тексты читаются.
    saved_tabs: Option<TabOrder>,
}

views_from_state! { Panes {
    state: PanesState[id: ()] => {
        ShownFiles(id),
        Tabs(id),
        PaneRects(id),
        Area(AreaKey { component: ComponentId::Panes, area: AreaId::Editor }),
    }
    tabs: TabState[path: PathBuf] => {
        Place(PlaceId { area: AreaKey { component: ComponentId::Texts, area: AreaId::Text(path) }, parent: EDITOR }),
    }
    tab_bars: TabBar[right: bool] => {
        Area(AreaKey { component: ComponentId::Panes, area: AreaId::TabBar { right } }),
        Place(PlaceId { area: AreaKey { component: ComponentId::Panes, area: AreaId::TabBar { right } }, parent: EDITOR }),
    }
    dragged_tab: DraggedTab[id: ()] => {
        NewPanePreview(id),
        Area(DRAGGED_TAB_AREA),
        Place(PlaceId { area: DRAGGED_TAB_AREA, parent: DRAGGED_TAB_AREA }),
    }
} }

impl Default for Panes {
    fn default() -> Self {
        Panes {
            state: TrackedMap::with_initial([((), PanesState::default())]),
            tabs: TrackedMap::default(),
            tab_bars: TrackedMap::with_initial([(false, TabBar), (true, TabBar)]),
            dragged_tab: TrackedMap::default(),
            pressed_tab: None,
            wheel: RowScroll::default(),
            saved_tabs: None,
        }
    }
}

impl Panes {
    /// Вкладки - по открытым текстам: закрытого нет, переименованного - под новым именем на
    /// прежнем месте, появившегося - заведена.
    fn sync_with_texts(&mut self, cx: &mut Cx<Self>) {
        let shown = |panes: &Self| panes.state.get(&()).map(|sides| sides.shown.clone());
        let before = shown(self);
        let texts: BTreeMap<u64, &PathBuf> = cx
            .ids::<Text>()
            .filter_map(|path| Some((cx.read::<Text>(path)?.opened, path)))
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
            // Вкладка - после места в ряду: после прерванной доставки сводится заново целиком.
            if let Some(sides) = self.state.get_mut(&(), cx) {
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
            if let Some(sides) = self.state.get_mut(&(), cx) {
                sides.add(path.clone());
            }
            let mut tab = TabState::new(opened);
            // Вкладку прошлого сеанса ставит его порядок.
            tab.is_placed = (self.saved_tabs.iter())
                .any(|order| order.tabs.iter().flatten().any(|it| it == path));
            self.tabs.insert(path.clone(), tab, cx);
            added.push(path.clone());
        }
        // Вкладки сеанса встают перед показанной: ряды - снова к ней.
        let mut regrouped = false;
        if let Some(order) = &self.saved_tabs
            && !added.is_empty()
            && let Some(sides) = self.state.get_mut(&(), cx)
        {
            sides.restore_order(order, &added);
            regrouped = true;
        }
        if shown(self) != before || regrouped {
            cx.send(PanesMsg::Reveal);
        }
    }

    /// Файл активной панели.
    fn shown(&self) -> Option<PathBuf> {
        self.state.get(&())?.active().cloned()
    }

    #[cfg(test)]
    pub(crate) fn opened(&self) -> Vec<(PathBuf, u64)> {
        let tabs = self.tabs.iter();

        tabs.map(|(path, tab)| (path.clone(), tab.opened)).collect()
    }

    /// Вкладки панелей по порядку.
    #[cfg(test)]
    pub(crate) fn rows(&self) -> [Vec<PathBuf>; 2] {
        (self.state.get(&())).map_or(Default::default(), |sides| sides.tabs.clone())
    }

    /// Место, с которого уходят: файл активной панели и курсор в нём.
    fn current_location(&self, cx: &Cx<Self>) -> Option<(PathBuf, TextPosition)> {
        let path = self.shown()?;
        let position = cx.read::<Caret>(&path)?.position;

        Some((path, position))
    }

    /// Пользователь выбирает вкладку или панель: сменился активный файл - он ушёл с прежнего.
    fn switch_tab(&mut self, cx: &mut Cx<Self>, step: impl FnOnce(&mut PanesState)) {
        let here = self.current_location(cx);
        let Some(sides) = self.state.get_mut(&(), cx) else {
            return;
        };
        step(sides);
        let now = sides.active();
        if let Some((path, position)) = here.filter(|(path, _)| Some(path) != now) {
            let searching = is_searching(&cx.views());
            cx.emit(PanesEvent::LocationLeft {
                from: (path, position),
                searching,
            });
            cx.send(PanesMsg::Reveal);
        }
    }

    fn place_tab(
        &mut self,
        path: PathBuf,
        aside: bool,
        (show, stay): (bool, bool),
        cx: &mut Cx<Self>,
    ) {
        let Some(placed) = self.tabs.get(&path).map(|tab| tab.is_placed) else {
            return;
        };
        let here = |sides: &PanesState| {
            sides
                .find(&path)
                .is_some_and(|(side, _)| side == sides.active_index())
        };
        if placed && aside && self.state.get(&()).is_some_and(here) {
            self.move_to_pane(&path, None, cx);
        }
        if let Some(sides) = self.state.get_mut(&(), cx) {
            if !placed {
                sides.place_tab(&path, aside);
            }
            if show {
                sides.show(&path);
            }
        }
        if !placed && let Some(tab) = self.tabs.get_mut(&path, cx) {
            tab.is_placed = true;
        }
        if show {
            cx.send(PanesMsg::Reveal);
            if !stay {
                cx.focus(EDITOR);
            }
        }
    }

    /// Вкладка `path` уходит в другую панель (`to` - в правую или левую, `None` - в соседнюю);
    /// переносить некуда - ничего.
    fn move_to_pane(&mut self, path: &PathBuf, to: Option<bool>, cx: &mut Cx<Self>) {
        if self
            .state
            .get_mut(&(), cx)
            .is_some_and(|sides| sides.move_to_pane(path, to))
        {
            self.reset_shifts(cx);
            cx.send(PanesMsg::Reveal);
            cx.focus(EDITOR);
        }
    }

    /// Место пустого редактора и его частей; есть вкладка или нет проекта - `None`.
    fn empty_editor(
        &self,
        painter: &Painter,
        views: &ViewReader,
    ) -> Option<(draw::PixelRect, NoFilesLayout)> {
        let project = views.read::<Project>(&())?;
        let none = self.state.get(&())?.tabs[0].is_empty();
        let pane = views.read::<PaneRects>(&())?.0[0]?;
        let there = none && !project.as_os_str().is_empty();

        there.then(|| (pane.text, NoFilesLayout::new(painter, pane.text)))
    }
}

/// Фокус - у редактора, у предпросмотра рядом с текстом (выделение в нём фокус у редактора
/// не отнимает) или у строки ввода, взявшей его у них, а не у панели рядом.
fn is_editor_focused(views: &ViewReader) -> bool {
    let stack = views.read::<Stack>(&());

    stack.is_none_or(|stack| {
        *stack.focus_without_input() == EDITOR
            || stack.focus_without_input().component == ComponentId::Preview
    })
}

impl Component for Panes {
    const ID: ComponentId = ComponentId::Panes;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Text,
        ViewTypeId::WindowLayout,
        ViewTypeId::Style,
    ];
    type Msg = PanesMsg;
    type Event = PanesEvent;

    fn handle(&mut self, msg: PanesMsg, cx: &mut Cx<Self>) {
        match msg {
            PanesMsg::PlaceTab {
                path,
                in_other_pane: aside,
                show,
                keep_focus: stay,
                restore_done: settled,
            } => {
                self.place_tab(path, aside, (show, stay), cx);
                if settled {
                    self.saved_tabs = None;
                }
            }
            PanesMsg::RestoreOrder(order) => self.saved_tabs = Some(order),
            PanesMsg::Close(action) => {
                if let Some(path) = self.shown() {
                    self.close(&path, action, cx);
                }
            }
            PanesMsg::SaveShown => {
                if let Some(path) = self.shown() {
                    let (paths, over) = (vec![path], false);
                    cx.send(TextsMsg::Save {
                        paths,
                        overwrite: over,
                    });
                }
            }
            PanesMsg::FocusPane { right } => {
                let other = |sides: &PanesState| !sides.is_single() && sides.right_active != right;
                if self.state.get(&()).is_some_and(other) {
                    self.switch_tab(cx, |sides| sides.select(right));
                    cx.focus(EDITOR);
                }
            }
            PanesMsg::Cycle(step) => {
                if let Some(path) = self.state.get(&()).and_then(|it| it.next_tab(step)) {
                    self.switch_tab(cx, |sides| sides.show(&path));
                    cx.focus(EDITOR);
                }
            }
            PanesMsg::MoveTab { right } => {
                if let Some(path) = self.shown() {
                    self.move_to_pane(&path, Some(right), cx);
                }
            }
            PanesMsg::CopyPath(form) => {
                if let Some(path) = self.shown() {
                    Self::copy_path(&path, form, cx);
                }
            }
            PanesMsg::MenuAnswered { opened, answer } => {
                if let Reply::Answered(PopupAnswer::Item { item, .. }) = answer {
                    self.menu_answered(opened, item, cx);
                }
            }
            PanesMsg::Reveal => self.scroll_rows(0, true, cx),
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match (area, input) {
            (
                AreaId::Editor,
                Input::FocusChild(AreaKey {
                    area: AreaId::Text(path),
                    ..
                }),
            ) => self.switch_tab(cx, |sides| sides.show(&path)),
            (
                AreaId::TabBar { right },
                Input::Pointer {
                    at, button, spot, ..
                },
            ) => self.press(*right, (at, spot), button, cx),
            (
                AreaId::Editor,
                Input::Pointer {
                    at,
                    button: Button::Right,
                    spot: HitSpot::EditorMargin,
                    ..
                },
            ) => self.margin_menu(at, cx),
            (AreaId::TabBar { .. }, Input::Drag { at, .. }) => self.drag_to(at, cx),
            (AreaId::TabBar { .. }, Input::Release { .. }) => self.release(false, cx),
            (AreaId::TabBar { .. }, Input::Cancel(_)) => self.release(true, cx),
            // Листаются ряды панели с фокусом.
            (AreaId::TabBar { right }, Input::Wheel { delta, phase, .. }) => {
                let own = self
                    .state
                    .get(&())
                    .is_some_and(|it| it.right_active == *right);
                let wheel = wheel_of(delta, phase, cx.style().line() as f64);
                if own {
                    let rows = self.wheel.wheel(wheel);
                    self.scroll_rows(rows, false, cx);
                }
            }
            _ => {}
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::WindowLayout(()) | ViewId::Style(()) => self.scroll_rows(0, false, cx),
            _ => self.sync_with_texts(cx),
        }
    }

    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let hand = |act, spot| HitInfo {
            action: act,
            spot,
            cursor_icon: CursorIcon::Pointer,
            ..HitInfo::default()
        };
        match area {
            AreaId::TabBar { right } => {
                let band = tab_bar_area(*right);
                let place = views.place(&band)?.1.rect;
                let point = (at.x - place.x, at.y - place.y);
                let mut tabs = self.visible_tabs(*right, now, views).into_iter().rev();
                let Some((index, path, rect)) = tabs.find(|(.., rect)| rect.contains(point)) else {
                    return Some(HitInfo::default());
                };
                let cross = tab_cross(rect, views.style().scale.ui).contains(point);
                let spot = Rect::new(
                    place.x + f64::from(rect.left),
                    place.y + f64::from(rect.top),
                    rect.width.into(),
                    rect.height as f64,
                );
                // Нажатую вкладку потянули - подсказки нет.
                let pulled = self
                    .pressed_tab
                    .as_ref()
                    .is_some_and(|held| held.pressed_at != at);
                let tip = (!cross && !pulled).then(|| {
                    let root = views
                        .read::<Project>(&())
                        .map_or(Path::new(""), |root| root);
                    let home = platform::home().unwrap_or_default();
                    let text = TooltipText::Text(display_path(path, root, &home).into());

                    TooltipContent { text, anchor: spot }
                });
                let hit_spot = HitSpot::Tab {
                    right: *right,
                    index,
                    cross,
                };

                Some(HitInfo {
                    menu_action: Some(Action::Menu),
                    click_group: (index, usize::from(cross)),
                    tooltip: tip,
                    ..hand(None, hit_spot)
                })
            }
            AreaId::Editor => {
                let mut out = DrawList::default();
                let (style, fonts) = (views.style(), views.fonts());
                let painter = Painter {
                    out: &mut out,
                    style,
                    fonts,
                };
                // Поле вокруг текста: правая кнопка - меню показанного текста.
                let Some((area, place)) = self.empty_editor(&painter, views) else {
                    return Some(HitInfo {
                        menu_action: Some(Action::Menu),
                        spot: HitSpot::EditorMargin,
                        ..HitInfo::default()
                    });
                };
                let at = (at.x - area.left as f64, at.y - area.top as f64);

                Some(match place.under(at) {
                    Some(act) => hand(Some(Action::Key(act)), HitSpot::EmptyEditorButton(act)),
                    None if place.logo.contains(at) => HitInfo {
                        spot: HitSpot::Logo,
                        ..HitInfo::default()
                    },
                    None => HitInfo::default(),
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
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        let fonts = views.fonts();
        let painter = &mut Painter { out, style, fonts };
        match area {
            AreaId::TabBar { right } => {
                let Some(sides) = self.state.get(&()) else {
                    return;
                };
                let shown = sides.shown[usize::from(*right)].as_ref();
                let hovered_spot = views.hovered_spot(&tab_bar_area(*right));
                let tabs = self.visible_tabs(*right, now, views);
                let names: Vec<String> = tabs.iter().map(|(_, path, _)| name(path)).collect();
                let tabs = tabs.iter().zip(&names).map(|(&(at, path, rect), name)| {
                    let hovered = match hovered_spot {
                        Some(HitSpot::Tab { index, cross, .. }) if index == at => Some(cross),
                        _ => None,
                    };

                    Tab {
                        shown: shown == Some(path),
                        hovered: hovered.is_some(),
                        close_hovered: hovered == Some(true),
                        ..Self::tab_to_draw(path, name, rect, views)
                    }
                });
                let tabs: Vec<Tab> = tabs.collect();
                let focused = *right == sides.right_active && is_editor_focused(views);
                let area = rect.area();
                painter.part(area, |painter| painter.tabs(area, &tabs, focused));
            }
            AreaId::Editor => {
                if let Some((area, place)) = self.empty_editor(painter, views) {
                    let (hovered_button, is_logo_gray) = match views.hovered_spot(&EDITOR) {
                        Some(HitSpot::EmptyEditorButton(act)) => (Some(act), true),
                        other => (None, other != Some(HitSpot::Logo)),
                    };
                    let logo = views
                        .read::<Favicon>(&())
                        .map(|icon| (&*icon.0, is_logo_gray));
                    painter.part(area, |painter| place.paint(painter, hovered_button, logo));
                }
            }
            AreaId::DragPreview => {
                if let Some(ghost) = self.dragged_tab.get(&()) {
                    let rect = pepe_ui::draw::Rect {
                        left: rect.x as f32,
                        top: (rect.y as f32).round() as i32,
                        width: rect.width as f32,
                        height: rect.height as usize,
                    };
                    let name = name(&ghost.path);
                    painter.tab_ghost(Tab {
                        shown: true,
                        ..Self::tab_to_draw(&ghost.path, &name, rect, views)
                    });
                }
            }
            _ => {}
        }
    }

    /// Плавное движение соседей и отпущенной вкладки.
    fn next_deadline(&self, now: Instant, views: &ViewReader) -> Option<Deadline> {
        let at = self.shift_ends(now).chain(self.arrival_time(views)).min()?;
        let (frames, why) = (RedrawNeed::UntilDeadline, TAB_MOVE_DEADLINE);

        Some(Deadline {
            at,
            redraw: frames,
            name: why,
        })
    }

    /// Отпущенная вкладка на месте: дальше её рисует полоса вкладок.
    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self
            .arrival_time(&cx.views())
            .is_some_and(|at| at <= cx.now)
        {
            self.dragged_tab.remove(&(), cx);
        }
    }

    /// Вкладки и показанное остаются, перетаскивание отменено.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Panes {
            state: std::mem::take(&mut self.state),
            tabs: std::mem::take(&mut self.tabs),
            ..Panes::default()
        };
        self.reset_shifts(cx);
    }
}
