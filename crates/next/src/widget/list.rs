//! Список с выбором: шаг клавишей, прокрутка за выбором и колесом, строка под указателем.

use std::time::Instant;

use pepe_lib::editor::{list::pick, scroll::wheel_of};
use pepe_ui::{draw::pen::visible_rows, keys::Act};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::scroll::{Scroll, Span};

/// Строки списка и окно, в которое они видны.
#[derive(Clone, Copy, Debug)]
pub enum Rows<'a> {
    /// Одной высоты: сколько всего и сколько видно сразу. Место меряется в строках.
    Even { count: usize, page: usize },
    /// Разной высоты: верх и низ каждой, высота окна и наибольшее место - в точках экрана;
    /// `page` - на сколько строк шагает страница.
    Uneven {
        edges: &'a [(f64, f64)],
        page: usize,
        view: f64,
        last: f64,
    },
}

impl Rows<'_> {
    fn shape(&self) -> (usize, usize) {
        match *self {
            Rows::Even { count, page } => (count, page),
            Rows::Uneven { edges, page, .. } => (edges.len(), page),
        }
    }

    /// Наибольшее место.
    fn last(&self) -> f64 {
        match *self {
            Rows::Even { count, page } => count.saturating_sub(page) as f64,
            Rows::Uneven { last, .. } => last,
        }
    }

    /// Верх и низ строки и высота окна.
    fn place(&self, row: usize) -> ((f64, f64), f64) {
        match *self {
            Rows::Even { page, .. } => ((row as f64, row as f64 + 1.0), page.max(1) as f64),
            Rows::Uneven { edges, view, .. } => (edges.get(row).copied().unwrap_or_default(), view),
        }
    }
}

#[derive(Debug, Default)]
pub struct List {
    picked: usize,
    /// Место: верх видимого.
    at: f64,
    scroll: Scroll,
}

impl List {
    /// Список с начала, выбрана строка `picked`.
    pub fn new(picked: usize) -> Self {
        List {
            picked,
            ..List::default()
        }
    }

    pub fn picked(&self) -> usize {
        self.picked
    }

    /// Куда действие `act` ведёт выбор: на строку, страницу, к краю; `None` - оно не списка.
    /// Края берёт список, у которого нет строки ввода (`ends`); строки `skip` переступаются.
    pub fn step(
        &self,
        act: Act,
        rows: Rows,
        ends: bool,
        skip: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        pick(Some(act), self.picked, rows.shape(), ends, skip)
    }

    /// Выбрана строка `row`, за последней - последняя; она видна, доезд прерван.
    pub fn choose(&mut self, row: usize, rows: Rows, now: Instant) {
        self.picked = row.min(rows.shape().0.saturating_sub(1));
        self.show(self.picked, rows, now);
    }

    /// Выбрана строка `row`, список стоит: по ней щёлкнули, или её место среди нарисованных -
    /// другое (найденное под именем файла), и его показывает `show`.
    pub fn mark(&mut self, row: usize) {
        self.picked = row;
    }

    /// Строка `row` видна, доезд прерван.
    pub fn show(&mut self, row: usize, rows: Rows, now: Instant) {
        let (edges, view) = rows.place(row);
        self.at += self.scroll.show(edges, view, self.at, now);
        self.at = self.at.min(rows.last());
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
            Rows::Even { .. } => wheel_of(delta, phase, line),
            Rows::Uneven { .. } => wheel_of(delta, phase, line).times(line),
        };
        let span = Span {
            at: self.at,
            last: rows.last(),
        };
        self.at += self.scroll.wheel(wheel, span, now);
    }

    /// Место, в котором список встанет.
    pub fn top(&self) -> f64 {
        self.at
    }

    /// Место, нарисованное в `now`.
    pub fn drawn(&self, now: Instant) -> f64 {
        self.scroll.drawn(self.at, now)
    }

    /// До какого времени список едет и кадр нужен каждый; стоит - `None`.
    pub fn due(&self, now: Instant) -> Option<Instant> {
        let glide = self.scroll.glide().map(|glide| glide.end());

        glide.filter(|&end| now < end)
    }

    /// Видимые строки одной высоты `row` в полосе высотой `height`: номер и верх от её верха.
    pub fn visible(
        &self,
        (row, height): (usize, usize),
        count: usize,
        now: Instant,
    ) -> impl Iterator<Item = (usize, i32)> + use<> {
        visible_rows(self.drawn(now), row, height, count)
    }

    /// Строка под точкой на высоте `y` полосы - та, что там нарисована.
    pub fn under(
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

    fn walk(list: &mut List, act: Act, rows: Rows, now: Instant) {
        let row = list.step(act, rows, true, |_| false).unwrap();
        list.choose(row, rows, now);
    }

    #[test]
    fn choice_walks_by_keys_and_stays_in_sight() {
        let (now, mut list) = (Instant::now(), List::default());
        walk(&mut list, Act::ListPageDown, ROWS, now);
        assert_eq!((list.picked(), list.drawn(now)), (10, 1.0));
        walk(&mut list, Act::ListLast, ROWS, now);
        assert_eq!((list.picked(), list.drawn(now)), (39, 30.0));
        walk(&mut list, Act::ListDown, ROWS, now);
        walk(&mut list, Act::ListUp, ROWS, now);
        assert_eq!((list.picked(), list.drawn(now)), (38, 30.0));
        // Края строки ввода - не списка, заголовки переступаются, остальное - не о списке.
        assert_eq!(list.step(Act::ListFirst, ROWS, false, |_| false), None);
        assert_eq!(
            list.step(Act::ListUp, ROWS, true, |row| row == 37),
            Some(36)
        );
        assert_eq!(list.step(Act::ListAccept, ROWS, true, |_| false), None);
        // Строк стало меньше: выбрана последняя.
        list.choose(38, Rows::Even { count: 5, page: 10 }, now);
        assert_eq!((list.picked(), list.drawn(now)), (4, 0.0));
        list.choose(3, Rows::Even { count: 0, page: 10 }, now);
        assert_eq!(list.picked(), 0);
    }

    #[test]
    fn wheel_rolls_past_the_choice_until_a_key() {
        let (now, mut list) = (Instant::now(), List::default());
        list.wheel(click(2.0), LINE, ROWS, now);
        assert_eq!(list.drawn(now), 0.0, "доезд только начат");
        let end = list.due(now).unwrap();
        assert!(list.due(end).is_none());
        assert_eq!((list.picked(), list.drawn(end)), (0, 6.0));
        list.wheel(fingers(10.0), LINE, ROWS, end);
        assert_eq!(list.drawn(end), 6.75, "путь пальцев - в строках кода");
        list.wheel(click(100.0), LINE, ROWS, end);
        let late = end + Duration::from_secs(9);
        assert_eq!(list.drawn(late), 30.0);
        walk(&mut list, Act::ListDown, ROWS, late);
        assert_eq!((list.picked(), list.drawn(late)), (1, 1.0));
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
        let picked = list
            .step(Act::ListPageDown, found, false, |_| false)
            .unwrap();
        list.mark(picked);
        assert_eq!((list.picked(), list.drawn(now)), (10, 0.0));
        list.show(picked + 3, drawn, now);
        assert_eq!((list.picked(), list.drawn(now)), (10, 4.0));
    }

    #[test]
    fn uneven_rows_are_shown_and_rolled_in_pixels() {
        let edges = [(0.0, 10.0), (10.0, 40.0), (44.0, 64.0)];
        let rows = Rows::Uneven {
            edges: &edges,
            page: 2,
            view: 40.0,
            last: 30.0,
        };
        let (now, mut list) = (Instant::now(), List::default());
        walk(&mut list, Act::ListPageDown, rows, now);
        assert_eq!((list.picked(), list.drawn(now)), (2, 24.0));
        list.wheel(fingers(2.0), LINE, rows, now);
        assert_eq!(list.drawn(now), 27.0);
        list.wheel(fingers(20.0), LINE, rows, now);
        assert_eq!(list.drawn(now), 30.0);
    }

    #[test]
    fn row_under_the_point_is_the_drawn_one() {
        let (now, mut list) = (Instant::now(), List::default());
        list.wheel(fingers(10.0), LINE, ROWS, now);
        let under = |y| list.under(y, (24, 240), 40, now);
        assert_eq!(
            (under(0.0), under(5.9), under(6.0)),
            (Some(0), Some(0), Some(1))
        );
        assert_eq!(
            (under(239.0), under(240.0), under(-1.0)),
            (Some(10), None, None)
        );
        assert_eq!(list.under(30.0, (24, 240), 1, now), None);
        let tops: Vec<_> = list.visible((24, 50), 40, now).collect();
        assert_eq!(tops, [(0, -18), (1, 6), (2, 30)]);
    }
}
