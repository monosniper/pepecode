//! Список с выбранной строкой: шаги клавишами, прокрутка к выбранной и колесом, строка под
//! указателем.

use std::time::Instant;

use pepe_lib::editor::{
    list::next_selected,
    scroll::{WheelInput, wheel_of},
};
use pepe_ui::{draw::parts::visible_rows, keys::KeyAction};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::scroll::{MoveAnimation, Scroll, ScrollRange};

/// Строки списка и сколько из них видно.
#[derive(Clone, Copy, Debug)]
pub enum Rows<'a> {
    /// Строки одной высоты: сколько их всего и сколько видно сразу. Место измеряется в строках.
    Even { count: usize, page: usize },
    /// То же, но видно нецелое число строк: нижняя обрезана.
    PartialLast { count: usize, page: f64 },
    /// Строки разной высоты: верх и низ каждой, высота окна и наибольшее место - в пикселях.
    /// `page` - на сколько строк переходит страница.
    Uneven {
        edges: &'a [(f64, f64)],
        page: usize,
        view: f64,
        max_top: f64,
    },
}

impl Rows<'_> {
    fn counts(&self) -> (usize, usize) {
        match *self {
            Rows::Even { count, page } => (count, page),
            Rows::PartialLast { count, page } => (count, page as usize),
            Rows::Uneven { edges, page, .. } => (edges.len(), page),
        }
    }

    /// Помещаются ли не все строки.
    pub fn is_scrollable(&self) -> bool {
        self.max_top() > 0.0
    }

    fn max_top(&self) -> f64 {
        match *self {
            Rows::Even { count, page } => count.saturating_sub(page) as f64,
            Rows::PartialLast { count, page } => (count as f64 - page).max(0.0),
            Rows::Uneven { max_top, .. } => max_top,
        }
    }

    fn row_span(&self, row: usize) -> ((f64, f64), f64) {
        match *self {
            Rows::Even { page, .. } => ((row as f64, row as f64 + 1.0), page.max(1) as f64),
            Rows::PartialLast { page, .. } => ((row as f64, row as f64 + 1.0), page),
            Rows::Uneven { edges, view, .. } => (edges.get(row).copied().unwrap_or_default(), view),
        }
    }
}

/// На какую строку переходит выбор от `start_row` по действию `action`: соседнюю, через страницу
/// или крайнюю; `None` - действие не о списке. Переход к краям работает, только если
/// `accepts_ends`: в списке со строкой ввода эти клавиши двигают курсор в ней. Строки, для которых
/// `is_skipped`, пропускаются.
pub fn step(
    action: KeyAction,
    start_row: usize,
    rows: Rows,
    accepts_ends: bool,
    is_skipped: impl Fn(usize) -> bool,
) -> Option<usize> {
    next_selected(
        Some(action),
        start_row,
        rows.counts(),
        accepts_ends,
        is_skipped,
    )
}

/// Место и прокрутка строк. Какая строка выбрана, знает владелец.
#[derive(Debug, Default)]
pub struct ListScroll {
    /// Верх видимой части.
    position: f64,
    scroll: Scroll,
}

impl ListScroll {
    fn range(&self, rows: Rows) -> ScrollRange {
        ScrollRange {
            position: self.position,
            max: rows.max_top(),
        }
    }

    pub fn show(&mut self, row: usize, rows: Rows, now: Instant) {
        let (edges, viewport_height) = rows.row_span(row);
        self.position += self
            .scroll
            .scroll_into_view(edges, viewport_height, self.position, now);
        self.position = self.position.min(rows.max_top());
    }

    /// Показывает строку `row`. Если её не было видно, она встаёт не у ближнего края, а на доле
    /// `top_share` высоты от верха.
    pub fn show_below(&mut self, row: usize, top_share: f64, rows: Rows, now: Instant) {
        self.stop_animation(now);
        let ((row_top, row_bottom), viewport_height) = rows.row_span(row);
        if row_top < self.position || row_bottom > self.position + viewport_height {
            self.scroll_by(
                row_top - (viewport_height * top_share).floor() - self.position,
                rows,
                now,
            );
        }
    }

    /// Видна ли строка `row` целиком там, где строки остановятся.
    fn is_shown(&self, row: usize, rows: Rows) -> bool {
        let ((row_top, row_bottom), viewport_height) = rows.row_span(row);

        row_top >= self.position && row_bottom <= self.position + viewport_height
    }

    /// Строк стало меньше: место за последней - её место. Начатая прокрутка туда, где строки ещё
    /// есть, продолжается.
    fn stay_within(&mut self, rows: Rows, now: Instant) {
        if self.position > rows.max_top() {
            self.scroll_by(0.0, rows, now);
            self.position = rows.max_top();
        }
    }

    /// Сдвигает строки на `distance` сразу и прерывает плавную прокрутку.
    pub fn scroll_by(&mut self, distance: f64, rows: Rows, now: Instant) {
        let target = self.scroll.drawn_position(self.position, now) + distance;
        self.stop_animation(now);
        self.position = target.clamp(0.0, rows.max_top());
    }

    /// Плавно прокручивает на `lines` строк, как щелчок колеса.
    pub fn scroll_smoothly(&mut self, lines: f64, rows: Rows, now: Instant) {
        self.position += self
            .scroll
            .wheel(WheelInput::Notch(lines), self.range(rows), now);
    }

    /// Останавливает плавную прокрутку там, где она нарисована.
    pub fn stop_animation(&mut self, now: Instant) {
        self.position += self.scroll.stop(self.position, now);
    }

    /// Колесо или тачпад; `line` - высота строки кода: в таких строках измеряется их движение.
    pub fn wheel(
        &mut self,
        (delta, phase): (MouseScrollDelta, TouchPhase),
        line: f64,
        rows: Rows,
        now: Instant,
    ) {
        let wheel = match rows {
            Rows::Even { .. } | Rows::PartialLast { .. } => wheel_of(delta, phase, line),
            Rows::Uneven { .. } => wheel_of(delta, phase, line).times(line),
        };
        self.position += self.scroll.wheel(wheel, self.range(rows), now);
    }

    /// Место, где строки остановятся.
    pub fn top(&self) -> f64 {
        self.position
    }

    pub fn animation(&self) -> Option<MoveAnimation> {
        self.scroll.animation()
    }

    /// Место, нарисованное в `now`.
    pub fn drawn_top(&self, now: Instant) -> f64 {
        self.scroll.drawn_position(self.position, now)
    }

    /// До какого времени идёт прокрутка и нужен каждый кадр; `None` - строки стоят.
    pub fn animation_end(&self, now: Instant) -> Option<Instant> {
        let end = self.animation().map(|animation| animation.end());

        end.filter(|&end| now < end)
    }

    /// Видимые строки высотой `row_height` в области высотой `height`: номер и верх относительно
    /// верха области.
    pub fn visible(
        &self,
        (row_height, height): (usize, usize),
        count: usize,
        now: Instant,
    ) -> impl Iterator<Item = (usize, i32)> + use<> {
        visible_rows(self.drawn_top(now), row_height, height, count)
    }

    /// Строка, которая нарисована на высоте `y` области.
    pub fn row_at(
        &self,
        y: f64,
        (row_height, height): (usize, usize),
        count: usize,
        now: Instant,
    ) -> Option<usize> {
        let mut rows = self.visible((row_height, height), count, now);
        let is_inside = (0.0..height as f64).contains(&y);
        let is_on_row =
            |top: i32| (f64::from(top)..f64::from(top) + row_height as f64).contains(&y);

        rows.find(|&(_, top)| is_inside && is_on_row(top))
            .map(|(index, _)| index)
    }
}

/// `ListScroll` с выбранной строкой.
#[derive(Debug, Default)]
pub struct List {
    selected: usize,
    scroll: ListScroll,
}

impl List {
    /// Список, прокрученный к началу, с выбранной строкой `selected`.
    pub fn new(selected: usize) -> Self {
        List {
            selected,
            ..List::default()
        }
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// То же, что функция `step`, от выбранной строки.
    pub fn step(
        &self,
        action: KeyAction,
        rows: Rows,
        accepts_ends: bool,
        is_skipped: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        step(action, self.selected, rows, accepts_ends, is_skipped)
    }

    /// Выбирает строку `row` или последнюю, если такой нет, и показывает её.
    pub fn select(&mut self, row: usize, rows: Rows, now: Instant) {
        self.selected = row.min(rows.counts().0.saturating_sub(1));
        self.show(self.selected, rows, now);
    }

    /// Выбирает строку `row` и не прокручивает список. Так делают, когда по строке щёлкнули или
    /// когда её номер отличается от номера нарисованной строки (найденное под именами файлов);
    /// нарисованную тогда показывает `show`.
    pub fn select_without_scroll(&mut self, row: usize) {
        self.selected = row;
    }

    /// Строки `old_rows` сменились на `rows`, и выбрана теперь `row`. Список остаётся, где был, а если
    /// выбранную было видно, она видна и теперь.
    pub fn replace_rows(&mut self, row: usize, (old_rows, rows): (Rows, Rows), now: Instant) {
        if self.scroll.is_shown(self.selected, old_rows) {
            return self.select(row, rows, now);
        }
        self.selected = row.min(rows.counts().0.saturating_sub(1));
        self.scroll.stay_within(rows, now);
    }

    pub fn show(&mut self, row: usize, rows: Rows, now: Instant) {
        self.scroll.show(row, rows, now);
    }

    pub fn wheel(
        &mut self,
        wheel: (MouseScrollDelta, TouchPhase),
        line: f64,
        rows: Rows,
        now: Instant,
    ) {
        self.scroll.wheel(wheel, line, rows, now);
    }

    /// Место, где список остановится.
    pub fn top(&self) -> f64 {
        self.scroll.top()
    }

    /// Место, нарисованное в `now`.
    pub fn drawn_top(&self, now: Instant) -> f64 {
        self.scroll.drawn_top(now)
    }

    /// До какого времени идёт прокрутка и нужен каждый кадр; `None` - список стоит.
    pub fn animation_end(&self, now: Instant) -> Option<Instant> {
        self.scroll.animation_end(now)
    }

    pub fn visible(
        &self,
        size: (usize, usize),
        count: usize,
        now: Instant,
    ) -> impl Iterator<Item = (usize, i32)> + use<> {
        self.scroll.visible(size, count, now)
    }

    pub fn row_at(
        &self,
        y: f64,
        size: (usize, usize),
        count: usize,
        now: Instant,
    ) -> Option<usize> {
        self.scroll.row_at(y, size, count, now)
    }
}

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "часы тестов")]
mod tests {
    use std::time::Duration;

    use winit::dpi::PhysicalPosition;

    use super::*;

    const ROWS: Rows = Rows::Even {
        count: 40,
        page: 10,
    };
    const LINE: f64 = 20.0;

    fn click(lines: f32) -> (MouseScrollDelta, TouchPhase) {
        (MouseScrollDelta::LineDelta(0.0, -lines), TouchPhase::Moved)
    }

    fn fingers(distance: f64) -> (MouseScrollDelta, TouchPhase) {
        let delta = PhysicalPosition::new(0.0, -distance);

        (MouseScrollDelta::PixelDelta(delta), TouchPhase::Moved)
    }

    fn walk(list: &mut List, action: KeyAction, rows: Rows, now: Instant) {
        let row = list.step(action, rows, true, |_| false).unwrap();
        list.select(row, rows, now);
    }

    #[test]
    fn choice_walks_by_keys_and_stays_in_sight() {
        let (now, mut list) = (Instant::now(), List::default());
        walk(&mut list, KeyAction::ListPageDown, ROWS, now);
        assert_eq!((list.selected(), list.drawn_top(now)), (10, 1.0));
        walk(&mut list, KeyAction::ListLast, ROWS, now);
        assert_eq!((list.selected(), list.drawn_top(now)), (39, 30.0));
        walk(&mut list, KeyAction::ListDown, ROWS, now);
        walk(&mut list, KeyAction::ListUp, ROWS, now);
        assert_eq!((list.selected(), list.drawn_top(now)), (38, 30.0));
        // Без `accepts_ends` края не берутся, заголовки пропускаются, а чужое действие ничего не
        // меняет.
        assert_eq!(
            list.step(KeyAction::ListFirst, ROWS, false, |_| false),
            None
        );
        assert_eq!(
            list.step(KeyAction::ListUp, ROWS, true, |row| row == 37),
            Some(36)
        );
        assert_eq!(
            list.step(KeyAction::ListAccept, ROWS, true, |_| false),
            None
        );
        // Строк стало меньше: выбрана последняя.
        list.select(38, Rows::Even { count: 5, page: 10 }, now);
        assert_eq!((list.selected(), list.drawn_top(now)), (4, 0.0));
        list.select(3, Rows::Even { count: 0, page: 10 }, now);
        assert_eq!(list.selected(), 0);
    }

    #[test]
    fn wheel_rolls_past_the_choice_until_a_key() {
        let (now, mut list) = (Instant::now(), List::default());
        list.wheel(click(2.0), LINE, ROWS, now);
        assert_eq!(list.drawn_top(now), 0.0, "доезд только начат");
        let end = list.animation_end(now).unwrap();
        assert!(list.animation_end(end).is_none());
        assert_eq!((list.selected(), list.drawn_top(end)), (0, 6.0));
        list.wheel(fingers(10.0), LINE, ROWS, end);
        assert_eq!(list.drawn_top(end), 6.75, "путь пальцев - в строках кода");
        list.wheel(click(100.0), LINE, ROWS, end);
        let later_time = end + Duration::from_secs(9);
        assert_eq!(list.drawn_top(later_time), 30.0);
        walk(&mut list, KeyAction::ListDown, ROWS, later_time);
        assert_eq!((list.selected(), list.drawn_top(later_time)), (1, 1.0));
    }

    /// Найденное под именами файлов: выбор ходит по найденному, а показывается нарисованная строка.
    #[test]
    fn choice_may_stand_at_another_row_than_it_is_drawn() {
        let (now, mut list) = (Instant::now(), List::default());
        let (found_rows, drawn_rows) = (
            Rows::Even {
                count: 30,
                page: 10,
            },
            ROWS,
        );
        let selected = list
            .step(KeyAction::ListPageDown, found_rows, false, |_| false)
            .unwrap();
        list.select_without_scroll(selected);
        assert_eq!((list.selected(), list.drawn_top(now)), (10, 0.0));
        list.show(selected + 3, drawn_rows, now);
        assert_eq!((list.selected(), list.drawn_top(now)), (10, 4.0));
    }

    #[test]
    fn uneven_rows_are_shown_and_rolled_in_pixels() {
        let edges = [(0.0, 10.0), (10.0, 40.0), (44.0, 64.0)];
        let rows = Rows::Uneven {
            edges: &edges,
            page: 2,
            view: 40.0,
            max_top: 30.0,
        };
        let (now, mut list) = (Instant::now(), List::default());
        walk(&mut list, KeyAction::ListPageDown, rows, now);
        assert_eq!((list.selected(), list.drawn_top(now)), (2, 24.0));
        list.wheel(fingers(2.0), LINE, rows, now);
        assert_eq!(list.drawn_top(now), 27.0);
        list.wheel(fingers(20.0), LINE, rows, now);
        assert_eq!(list.drawn_top(now), 30.0);
    }

    #[test]
    fn row_under_the_point_is_the_drawn_one() {
        let (now, mut list) = (Instant::now(), List::default());
        list.wheel(fingers(10.0), LINE, ROWS, now);
        let row_at = |y| list.row_at(y, (24, 240), 40, now);
        assert_eq!(
            (row_at(0.0), row_at(5.9), row_at(6.0)),
            (Some(0), Some(0), Some(1))
        );
        assert_eq!(
            (row_at(239.0), row_at(240.0), row_at(-1.0)),
            (Some(10), None, None)
        );
        assert_eq!(list.row_at(30.0, (24, 240), 1, now), None);
        let tops: Vec<_> = list.visible((24, 50), 40, now).collect();
        assert_eq!(tops, [(0, -18), (1, 6), (2, 30)]);
    }

    /// Дерево файлов: видно нецелое число строк, показанная встаёт с запасом сверху.
    #[test]
    fn cut_rows_are_shown_below_the_top_and_rolled_to_the_last_one() {
        let (now, mut list_scroll) = (Instant::now(), ListScroll::default());
        let rows = Rows::PartialLast {
            count: 40,
            page: 9.5,
        };
        list_scroll.show_below(5, 1.0 / 3.0, rows, now);
        assert_eq!(list_scroll.top(), 0.0, "видна и так");
        list_scroll.show_below(20, 1.0 / 3.0, rows, now);
        assert_eq!(list_scroll.top(), 17.0);
        list_scroll.show(26, rows, now);
        assert_eq!(list_scroll.top(), 17.5, "целиком");
        list_scroll.scroll_by(100.0, rows, now);
        assert_eq!(list_scroll.top(), 30.5);
        list_scroll.wheel(click(-1.0), LINE, rows, now);
        assert_eq!(
            (list_scroll.top(), list_scroll.drawn_top(now)),
            (27.5, 30.5)
        );
        list_scroll.scroll_by(
            0.0,
            Rows::PartialLast {
                count: 20,
                page: 9.5,
            },
            now,
        );
        assert_eq!(
            (list_scroll.top(), list_scroll.animation_end(now)),
            (10.5, None),
            "строк меньше"
        );
        assert_eq!(
            step(KeyAction::ListPageDown, 3, rows, true, |_| false),
            Some(12)
        );
    }
}
