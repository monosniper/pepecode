//! История переходов: места, к которым можно вернуться. Писать ли уход с места, решает `left`, кто
//! бы ни просил перехода.

pub mod msg;

use std::path::{Path, PathBuf};

use pepe_core::Cursor;
use pepe_lib::infra::util::path_after_move;

use crate::{
    exec::{
        Component, ComponentId, Cx, Event, ViewId, ViewReader, ViewTypeId, view::Project,
        views_from_state,
    },
    file_ops::msg::FileOpsEvent,
    panes::{msg::PanesEvent, view::ShownFiles},
    search::view::is_searching,
    texts::{
        msg::{JumpCause, OpenParams, TextsEvent, TextsMsg},
        view::Caret,
    },
};
use msg::HistoryMsg;

/// Сколько мест помнит история.
const MAX_PLACES: usize = 100;

/// Место в файле.
type Place = (PathBuf, Cursor);

#[derive(Default)]
pub struct History {
    back: Vec<Place>,
    forward: Vec<Place>,
    /// Проект, о котором она.
    root: Option<PathBuf>,
}

views_from_state! { History {} }

impl History {
    /// С места `from` ушли: оно встаёт в "назад", путь "вперёд" забыт. Шаги поиска и всё, чем
    /// ходят, пока ищут, истории не засоряют: в ней остаётся место, с которого искать начали.
    fn record_leave(&mut self, from: &Place, cause: JumpCause, seen: &ViewReader) {
        let written = match cause {
            JumpCause::Jump => !is_searching(seen),
            JumpCause::SearchStep { first } => first,
            JumpCause::SearchResult => true,
            JumpCause::NoHistory => false,
        };
        if !written || self.back.last() == Some(from) {
            return;
        }
        self.back.push(from.clone());
        self.forward.clear();
        if self.back.len() > MAX_PLACES {
            self.back.remove(0);
        }
    }

    /// Место показанного.
    fn current_place(seen: &ViewReader) -> Option<Place> {
        let path = seen.read::<ShownFiles>(&())?.active()?;

        Some((path.clone(), seen.read::<Caret>(path)?.cursor))
    }

    /// Место шага от места `here`; оно само встаёт в обратный путь.
    fn step(&mut self, back: bool, here: Option<Place>) -> Option<Place> {
        let (from, to) = match back {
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

    /// Файл или папка `old` переехали в `new`: места в них ведут по новому пути.
    fn move_places(&mut self, old: &Path, new: &Path) {
        for (path, _) in self.back.iter_mut().chain(&mut self.forward) {
            if let Some(to) = path_after_move(path, old, new) {
                *path = to;
            }
        }
    }
}

impl Component for History {
    const ID: ComponentId = ComponentId::History;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::Project];
    type Msg = HistoryMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, HistoryMsg::Step { back }: HistoryMsg, cx: &mut Cx<Self>) {
        let here = Self::current_place(&cx.views());
        if let Some((path, cursor)) = self.step(back, here) {
            let how = OpenParams {
                show: true,
                cause: JumpCause::NoHistory,
                ..OpenParams::default()
            };
            let at = Some((cursor.line, cursor.column).into());
            cx.send(TextsMsg::Open { path, at, how });
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Texts(TextsEvent::Jumped {
                from: Some(from),
                cause,
                ..
            }) => self.record_leave(from, *cause, &cx.views()),
            Event::Panes(PanesEvent::PlaceLeft { from, searching }) => {
                let cause = match searching {
                    true => JumpCause::NoHistory,
                    false => JumpCause::Jump,
                };
                self.record_leave(from, cause, &cx.views());
            }
            Event::FileOps(FileOpsEvent::Moved { old, new }) => self.move_places(old, new),
            _ => {}
        }
    }

    /// Проект другой: история пуста.
    fn changed(&mut self, _: &ViewId, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&()).cloned();
        if root != self.root {
            *self = History {
                root,
                ..History::default()
            };
        }
    }

    /// Места остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = History {
            back: std::mem::take(&mut self.back),
            forward: std::mem::take(&mut self.forward),
            root: self.root.take(),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(name: &str, line: usize) -> Place {
        (PathBuf::from(name), Cursor { line, column: 0 })
    }

    #[test]
    fn step_skips_the_place_of_the_caret_and_keeps_the_way_back() {
        let mut history = History {
            back: vec![place("a", 1), place("b", 2)],
            ..History::default()
        };
        assert_eq!(history.step(true, Some(place("b", 2))), Some(place("a", 1)));
        assert_eq!(history.forward, [place("b", 2)]);
        assert_eq!(history.step(true, None), None);
        assert_eq!(
            history.step(false, Some(place("a", 1))),
            Some(place("b", 2))
        );
        assert_eq!(history.back, [place("a", 1)]);
    }

    #[test]
    fn places_of_a_moved_folder_lead_to_the_new_one() {
        let mut history = History {
            back: vec![place("/p/dir/a.rs", 3), place("/p/other.rs", 1)],
            forward: vec![place("/p/dir/b.rs", 0)],
            root: None,
        };
        history.move_places(Path::new("/p/dir"), Path::new("/p/new"));
        assert_eq!(
            history.back,
            [place("/p/new/a.rs", 3), place("/p/other.rs", 1)]
        );
        assert_eq!(history.forward, [place("/p/new/b.rs", 0)]);
    }
}
