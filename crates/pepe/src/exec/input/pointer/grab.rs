//! Захват указателя нажатой областью и протяжка.

use std::time::Instant;

use super::{Grabbed, PULL, PULL_MOST, START};
use crate::exec::{
    Exec,
    component::{Part, Step},
    input::{Grab, Input},
    view::Point,
};

/// Захват и протяжка.
impl Exec {
    /// Нажатая область компонента `part` захватывает указатель до отпускания.
    pub(in crate::exec) fn grab(&mut self, part: Part, grab: Grab) {
        let pressed = self
            .pointing
            .pressed
            .take_if(|(area, ..)| area.part == part);
        if let Some((area, source, from)) = pressed {
            self.pointing.grabbed = Some(Grabbed {
                area,
                source,
                grab,
                from,
                moved: false,
                beyond: None,
            });
        }
    }

    /// Захваченный указатель ведут в точку `at`.
    pub(super) fn drag(&mut self, at: Point) {
        let far = START
            * self
                .see::<crate::exec::view::Window>(&())
                .map_or(1.0, |it| it.scale);
        let Some(held) = &mut self.pointing.grabbed else {
            return;
        };
        let path = (at.x - held.from.x).hypot(at.y - held.from.y);
        held.moved |= held.grab != Grab::Carry || path > far;
        if held.moved {
            self.pull(at, None);
        }
    }

    /// Шаг протяжки в точку `at`; `since` - прошлый шаг за краем, если указатель стоит.
    pub(super) fn pull(&mut self, at: Point, since: Option<Instant>) {
        let Some(area) = self.pointing.grabbed.as_ref().map(|it| it.area.clone()) else {
            return;
        };
        let beyond = matches!(self.under(&area, at), Ok(Some(under)) if under.beyond);
        // Владелец мог упасть: захвата нет.
        let now = self.now;
        let Some(held) = &mut self.pointing.grabbed else {
            return;
        };
        let source = held.source;
        let pull = since.map(|since| (now - since).min(PULL_MOST).as_secs_f64());
        held.beyond = match since {
            Some(_) => beyond.then_some(now),
            None => beyond.then(|| held.beyond.unwrap_or(now)),
        };
        if since.is_none() || beyond {
            self.push(Step::Input(area, Input::Drag { at, source, pull }));
        }
    }

    /// Указатель стоит за краем: протяжка идёт к нему по времени.
    pub(in crate::exec) fn pull_beyond(&mut self) {
        let since = self.pointing.grabbed.as_ref().and_then(|it| it.beyond);
        if let Some((since, at)) = since.zip(self.pointing.at)
            && since + PULL <= self.now
        {
            self.pull(at, Some(since));
            self.run();
        }
    }

    /// Захват кончен в точке `at`: после шагов за краем - ещё шаг туда, где отпустили.
    pub(super) fn let_go(&mut self, at: Point) {
        self.pointing.pressed = None;
        let Some(held) = self.pointing.grabbed.take() else {
            return;
        };
        let Grabbed {
            area,
            source,
            moved,
            beyond,
            ..
        } = held;
        self.push(Step::Input(area.clone(), Input::Drop { at, source, moved }));
        if beyond.is_some() && self.shows(&area) {
            let pull = None;
            self.push(Step::Input(area, Input::Drag { at, source, pull }));
        }
    }

    /// Отпускания не было и не будет: захват кончен там, где указатель был последним.
    pub(super) fn lost(&mut self) {
        if let Some(at) = self.pointing.at {
            self.let_go(at);
        }
    }

    /// Указатель отняли: несомое возвращается, прочее кончено там, где указатель был.
    pub(super) fn lose_grab(&mut self) {
        match self.pointing.carries() {
            true => self.cancel_grab(),
            false => self.lost(),
        }
    }

    pub(in crate::exec::input) fn cancel_grab(&mut self) {
        self.pointing.pressed = None;
        if let Some(Grabbed { area, source, .. }) = self.pointing.grabbed.take() {
            self.push(Step::Input(area, Input::Cancel(source)));
        }
    }
}
