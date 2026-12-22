//! Перетаскивание вкладки: она сама под указателем, соседи расступаются, отпущенная плавно
//! движется до места.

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
/// Ближе этого, в точках, сдвиг дошёл.
const STOP_DISTANCE: f64 = 0.5;
/// Сколько сдвиги соседей уже движутся в первом кадре перетаскивания.
const HEAD_START: Duration = Duration::from_millis(33);

/// Левый верх вкладки или её сдвиг.
type TabCorner = (f32, f32);

/// Плавное движение из `from` в `to` с начала `start`.
fn shift_animation(from: TabCorner, to: TabCorner, start: Instant) -> MoveAnimationXY {
    let side = |from: f32, to: f32| {
        MoveAnimation::without_limit(f64::from(to - from), STOP_DISTANCE, SHIFT_DECAY, start)
    };

    MoveAnimationXY {
        x: side(from.0, to.0),
        y: side(from.1, to.1),
    }
}

/// Когда плавное движение кончится.
fn animation_end(slide: MoveAnimationXY) -> Option<Instant> {
    let ends = [slide.x, slide.y].into_iter().flatten();

    ends.map(|glide| glide.end()).max()
}

/// Сдвиг вкладки от её места: соседи перетаскиваемой расступаются.
#[derive(Default)]
pub(super) struct TabShift {
    target: TabCorner,
    animation: MoveAnimationXY,
}

impl TabShift {
    pub(super) fn at(&self, now: Instant) -> TabCorner {
        let left =
            |glide: Option<MoveAnimation>| glide.map_or(0.0, |glide| glide.offset(now)) as f32;

        (
            self.target.0 + left(self.animation.x),
            self.target.1 + left(self.animation.y),
        )
    }

    fn end_time(&self) -> Option<Instant> {
        animation_end(self.animation)
    }
}

/// Нажатая вкладка: её можно перетащить.
pub(super) struct PressedTab {
    pub(super) path: PathBuf,
    /// Где нажата.
    pub(super) pressed_at: Point,
    /// Левый верх вкладки от указателя.
    grab_offset: TabCorner,
}

/// Вкладка над окном: под указателем или на пути к своему месту в ряду.
pub(super) struct DraggedTab {
    pub(super) path: PathBuf,
    /// Левый верх в окне, когда её тянули последний раз.
    corner: TabCorner,
    drop_target: Option<DropTarget>,
    /// Когда отпущена.
    released_at: Option<Instant>,
}

/// Вкладка `path` в полосе по опубликованному.
fn find_in_tab_bar(path: &PathBuf, views: &mut TrackingReader) -> Option<(TabBarLayout, usize)> {
    let tabs = views.read::<Tabs>(&())?;
    let at = |side: &usize| tabs.tabs[*side].iter().position(|it| it == path);
    let side = [0, 1].into_iter().find(|side| at(side).is_some())?;
    let area = views.read::<PaneRects>(&())?.0[side]?.tabs;
    let strip = TabBarLayout::new(
        &tabs.tabs[side],
        area,
        tabs.first_visible_rows[side],
        views.style(),
        views.fonts(),
    );

    Some((strip, at(&side)?))
}

impl ComputeView<Area> for DraggedTab {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Floating)
    }
}

impl ComputeView<Place> for DraggedTab {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let Some((strip, at)) = find_in_tab_bar(&self.path, views) else {
            return PlaceView::default();
        };
        let Some((width, home)) = strip.width(at).zip(strip.corner(at)) else {
            return PlaceView::default();
        };
        let (spot, slide) = match self.released_at {
            Some(start) => (home, shift_animation(self.corner, home, start)),
            None => (self.corner, MoveAnimationXY::default()),
        };
        let rect = Rect::new(
            spot.0.into(),
            spot.1.into(),
            width.into(),
            strip.height() as f64,
        );

        PlaceView {
            animation: slide,
            ..rect.into()
        }
    }
}

impl ComputeView<NewPanePreview> for DraggedTab {
    /// Правая половина текста: там встанет новая панель.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Option<Rect> {
        let text = views.read::<PaneRects>(&())?.0[0]?.text;
        let half = text.width / 2;

        (self.drop_target == Some(DropTarget::NewPane)).then(|| {
            pepe_ui::draw::PixelRect {
                left: text.left + half,
                width: text.width - half,
                ..text
            }
            .into()
        })
    }
}

impl Panes {
    /// Полосы панелей по своему порядку вкладок.
    pub(super) fn tab_bar_layouts(&self, views: &ViewReader) -> [Option<TabBarLayout>; 2] {
        let panes = views.read::<PaneRects>(&());

        [0, 1].map(|side| {
            let sides = self.state.get(&())?;
            let area = panes?.0[side]?.tabs;
            let (row, top) = (&sides.tabs[side], sides.first_visible_rows[side]);

            Some(TabBarLayout::new(
                row,
                area,
                top,
                views.style(),
                views.fonts(),
            ))
        })
    }

    /// Вкладка `path` нажата в точке `at`.
    pub(super) fn press_tab(&mut self, path: PathBuf, at: Point, cx: &Cx<Self>) {
        let place = self.state.get(&()).and_then(|sides| sides.find(&path));
        let spot = place.and_then(|(side, index)| {
            self.tab_bar_layouts(&cx.views())[side]
                .as_ref()?
                .corner(index)
        });
        self.pressed_tab = spot.map(|(left, top)| PressedTab {
            path,
            pressed_at: at,
            grab_offset: (left - at.x as f32, top - at.y as f32),
        });
    }

    /// Куда встанет вкладка `path`, если бросить её в точке `at`: в ряд полосы под ней, а при одной
    /// панели и на правую половину страницы - в новую панель.
    fn drop_target(&self, path: &PathBuf, at: Point, views: &ViewReader) -> Option<DropTarget> {
        let sides = self.state.get(&())?;
        let (from, index) = sides.find(path)?;
        for (side, strip) in self.tab_bar_layouts(views).iter().enumerate() {
            if let Some((strip, at)) = strip
                .as_ref()
                .and_then(|it| Some((it, it.local_point(at)?)))
            {
                let slot = strip.drop_index(at, (side == from).then_some(index));

                return Some(DropTarget::Row {
                    right: side == 1,
                    index: slot,
                });
            }
        }
        let sheet = Rect::from(views.read::<PaneRects>(&())?.0[0]?.page);
        let half = at.x >= sheet.x + sheet.width / 2.0;
        let room = sides.is_single() && sides.tabs[0].len() > 1;

        (room && sheet.contains(at) && half).then_some(DropTarget::NewPane)
    }

    /// Нажатую вкладку тянут в точку `at`.
    pub(super) fn drag_to(&mut self, at: Point, cx: &mut Cx<Self>) {
        let Some(PressedTab {
            path, grab_offset, ..
        }) = &self.pressed_tab
        else {
            return;
        };
        let (path, spot) = (
            path.clone(),
            (at.x as f32 + grab_offset.0, at.y as f32 + grab_offset.1),
        );
        let landing = self.drop_target(&path, at, &cx.views());
        let going = self
            .dragged_tab
            .get(&())
            .is_some_and(|ghost| ghost.released_at.is_none());
        let start = if going { cx.now } else { cx.now - HEAD_START };
        let ghost = DraggedTab {
            path: path.clone(),
            corner: spot,
            drop_target: landing,
            released_at: None,
        };
        self.dragged_tab.insert((), ghost, cx);
        self.spread_tabs(Some((&path, landing)), start, cx);
    }

    /// Соседи перетаскиваемой вкладки `drag` расступаются там, куда её бросят; без неё сходятся.
    fn spread_tabs(
        &mut self,
        drag: Option<(&PathBuf, Option<DropTarget>)>,
        start: Instant,
        cx: &mut Cx<Self>,
    ) {
        let Some(sides) = self.state.get(&()) else {
            return;
        };
        let strips = self.tab_bar_layouts(&cx.views());
        let from = drag.and_then(|(path, landing)| {
            let (side, at) = sides.find(path)?;

            Some((side, at, strips[side].as_ref()?.width(at)?, landing))
        });
        let mut moves: Vec<(PathBuf, TabCorner)> = Vec::new();
        for (side, strip) in strips.iter().enumerate() {
            let row = &sides.tabs[side];
            let spread = strip
                .as_ref()
                .zip(from)
                .map(|(strip, (own, at, width, landing))| {
                    let gap = match landing {
                        Some(DropTarget::Row { right, index: slot })
                            if usize::from(right) == side =>
                        {
                            Some((slot, width))
                        }
                        _ => None,
                    };

                    strip.drag_shifts((own == side).then_some(at), gap)
                });
            let spread = spread.unwrap_or_else(|| vec![(0.0, 0.0); row.len()]);
            moves.extend(row.iter().cloned().zip(spread));
        }
        for (path, to) in moves {
            let same = |tab: &super::TabState| tab.shift.target == to;
            if self.tabs.get(&path).is_none_or(same) {
                continue;
            }
            if let Some(tab) = self.tabs.get_mut(&path, cx) {
                let from = tab.shift.at(cx.now);
                let slide = shift_animation(from, to, start);
                tab.shift = TabShift {
                    target: to,
                    animation: slide,
                };
            }
        }
    }

    /// Вкладки стоят на своих местах без плавного движения.
    pub(super) fn reset_shifts(&mut self, cx: &mut Cx<Self>) {
        for path in self.tabs.ids() {
            let still = |tab: &super::TabState| {
                tab.shift.target == (0.0, 0.0) && tab.shift.end_time().is_none()
            };
            if !self.tabs.get(&path).is_none_or(still)
                && let Some(tab) = self.tabs.get_mut(&path, cx)
            {
                tab.shift = TabShift::default();
            }
        }
    }

    /// Вкладка отпущена: брошена в цель или, с `cancelled`, остаётся на месте.
    pub(super) fn release(&mut self, cancelled: bool, cx: &mut Cx<Self>) {
        self.pressed_tab = None;
        let Some(ghost) = self.dragged_tab.get_mut(&(), cx) else {
            return;
        };
        ghost.released_at.get_or_insert(cx.now);
        let landing = ghost.drop_target.take().filter(|_| !cancelled);
        let path = ghost.path.clone();
        let moved = landing
            .zip(self.state.get_mut(&(), cx))
            .is_some_and(|(landing, sides)| sides.drop_tab(&path, landing));
        if !moved {
            return self.spread_tabs(None, cx.now, cx);
        }
        self.reset_shifts(cx);
        cx.send(PanesMsg::Reveal);
        cx.focus(EDITOR);
    }

    /// Вкладки `path` нет: тянуть нечего; отпущенная вкладка, которая ещё движется на место,
    /// встаёт на него сразу.
    pub(super) fn forget(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if self
            .pressed_tab
            .take_if(|held| held.path == *path)
            .is_some()
        {
            cx.release_pointer();
        }
        let gone = |ghost: &DraggedTab| ghost.path == *path || ghost.released_at.is_some();
        if self.dragged_tab.get(&()).is_some_and(gone) {
            self.dragged_tab.remove(&(), cx);
            self.spread_tabs(None, cx.now, cx);
        }
    }

    pub(super) fn renamed(&mut self, old: &PathBuf, new: &PathBuf, cx: &mut Cx<Self>) {
        if let Some(held) = self.pressed_tab.as_mut().filter(|held| held.path == *old) {
            held.path.clone_from(new);
        }
        if self
            .dragged_tab
            .get(&())
            .is_some_and(|ghost| ghost.path == *old)
            && let Some(ghost) = self.dragged_tab.get_mut(&(), cx)
        {
            ghost.path.clone_from(new);
        }
    }

    /// Когда отпущенная вкладка будет на месте.
    pub(super) fn arrival_time(&self, views: &ViewReader) -> Option<Instant> {
        let home = self.dragged_tab.get(&())?.released_at?;
        let place = views.read::<Place>(&PlaceId::self_placed(DRAGGED_TAB_AREA));

        Some(
            place
                .and_then(|place| animation_end(place.animation))
                .unwrap_or(home),
        )
    }

    /// Концы сдвигов, которые в `now` ещё движутся.
    pub(super) fn shift_ends(&self, now: Instant) -> impl Iterator<Item = Instant> {
        let ends = self.tabs.iter().filter_map(|(_, tab)| tab.shift.end_time());

        ends.filter(move |end| *end > now)
    }
}
