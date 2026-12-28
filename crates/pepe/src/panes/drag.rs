//! Перетаскивание вкладки: она следует за указателем, соседи расступаются, а отпущенная вкладка
//! плавно движется на своё место.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use pepe_lib::editor::split_tree::{PaneId, PanePlaces, Side};
use pepe_ui::{
    draw::PixelRect,
    text::{UiText, t},
};

use super::{
    Panes, has_room,
    state::DropTarget,
    tab_bar_layout::TabBarLayout,
    view::{DropPreview, EDGE_SHARE, PaneRects, PaneRectsView, PaneTabs, SplitLayout, Tabs},
};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        view::{
            Area, AreaKind, AreaView, EDITOR, MoveAnimationXY, Place, PlaceId, PlaceView, Point,
            Rect,
        },
    },
    panes::{DRAGGED_TAB_AREA, msg::PanesMsg},
    status::msg::StatusMsg,
    widget::scroll::MoveAnimation,
};

/// За это время сдвиг проходит примерно две трети пути, в секундах.
const SHIFT_DECAY: f64 = 0.06;
/// Если до места осталось меньше этого числа точек, движение закончено.
const STOP_DISTANCE: f64 = 0.5;
/// Сколько времени сдвиг соседей считается уже идущим в первом кадре перетаскивания.
const HEAD_START: Duration = Duration::from_millis(33);

/// Левый верхний угол вкладки или её сдвиг.
type TabCorner = (f32, f32);

/// Плавное движение из `from` в `to`, которое началось в `start`.
fn shift_animation(from: TabCorner, to: TabCorner, start: Instant) -> MoveAnimationXY {
    let axis_animation = |from: f32, to: f32| {
        MoveAnimation::without_limit(f64::from(to - from), STOP_DISTANCE, SHIFT_DECAY, start)
    };

    MoveAnimationXY {
        x: axis_animation(from.0, to.0),
        y: axis_animation(from.1, to.1),
    }
}

fn animation_end(animation: MoveAnimationXY) -> Option<Instant> {
    let ends = [animation.x, animation.y].into_iter().flatten();

    ends.map(|animation| animation.end()).max()
}

/// Сдвиг вкладки от её места: им соседи уступают место перетаскиваемой.
#[derive(Default)]
pub(super) struct TabShift {
    target: TabCorner,
    animation: MoveAnimationXY,
}

impl TabShift {
    pub(super) fn at(&self, now: Instant) -> TabCorner {
        let axis_offset = |animation: Option<MoveAnimation>| {
            animation.map_or(0.0, |animation| animation.offset(now)) as f32
        };

        (
            self.target.0 + axis_offset(self.animation.x),
            self.target.1 + axis_offset(self.animation.y),
        )
    }

    fn end_time(&self) -> Option<Instant> {
        animation_end(self.animation)
    }
}

/// Нажатая вкладка: её можно перетащить.
pub(super) struct PressedTab {
    pub(super) path: PathBuf,
    /// Точка нажатия.
    pub(super) pressed_at: Point,
    /// Указатель уже уходил с неё: вкладку тянут, даже если он вернулся.
    pub(super) has_moved: bool,
    /// Левый верхний угол вкладки относительно указателя.
    grab_offset: TabCorner,
}

/// Вкладка поверх окна: она под указателем или уже отпущена и движется на своё место.
pub(super) struct DraggedTab {
    pub(super) path: PathBuf,
    /// Левый верхний угол в окне при последнем движении указателя.
    corner: TabCorner,
    drop_target: Option<DropTarget>,
    /// Когда её отпустили.
    released_at: Option<Instant>,
}

/// Полоса, в которой лежит вкладка `path`, и её номер там.
fn find_in_tab_bar(path: &PathBuf, views: &mut TrackingReader) -> Option<(TabBarLayout, usize)> {
    let panes = &views.read::<Tabs>(&())?.panes;
    let (pane, index) = panes.iter().find_map(|pane| {
        let index = pane.tabs.iter().position(|it| it == path)?;

        Some((pane, index))
    })?;
    let rects = views.read::<PaneRects>(&())?;

    Some((tab_bar_layout(pane, rects, &views.views())?, index))
}

fn tab_bar_layout(
    pane: &PaneTabs,
    rects: &PaneRectsView,
    views: &ViewReader,
) -> Option<TabBarLayout> {
    let tab_bar_rect = rects.pane(pane.id)?.tabs;

    Some(TabBarLayout::new(
        &pane.tabs,
        tab_bar_rect,
        pane.first_visible_row,
        views.style(),
        views.fonts(),
    ))
}

/// Место панели `pane` под её полосой вкладок: вместе с предпросмотром.
fn page_with_preview(
    pane: PaneId,
    places: &PanePlaces,
    rects: &PaneRectsView,
) -> Option<PixelRect> {
    let (_, rect) = places.panes.iter().find(|(id, _)| *id == pane)?;
    let top = rects.pane(pane)?.page.top;

    Some(PixelRect {
        top,
        height: (rect.top + rect.height).saturating_sub(top),
        ..*rect
    })
}

/// Половина прямоугольника со стороны `side`.
fn half(rect: PixelRect, side: Side) -> PixelRect {
    let (width, height) = (rect.width / 2, rect.height / 2);
    match side {
        Side::Left => PixelRect { width, ..rect },
        Side::Right => PixelRect {
            left: rect.left + width,
            width: rect.width - width,
            ..rect
        },
        Side::Top => PixelRect { height, ..rect },
        Side::Bottom => PixelRect {
            top: rect.top + height,
            height: rect.height - height,
            ..rect
        },
    }
}

/// Край прямоугольника, у которого лежит точка; `None` - она в середине.
fn edge_at(rect: Rect, at: Point) -> Option<Side> {
    let (x, y) = ((at.x - rect.x) / rect.width, (at.y - rect.y) / rect.height);
    let distances = [
        (Side::Left, x),
        (Side::Right, 1.0 - x),
        (Side::Top, y),
        (Side::Bottom, 1.0 - y),
    ];
    let nearest = distances
        .into_iter()
        .min_by(|(_, first), (_, second)| first.total_cmp(second));

    nearest
        .filter(|(_, distance)| *distance < EDGE_SHARE)
        .map(|(side, _)| side)
}

impl ComputeView<Area> for DraggedTab {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Floating)
    }
}

impl ComputeView<Place> for DraggedTab {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let Some((tab_bar, index)) = find_in_tab_bar(&self.path, views) else {
            return PlaceView::default();
        };
        let Some((width, tab_corner)) = tab_bar.width(index).zip(tab_bar.corner(index)) else {
            return PlaceView::default();
        };
        let (corner, animation) = match self.released_at {
            Some(start) => (tab_corner, shift_animation(self.corner, tab_corner, start)),
            None => (self.corner, MoveAnimationXY::default()),
        };
        let rect = Rect::new(
            corner.0.into(),
            corner.1.into(),
            width.into(),
            tab_bar.height() as f64,
        );

        PlaceView {
            animation,
            ..rect.into()
        }
    }
}

impl ComputeView<DropPreview> for DraggedTab {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Option<Rect> {
        let (pane, side) = match self.drop_target? {
            DropTarget::Row { .. } | DropTarget::NoRoom => return None,
            DropTarget::Pane(pane) => (pane, None),
            DropTarget::NewPane {
                neighbour_pane,
                side,
            } => (neighbour_pane, Some(side)),
        };
        let places = views.read::<SplitLayout>(&())?;
        let page = page_with_preview(pane, places, views.read::<PaneRects>(&())?)?;

        Some(side.map_or(page, |side| half(page, side)).into())
    }
}

impl Panes {
    /// Раскладка полосы панели `id`.
    pub(super) fn tab_bar(&self, id: PaneId, views: &ViewReader) -> Option<TabBarLayout> {
        let pane = self.state.get(&())?.pane(id)?;

        tab_bar_layout(pane, views.read::<PaneRects>(&())?, views)
    }

    /// Раскладка полос всех панелей.
    pub(super) fn tab_bars(&self, views: &ViewReader) -> Vec<(PaneId, TabBarLayout)> {
        let (Some(state), Some(rects)) = (self.state.get(&()), views.read::<PaneRects>(&())) else {
            return Vec::new();
        };
        let panes = state.panes.iter();

        panes
            .filter_map(|pane| Some((pane.id, tab_bar_layout(pane, rects, views)?)))
            .collect()
    }

    /// Запоминает вкладку `path`, нажатую в точке `at`.
    pub(super) fn press_tab(&mut self, path: PathBuf, at: Point, cx: &Cx<Self>) {
        let tab_position = self.state.get(&()).and_then(|state| state.find(&path));
        let corner = tab_position.and_then(|(id, index)| {
            let tab_bar = self.tab_bar(id, &cx.views())?;

            tab_bar.corner(index)
        });
        self.pressed_tab = corner.map(|(left, top)| PressedTab {
            path,
            pressed_at: at,
            has_moved: false,
            grab_offset: (left - at.x as f32, top - at.y as f32),
        });
    }

    /// Куда встанет вкладка `path`, если отпустить её в точке `at`: в полосу под этой точкой, у края
    /// страницы - в новую панель, в середине - в эту. `None` - вкладка останется на месте.
    fn drop_target(&self, path: &PathBuf, at: Point, views: &ViewReader) -> Option<DropTarget> {
        let state = self.state.get(&())?;
        let (from, index) = state.find(path)?;
        for (pane, tab_bar) in self.tab_bars(views) {
            if let Some(point) = tab_bar.local_point(at) {
                let index = tab_bar.drop_index(point, (pane == from).then_some(index));

                return Some(DropTarget::Row { pane, index });
            }
        }
        let places = views.read::<SplitLayout>(&())?;
        let rects = views.read::<PaneRects>(&())?;
        let (pane, page) = places.panes.iter().find_map(|(pane, _)| {
            let page = Rect::from(page_with_preview(*pane, places, rects)?);

            page.contains(at).then_some((*pane, page))
        })?;
        match edge_at(page, at) {
            Some(side) => {
                let mut next_state = state.clone();
                if !next_state.try_split(path, pane, side) {
                    return None;
                }

                Some(match has_room(state, &next_state, views) {
                    true => DropTarget::NewPane {
                        neighbour_pane: pane,
                        side,
                    },
                    false => DropTarget::NoRoom,
                })
            }
            None => (pane != from).then_some(DropTarget::Pane(pane)),
        }
    }

    /// Нажатую вкладку перетащили в точку `at`.
    pub(super) fn drag_to(&mut self, at: Point, cx: &mut Cx<Self>) {
        let Some(PressedTab {
            path,
            grab_offset,
            pressed_at,
            has_moved,
        }) = &mut self.pressed_tab
        else {
            return;
        };
        *has_moved |= *pressed_at != at;
        let (path, corner) = (
            path.clone(),
            (at.x as f32 + grab_offset.0, at.y as f32 + grab_offset.1),
        );
        let drop_target = self.drop_target(&path, at, &cx.views());
        let is_dragging = self
            .dragged_tab
            .get(&())
            .is_some_and(|dragged_tab| dragged_tab.released_at.is_none());
        let start = if is_dragging {
            cx.now
        } else {
            cx.now - HEAD_START
        };
        let dragged_tab = DraggedTab {
            path: path.clone(),
            corner,
            drop_target,
            released_at: None,
        };
        self.dragged_tab.insert((), dragged_tab, cx);
        self.spread_tabs(Some((&path, drop_target)), start, cx);
    }

    /// Раздвигает соседей там, куда встанет перетаскиваемая вкладка `dragged`, а без неё сдвигает
    /// их обратно.
    fn spread_tabs(
        &mut self,
        dragged: Option<(&PathBuf, Option<DropTarget>)>,
        start: Instant,
        cx: &mut Cx<Self>,
    ) {
        let Some(state) = self.state.get(&()) else {
            return;
        };
        let tab_bars = self.tab_bars(&cx.views());
        let source = dragged.and_then(|(path, drop_target)| {
            let (source, index) = state.find(path)?;
            let (_, tab_bar) = tab_bars.iter().find(|(id, _)| *id == source)?;

            Some((source, index, tab_bar.width(index)?, drop_target))
        });
        let mut targets: Vec<(PathBuf, TabCorner)> = Vec::new();
        for pane in &state.panes {
            let tab_bar = tab_bars.iter().find(|(id, _)| *id == pane.id);
            let shifts =
                tab_bar
                    .zip(source)
                    .map(|((_, tab_bar), (source, index, width, drop_target))| {
                        let gap = match drop_target {
                            Some(DropTarget::Row {
                                pane: target,
                                index: drop_index,
                            }) if target == pane.id => Some((drop_index, width)),
                            _ => None,
                        };

                        tab_bar.drag_shifts((source == pane.id).then_some(index), gap)
                    });
            let shifts = shifts.unwrap_or_else(|| vec![(0.0, 0.0); pane.tabs.len()]);
            targets.extend(pane.tabs.iter().cloned().zip(shifts));
        }
        for (path, target) in targets {
            let is_unchanged = |tab: &super::TabState| tab.shift.target == target;
            if self.tabs.get(&path).is_none_or(is_unchanged) {
                continue;
            }
            if let Some(tab) = self.tabs.get_mut(&path, cx) {
                let offset = tab.shift.at(cx.now);
                let animation = shift_animation(offset, target, start);
                tab.shift = TabShift { target, animation };
            }
        }
    }

    /// Ставит вкладки на свои места без плавного движения.
    pub(super) fn reset_shifts(&mut self, cx: &mut Cx<Self>) {
        for path in self.tabs.ids() {
            let is_still = |tab: &super::TabState| {
                tab.shift.target == (0.0, 0.0) && tab.shift.end_time().is_none()
            };
            if !self.tabs.get(&path).is_none_or(is_still)
                && let Some(tab) = self.tabs.get_mut(&path, cx)
            {
                tab.shift = TabShift::default();
            }
        }
    }

    /// Вкладку отпустили: она встаёт туда, куда её принесли, или, если `is_cancelled`, остаётся на
    /// месте.
    pub(super) fn release(&mut self, is_cancelled: bool, cx: &mut Cx<Self>) {
        self.pressed_tab = None;
        let Some(dragged_tab) = self.dragged_tab.get_mut(&(), cx) else {
            return;
        };
        dragged_tab.released_at.get_or_insert(cx.now);
        let drop_target = dragged_tab.drop_target.take().filter(|_| !is_cancelled);
        let path = dragged_tab.path.clone();
        if drop_target == Some(DropTarget::NoRoom) {
            cx.send(StatusMsg::Fail(t(UiText::NoRoomToSplit).into()));
        }
        let is_dropped = drop_target
            .zip(self.state.get_mut(&(), cx))
            .is_some_and(|(drop_target, state)| state.try_drop_tab(&path, drop_target));
        if !is_dropped {
            return self.spread_tabs(None, cx.now, cx);
        }
        self.reset_shifts(cx);
        cx.send(PanesMsg::Reveal);
        cx.focus(EDITOR);
    }

    /// Вкладки `path` больше нет: если тянули её, перетаскивание прекращается. Вкладка, которая уже
    /// отпущена и движется на своё место, встаёт на него сразу.
    pub(super) fn forget(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if self
            .pressed_tab
            .take_if(|pressed_tab| pressed_tab.path == *path)
            .is_some()
        {
            cx.release_pointer();
        }
        let is_finished = |dragged_tab: &DraggedTab| {
            dragged_tab.path == *path || dragged_tab.released_at.is_some()
        };
        if self.dragged_tab.get(&()).is_some_and(is_finished) {
            self.dragged_tab.remove(&(), cx);
            self.spread_tabs(None, cx.now, cx);
        }
    }

    pub(super) fn renamed(&mut self, old: &PathBuf, new: &PathBuf, cx: &mut Cx<Self>) {
        if let Some(pressed_tab) = self
            .pressed_tab
            .as_mut()
            .filter(|pressed_tab| pressed_tab.path == *old)
        {
            pressed_tab.path.clone_from(new);
        }
        if self
            .dragged_tab
            .get(&())
            .is_some_and(|dragged_tab| dragged_tab.path == *old)
            && let Some(dragged_tab) = self.dragged_tab.get_mut(&(), cx)
        {
            dragged_tab.path.clone_from(new);
        }
    }

    /// Когда отпущенная вкладка встанет на своё место.
    pub(super) fn arrival_time(&self, views: &ViewReader) -> Option<Instant> {
        let released_at = self.dragged_tab.get(&())?.released_at?;
        let place = views.read::<Place>(&PlaceId::self_placed(DRAGGED_TAB_AREA));

        Some(
            place
                .and_then(|place| animation_end(place.animation))
                .unwrap_or(released_at),
        )
    }

    /// Когда закончатся сдвиги вкладок, которые в `now` ещё идут.
    pub(super) fn shift_ends(&self, now: Instant) -> impl Iterator<Item = Instant> {
        let ends = self.tabs.iter().filter_map(|(_, tab)| tab.shift.end_time());

        ends.filter(move |end| *end > now)
    }
}
