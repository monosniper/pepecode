//! Команды вкладок о панелях и протяжке: перестановка, доля панелей, место броска, доезд
//! сдвигов и призрака. Раскладку полос и отрисовку приносит маршрутизатор аргументом.

use std::{path::PathBuf, time::Instant};

use pepe_core::Editor;

use super::{
    Panes, SHARE_MIN, Sides,
    tab_drag::{GLIDE_STEP, Strip, TabDrop, ease},
};
use crate::{app::Fx, paint};

/// Указатель в окне.
type Point = (f64, f64);
/// Левый верх вкладки в окне или её сдвиг.
type Spot = (f32, f32);

impl Panes {
    /// Перестановка вкладок `step` (порядок, панели, показанные); призрак остаётся у своей
    /// вкладки, сдвиги соседей обнуляются. `false` - `step` ничего не изменил.
    pub(crate) fn rearrange(
        &mut self,
        step: impl FnOnce(&mut Sides, &mut Vec<PathBuf>, &mut usize) -> bool,
        fx: &mut Fx<Self>,
    ) -> bool {
        let ghost = (self.tab_animation.ghost)
            .and_then(|(index, at)| Some((self.tabs.get(index)?.clone(), at)));
        if !step(&mut self.sides, &mut self.tabs, &mut self.active) {
            return false;
        }
        let ghost = ghost.and_then(|(path, at)| Some((self.index_of(&path)?, at)));
        self.tab_animation.shifts.fill((0.0, 0.0));
        self.tab_animation.ghost = ghost;
        self.reveal = true;
        self.announce(fx);

        true
    }

    /// Доля левой панели.
    pub(crate) fn set_share(&mut self, share: f32) {
        self.sides.share = share.clamp(SHARE_MIN, 1.0 - SHARE_MIN);
    }

    /// Верхний ряд полосы другой панели - `top`, рядов на экране - `rows`.
    pub(crate) fn set_other_top(&mut self, top: usize, rows: usize) {
        (self.sides.other_top, self.rows.1) = (top, rows);
    }

    /// Файл `path` просили открыть в соседней панели; `None` - просьба снята.
    pub(crate) fn ask_aside(&mut self, path: Option<PathBuf>) {
        self.sides.aside = path;
    }

    /// Куда встанет вкладка `index`, если бросить её в точке `at`: в ряд полосы под ней или, при
    /// одной панели, на правую половину листа `sheet` - в новую панель. `texts` - тексты вкладок
    /// по порядку.
    pub(crate) fn drop_target(
        &self,
        (texts, strips): (&[&Editor], &[Strip]),
        at: (f64, f64),
        scale: f32,
        painter: &mut paint::Painter,
        sheet: paint::Area,
        index: usize,
    ) -> Option<TabDrop> {
        let len = self.len();
        if let Some((right, slot)) =
            (self.slot_under(texts, strips, at, scale, painter, index)).filter(|_| len > 0)
        {
            return Some(TabDrop::Row { right, slot });
        }
        let (x, y) = at;
        let inside = (sheet.left as f64..(sheet.left + sheet.width) as f64).contains(&x)
            && (sheet.top as f64..(sheet.top + sheet.height) as f64).contains(&y);
        let half = sheet.left as f64 + sheet.width as f64 / 2.0;
        (self.sides.cut.is_none() && len > 1 && index < len && inside && x >= half)
            .then_some(TabDrop::Split)
    }

    /// Ряд вкладок под точкой `at` для протягиваемой вкладки `dragged`: панель (`true` -
    /// правая) и место броска в общем ряду.
    pub(crate) fn slot_under(
        &self,
        texts: &[&Editor],
        strips: &[Strip],
        at: Point,
        scale: f32,
        painter: &mut paint::Painter,
        dragged: usize,
    ) -> Option<(bool, usize)> {
        let (x, y) = at;
        let (area, right, span, top) = strips.iter().find(|(area, ..)| {
            let (left, top) = (area.left as f64, area.top as f64);
            (left..left + area.width as f64).contains(&x)
                && (top..top + area.height as f64).contains(&y)
        })?;
        let point = (x - area.left as f64, y - area.top as f64);
        let inside = span.contains(&dragged).then(|| dragged - span.start);
        let room = (area.width, *top);
        let slot = painter.tab_slot(point, scale, &texts[span.clone()], room, inside);

        Some((*right, span.start + slot))
    }

    /// Нажатая вкладка идёт за указателем `at`: дальше `far` от нажатия начинается протяжка,
    /// цель броска - `target` от места указателя. `Some(true)` - цель сменилась.
    pub(crate) fn pull_drag(
        &mut self,
        at: Point,
        far: f64,
        target: impl FnOnce(&Panes, usize) -> Option<TabDrop>,
    ) -> Option<bool> {
        let mut drag = self.drag?;
        drag.moving |= (at.0 - drag.from.0).hypot(at.1 - drag.from.1) > far;
        if !drag.moving {
            return None;
        }
        let target = target(self, drag.index);
        let changed = !self
            .drag
            .is_some_and(|old| old.moving && old.target == target);
        drag.target = target;
        self.drag = Some(drag);

        Some(changed)
    }

    /// Протяжка кончилась броском: вкладка, панель (`true` - правая), место в общем ряду и
    /// была ли цель. `None` - вкладку не тянули.
    pub(crate) fn dropped(&mut self) -> Option<(usize, bool, usize, bool)> {
        let drag = self.drag.take().filter(|drag| drag.moving)?;
        let (right, slot) = match drag.target {
            Some(TabDrop::Row { right, slot, .. }) => (right, slot),
            Some(TabDrop::Split) => (true, self.tabs.len()),
            None => (false, drag.index),
        };

        Some((drag.index, right, slot, drag.target.is_some()))
    }

    /// Шаг сдвигов вкладок и призрака к их цели в кадре `now`; тексты вкладок `texts` по
    /// порядку, полосы панелей `strips` при масштабе `scale` (`None` - окна нет), указатель `at`.
    /// `true` - ещё едут.
    pub(crate) fn glide_tabs(
        &mut self,
        texts: &[&Editor],
        now: Instant,
        strips: &[Strip],
        scale: Option<f32>,
        painter: &mut paint::Painter,
        at: Point,
    ) -> bool {
        let len = self.tabs.len();
        let drag = (self.drag).filter(|drag| drag.moving && drag.index < len);
        let glide = &mut self.tab_animation;
        glide.shifts.resize(len, (0.0, 0.0));
        glide.ghost = glide.ghost.filter(|(index, _)| *index < len);
        if drag.is_none() && glide.ghost.is_none() && glide.shifts.iter().all(|&s| s == (0.0, 0.0))
        {
            glide.at = None;
            return false;
        }
        let step = glide.at.map_or(GLIDE_STEP, |at| (now - at).min(GLIDE_STEP));
        glide.at = Some(now);
        let Some(scale) = scale else {
            return false;
        };
        let (spots, targets) = self.glide_targets(texts, strips, scale, painter, drag);
        let glide = &mut self.tab_animation;
        let step = step.as_secs_f32();
        let mut done = true;
        for (shift, target) in glide.shifts.iter_mut().zip(targets) {
            done &= ease(&mut shift.0, target.0, step) & ease(&mut shift.1, target.1, step);
        }
        glide.ghost = match (drag, glide.ghost) {
            (Some(drag), _) => {
                let (left, top) = drag.spot;
                let moved = ((at.0 - drag.from.0) as f32, (at.1 - drag.from.1) as f32);
                Some((drag.index, (left + moved.0, top + moved.1)))
            }
            (None, Some((index, (mut x, mut y)))) => {
                let (left, top) = spots[index];
                let arrived = ease(&mut x, left, step) & ease(&mut y, top, step);
                done &= arrived;
                (!arrived).then_some((index, (x, y)))
            }
            (None, None) => None,
        };

        !done
    }

    /// Место каждой вкладки в окне без сдвигов и цель её сдвига при протяжке `drag`.
    fn glide_targets(
        &self,
        texts: &[&Editor],
        strips: &[Strip],
        scale: f32,
        painter: &mut paint::Painter,
        drag: Option<super::TabDrag>,
    ) -> (Vec<Spot>, Vec<Spot>) {
        let len = self.tabs.len();
        let mut spots = vec![(0.0, 0.0); len];
        let mut targets = vec![(0.0, 0.0); len];
        let dragged = drag.map(|drag| drag.index);
        let mut placed_all = Vec::new();
        for (area, right, span, top) in strips {
            let placed = painter.tab_places(scale, &texts[span.clone()], area.width);
            for (index, &(row, left, _)) in placed.iter().enumerate() {
                let above = paint::tab_row_top(row.saturating_sub(*top), scale);
                spots[span.start + index] = (area.left as f32 + left, (area.top + above) as f32);
            }
            placed_all.push((*right, span.clone(), placed, area.width));
        }
        let room = dragged.and_then(|dragged| {
            (placed_all.iter())
                .find(|(_, span, ..)| span.contains(&dragged))
                .map(|(_, span, placed, ..)| {
                    let (_, left, right) = placed[dragged - span.start];
                    right - left
                })
        });
        let (Some(drag), Some(room)) = (drag, room) else {
            return (spots, targets);
        };
        for (right, span, _, width) in placed_all {
            let inside = span.contains(&drag.index).then(|| drag.index - span.start);
            let gap = match drag.target {
                Some(TabDrop::Row { right: to, slot }) if to == right => {
                    Some((slot - span.start, room))
                }
                _ => None,
            };
            let tabs = &texts[span.clone()];
            let shifts = painter.tab_spread(scale, tabs, width, inside, gap);
            targets[span].copy_from_slice(&shifts);
        }

        (spots, targets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabs(names: &[&str]) -> Panes {
        Panes {
            tabs: names.iter().map(PathBuf::from).collect(),
            ..Panes::default()
        }
    }

    #[test]
    fn ghost_follows_its_tab_through_a_rearrangement() {
        let mut tabs = crate::app::component::Slot::new(tabs(&["a.rs", "b.rs", "c.rs"]));
        tabs.tab_animation.ghost = Some((0, (1.0, 2.0)));
        tabs.tab_animation.shifts = vec![(3.0, 0.0); 3];
        let rotate = |_: &mut Sides, list: &mut Vec<PathBuf>, _: &mut usize| {
            list.rotate_left(1);
            true
        };
        let moved = tabs.attempt(|tabs, fx| tabs.rearrange(rotate, fx));
        assert!(moved.is_ok_and(|(moved, _)| moved));
        assert_eq!(tabs.tab_animation.ghost, Some((2, (1.0, 2.0))));
        assert!(
            tabs.tab_animation
                .shifts
                .iter()
                .all(|&shift| shift == (0.0, 0.0))
        );
        let kept = tabs.attempt(|tabs, fx| tabs.rearrange(|_, _, _| false, fx));
        assert!(kept.is_ok_and(|(moved, _)| !moved));
    }

    #[test]
    fn only_a_moving_drag_drops_and_split_goes_to_the_end_of_the_right_pane() {
        let mut tabs = tabs(&["a.rs", "b.rs"]);
        let mut drag = super::super::TabDrag {
            index: 0,
            from: (0.0, 0.0),
            spot: (0.0, 0.0),
            moving: false,
            target: Some(TabDrop::Split),
        };
        tabs.set_tab_drag(Some(drag));
        assert_eq!(tabs.dropped(), None);
        drag.moving = true;
        tabs.set_tab_drag(Some(drag));
        assert_eq!(tabs.dropped(), Some((0, true, 2, true)));
        assert!(tabs.tab_drag().is_none());
    }

    #[test]
    fn drag_starts_past_the_threshold_and_reports_a_changed_target() {
        let mut tabs = tabs(&["a.rs", "b.rs"]);
        tabs.set_tab_drag(Some(super::super::TabDrag {
            index: 1,
            from: (0.0, 0.0),
            spot: (0.0, 0.0),
            moving: false,
            target: None,
        }));
        let row = |_: &Panes, _| {
            Some(TabDrop::Row {
                right: false,
                slot: 0,
            })
        };
        assert_eq!(tabs.pull_drag((1.0, 1.0), 5.0, row), None);
        assert_eq!(tabs.pull_drag((10.0, 0.0), 5.0, row), Some(true));
        assert_eq!(tabs.pull_drag((12.0, 0.0), 5.0, row), Some(false));
    }
}
