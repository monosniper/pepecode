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
    opened: u64,
    /// Вкладка уже стоит там, куда её просили поставить.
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
    /// Порядок вкладок прошлого сеанса; он нужен, пока читаются файлы сеанса.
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
    /// Приводит вкладки к открытым текстам: убирает вкладки закрытых, переименовывает вкладки
    /// переименованных, не сдвигая их, и заводит вкладки новым.
    fn sync_with_texts(&mut self, cx: &mut Cx<Self>) {
        let shown_files = |panes: &Self| panes.state.get(&()).map(|state| state.shown.clone());
        let shown_before = shown_files(self);
        let texts: BTreeMap<u64, &PathBuf> = cx
            .ids::<Text>()
            .filter_map(|path| Some((cx.read::<Text>(path)?.opened, path)))
            .collect();
        let mut stale: Vec<(PathBuf, Option<&PathBuf>)> = self
            .tabs
            .iter()
            .map(|(path, tab)| (path.clone(), texts.get(&tab.opened).copied()))
            .filter(|(path, new_path)| *new_path != Some(path))
            .collect();
        // Сначала закрываются вкладки закрытых: их имена могли занять переименованные.
        stale.sort_by_key(|(_, new_path)| new_path.is_some());
        for (path, new_path) in stale {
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
        let mut added = Vec::new();
        for (opened, path) in texts {
            if self.tabs.get(path).is_some() {
                continue;
            }
            if let Some(state) = self.state.get_mut(&(), cx) {
                state.add(path.clone());
            }
            let mut tab = TabState::new(opened);
            // Вкладку прошлого сеанса расставит `restore_order`.
            tab.is_placed = (self.saved_tabs.iter())
                .any(|order| order.tabs.iter().flatten().any(|it| it == path));
            self.tabs.insert(path.clone(), tab, cx);
            added.push(path.clone());
        }
        // Вкладки сеанса могут встать перед показанной, и полосу нужно снова прокрутить к ней.
        let mut is_order_restored = false;
        if let Some(order) = &self.saved_tabs
            && !added.is_empty()
            && let Some(state) = self.state.get_mut(&(), cx)
        {
            state.restore_order(order, &added);
            is_order_restored = true;
        }
        if shown_files(self) != shown_before || is_order_restored {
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

    #[cfg(test)]
    pub(crate) fn rows(&self) -> [Vec<PathBuf>; 2] {
        (self.state.get(&())).map_or(Default::default(), |state| state.tabs.clone())
    }

    /// Файл активной панели и курсор в нём.
    fn current_location(&self, cx: &Cx<Self>) -> Option<(PathBuf, TextPosition)> {
        let path = self.shown()?;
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
        let active_path = state.active();
        if let Some((path, position)) = location.filter(|(path, _)| Some(path) != active_path) {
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
                .is_some_and(|(side, _)| side == state.active_index())
        };
        if is_placed && in_other_pane && self.state.get(&()).is_some_and(is_in_active_pane) {
            self.move_to_pane(&path, None, cx);
        }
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

    /// Переносит вкладку `path` в другую панель, если есть куда: в правую или левую (`to_right`), а
    /// без него в соседнюю.
    fn move_to_pane(&mut self, path: &PathBuf, to_right: Option<bool>, cx: &mut Cx<Self>) {
        if self
            .state
            .get_mut(&(), cx)
            .is_some_and(|state| state.try_move_to_pane(path, to_right))
        {
            self.reset_shifts(cx);
            cx.send(PanesMsg::Reveal);
            cx.focus(EDITOR);
        }
    }

    /// Место пустого редактора и раскладка его частей; `None` - открыта вкладка или нет проекта.
    fn empty_editor(
        &self,
        painter: &Painter,
        views: &ViewReader,
    ) -> Option<(draw::PixelRect, NoFilesLayout)> {
        let project = views.read::<Project>(&())?;
        let has_no_tabs = self.state.get(&())?.tabs[0].is_empty();
        let pane = views.read::<PaneRects>(&())?.0[0]?;
        let is_shown = has_no_tabs && !project.as_os_str().is_empty();

        is_shown.then(|| (pane.text, NoFilesLayout::new(painter, pane.text)))
    }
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
            PanesMsg::RestoreOrder(order) => self.saved_tabs = Some(order),
            PanesMsg::Close(action) => {
                if let Some(path) = self.shown() {
                    self.close(&path, action, cx);
                }
            }
            PanesMsg::SaveShown => {
                if let Some(path) = self.shown() {
                    cx.send(TextsMsg::Save {
                        paths: vec![path],
                        overwrite: Overwrite::default(),
                    });
                }
            }
            PanesMsg::FocusPane { right } => {
                let is_other_pane =
                    |state: &PanesState| !state.is_single() && state.right_active != right;
                if self.state.get(&()).is_some_and(is_other_pane) {
                    self.switch_tab(cx, |state| state.select(right));
                    cx.focus(EDITOR);
                }
            }
            PanesMsg::Cycle(step) => {
                if let Some(path) = self.state.get(&()).and_then(|it| it.next_tab(step)) {
                    self.switch_tab(cx, |state| state.show(&path));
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
            ) => self.switch_tab(cx, |state| state.show(&path)),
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
            // Колесо листает полосу только активной панели.
            (AreaId::TabBar { right }, Input::Wheel { delta, phase, .. }) => {
                let is_active = self
                    .state
                    .get(&())
                    .is_some_and(|it| it.right_active == *right);
                let wheel_input = wheel_of(delta, phase, cx.style().line() as f64);
                if is_active {
                    let rows = self.wheel.wheel(wheel_input);
                    self.scroll_rows(rows, false, cx);
                }
            }
            _ => {}
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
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
        let button_hit = |action, spot| HitInfo {
            action,
            spot,
            cursor_icon: CursorIcon::Pointer,
            ..HitInfo::default()
        };
        match area {
            AreaId::TabBar { right } => {
                let tab_bar = tab_bar_area(*right);
                let tab_bar_rect = views.place(&tab_bar)?.1.rect;
                let point = (at.x - tab_bar_rect.x, at.y - tab_bar_rect.y);
                let mut tabs = self.visible_tabs(*right, now, views).into_iter().rev();
                let Some((index, path, rect)) = tabs.find(|(.., rect)| rect.contains(point)) else {
                    return Some(HitInfo::default());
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
                    right: *right,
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
                    None if layout.logo.contains(at) => HitInfo {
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
                let Some(state) = self.state.get(&()) else {
                    return;
                };
                let shown = state.shown[usize::from(*right)].as_ref();
                let hovered_spot = views.hovered_spot(&tab_bar_area(*right));
                let tabs = self.visible_tabs(*right, now, views);
                let names: Vec<String> = tabs.iter().map(|(_, path, _)| name(path)).collect();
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
                            shown: shown == Some(path),
                            hovered: hovered_cross.is_some(),
                            close_hovered: hovered_cross == Some(true),
                            ..Self::tab_to_draw(path, name, rect, views)
                        }
                    });
                let tabs: Vec<Tab> = tabs.collect();
                let is_focused = *right == state.right_active && is_editor_focused(views);
                let pixel_rect = rect.area();
                painter.part(pixel_rect, |painter| {
                    painter.tabs(pixel_rect, &tabs, is_focused)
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
                    let rect = pepe_ui::draw::Rect {
                        left: rect.x as f32,
                        top: (rect.y as f32).round() as i32,
                        width: rect.width as f32,
                        height: rect.height as usize,
                    };
                    let name = name(&dragged_tab.path);
                    painter.tab_ghost(Tab {
                        shown: true,
                        ..Self::tab_to_draw(&dragged_tab.path, &name, rect, views)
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
            ..Panes::default()
        };
        self.reset_shifts(cx);
    }
}
