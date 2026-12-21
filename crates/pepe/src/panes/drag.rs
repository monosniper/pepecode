//! Протяжка вкладки: она сама под указателем, соседи расступаются, отпущенная доезжает до места.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use super::{
    Panes,
    sides::Landing as Drop,
    strip::Strip,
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
    panes::{GHOST, msg::PanesMsg},
    widget::scroll::MoveAnimation,
};

/// За это время сдвиг проходит примерно две трети пути, в секундах.
const GLIDE: f64 = 0.06;
/// Ближе этого, в точках, сдвиг дошёл.
const THERE: f64 = 0.5;
/// Сколько сдвиги соседей уже едут в первом кадре протяжки.
const AHEAD: Duration = Duration::from_millis(33);

/// Левый верх вкладки или её сдвиг.
type Spot = (f32, f32);

/// Доезд из `from` в `to` с начала `start`.
fn slide(from: Spot, to: Spot, start: Instant) -> MoveAnimationXY {
    let side = |from: f32, to: f32| {
        MoveAnimation::without_limit(f64::from(to - from), THERE, GLIDE, start)
    };

    MoveAnimationXY {
        x: side(from.0, to.0),
        y: side(from.1, to.1),
    }
}

/// Когда доезд кончится.
fn end(slide: MoveAnimationXY) -> Option<Instant> {
    let ends = [slide.x, slide.y].into_iter().flatten();

    ends.map(|glide| glide.end()).max()
}

/// Сдвиг вкладки от её места: соседи протягиваемой расступаются.
#[derive(Default)]
pub(super) struct Shift {
    to: Spot,
    slide: MoveAnimationXY,
}

impl Shift {
    pub(super) fn at(&self, now: Instant) -> Spot {
        let left =
            |glide: Option<MoveAnimation>| glide.map_or(0.0, |glide| glide.offset(now)) as f32;

        (
            self.to.0 + left(self.slide.x),
            self.to.1 + left(self.slide.y),
        )
    }

    fn end(&self) -> Option<Instant> {
        end(self.slide)
    }
}

/// Нажатая вкладка: её можно понести.
pub(super) struct Held {
    pub(super) path: PathBuf,
    /// Где нажата.
    pub(super) from: Point,
    /// Левый верх вкладки от указателя.
    grip: Spot,
}

/// Вкладка над окном: под указателем или на пути к своему месту в ряду.
pub(super) struct Ghost {
    pub(super) path: PathBuf,
    /// Левый верх в окне, когда её вели последний раз.
    spot: Spot,
    landing: Option<Drop>,
    /// Когда отпущена.
    home: Option<Instant>,
}

/// Вкладка `path` в полосе по опубликованному.
fn laid(path: &PathBuf, seen: &mut TrackingReader) -> Option<(Strip, usize)> {
    let tabs = seen.read::<Tabs>(&())?;
    let at = |side: &usize| tabs.rows[*side].iter().position(|it| it == path);
    let side = [0, 1].into_iter().find(|side| at(side).is_some())?;
    let area = seen.read::<PaneRects>(&())?.0[side]?.tabs;
    let strip = Strip::new(
        &tabs.rows[side],
        area,
        tabs.tops[side],
        seen.look(),
        seen.fonts(),
    );

    Some((strip, at(&side)?))
}

impl ComputeView<Area> for Ghost {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Floating)
    }
}

impl ComputeView<Place> for Ghost {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        let Some((strip, at)) = laid(&self.path, seen) else {
            return PlaceView::default();
        };
        let Some((width, home)) = strip.width(at).zip(strip.spot(at)) else {
            return PlaceView::default();
        };
        let (spot, slide) = match self.home {
            Some(start) => (home, slide(self.spot, home, start)),
            None => (self.spot, MoveAnimationXY::default()),
        };
        let rect = Rect::new(
            spot.0.into(),
            spot.1.into(),
            width.into(),
            strip.height() as f64,
        );

        PlaceView {
            slide,
            ..rect.into()
        }
    }
}

impl ComputeView<NewPanePreview> for Ghost {
    /// Правая половина текста: там встанет новая панель.
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> Option<Rect> {
        let text = seen.read::<PaneRects>(&())?.0[0]?.text;
        let half = text.width / 2;

        (self.landing == Some(Drop::Split)).then(|| {
            pepe_ui::draw::Area {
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
    pub(super) fn strips(&self, seen: &ViewReader) -> [Option<Strip>; 2] {
        let islands = seen.read::<PaneRects>(&());

        [0, 1].map(|side| {
            let sides = self.sides.get(&())?;
            let area = islands?.0[side]?.tabs;
            let (row, top) = (&sides.rows[side], sides.tops[side]);

            Some(Strip::new(row, area, top, seen.look(), seen.fonts()))
        })
    }

    /// Вкладка `path` нажата в точке `at`.
    pub(super) fn take(&mut self, path: PathBuf, at: Point, cx: &Cx<Self>) {
        let place = self.sides.get(&()).and_then(|sides| sides.find(&path));
        let spot =
            place.and_then(|(side, index)| self.strips(&cx.views())[side].as_ref()?.spot(index));
        self.held = spot.map(|(left, top)| Held {
            path,
            from: at,
            grip: (left - at.x as f32, top - at.y as f32),
        });
    }

    /// Куда встанет вкладка `path`, если бросить её в точке `at`: в ряд полосы под ней, а при одной
    /// панели и на правую половину листа - в новую панель.
    fn landing(&self, path: &PathBuf, at: Point, seen: &ViewReader) -> Option<Drop> {
        let sides = self.sides.get(&())?;
        let (from, index) = sides.find(path)?;
        for (side, strip) in self.strips(seen).iter().enumerate() {
            if let Some((strip, at)) = strip.as_ref().and_then(|it| Some((it, it.inside(at)?))) {
                let slot = strip.slot(at, (side == from).then_some(index));

                return Some(Drop::Row {
                    right: side == 1,
                    slot,
                });
            }
        }
        let sheet = Rect::from(seen.read::<PaneRects>(&())?.0[0]?.sheet);
        let half = at.x >= sheet.x + sheet.width / 2.0;
        let room = sides.alone() && sides.rows[0].len() > 1;

        (room && sheet.contains(at) && half).then_some(Drop::Split)
    }

    /// Нажатую вкладку ведут в точку `at`.
    pub(super) fn pull(&mut self, at: Point, cx: &mut Cx<Self>) {
        let Some(Held { path, grip, .. }) = &self.held else {
            return;
        };
        let (path, spot) = (path.clone(), (at.x as f32 + grip.0, at.y as f32 + grip.1));
        let landing = self.landing(&path, at, &cx.views());
        let going = self
            .ghost
            .get(&())
            .is_some_and(|ghost| ghost.home.is_none());
        let start = if going { cx.now } else { cx.now - AHEAD };
        let ghost = Ghost {
            path: path.clone(),
            spot,
            landing,
            home: None,
        };
        self.ghost.insert((), ghost, cx);
        self.part(Some((&path, landing)), start, cx);
    }

    /// Соседи протягиваемой вкладки `drag` расступаются там, куда её бросят; без неё сходятся.
    fn part(&mut self, drag: Option<(&PathBuf, Option<Drop>)>, start: Instant, cx: &mut Cx<Self>) {
        let Some(sides) = self.sides.get(&()) else {
            return;
        };
        let strips = self.strips(&cx.views());
        let from = drag.and_then(|(path, landing)| {
            let (side, at) = sides.find(path)?;

            Some((side, at, strips[side].as_ref()?.width(at)?, landing))
        });
        let mut moves: Vec<(PathBuf, Spot)> = Vec::new();
        for (side, strip) in strips.iter().enumerate() {
            let row = &sides.rows[side];
            let spread = strip
                .as_ref()
                .zip(from)
                .map(|(strip, (own, at, width, landing))| {
                    let gap = match landing {
                        Some(Drop::Row { right, slot }) if usize::from(right) == side => {
                            Some((slot, width))
                        }
                        _ => None,
                    };

                    strip.spread((own == side).then_some(at), gap)
                });
            let spread = spread.unwrap_or_else(|| vec![(0.0, 0.0); row.len()]);
            moves.extend(row.iter().cloned().zip(spread));
        }
        for (path, to) in moves {
            let same = |tab: &super::Tab| tab.shift.to == to;
            if self.tabs.get(&path).is_none_or(same) {
                continue;
            }
            if let Some(tab) = self.tabs.get_mut(&path, cx) {
                let from = tab.shift.at(cx.now);
                let slide = slide(from, to, start);
                tab.shift = Shift { to, slide };
            }
        }
    }

    /// Вкладки стоят на своих местах без доезда.
    pub(super) fn settle(&mut self, cx: &mut Cx<Self>) {
        for path in self.tabs.ids() {
            let still = |tab: &super::Tab| tab.shift.to == (0.0, 0.0) && tab.shift.end().is_none();
            if !self.tabs.get(&path).is_none_or(still)
                && let Some(tab) = self.tabs.get_mut(&path, cx)
            {
                tab.shift = Shift::default();
            }
        }
    }

    /// Вкладка отпущена: брошена в цель или, с `cancelled`, остаётся на месте.
    pub(super) fn release(&mut self, cancelled: bool, cx: &mut Cx<Self>) {
        self.held = None;
        let Some(ghost) = self.ghost.get_mut(&(), cx) else {
            return;
        };
        ghost.home.get_or_insert(cx.now);
        let landing = ghost.landing.take().filter(|_| !cancelled);
        let path = ghost.path.clone();
        let moved = landing
            .zip(self.sides.get_mut(&(), cx))
            .is_some_and(|(landing, sides)| sides.drop(&path, landing));
        if !moved {
            return self.part(None, cx.now, cx);
        }
        self.settle(cx);
        cx.send(PanesMsg::Reveal);
        cx.focus(EDITOR);
    }

    /// Вкладки `path` нет: вести нечего; отпущенная вкладка, которая ещё летит на место, встаёт на
    /// него сразу.
    pub(super) fn forget(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if self.held.take_if(|held| held.path == *path).is_some() {
            cx.release_pointer();
        }
        let gone = |ghost: &Ghost| ghost.path == *path || ghost.home.is_some();
        if self.ghost.get(&()).is_some_and(gone) {
            self.ghost.remove(&(), cx);
            self.part(None, cx.now, cx);
        }
    }

    pub(super) fn renamed(&mut self, old: &PathBuf, new: &PathBuf, cx: &mut Cx<Self>) {
        if let Some(held) = self.held.as_mut().filter(|held| held.path == *old) {
            held.path.clone_from(new);
        }
        if self.ghost.get(&()).is_some_and(|ghost| ghost.path == *old)
            && let Some(ghost) = self.ghost.get_mut(&(), cx)
        {
            ghost.path.clone_from(new);
        }
    }

    /// Когда отпущенная вкладка будет на месте.
    pub(super) fn landed(&self, seen: &ViewReader) -> Option<Instant> {
        let home = self.ghost.get(&())?.home?;
        let place = seen.read::<Place>(&PlaceId::self_placed(GHOST));

        Some(place.and_then(|place| end(place.slide)).unwrap_or(home))
    }

    /// Концы сдвигов, которые в `now` ещё едут.
    pub(super) fn moving(&self, now: Instant) -> impl Iterator<Item = Instant> {
        let ends = self.tabs.iter().filter_map(|(_, tab)| tab.shift.end());

        ends.filter(move |end| *end > now)
    }
}
