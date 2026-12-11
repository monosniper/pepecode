//! История переходов: места, к которым можно вернуться.

use crate::app::ask::Never;
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::Cursor;

use crate::app::{Cx, Fact, Fx};
use crate::editor::texts::msg::{Aim, How, TextsMsg};
use msg::HistoryMsg;

pub(crate) mod msg;

/// Сколько мест помнит история переходов.
const HISTORY: usize = 100;

/// История переходов.
#[derive(Debug, Default)]
pub(crate) struct History {
    /// История переходов: места, к которым можно вернуться, и места, с которых вернулись.
    back: Vec<(PathBuf, Cursor)>,
    forward: Vec<(PathBuf, Cursor)>,
    /// Копия показанного пути (`Shown`) и курсора показанного текста (`Caret`): место, с
    /// которого идёт шаг.
    shown: Option<PathBuf>,
    caret: Option<Place>,
}

/// Место в файле.
type Place = (PathBuf, Cursor);

impl History {
    /// Запоминает место `place`, с которого ушли; путь "вперёд" после этого забывается.
    fn record(&mut self, place: Place) {
        if self.back.last() == Some(&place) {
            return;
        }
        self.back.push(place);
        self.forward.clear();
        // История не растёт без конца: самое давнее место забывается.
        if self.back.len() > HISTORY {
            self.back.remove(0);
        }
    }

    /// Место показанного текста: путь из `Shown`, курсор из `Caret` того же пути.
    fn here(&self) -> Option<Place> {
        let shown = self.shown.as_ref()?;

        (self.caret.clone()).filter(|(path, _)| path == shown)
    }

    /// Шаг назад или вперёд от показанного места: открыть место шага без записи ухода.
    fn walk(&mut self, backward: bool, fx: &mut Fx<Self>) {
        let here = self.here();
        let Some((path, cursor)) = self.step(backward, here) else {
            return;
        };
        let at = Some(Aim::center(cursor, false));
        fx.to(TextsMsg::Open {
            path,
            at,
            how: How::quiet(),
        });
    }

    /// Шаг назад (`backward`) или вперёд от места `here`: место, к которому идти; `here`
    /// встаёт в обратный путь.
    fn step(&mut self, backward: bool, here: Option<Place>) -> Option<Place> {
        let (from, to) = match backward {
            true => (&mut self.back, &mut self.forward),
            false => (&mut self.forward, &mut self.back),
        };
        // Место, на котором и так стоит курсор, пропускается.
        while from
            .last()
            .is_some_and(|place| Some(place) == here.as_ref())
        {
            from.pop();
        }
        let place = from.pop()?;
        to.extend(here);

        Some(place)
    }

    /// Файл или каталог `old` переименован в `new`: места в нём ведут по новому пути.
    fn moved(&mut self, old: &Path, new: &Path) {
        for (path, _) in self.back.iter_mut().chain(&mut self.forward) {
            if let Some(moved) = crate::infra::util::moved(path, old, new) {
                *path = moved;
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn back(&self) -> &[Place] {
        &self.back
    }

    #[cfg(test)]
    pub(crate) fn forward(&self) -> &[Place] {
        &self.forward
    }
}

impl crate::app::Component for History {
    const PART: crate::app::Part = crate::app::Part::History;
    type Msg = HistoryMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            HistoryMsg::Left(path, cursor) => self.record((path, cursor)),
            HistoryMsg::Step { backward } => self.walk(backward, fx),
            HistoryMsg::Answered(..) => {}
        }
    }

    /// Копия места показанного текста; путь переехал - места под ним по новому; проект закрыт -
    /// история пуста.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, _: &mut Fx<Self>) {
        match fact {
            Fact::Shown { path, .. } => self.shown.clone_from(path),
            Fact::Caret(caret) => self.caret = Some((caret.path.clone(), caret.caret)),
            Fact::Resynced(state) => {
                self.caret = (state.caret.as_ref()).map(|caret| (caret.path.clone(), caret.caret));
            }
            Fact::Moved(old, new) => self.moved(old, new),
            Fact::ProjectClosing => {
                self.back.clear();
                self.forward.clear();
            }
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: Instant, _: &mut Cx, _: &mut Fx<Self>) {}

    /// История остаётся; место показанного вернёт повтор `Shown` и `Resynced`.
    fn reset_after_panic(&mut self) {
        (self.shown, self.caret) = (None, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    fn place(name: &str, line: usize) -> Place {
        (PathBuf::from(name), Cursor { line, column: 0 })
    }

    #[test]
    fn renamed_directory_moves_places_in_history() {
        let mut history = History::default();
        history.record(place("/p/dir/a.rs", 3));
        history.record(place("/p/other.rs", 1));
        history.moved(Path::new("/p/dir"), Path::new("/p/renamed"));
        assert_eq!(history.step(true, None), Some(place("/p/other.rs", 1)));
        assert_eq!(history.step(true, None), Some(place("/p/renamed/a.rs", 3)));
        history.record(place("/p/one.rs", 0));
        history.moved(Path::new("/p/one.rs"), Path::new("/p/two.rs"));
        assert_eq!(history.step(true, None), Some(place("/p/two.rs", 0)));
    }

    #[test]
    fn history_forgets_oldest_place_past_limit() {
        let mut history = History::default();
        for line in 0..=HISTORY {
            history.record(place("a", line));
        }
        assert_eq!(history.back.len(), HISTORY);
        assert_eq!(history.back[0], place("a", 1));
    }

    #[test]
    fn step_skips_current_place_and_keeps_way_back() {
        let mut history = History::default();
        history.record(place("a", 1));
        history.record(place("b", 2));
        assert_eq!(history.step(true, Some(place("b", 2))), Some(place("a", 1)));
        assert_eq!(history.forward, vec![place("b", 2)]);
        history.record(place("c", 3));
        assert!(history.forward.is_empty());
    }

    #[test]
    fn reset_after_panic_on_left_keeps_the_places() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::History, Step::Msg("Left"));
            h.key("Ctrl+Tab");
        };
        let h = scenario!(
            History,
            scene: |s: Scene| s.project(&[("a.txt", "а"), ("b.txt", "б")]).open("a.txt").open("b.txt"),
            steps: fall,
        );
        // Место ухода с `a.txt` при открытии `b.txt` осталось, уход с `b.txt` не записан.
        assert_eq!(h.view::<History>().back().len(), 1);
        h.copies_agree();
    }
}
