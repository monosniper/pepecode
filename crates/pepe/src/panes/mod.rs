//! Панели и вкладки: какие файлы показаны, какая панель активна, порядок вкладок, их перетаскивание
//! и меню, а также пустой редактор.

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
use pepe_core::{ShownName, TextPosition};
use pepe_lib::{
    editor::{
        scroll::{WheelInput, wheel_of},
        split_tree::{PaneDivider, PaneId, Side},
    },
    infra::util::display_path,
    platform,
};
use pepe_ui::{
    draw::{
        self, DrawList, UiStyle,
        parts::{NoFilesLayout, Painter, Tab, tab_cross},
    },
    text::UiText,
};
use state::PanesState;
use tab_bar_layout::ShownTabRow;
use view::{
    DropPreview, PaneRects, PaneTabs, ShownFiles, SplitLayout, Tabs, nearest_pane, pane_limits,
    tab_bar_area,
};

use crate::{
    disk::msg::Overwrite,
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
    status::view::{StatusParts, StatusSubject},
    texts::{
        msg::TextsMsg,
        view::{Caret, Text},
    },
    widget::scroll::RowScroll,
};

/// Перетаскиваемая вкладка поверх окна.
const DRAGGED_TAB_AREA: AreaKey = AreaKey {
    component: ComponentId::Panes,
    area: AreaId::DragPreview,
};

const TAB_MOVE_DEADLINE: &str = "движение вкладок";

/// Вкладка файла. Её место среди других помнит `PanesState`.
struct TabState {
    /// Номер открытия файла: по нему вкладка находит свой текст, когда файл переименуют.
    opening_id: u64,
    /// Вкладка уже стоит там, куда её просили поставить.
    is_placed: bool,
    shift: TabShift,
}

impl TabState {
    fn new(opening_id: u64) -> Self {
        TabState {
            opening_id,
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
    /// Как стояла показанная вкладка каждой панели при последней прокрутке полос.
    shown_rows: BTreeMap<PaneId, ShownTabRow>,
    /// Порядок вкладок прошлого сеанса; он нужен, пока читаются файлы сеанса.
    saved_tabs: Option<TabOrder>,
}

views_from_state! { Panes {
    state: PanesState[id: ()] => {
        ShownFiles(id),
        Tabs(id),
        SplitLayout(id),
        PaneRects(id),
        StatusParts((ComponentId::Panes, StatusSubject::Window)),
        Area(AreaKey { component: ComponentId::Panes, area: AreaId::Editor }),
    }
    tabs: TabState[path: PathBuf] => {
        Place(PlaceId { area: AreaKey { component: ComponentId::Texts, area: AreaId::Text(path) }, parent: EDITOR }),
    }
    tab_bars: TabBar[pane: PaneId] => {
        Area(AreaKey { component: ComponentId::Panes, area: AreaId::TabBar(pane) }),
        Place(PlaceId { area: AreaKey { component: ComponentId::Panes, area: AreaId::TabBar(pane) }, parent: EDITOR }),
    }
    dragged_tab: DraggedTab[id: ()] => {
        DropPreview(id),
        Area(DRAGGED_TAB_AREA),
        Place(PlaceId { area: DRAGGED_TAB_AREA, parent: DRAGGED_TAB_AREA }),
    }
} }

impl Default for Panes {
    fn default() -> Self {
        Panes {
            state: TrackedMap::with_initial([((), PanesState::default())]),
            tabs: TrackedMap::default(),
            tab_bars: TrackedMap::with_initial([(PaneId::default(), TabBar)]),
            dragged_tab: TrackedMap::default(),
            pressed_tab: None,
            wheel: RowScroll::default(),
            shown_rows: BTreeMap::new(),
            saved_tabs: None,
        }
    }
}

impl Panes {
    /// Приводит вкладки к открытым текстам: убирает вкладки закрытых, переименовывает вкладки
    /// переименованных, не сдвигая их, и заводит вкладки новым.
    fn sync_with_texts(&mut self, cx: &mut Cx<Self>) {
        let shown_files = |panes: &Self| -> Option<Vec<(PaneId, Option<PathBuf>)>> {
            let panes = panes.state.get(&())?.panes.iter();

            Some(
                panes
                    .map(|pane| (pane.id, pane.shown_path.clone()))
                    .collect(),
            )
        };
        let shown_before = shown_files(self);
        let texts: BTreeMap<u64, &PathBuf> = cx
            .ids::<Text>()
            .filter_map(|path| Some((cx.read::<Text>(path)?.opening_id, path)))
            .collect();
        let mut stale_tabs: Vec<(PathBuf, Option<&PathBuf>)> = self
            .tabs
            .iter()
            .map(|(path, tab)| (path.clone(), texts.get(&tab.opening_id).copied()))
            .filter(|(path, new_path)| *new_path != Some(path))
            .collect();
        // Сначала закрываются вкладки закрытых: их имена могли занять переименованные.
        stale_tabs.sort_by_key(|(_, new_path)| new_path.is_some());
        let has_stale_tabs = !stale_tabs.is_empty();
        for (path, new_path) in stale_tabs {
            // Состояние панелей меняется раньше `tabs`: тогда прерванная доставка потом повторится
            // целиком.
            if let Some(state) = self.state.get_mut(&(), cx) {
                match new_path {
                    Some(new_path) => state.rename(&path, new_path),
                    None => state.close(&path),
                }
            }
            match new_path {
                Some(new_path) => {
                    self.tabs.rename(&path, new_path.clone(), cx);
                    self.renamed(&path, new_path, cx);
                }
                None => {
                    self.tabs.remove(&path, cx);
                    self.forget(&path, cx);
                }
            }
        }
        let mut added_paths = Vec::new();
        for (opening_id, path) in texts {
            if self.tabs.get(path).is_some() {
                continue;
            }
            if let Some(state) = self.state.get_mut(&(), cx) {
                state.add(path.clone());
            }
            let mut tab = TabState::new(opening_id);
            // Вкладку прошлого сеанса расставит `restore_order`.
            tab.is_placed = (self.saved_tabs.iter()).any(|order| order.contains(path));
            self.tabs.insert(path.clone(), tab, cx);
            added_paths.push(path.clone());
        }
        // Вкладки сеанса могут встать перед показанной, и полосу нужно снова прокрутить к ней.
        let mut is_order_restored = false;
        if let Some(order) = &self.saved_tabs
            && !added_paths.is_empty()
            && let Some(state) = self.state.get_mut(&(), cx)
        {
            state.restore_order(order, &added_paths);
            is_order_restored = true;
        }
        if shown_files(self) != shown_before || is_order_restored {
            cx.send(PanesMsg::Reveal);
        } else if has_stale_tabs || !added_paths.is_empty() {
            cx.send(PanesMsg::ScrollTabs(0));
        }
    }

    /// Файл активной панели.
    fn shown_path(&self) -> Option<PathBuf> {
        self.state.get(&())?.shown_path().cloned()
    }

    #[cfg(test)]
    pub(crate) fn opening_ids(&self) -> Vec<(PathBuf, u64)> {
        let tabs = self.tabs.iter();

        tabs.map(|(path, tab)| (path.clone(), tab.opening_id))
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn rows(&self) -> Vec<Vec<PathBuf>> {
        let panes = self.state.get(&()).into_iter().flat_map(|it| &it.panes);

        panes.map(|pane| pane.tabs.clone()).collect()
    }

    /// Файл активной панели и курсор в нём.
    fn current_location(&self, cx: &Cx<Self>) -> Option<(PathBuf, TextPosition)> {
        let path = self.shown_path()?;
        let position = cx.read::<Caret>(&path)?.position;

        Some((path, position))
    }

    /// Меняет вкладку или панель по выбору пользователя. Если активным стал другой файл, сообщает,
    /// с какого места ушли.
    fn switch_tab(&mut self, cx: &mut Cx<Self>, update: impl FnOnce(&mut PanesState)) {
        let location = self.current_location(cx);
        let Some(state) = self.state.get_mut(&(), cx) else {
            return;
        };
        update(state);
        let active_path = state.shown_path();
        if let Some((path, position)) = location.filter(|(path, _)| Some(path) != active_path) {
            let is_searching = is_searching(&cx.views());
            cx.emit(PanesEvent::LocationLeft {
                from: (path, position),
                is_searching,
            });
            cx.send(PanesMsg::Reveal);
        }
    }

    fn place_tab(
        &mut self,
        path: PathBuf,
        in_other_pane: bool,
        (show, keep_focus): (bool, bool),
        cx: &mut Cx<Self>,
    ) {
        let Some(is_placed) = self.tabs.get(&path).map(|tab| tab.is_placed) else {
            return;
        };
        let is_in_active_pane = |state: &PanesState| {
            state
                .find(&path)
                .is_some_and(|(pane, _)| pane == state.active)
        };
        if is_placed && in_other_pane && self.state.get(&()).is_some_and(is_in_active_pane) {
            self.move_tab(cx, |state| state.try_move_aside(&path));
        }
        let in_other_pane = in_other_pane && (is_placed || self.has_other_pane(&path, cx));
        if let Some(state) = self.state.get_mut(&(), cx) {
            if !is_placed {
                state.place_tab(&path, in_other_pane);
            }
            if show {
                state.show(&path);
            }
        }
        if !is_placed && let Some(tab) = self.tabs.get_mut(&path, cx) {
            tab.is_placed = true;
        }
        if show {
            cx.send(PanesMsg::Reveal);
            if !keep_focus {
                cx.focus(EDITOR);
            }
        }
    }

    /// Есть ли куда поставить новую вкладку `path` рядом с активной панелью: там стоит соседняя или
    /// хватит места новой. Если не хватит, говорит об этом в строке статуса.
    fn has_other_pane(&self, path: &PathBuf, cx: &mut Cx<Self>) -> bool {
        let Some(state) = self.state.get(&()) else {
            return false;
        };
        let mut next_state = state.clone();
        next_state.place_tab(path, true);
        let has_room = has_room(state, &next_state, &cx.views());
        if !has_room {
            cx.tell_failure(UiText::SplitEven, UiText::NoRoomToSplit);
        }

        has_room
    }

    /// Переносит вкладки между панелями. `try_move` возвращает `false`, если переносить некуда; тогда
    /// `false` возвращает и `move_tab`. Если для этого нужна новая панель, а места ей не хватит,
    /// вкладка остаётся, и об этом сказано в строке статуса.
    fn move_tab(
        &mut self,
        cx: &mut Cx<Self>,
        try_move: impl FnOnce(&mut PanesState) -> bool,
    ) -> bool {
        let Some(state) = self.state.get(&()) else {
            return false;
        };
        let mut next_state = state.clone();
        if !try_move(&mut next_state) {
            return false;
        }
        if !has_room(state, &next_state, &cx.views()) {
            cx.tell_failure(UiText::SplitEven, UiText::NoRoomToSplit);
            return true;
        }
        if let Some(state) = self.state.get_mut(&(), cx) {
            *state = next_state;
        }
        self.reset_shifts(cx);
        cx.send(PanesMsg::Reveal);
        cx.focus(EDITOR);

        true
    }

    /// Переносит вкладку `path` в новую панель со стороны `side`. Если вкладка в панели одна,
    /// говорит об этом в строке статуса.
    fn split(&mut self, path: &PathBuf, side: Side, cx: &mut Cx<Self>) {
        let is_split = self.move_tab(cx, |state| {
            let pane = state.find(path).map(|(pane, _)| pane);

            pane.is_some_and(|pane| state.try_split(path, pane, side))
        });
        if !is_split {
            cx.tell_failure(UiText::SplitEven, UiText::NothingToSplit);
        }
    }

    /// Отдаёт фокус панели `pane`.
    fn focus_pane(&mut self, pane: PaneId, cx: &mut Cx<Self>) {
        self.switch_tab(cx, |state| state.select(pane));
        cx.focus(EDITOR);
    }

    /// Отдаёт фокус панели, ближайшей к точке окна.
    fn focus_at(&mut self, at: Point, cx: &mut Cx<Self>) {
        let places = cx.read::<SplitLayout>(&());
        if let Some(pane) = places.and_then(|places| nearest_pane(places, at)) {
            self.focus_pane(pane, cx);
        }
    }

    /// Ставит границу перед панелью `pane_after`: части перед ней достаётся доля, которую
    /// возвращает `share`.
    fn share_out(
        &mut self,
        pane_after: PaneId,
        share: impl FnOnce(&PaneDivider) -> f32,
        cx: &mut Cx<Self>,
    ) {
        let views = cx.views();
        let places = views.read::<SplitLayout>(&());
        let divider = places.and_then(|places| {
            let mut dividers = places.dividers.iter();

            dividers.find(|divider| divider.pane_after == pane_after)
        });
        let editor_place = views.place(&EDITOR).map(|(_, place)| place.rect.area());
        if let Some((divider, editor_rect)) = divider.zip(editor_place)
            && let Some(state) = self.state.get_mut(&(), cx)
        {
            let limits = pane_limits(views.style().scale);
            (state.splits).adopt_sizes((editor_rect.width, editor_rect.height), limits);
            state.splits.set_share(pane_after, share(divider));
            cx.send(PanesMsg::ScrollTabs(0));
        }
    }

    /// Заводит полосы вкладок новым панелям и убирает полосы закрытых.
    fn sync_tab_bars(&mut self, cx: &mut Cx<Self>) {
        let state = self.state.get(&());
        let panes: Vec<PaneId> = state
            .into_iter()
            .flat_map(|state| &state.panes)
            .map(|pane| pane.id)
            .collect();
        for id in self.tab_bars.ids() {
            if !panes.contains(&id) {
                self.tab_bars.remove(&id, cx);
            }
        }
        for id in panes {
            if self.tab_bars.get(&id).is_none() {
                self.tab_bars.insert(id, TabBar, cx);
            }
        }
    }

    /// Место пустого редактора и раскладка его частей; `None` - открыта вкладка или нет проекта.
    fn empty_editor(
        &self,
        painter: &Painter,
        views: &ViewReader,
    ) -> Option<(draw::PixelRect, NoFilesLayout)> {
        let project = views.read::<Project>(&())?;
        let first_pane = self.state.get(&())?.panes.first()?;
        let has_no_tabs = first_pane.tabs.is_empty();
        let pane = views.read::<PaneRects>(&())?.pane(first_pane.id)?;
        let is_shown = has_no_tabs && !project.as_os_str().is_empty();

        is_shown.then(|| (pane.text, NoFilesLayout::new(painter, pane.text)))
    }
}

/// Хватает ли места панелям `next_state`, если среди них появилась новая.
fn has_room(state: &PanesState, next_state: &PanesState, views: &ViewReader) -> bool {
    let is_new = |pane: &PaneTabs| state.pane(pane.id).is_none();
    let Some((_, editor_place)) = views.place(&EDITOR) else {
        return true;
    };
    let (min_width, min_height) = next_state.splits.min_size(pane_limits(views.style().scale));
    let editor_rect = editor_place.rect.area();
    let is_enough = editor_rect.width >= min_width && editor_rect.height >= min_height;

    is_enough || !next_state.panes.iter().any(is_new)
}

/// У редактора ли фокус. Предпросмотр рядом с текстом и строка ввода, взявшая фокус у них, тоже
/// считаются редактором, а панель рядом - нет.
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
        ViewTypeId::PreviewPane,
    ];
    type Msg = PanesMsg;
    type Event = PanesEvent;

    fn handle(&mut self, msg: PanesMsg, cx: &mut Cx<Self>) {
        match msg {
            PanesMsg::PlaceTab {
                path,
                in_other_pane,
                show,
                keep_focus,
                restore_done,
            } => {
                self.place_tab(path, in_other_pane, (show, keep_focus), cx);
                if restore_done {
                    self.saved_tabs = None;
                }
            }
            PanesMsg::RestoreDone => self.saved_tabs = None,
            PanesMsg::RestoreOrder(order) => {
                let state = self.state.get_mut(&(), cx);
                self.saved_tabs = state.map(|state| state.number_saved_panes(order));
            }
            PanesMsg::Close(action) => self.close_from_shown(action, cx),
            PanesMsg::SaveShown => {
                if let Some(path) = self.shown_path() {
                    cx.send(TextsMsg::Save {
                        paths: vec![path],
                        overwrite: Overwrite::default(),
                    });
                }
            }
            PanesMsg::SaveShownAs => {
                if let Some(path) = self.shown_path() {
                    cx.send(TextsMsg::SaveAs(path));
                }
            }
            PanesMsg::FocusNeighbour(side) => {
                let state = self.state.get(&());
                let neighbour = state.and_then(|it| it.splits.neighbour(it.active, side));
                if let Some(pane) = neighbour {
                    self.focus_pane(pane, cx);
                }
            }
            PanesMsg::FocusAt(at) => self.focus_at(at, cx),
            PanesMsg::Cycle(step) => {
                if let Some(path) = self.state.get(&()).and_then(|it| it.next_tab(step)) {
                    self.switch_tab(cx, |state| state.show(&path));
                    cx.focus(EDITOR);
                }
            }
            PanesMsg::MoveTab(side) => {
                if let Some(path) = self.shown_path() {
                    self.move_tab(cx, |state| state.try_move(&path, side));
                }
            }
            PanesMsg::SplitPane(side) => {
                if let Some(path) = self.shown_path() {
                    self.split(&path, side, cx);
                }
            }
            PanesMsg::Merge => self.merge(cx),
            PanesMsg::DragDivider { pane_after, at } => {
                self.share_out(pane_after, |divider| divider.share_at((at.x, at.y)), cx)
            }
            PanesMsg::ResetDivider(pane_after) => {
                self.share_out(pane_after, |divider| divider.limited_share(0.5), cx)
            }
            PanesMsg::CopyPath(form) => {
                if let Some(path) = self.shown_path() {
                    Self::copy_path(&path, form, cx);
                }
            }
            PanesMsg::MenuAnswered {
                opening_id,
                actions,
                answer,
            } => {
                if let Reply::Answered(PopupAnswer::Item { item, .. }) = answer
                    && let Some(&action) = actions.get(item)
                {
                    self.menu_answered(opening_id, action, cx);
                }
            }
            PanesMsg::Reveal => self.scroll_rows(0, true, cx),
            PanesMsg::ScrollTabs(row_shift) => self.scroll_rows(row_shift, false, cx),
        }
        self.sync_tab_bars(cx);
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match (area, input) {
            (
                AreaId::Editor,
                Input::FocusChild(AreaKey {
                    area: AreaId::Text(path),
                    ..
                }),
            ) => self.switch_tab(cx, |state| state.show(&path)),
            (
                AreaId::TabBar(pane),
                Input::Pointer {
                    at, button, spot, ..
                },
            ) => self.press(*pane, (at, spot), button, cx),
            (
                AreaId::Editor,
                Input::Pointer {
                    at,
                    button: Button::Right,
                    spot: HitSpot::EditorMargin,
                    ..
                },
            ) => self.margin_menu(at, cx),
            (AreaId::TabBar(_), Input::Drag { at, .. }) => self.drag_to(at, cx),
            (AreaId::TabBar(_), Input::Release { .. }) => self.release(false, cx),
            (AreaId::TabBar(_), Input::Cancel(_)) => self.release(true, cx),
            // Колесо листает полосу только активной панели.
            (AreaId::TabBar(pane), Input::Wheel { delta, phase, .. }) => {
                let is_active = self.state.get(&()).is_some_and(|it| it.active == *pane);
                let wheel_input = wheel_of(delta, phase, cx.style().line() as f64);
                if is_active {
                    let rows = self.wheel.wheel(wheel_input);
                    self.scroll_rows(rows, false, cx);
                } else if wheel_input == WheelInput::FingersLifted {
                    // Начатое движение кончилось, где бы ни отпустили пальцы.
                    self.wheel.wheel(wheel_input);
                }
            }
            _ => {}
        }
        self.sync_tab_bars(cx);
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::WindowLayout(()) | ViewId::Style(()) | ViewId::PreviewPane(()) => {
                self.scroll_rows(0, false, cx)
            }
            _ => self.sync_with_texts(cx),
        }
        self.sync_tab_bars(cx);
    }

    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let button_hit = |action, spot| HitInfo {
            action,
            spot,
            cursor_icon: CursorIcon::Pointer,
            ..HitInfo::default()
        };
        match area {
            AreaId::TabBar(pane) => {
                let tab_bar_rect = views.place(&tab_bar_area(*pane))?.1.rect;
                let point = (at.x - tab_bar_rect.x, at.y - tab_bar_rect.y);
                let tab_bar = self.tab_bar(*pane, views)?;
                let arrows = tab_bar.arrows(None);
                if let Some(arrow) = arrows.iter().find(|arrow| arrow.rect.contains(point)) {
                    return Some(match arrow.is_enabled {
                        true => button_hit(
                            None,
                            HitSpot::TabArrow {
                                pane: *pane,
                                is_forward: arrow.is_forward,
                            },
                        ),
                        false => HitInfo::default(),
                    });
                }
                let mut tabs = self.visible_tabs(*pane, &tab_bar, now).into_iter().rev();
                let Some((index, path, rect)) = tabs.find(|(.., rect)| rect.contains(point)) else {
                    // Без вкладок открывать меню не о чем.
                    let has_tabs = self.tab(*pane, 0).is_some();

                    return Some(HitInfo {
                        menu_action: has_tabs.then_some(Action::Menu),
                        spot: HitSpot::TabBar(*pane),
                        ..HitInfo::default()
                    });
                };
                let is_cross = tab_cross(rect, views.style().scale.ui).contains(point);
                let tab_rect = Rect::new(
                    tab_bar_rect.x + f64::from(rect.left),
                    tab_bar_rect.y + f64::from(rect.top),
                    rect.width.into(),
                    rect.height as f64,
                );
                // Пока вкладку тянут, подсказки у неё нет.
                let is_dragged = self
                    .pressed_tab
                    .as_ref()
                    .is_some_and(|pressed_tab| pressed_tab.pressed_at != at);
                let tooltip = (!is_cross && !is_dragged).then(|| {
                    let root = views
                        .read::<Project>(&())
                        .map_or(Path::new(""), |root| root);
                    let home = platform::home().unwrap_or_default();
                    let text = TooltipText::Text(display_path(path, root, &home).into());

                    TooltipContent {
                        text,
                        anchor: tab_rect,
                    }
                });
                let hit_spot = HitSpot::Tab {
                    pane: *pane,
                    index,
                    cross: is_cross,
                };

                Some(HitInfo {
                    menu_action: Some(Action::Menu),
                    click_group: (index, usize::from(is_cross)),
                    tooltip,
                    ..button_hit(None, hit_spot)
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
                // Вокруг текста правая кнопка открывает меню показанного файла.
                let Some((editor_rect, layout)) = self.empty_editor(&painter, views) else {
                    return Some(HitInfo {
                        menu_action: Some(Action::Menu),
                        spot: HitSpot::EditorMargin,
                        ..HitInfo::default()
                    });
                };
                let at = (
                    at.x - editor_rect.left as f64,
                    at.y - editor_rect.top as f64,
                );

                Some(match layout.under(at) {
                    Some(action) => button_hit(
                        Some(Action::Key(action)),
                        HitSpot::EmptyEditorButton(action),
                    ),
                    None if layout.logo.is_some_and(|rect| rect.contains(at)) => HitInfo {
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
            AreaId::TabBar(pane) => {
                let Some((state, tab_bar)) = self.state.get(&()).zip(self.tab_bar(*pane, views))
                else {
                    return;
                };
                let shown_path = state.pane(*pane).and_then(|pane| pane.shown_path.as_ref());
                let hovered_spot = views.hovered_spot(&tab_bar_area(*pane));
                let tabs = self.visible_tabs(*pane, &tab_bar, now);
                let names: Vec<ShownName> = tabs
                    .iter()
                    .map(|(_, path, _)| tab_bar_layout::tab_name(path))
                    .collect();
                let tabs = tabs
                    .iter()
                    .zip(&names)
                    .map(|(&(tab_index, path, rect), name)| {
                        let hovered_cross = match hovered_spot {
                            Some(HitSpot::Tab { index, cross, .. }) if index == tab_index => {
                                Some(cross)
                            }
                            _ => None,
                        };

                        Tab {
                            is_shown: shown_path == Some(path),
                            hovered: hovered_cross.is_some(),
                            close_hovered: hovered_cross == Some(true),
                            ..Self::tab_to_draw(path, name, rect, views)
                        }
                    });
                let tabs: Vec<Tab> = tabs.collect();
                let is_focused = *pane == state.active && is_editor_focused(views);
                let pixel_rect = rect.area();
                let hovered_arrow = match hovered_spot {
                    Some(HitSpot::TabArrow { is_forward, .. }) => Some(is_forward),
                    _ => None,
                };
                painter.viewport(pixel_rect, |painter| {
                    painter.tabs(pixel_rect, &tabs, is_focused);
                    for arrow in tab_bar.arrows(hovered_arrow) {
                        painter.tab_arrow(arrow);
                    }
                });
            }
            AreaId::Editor => {
                if let Some((editor_rect, layout)) = self.empty_editor(painter, views) {
                    let (hovered_button, is_logo_gray) = match views.hovered_spot(&EDITOR) {
                        Some(HitSpot::EmptyEditorButton(action)) => (Some(action), true),
                        other => (None, other != Some(HitSpot::Logo)),
                    };
                    let logo = views
                        .read::<Favicon>(&())
                        .map(|icon| (&*icon.0, is_logo_gray));
                    painter.part(editor_rect, |painter| {
                        layout.paint(painter, hovered_button, logo)
                    });
                }
            }
            AreaId::DragPreview => {
                if let Some(dragged_tab) = self.dragged_tab.get(&()) {
                    let window = views.window_area();
                    // Вкладка едет за указателем и под нижний край окна, но не за боковые: имя
                    // остаётся видно.
                    let max_left = (window.width as f64 - rect.width).max(0.0);
                    let rect = pepe_ui::draw::Rect {
                        left: rect.x.clamp(0.0, max_left) as f32,
                        top: (rect.y as f32).round() as i32,
                        width: rect.width as f32,
                        height: rect.height as usize,
                    };
                    let name = tab_bar_layout::tab_name(&dragged_tab.path);
                    painter.viewport(window, |painter| {
                        painter.tab_ghost(Tab {
                            is_shown: true,
                            ..Self::tab_to_draw(&dragged_tab.path, &name, rect, views)
                        });
                    });
                }
            }
            _ => {}
        }
    }

    /// Пока соседи или отпущенная вкладка движутся, нужен каждый кадр.
    fn next_deadline(&self, now: Instant, views: &ViewReader) -> Option<Deadline> {
        let at = self.shift_ends(now).chain(self.arrival_time(views)).min()?;

        Some(Deadline {
            at,
            redraw: RedrawNeed::UntilDeadline,
            name: TAB_MOVE_DEADLINE,
        })
    }

    /// Когда отпущенная вкладка дошла до места, её снова рисует полоса вкладок.
    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self
            .arrival_time(&cx.views())
            .is_some_and(|at| at <= cx.now)
        {
            self.dragged_tab.remove(&(), cx);
        }
    }

    /// Вкладки и показанные файлы остаются, а перетаскивание отменяется.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Panes {
            state: std::mem::take(&mut self.state),
            tabs: std::mem::take(&mut self.tabs),
            tab_bars: TrackedMap::default(),
            ..Panes::default()
        };
        self.sync_tab_bars(cx);
        self.reset_shifts(cx);
    }
}
