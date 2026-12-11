//! История переходов: места, к которым можно вернуться, и место, на которое встанет курсор
//! открываемого файла.

use crate::app::ask::Never;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::Cursor;

use crate::app::{Cx, Fact, Fx};
use msg::HistoryMsg;

pub(crate) mod msg;

/// Сколько мест помнит история переходов.
const HISTORY: usize = 100;

/// История переходов и место, на которое встанет курсор открываемого файла.
#[derive(Debug, Default)]
pub(crate) struct History {
    /// История переходов: места, к которым можно вернуться, и места, с которых вернулись.
    back: Vec<(PathBuf, Cursor)>,
    forward: Vec<(PathBuf, Cursor)>,
    /// Файлы, которые открываются переходом по истории или из сеанса: их показ в историю
    /// не записывается.
    skip_history: HashSet<PathBuf>,
    /// Место, на которое курсор встанет после открытия файла.
    jump_target: Option<JumpTarget>,
}

/// Файл и место в нём; позиция в строке от языкового сервера - в единицах UTF-16.
#[derive(Debug)]
struct JumpTarget {
    path: PathBuf,
    cursor: Cursor,
    utf16: bool,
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

    /// Шаг назад (`backward`) или вперёд от места `here`: место, к которому идти; `here`
    /// встаёт в обратный путь.
    pub(crate) fn step(&mut self, backward: bool, here: Option<Place>) -> Option<Place> {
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
    pub(crate) fn moved(&mut self, old: &Path, new: &Path) {
        for (path, _) in self.back.iter_mut().chain(&mut self.forward) {
            if let Some(moved) = crate::infra::util::moved(path, old, new) {
                *path = moved;
            }
        }
    }

    /// Место, на которое встанет курсор открываемого файла, забыто.
    pub(crate) fn forget_target(&mut self) {
        self.jump_target = None;
    }

    /// Курсор открываемого файла `path` встанет на `cursor` (`utf16` - позиция в строке от
    /// языкового сервера).
    pub(crate) fn aim(&mut self, path: PathBuf, cursor: Cursor, utf16: bool) {
        self.jump_target = Some(JumpTarget {
            path,
            cursor,
            utf16,
        });
    }

    /// Место для показанного файла `shown` и `utf16`, если ради него файл и открывали.
    pub(crate) fn take_target(&mut self, shown: &Path) -> Option<(Cursor, bool)> {
        (self.jump_target)
            .take_if(|landing| landing.path == shown)
            .map(|landing| (landing.cursor, landing.utf16))
    }

    /// Открытие файла `path` не пишется в историю.
    pub(crate) fn skip(&mut self, path: PathBuf) {
        self.skip_history.insert(path);
    }

    /// Открытие файла `path` снова пишется в историю; `true` - его пропускали.
    pub(crate) fn unskip(&mut self, path: &Path) -> bool {
        self.skip_history.remove(path)
    }

    pub(crate) fn clear(&mut self) {
        self.back.clear();
        self.forward.clear();
        self.skip_history.clear();
    }

    #[cfg(test)]
    pub(crate) fn back(&self) -> &[Place] {
        &self.back
    }

    #[cfg(test)]
    pub(crate) fn forward(&self) -> &[Place] {
        &self.forward
    }

    #[cfg(test)]
    pub(crate) fn aiming(&self) -> bool {
        self.jump_target.is_some()
    }
}

impl crate::app::Component for History {
    const PART: crate::app::Part = crate::app::Part::History;
    type Msg = HistoryMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut Cx, _: &mut Fx<Self>) {
        match msg {
            HistoryMsg::Left(path, cursor) => self.record((path, cursor)),
        }
    }

    fn on_fact(&mut self, _: &Fact, _: &mut Cx, _: &mut Fx<Self>) {}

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

    /// Ждущий открытия файла переход забывается; история остаётся.
    fn reset_after_panic(&mut self) {
        self.jump_target = None;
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
