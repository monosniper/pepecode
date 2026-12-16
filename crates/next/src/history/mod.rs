//! История переходов: места, к которым можно вернуться. Писать ли уход с места, решает `left`, кто
//! бы ни просил перехода.

pub mod msg;

use std::path::{Path, PathBuf};

use pepe_core::Cursor;
use pepe_lib::infra::util::moved;

use crate::{
    exec::{
        Component, Cx, Event, Family, KeyRef, Part, Seen, feeds,
        view::{AreaId, AreaRef, Project, Stack},
    },
    file_ops::msg::FileOpsEvent,
    panes::{msg::PanesEvent, view::Shown},
    search::view::{Kind, PREVIEW, Prompt},
    texts::{
        msg::{Cause, How, TextsEvent, TextsMsg},
        view::Caret,
    },
};
use msg::HistoryMsg;

/// Сколько мест помнит история.
const PLACES: usize = 100;

/// Место в файле.
type Place = (PathBuf, Cursor);

#[derive(Default)]
pub struct History {
    back: Vec<Place>,
    forward: Vec<Place>,
    /// Проект, о котором она.
    root: Option<PathBuf>,
}

feeds! { History {} }

/// Ищут ли в тексте: открыта строка поиска в файле или предпросмотр найденного.
fn searching(seen: &Seen) -> bool {
    let open = |area: &AreaRef| {
        let stack = seen.see::<Stack>(&());

        stack.is_some_and(|stack| stack.order.contains(area))
    };
    let find = seen
        .see::<Prompt>(&())
        .is_some_and(|line| line.kind == Kind::Find);

    find && open(&AreaRef::new(Part::Search, AreaId::Prompt)) || open(&PREVIEW)
}

impl History {
    /// С места `from` ушли: оно встаёт в "назад", путь "вперёд" забыт. Шаги поиска и всё, чем
    /// ходят, пока ищут, истории не засоряют: в ней остаётся место, с которого искать начали.
    fn left(&mut self, from: &Place, cause: Cause, seen: &Seen) {
        let written = match cause {
            Cause::Jump => !searching(seen),
            Cause::Found { first } => first,
            Cause::Chosen => true,
            Cause::Quiet => false,
        };
        if !written || self.back.last() == Some(from) {
            return;
        }
        self.back.push(from.clone());
        self.forward.clear();
        if self.back.len() > PLACES {
            self.back.remove(0);
        }
    }

    /// Место показанного.
    fn here(seen: &Seen) -> Option<Place> {
        let path = seen.see::<Shown>(&())?.active()?;

        Some((path.clone(), seen.see::<Caret>(path)?.cursor))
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
    fn moved(&mut self, old: &Path, new: &Path) {
        for (path, _) in self.back.iter_mut().chain(&mut self.forward) {
            if let Some(to) = moved(path, old, new) {
                *path = to;
            }
        }
    }
}

impl Component for History {
    const PART: Part = Part::History;
    const WATCHES: &'static [Family] = &[Family::Project];
    type Msg = HistoryMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, HistoryMsg::Step { back }: HistoryMsg, cx: &mut Cx<Self>) {
        let here = Self::here(&cx.seen());
        if let Some((path, cursor)) = self.step(back, here) {
            let how = How {
                show: true,
                cause: Cause::Quiet,
                ..How::default()
            };
            let at = Some((cursor.line, cursor.column).into());
            cx.to(TextsMsg::Open { path, at, how });
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Texts(TextsEvent::Jumped {
                from: Some(from),
                cause,
                ..
            }) => self.left(from, *cause, &cx.seen()),
            Event::Panes(PanesEvent::Left(from)) => self.left(from, Cause::Jump, &cx.seen()),
            Event::FileOps(FileOpsEvent::Moved { old, new }) => self.moved(old, new),
            _ => {}
        }
    }

    /// Проект другой: история пуста.
    fn changed(&mut self, _: &KeyRef, cx: &mut Cx<Self>) {
        let root = cx.see::<Project>(&()).cloned();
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
        history.moved(Path::new("/p/dir"), Path::new("/p/new"));
        assert_eq!(
            history.back,
            [place("/p/new/a.rs", 3), place("/p/other.rs", 1)]
        );
        assert_eq!(history.forward, [place("/p/new/b.rs", 0)]);
    }
}
