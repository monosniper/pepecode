//! Перетаскивание вкладки: она следует за указателем, соседи расступаются, а отпущенная вкладка
//! плавно движется на своё место.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use super::{
    Panes,
    state::DropTarget,
    tab_bar_layout::TabBarLayout,
    view::{NewPanePreview, PaneRects, Tabs},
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
    let tabs = views.read::<Tabs>(&())?;
    let index_in = |side: &usize| tabs.tabs[*side].iter().position(|it| it == path);
    let side = [0, 1].into_iter().find(|side| index_in(side).is_some())?;
    let tab_bar_rect = views.read::<PaneRects>(&())?.0[side]?.tabs;
    let tab_bar = TabBarLayout::new(
        &tabs.tabs[side],
        tab_bar_rect,
        tabs.first_visible_rows[side],
        views.style(),
        views.fonts(),
    );

    Some((tab_bar, index_in(&side)?))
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

impl ComputeView<NewPanePreview> for DraggedTab {
    /// Правая половина текста: там появится новая панель.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Option<Rect> {
        let text_rect = views.read::<PaneRects>(&())?.0[0]?.text;
        let half_width = text_rect.width / 2;

        (self.drop_target == Some(DropTarget::NewPane)).then(|| {
            pepe_ui::draw::PixelRect {
                left: text_rect.left + half_width,
                width: text_rect.width - half_width,
                ..text_rect
            }
            .into()
        })
    }
}

impl Panes {
    /// Раскладка полос обеих панелей.
    pub(super) fn tab_bar_layouts(&self, views: &ViewReader) -> [Option<TabBarLayout>; 2] {
        let panes = views.read::<PaneRects>(&());

        [0, 1].map(|side| {
            let state = self.state.get(&())?;
            let tab_bar_rect = panes?.0[side]?.tabs;
            let (paths, first_row) = (&state.tabs[side], state.first_visible_rows[side]);

            Some(TabBarLayout::new(
                paths,
                tab_bar_rect,
                first_row,
                views.style(),
                views.fonts(),
            ))
        })
    }

    /// Запоминает вкладку `path`, нажатую в точке `at`.
    pub(super) fn press_tab(&mut self, path: PathBuf, at: Point, cx: &Cx<Self>) {
        let tab_position = self.state.get(&()).and_then(|state| state.find(&path));
        let corner = tab_position.and_then(|(side, index)| {
            self.tab_bar_layouts(&cx.views())[side]
                .as_ref()?
                .corner(index)
        });
        self.pressed_tab = corner.map(|(left, top)| PressedTab {
            path,
            pressed_at: at,
            grab_offset: (left - at.x as f32, top - at.y as f32),
        });
    }

    /// Куда встанет вкладка `path`, если отпустить её в точке `at`: в полосу под этой точкой. Если
    /// панель одна, то правая половина страницы - это новая панель.
    fn drop_target(&self, path: &PathBuf, at: Point, views: &ViewReader) -> Option<DropTarget> {
        let state = self.state.get(&())?;
        let (from_side, index) = state.find(path)?;
        for (side, tab_bar) in self.tab_bar_layouts(views).iter().enumerate() {
            if let Some((tab_bar, point)) = tab_bar
                .as_ref()
                .and_then(|tab_bar| Some((tab_bar, tab_bar.local_point(at)?)))
            {
                let drop_index = tab_bar.drop_index(point, (side == from_side).then_some(index));

                return Some(DropTarget::Row {
                    right: side == 1,
                    index: drop_index,
                });
            }
        }
        let page = Rect::from(views.read::<PaneRects>(&())?.0[0]?.page);
        let is_right_half = at.x >= page.x + page.width / 2.0;
        let can_split = state.is_single() && state.tabs[0].len() > 1;

        (can_split && page.contains(at) && is_right_half).then_some(DropTarget::NewPane)
    }

    /// Нажатую вкладку перетащили в точку `at`.
    pub(super) fn drag_to(&mut self, at: Point, cx: &mut Cx<Self>) {
        let Some(PressedTab {
            path, grab_offset, ..
        }) = &self.pressed_tab
        else {
            return;
        };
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
        let tab_bars = self.tab_bar_layouts(&cx.views());
        let source = dragged.and_then(|(path, drop_target)| {
            let (side, index) = state.find(path)?;
            let width = tab_bars[side].as_ref()?.width(index)?;

            Some((side, index, width, drop_target))
        });
        let mut targets: Vec<(PathBuf, TabCorner)> = Vec::new();
        for (side, tab_bar) in tab_bars.iter().enumerate() {
            let tabs = &state.tabs[side];
            let shifts = tab_bar.as_ref().zip(source).map(
                |(tab_bar, (source_side, index, width, drop_target))| {
                    let gap = match drop_target {
                        Some(DropTarget::Row {
                            right,
                            index: drop_index,
                        }) if usize::from(right) == side => Some((drop_index, width)),
                        _ => None,
                    };

                    tab_bar.drag_shifts((source_side == side).then_some(index), gap)
                },
            );
            let shifts = shifts.unwrap_or_else(|| vec![(0.0, 0.0); tabs.len()]);
            targets.extend(tabs.iter().cloned().zip(shifts));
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
