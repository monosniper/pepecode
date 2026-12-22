//! Список с выбором: шаг клавишей, прокрутка за выбором и колесом, строка под указателем.

use std::time::Instant;

use pepe_lib::editor::{
    list::next_selected,
    scroll::{WheelInput, wheel_of},
};
use pepe_ui::{draw::parts::visible_rows, keys::KeyAction};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::scroll::{MoveAnimation, Scroll, ScrollRange};

/// Строки списка и окно, в которое они видны.
#[derive(Clone, Copy, Debug)]
pub enum Rows<'a> {
    /// Одной высоты: сколько всего и сколько видно сразу. Место меряется в строках.
    Even { count: usize, page: usize },
    /// То же, а видно сразу нецелое число: нижняя строка обрезана.
    PartialLast { count: usize, page: f64 },
    /// Разной высоты: верх и низ каждой, высота окна и наибольшее место - в точках экрана;
    /// `page` - на сколько строк шагает страница.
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

    /// Наибольшее место.
    fn max_top(&self) -> f64 {
        match *self {
            Rows::Even { count, page } => count.saturating_sub(page) as f64,
            Rows::PartialLast { count, page } => (count as f64 - page).max(0.0),
            Rows::Uneven { max_top: last, .. } => last,
        }
    }

    /// Верх и низ строки и высота окна.
    fn row_span(&self, row: usize) -> ((f64, f64), f64) {
        match *self {
            Rows::Even { page, .. } => ((row as f64, row as f64 + 1.0), page.max(1) as f64),
            Rows::PartialLast { page, .. } => ((row as f64, row as f64 + 1.0), page),
            Rows::Uneven { edges, view, .. } => (edges.get(row).copied().unwrap_or_default(), view),
        }
    }
}

/// Шаг клавиши `act` по строкам `rows` от строки `from`: на строку, страницу, к краю; `None` - не
/// шаг. Края берёт список, у которого нет строки ввода (`ends`); строки `skip` переступаются.
pub fn step(
    act: KeyAction,
    from: usize,
    rows: Rows,
    ends: bool,
    skip: impl Fn(usize) -> bool,
) -> Option<usize> {
    next_selected(Some(act), from, rows.counts(), ends, skip)
}

/// Что из строк видно: место и прокрутка. Выбор - у владельца.
#[derive(Debug, Default)]
pub struct ListScroll {
    /// Место: верх видимого.
    position: f64,
    scroll: Scroll,
}

impl ListScroll {
    fn span(&self, rows: Rows) -> ScrollRange {
        ScrollRange {
            position: self.position,
            max: rows.max_top(),
        }
    }

    /// Строка `row` видна, плавная прокрутка прервана.
    pub fn show(&mut self, row: usize, rows: Rows, now: Instant) {
        let (edges, view) = rows.row_span(row);
        self.position += self
            .scroll
            .scroll_into_view(edges, view, self.position, now);
        self.position = self.position.min(rows.max_top());
    }

    /// То же, а невидимая встаёт на долю `lead` высоты от верха, а не у ближнего края.
    pub fn show_below(&mut self, row: usize, lead: f64, rows: Rows, now: Instant) {
        self.stop_animation(now);
        let ((from, to), view) = rows.row_span(row);
        if from < self.position || to > self.position + view {
            self.scroll_by(from - (view * lead).floor() - self.position, rows, now);
        }
    }

    /// Сдвиг на `path` сразу, плавная прокрутка прервана.
    pub fn scroll_by(&mut self, path: f64, rows: Rows, now: Instant) {
        let to = self.scroll.drawn(self.position, now) + path;
        self.stop_animation(now);
        self.position = to.clamp(0.0, rows.max_top());
    }

    /// Шаг клавишей на `lines` строк: с плавной прокруткой, как щелчок колеса.
    pub fn scroll_smoothly(&mut self, lines: f64, rows: Rows, now: Instant) {
        self.position += self
            .scroll
            .wheel(WheelInput::Notch(lines), self.span(rows), now);
    }

    /// Плавная прокрутка прервана на нарисованном.
    pub fn stop_animation(&mut self, now: Instant) {
        self.position += self.scroll.stop(self.position, now);
    }

    /// Колесо или тачпад; `line` - высота строки кода, в которой меряется их путь.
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
        self.position += self.scroll.wheel(wheel, self.span(rows), now);
    }

    /// Место, в котором строки встанут.
    pub fn top(&self) -> f64 {
        self.position
    }

    pub fn animation(&self) -> Option<MoveAnimation> {
        self.scroll.animation()
    }

    /// Место, нарисованное в `now`.
    pub fn drawn_top(&self, now: Instant) -> f64 {
        self.scroll.drawn(self.position, now)
    }

    /// До какого времени строки движутся и кадр нужен каждый; стоят - `None`.
    pub fn animation_end(&self, now: Instant) -> Option<Instant> {
        let glide = self.animation().map(|glide| glide.end());

        glide.filter(|&end| now < end)
    }

    /// Видимые строки одной высоты `row` в полосе высотой `height`: номер и верх от её верха.
    pub fn visible(
        &self,
        (row, height): (usize, usize),
        count: usize,
        now: Instant,
    ) -> impl Iterator<Item = (usize, i32)> + use<> {
        visible_rows(self.drawn_top(now), row, height, count)
    }

    /// Строка под точкой на высоте `y` полосы - та, что там нарисована.
    pub fn row_at(
        &self,
        y: f64,
        (row, height): (usize, usize),
        count: usize,
        now: Instant,
    ) -> Option<usize> {
        let mut rows = self.visible((row, height), count, now);
        let inside = (0.0..height as f64).contains(&y);
        let hit = |top: i32| (f64::from(top)..f64::from(top) + row as f64).contains(&y);

        rows.find(|&(_, top)| inside && hit(top)).map(|(at, _)| at)
    }
}

/// `ListScroll` с выбранной строкой.
#[derive(Debug, Default)]
pub struct List {
    selected: usize,
    scroll: ListScroll,
}

impl List {
    /// Список с начала, выбрана строка `selected`.
    pub fn new(selected: usize) -> Self {
        List {
            selected,
            ..List::default()
        }
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Куда действие `act` ведёт выбор: `step` от выбранной.
    pub fn step(
        &self,
        act: KeyAction,
        rows: Rows,
        ends: bool,
        skip: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        step(act, self.selected, rows, ends, skip)
    }

    /// Выбрана строка `row`, за последней - последняя; она видна, плавная прокрутка прервана.
    pub fn select(&mut self, row: usize, rows: Rows, now: Instant) {
        self.selected = row.min(rows.counts().0.saturating_sub(1));
        self.show(self.selected, rows, now);
    }

    /// Выбрана строка `row`, список стоит: по ней щёлкнули, или её место среди нарисованных -
    /// другое (найденное под именем файла), и его показывает `show`.
    pub fn select_without_scroll(&mut self, row: usize) {
        self.selected = row;
    }

    /// Строка `row` видна, плавная прокрутка прервана.
    pub fn show(&mut self, row: usize, rows: Rows, now: Instant) {
        self.scroll.show(row, rows, now);
    }

    /// `ListScroll::wheel`.
    pub fn wheel(
        &mut self,
        wheel: (MouseScrollDelta, TouchPhase),
        line: f64,
        rows: Rows,
        now: Instant,
    ) {
        self.scroll.wheel(wheel, line, rows, now);
    }

    /// Место, в котором список встанет.
    pub fn top(&self) -> f64 {
        self.scroll.top()
    }

    /// Место, нарисованное в `now`.
    pub fn drawn_top(&self, now: Instant) -> f64 {
        self.scroll.drawn_top(now)
    }

    /// До какого времени список движется и кадр нужен каждый; стоит - `None`.
    pub fn animation_end(&self, now: Instant) -> Option<Instant> {
        self.scroll.animation_end(now)
    }

    /// `ListScroll::visible`.
    pub fn visible(
        &self,
        size: (usize, usize),
        count: usize,
        now: Instant,
    ) -> impl Iterator<Item = (usize, i32)> + use<> {
        self.scroll.visible(size, count, now)
    }

    /// `ListScroll::row_at`.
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

    fn fingers(path: f64) -> (MouseScrollDelta, TouchPhase) {
        let by = PhysicalPosition::new(0.0, -path);

        (MouseScrollDelta::PixelDelta(by), TouchPhase::Moved)
    }

    fn walk(list: &mut List, act: KeyAction, rows: Rows, now: Instant) {
        let row = list.step(act, rows, true, |_| false).unwrap();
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
        // Края строки ввода - не списка, заголовки переступаются, остальное - не о списке.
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
        let late = end + Duration::from_secs(9);
        assert_eq!(list.drawn_top(late), 30.0);
        walk(&mut list, KeyAction::ListDown, ROWS, late);
        assert_eq!((list.selected(), list.drawn_top(late)), (1, 1.0));
    }

    /// Найденное под именами файлов: шагают по найденному, показывают нарисованную строку.
    #[test]
    fn choice_may_stand_at_another_row_than_it_is_drawn() {
        let (now, mut list) = (Instant::now(), List::default());
        let (found, drawn) = (
            Rows::Even {
                count: 30,
                page: 10,
            },
            ROWS,
        );
        let selected = list
            .step(KeyAction::ListPageDown, found, false, |_| false)
            .unwrap();
        list.select_without_scroll(selected);
        assert_eq!((list.selected(), list.drawn_top(now)), (10, 0.0));
        list.show(selected + 3, drawn, now);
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
        let under = |y| list.row_at(y, (24, 240), 40, now);
        assert_eq!(
            (under(0.0), under(5.9), under(6.0)),
            (Some(0), Some(0), Some(1))
        );
        assert_eq!(
            (under(239.0), under(240.0), under(-1.0)),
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
