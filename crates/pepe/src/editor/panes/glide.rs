//! Перенос и протяжка вкладок, доля панелей, ряды полос вкладок и их прокрутка, доезд сдвигов и
//! призрака. Полосы - `Cx.geometry.strips`, ширины имён вкладок - `Cx.measure`.

use std::{path::PathBuf, time::Duration};

use super::{
    Panes, SHARE_MIN, Sides,
    msg::{Keys, PanesMsg, TabDragStep},
    tab_drag::{Strip, TAB_DRAG_START, TabDrag, TabDrop},
};
use crate::{
    app::{Cx, Fx},
    editor::commands::reveal,
    paint::{self, Area, Rect},
};
use pepe_lib::editor::scroll::WheelInput;

/// Указатель в окне.
type Point = (f64, f64);
/// Левый верх вкладки в окне или её сдвиг.
type Spot = (f32, f32);

/// Шаг доезда вкладок по сроку - кадр.
const GLIDE_FRAME: Duration = Duration::from_millis(16);
/// Имя срока в трассе.
const GLIDE_DEADLINE: &str = "доезд вкладок";
/// Время, за которое сдвиг проходит примерно две трети пути до цели.
const GLIDE: f32 = 0.06;
/// Наибольший учитываемый шаг между кадрами.
const GLIDE_STEP: Duration = Duration::from_millis(33);

/// Шаг `value` к `target` за время `step`; `true` - дошёл.
fn ease(value: &mut f32, target: f32, step: f32) -> bool {
    *value += (target - *value) * (1.0 - (-step / GLIDE).exp());
    let done = (target - *value).abs() < 0.5;
    if done {
        *value = target;
    }

    done
}

impl Panes {
    /// Перенос, доля панелей, протяжка и прокрутка рядов вкладок.
    pub(super) fn arrange(&mut self, msg: PanesMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            PanesMsg::MoveTab { path, to } => self.move_tab(path, to, fx),
            PanesMsg::PullPanes { x } => self.pull_panes(x, cx, fx),
            PanesMsg::DragTab(step) => self.drag_tab(step, cx, fx),
            PanesMsg::ScrollTabs(wheel) => self.scroll_tabs(wheel, cx, fx),
            _ => {}
        }
    }

    /// Перестановка вкладок `step` (порядок, панели, показанные); призрак остаётся у своей
    /// вкладки, сдвиги соседей обнуляются. `false` - `step` ничего не изменил.
    fn rearrange(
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

    /// Вкладка `path` (`None` - показанная с клавишами) уходит в другую панель (`to` - в правую
    /// или левую, `None` - в соседнюю); клавиши - редактору.
    fn move_tab(&mut self, path: Option<PathBuf>, to: Option<bool>, fx: &mut Fx<Self>) {
        let index = match path {
            Some(path) => self.index_of(&path),
            None => Some(self.active),
        };
        if let Some(index) = index {
            self.carry(index, to, fx);
        }
    }

    /// Вкладка `index` уходит в другую панель; клавиши - редактору.
    pub(super) fn carry(&mut self, index: usize, to: Option<bool>, fx: &mut Fx<Self>) {
        let carry = |sides: &mut Sides, tabs: &mut Vec<PathBuf>, active: &mut usize| {
            sides.move_to_other_pane(tabs, active, index, to)
        };
        if self.rearrange(carry, fx) {
            self.focus(Keys::Editor, fx);
        }
    }

    /// Граница между панелями ведёт к точке `x` окна: доля левой - по полосам вкладок панелей
    /// и зазору между ними.
    fn pull_panes(&mut self, x: f64, cx: &Cx, fx: &mut Fx<Self>) {
        let (own, Some(other)) = cx.geometry.strips else {
            return;
        };
        let (left, right) = match own.left < other.left {
            true => (own, other),
            false => (other, own),
        };
        let gap = f64::from(right.left - left.right()).max(0.0);
        let room = f64::from(own.right() - own.left + other.right() - other.left);
        let share = ((x - f64::from(left.left) - gap / 2.0) / room.max(1.0)) as f32;
        self.sides.share = share.clamp(SHARE_MIN, 1.0 - SHARE_MIN);
        fx.redraw();
    }

    /// Шаг протяжки вкладки: указатель ведёт её, отпускание бросает в цель, отмена оставляет
    /// на месте; без начатой протяжки отпускание и отмена ничего не делают.
    fn drag_tab(&mut self, step: TabDragStep, cx: &mut Cx, fx: &mut Fx<Self>) {
        match step {
            TabDragStep::Pull { at, from, spot } => self.pull_tab(at, (from, spot), cx, fx),
            TabDragStep::Drop => {
                let Some((index, right, slot, targeted)) = self.dropped() else {
                    return;
                };
                let drop = |sides: &mut Sides, tabs: &mut Vec<PathBuf>, active: &mut usize| {
                    sides.drop_tab(tabs, active, index, right, slot)
                };
                if targeted && self.rearrange(drop, fx) {
                    self.focus(Keys::Editor, fx);
                }
                fx.redraw();
            }
            TabDragStep::Cancel => {
                if self.drag.take().is_some_and(|drag| drag.moving) {
                    fx.redraw();
                }
            }
        }
    }

    /// Указатель в точке `at`: протяжки нет - она заводится от показанной вкладки, нажатой в
    /// `from` с левым верхом в `spot`; дальше порога от нажатия - протяжка, цель броска
    /// следует за указателем.
    fn pull_tab(&mut self, at: Point, (from, spot): (Point, Spot), cx: &mut Cx, fx: &mut Fx<Self>) {
        if self.drag.is_none() && self.active < self.tabs.len() {
            let index = self.active;
            let (moving, target) = (false, None);
            self.drag = Some(TabDrag {
                index,
                from,
                spot,
                at,
                moving,
                target,
            });
        }
        let scale = cx.geometry.scale as f32;
        let (sizes, strips, sheet) = (self.sizes(cx), self.strips(cx), sheet(cx));
        let far = cx.geometry.scale * TAB_DRAG_START;
        let target =
            |panes: &Panes, index| panes.drop_target((&sizes, &strips), at, scale, sheet, index);
        if self.pull_drag(at, far, target) {
            fx.redraw();
        }
    }

    /// Колесо или тачпад над вкладками листают ряды своей панели: путь пальцев копится, пока не
    /// наберётся на ряд; колесо вбок даёт нулевой путь.
    fn scroll_tabs(&mut self, wheel: WheelInput, cx: &mut Cx, fx: &mut Fx<Self>) {
        let rows = match wheel {
            WheelInput::Push(lines) if lines != 0.0 => lines.signum(),
            WheelInput::Push(_) => 0.0,
            WheelInput::Drag(lines) => {
                self.pending_swipe += lines;
                let rows = self.pending_swipe.trunc();
                self.pending_swipe -= rows;

                rows
            }
            WheelInput::Release => {
                self.pending_swipe = 0.0;
                0.0
            }
        };
        if rows != 0.0 && cx.screen.width > 0 && self.slide_rows(rows as isize, false, cx) {
            fx.redraw();
        }
    }

    /// Перед кадром: ряды полос обеих панелей под их ширину (показ сменился - своя прокручена к
    /// показанной), шаг доезда сдвигов и призрака к `Cx.now`.
    pub(super) fn lay(&mut self, cx: &mut Cx) {
        if cx.screen.width == 0 {
            return;
        }
        let reveal = std::mem::take(&mut self.reveal);
        self.slide_rows(0, reveal, cx);
        self.gliding = self.glide(cx);
    }

    /// Срок следующего шага доезда: вкладки едут, а кадра с прошлого шага не было.
    pub(super) fn glide_due(&self) -> Option<(std::time::Instant, &'static str)> {
        let at = self.tab_animation.at.filter(|_| self.gliding)?;

        Some((at + GLIDE_FRAME, GLIDE_DEADLINE))
    }

    /// Ширины вкладок по порядку: имя файла шрифтом интерфейса с отступами.
    fn sizes(&self, cx: &mut Cx) -> Vec<f32> {
        let scale = cx.geometry.scale as f32;

        (self.tabs.iter())
            .map(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                paint::tab_width(cx.measure.width(&name, scale), scale)
            })
            .collect()
    }

    /// Полосы вкладок панелей: своя и другой, если панелей две.
    fn strips(&self, cx: &Cx) -> Vec<Strip> {
        let (len, right) = (self.tabs.len(), self.sides.right(self.active));
        let own = (
            area(cx.geometry.strips.0),
            right,
            self.sides.span(right, len),
            self.top,
        );
        let other = (cx.geometry.strips.1).map(|other| {
            let span = self.sides.span(!right, len);
            (area(other), !right, span, self.sides.other_top)
        });

        std::iter::once(own).chain(other).collect()
    }

    /// Раскладывает вкладки по рядам под ширину полос и прокручивает ряды своей панели на
    /// `shift`; `show` - ещё и настолько, чтобы показанная вкладка была видна. Показанная
    /// вкладка другой панели видна всегда. `true` - ряды своей панели сдвинулись.
    fn slide_rows(&mut self, shift: isize, show: bool, cx: &mut Cx) -> bool {
        let (scale, sizes) = (cx.geometry.scale as f32, self.sizes(cx));
        let (len, right) = (self.tabs.len(), self.sides.right(self.active));
        // Ширина полосы вкладок от числа их рядов не зависит.
        if let Some(other) = cx.geometry.strips.1 {
            let span = self.sides.span(!right, len);
            let shown = self.sides.other.saturating_sub(span.start);
            let (rows, row) = tab_row(scale, &sizes[span], area(other).width, shown);
            let page = rows.min(paint::TAB_ROWS);
            let top = tab_top(self.sides.other_top, 0, rows, page, row);
            (self.sides.other_top, self.rows.1) = (top, page);
        }
        let own = self.sides.own(self.active, len);
        let shown = self.active.saturating_sub(own.start);
        let width = area(cx.geometry.strips.0).width;
        let (rows, row) = tab_row(scale, &sizes[own], width, shown);
        let page = rows.min(paint::TAB_ROWS);
        let top = tab_top(self.top, shift, rows, page, row.filter(|_| show));
        self.rows.0 = page;

        std::mem::replace(&mut self.top, top) != top
    }

    /// Куда встанет вкладка `index`, если бросить её в точке `at`: в ряд полосы под ней или, при
    /// одной панели, на правую половину листа `sheet` - в новую панель. `sizes` - ширины вкладок
    /// по порядку.
    fn drop_target(
        &self,
        (sizes, strips): (&[f32], &[Strip]),
        at: Point,
        scale: f32,
        sheet: Area,
        index: usize,
    ) -> Option<TabDrop> {
        let len = self.tabs.len();
        if let Some((right, slot)) =
            (self.slot_under(sizes, strips, at, scale, index)).filter(|_| len > 0)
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
    fn slot_under(
        &self,
        sizes: &[f32],
        strips: &[Strip],
        at: Point,
        scale: f32,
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
        let slot = paint::tab_slot(point, scale, &sizes[span.clone()], room, inside);

        Some((*right, span.start + slot))
    }

    /// Нажатая вкладка идёт за указателем `at`: дальше `far` от нажатия начинается протяжка,
    /// цель броска - `target` от места указателя. `true` - протяжка идёт.
    fn pull_drag(
        &mut self,
        at: Point,
        far: f64,
        target: impl FnOnce(&Panes, usize) -> Option<TabDrop>,
    ) -> bool {
        let Some(mut drag) = self.drag else {
            return false;
        };
        drag.at = at;
        drag.moving |= (at.0 - drag.from.0).hypot(at.1 - drag.from.1) > far;
        self.drag = Some(drag);
        if !drag.moving {
            return false;
        }
        drag.target = target(self, drag.index);
        self.drag = Some(drag);

        true
    }

    /// Протяжка кончилась броском: вкладка, панель (`true` - правая), место в общем ряду и
    /// была ли цель. `None` - вкладку не тянули.
    fn dropped(&mut self) -> Option<(usize, bool, usize, bool)> {
        let drag = self.drag.take().filter(|drag| drag.moving)?;
        let (right, slot) = match drag.target {
            Some(TabDrop::Row { right, slot, .. }) => (right, slot),
            Some(TabDrop::Split) => (true, self.tabs.len()),
            None => (false, drag.index),
        };

        Some((drag.index, right, slot, drag.target.is_some()))
    }

    /// Шаг сдвигов вкладок и призрака к их цели к `Cx.now`; призрак протяжки - у последнего
    /// места указателя. `true` - ещё едут.
    fn glide(&mut self, cx: &mut Cx) -> bool {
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
        let now = cx.now;
        let step = glide.at.map_or(GLIDE_STEP, |at| (now - at).min(GLIDE_STEP));
        glide.at = Some(now);
        let (spots, targets) = self.glide_targets(cx, drag);
        let glide = &mut self.tab_animation;
        let step = step.as_secs_f32();
        let mut done = true;
        for (shift, target) in glide.shifts.iter_mut().zip(targets) {
            done &= ease(&mut shift.0, target.0, step) & ease(&mut shift.1, target.1, step);
        }
        glide.ghost = match (drag, glide.ghost) {
            (Some(drag), _) => {
                let (left, top) = drag.spot;
                let (at, from) = (drag.at, drag.from);
                let moved = ((at.0 - from.0) as f32, (at.1 - from.1) as f32);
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
    fn glide_targets(&self, cx: &mut Cx, drag: Option<TabDrag>) -> (Vec<Spot>, Vec<Spot>) {
        let len = self.tabs.len();
        let (scale, sizes, strips) = (cx.geometry.scale as f32, self.sizes(cx), self.strips(cx));
        let mut spots = vec![(0.0, 0.0); len];
        let mut targets = vec![(0.0, 0.0); len];
        let dragged = drag.map(|drag| drag.index);
        let mut placed_all = Vec::new();
        for (area, right, span, top) in strips {
            let placed = paint::tab_places(scale, &sizes[span.clone()], area.width);
            for (index, &(row, left, _)) in placed.iter().enumerate() {
                let above = paint::tab_row_top(row.saturating_sub(top), scale);
                spots[span.start + index] = (area.left as f32 + left, (area.top + above) as f32);
            }
            placed_all.push((right, span, placed, area.width));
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
            let shifts = paint::tab_spread(scale, &sizes[span.clone()], width, inside, gap);
            targets[span].copy_from_slice(&shifts);
        }

        (spots, targets)
    }
}

/// Место области `Cx.geometry` в пикселях окна.
fn area(rect: Rect) -> Area {
    Area {
        left: rect.left as usize,
        top: rect.top.max(0) as usize,
        width: (rect.right() - rect.left) as usize,
        height: rect.height,
    }
}

/// Лист острова панели с клавишами: от низа её полосы вкладок до низа текста.
fn sheet(cx: &Cx) -> Area {
    let (strip, pane) = (area(cx.geometry.strips.0), area(cx.geometry.pane.0));
    let top = strip.top + strip.height;

    Area {
        top,
        height: (pane.top + pane.height).saturating_sub(top),
        ..strip
    }
}

/// Число рядов вкладок шириной `sizes` в полосе шириной `width` и ряд вкладки `shown` из них.
fn tab_row(scale: f32, sizes: &[f32], width: usize, shown: usize) -> (usize, Option<usize>) {
    let placed = paint::tab_places(scale, sizes, width);
    let rows = (placed.iter()).map(|&(row, ..)| row + 1).max().unwrap_or(1);

    (rows, placed.get(shown).map(|&(row, ..)| row))
}

/// Верхний видимый ряд вкладок после прокрутки на `shift` рядов, если рядов `rows`, а на экране
/// их `page`: не дальше последнего ряда и так, чтобы ряд `show` был виден.
fn tab_top(top: usize, shift: isize, rows: usize, page: usize, show: Option<usize>) -> usize {
    let mut top = top.saturating_add_signed(shift) as f64;
    if let Some(row) = show.map(|row| row as f64) {
        top += reveal(row, row + 1.0, top, page as f64);
    }

    (top as usize).min(rows - page)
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

    fn drag(index: usize, moving: bool, target: Option<TabDrop>) -> TabDrag {
        TabDrag {
            index,
            from: (0.0, 0.0),
            spot: (0.0, 0.0),
            at: (0.0, 0.0),
            moving,
            target,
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
        tabs.drag = Some(drag(0, false, Some(TabDrop::Split)));
        assert_eq!(tabs.dropped(), None);
        tabs.drag = Some(drag(0, true, Some(TabDrop::Split)));
        assert_eq!(tabs.dropped(), Some((0, true, 2, true)));
        assert!(tabs.drag.is_none());
    }

    #[test]
    fn drag_starts_past_the_threshold_and_follows_the_pointer() {
        let mut tabs = tabs(&["a.rs", "b.rs"]);
        tabs.drag = Some(drag(1, false, None));
        let row = |_: &Panes, _| {
            Some(TabDrop::Row {
                right: false,
                slot: 0,
            })
        };
        assert!(!tabs.pull_drag((1.0, 1.0), 5.0, row));
        assert!(tabs.pull_drag((10.0, 0.0), 5.0, row));
        let drag = tabs.drag.expect("протяжка");
        assert_eq!((drag.at, drag.target.is_some()), ((10.0, 0.0), true));
    }

    #[test]
    fn tab_rows_scroll_within_their_count_and_keep_the_shown_row_visible() {
        // Пять рядов, на экране три.
        assert_eq!(tab_top(0, 1, 5, 3, None), 1);
        assert_eq!(tab_top(1, 9, 5, 3, None), 2);
        assert_eq!(tab_top(1, -9, 5, 3, None), 0);
        assert_eq!(tab_top(0, 0, 5, 3, Some(4)), 2);
        assert_eq!(tab_top(2, 0, 5, 3, Some(0)), 0);
        assert_eq!(tab_top(1, 0, 5, 3, Some(2)), 1);
        // Рядов стало меньше, чем было прокручено.
        assert_eq!(tab_top(2, 0, 1, 1, None), 0);
    }
}
