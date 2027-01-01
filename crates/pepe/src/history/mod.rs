//! История переходов: места, к которым можно вернуться. Кто бы ни просил о переходе, запомнить ли
//! место, с которого ушли, решает `record_leave`.

pub mod msg;

use std::path::{Path, PathBuf};

use pepe_core::TextPosition;
use pepe_lib::{files::untitled::is_untitled, infra::util::path_after_move};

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
use msg::{HistoryMsg, MAX_LOCATIONS};

/// Место в файле.
type Location = (PathBuf, TextPosition);

#[derive(Default)]
pub struct History {
    back: Vec<Location>,
    forward: Vec<Location>,
    /// Проект, в котором ходили по этим местам.
    root: Option<PathBuf>,
}

views_from_state! { History {} }

impl History {
    /// Пользователь ушёл с места `from`. Оно попадает в путь "назад", а путь "вперёд" забывается.
    /// Шаги поиска и переходы, пока он идёт, в историю не попадают: в ней остаётся место, с
    /// которого начали искать.
    fn record_leave(&mut self, from: &Location, cause: JumpCause, views: &ViewReader) {
        let is_recorded = match cause {
            JumpCause::Jump => !is_searching(views),
            JumpCause::SearchStep { is_first } => is_first,
            JumpCause::SearchResult => true,
            JumpCause::NoHistory => false,
        };
        if !is_recorded {
            return;
        }
        self.forward.clear();
        if self.back.last() == Some(from) {
            return;
        }
        self.back.push(from.clone());
        if self.back.len() > MAX_LOCATIONS {
            self.back.remove(0);
        }
    }

    /// Файл активной вкладки и курсор в нём.
    fn current_location(views: &ViewReader) -> Option<Location> {
        let path = views.read::<ShownFiles>(&())?.active()?;

        Some((path.clone(), views.read::<Caret>(path)?.position))
    }

    /// Шаг назад или вперёд от места `current`: возвращает место, на которое перейти, а `current`
    /// кладёт в обратный путь.
    fn step(&mut self, back: bool, current: Option<Location>) -> Option<Location> {
        let (source, opposite) = match back {
            true => (&mut self.back, &mut self.forward),
            false => (&mut self.forward, &mut self.back),
        };
        // Место, на котором курсор уже стоит, пропускается.
        while source
            .last()
            .is_some_and(|location| Some(location) == current.as_ref())
        {
            source.pop();
        }
        let location = source.pop()?;
        opposite.extend(current);

        Some(location)
    }

    /// Файл или директория `old` переехали в `new`: места в них получают новый путь.
    fn move_locations(&mut self, old: &Path, new: &Path) {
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
        let current = Self::current_location(&cx.views());
        if let Some((path, position)) = self.step(back, current) {
            let params = OpenParams {
                show: true,
                cause: JumpCause::NoHistory,
                ..OpenParams::default()
            };
            let target = Some((position.line, position.column).into());
            cx.send(TextsMsg::Open {
                path,
                at: target,
                params,
            });
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Texts(TextsEvent::Jumped {
                from: Some(from),
                cause,
                ..
            }) => self.record_leave(from, *cause, &cx.views()),
            Event::Panes(PanesEvent::LocationLeft { from, is_searching }) => {
                let cause = match is_searching {
                    true => JumpCause::NoHistory,
                    false => JumpCause::Jump,
                };
                self.record_leave(from, cause, &cx.views());
            }
            Event::FileOps(FileOpsEvent::Moved { old, new }) => self.move_locations(old, new),
            Event::Texts(TextsEvent::SavedAs { old, new }) if is_untitled(old) => {
                self.move_locations(old, new)
            }
            // Закрытый безымянный текст заново не открыть.
            Event::Texts(TextsEvent::Closed { path, .. }) if is_untitled(path) => {
                self.back.retain(|(location_path, _)| location_path != path);
                self.forward
                    .retain(|(location_path, _)| location_path != path);
            }
            _ => {}
        }
    }

    /// Когда меняется проект, история начинается заново.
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

    fn location(name: &str, line: usize) -> Location {
        (PathBuf::from(name), TextPosition { line, column: 0 })
    }

    #[test]
    fn step_skips_the_place_of_the_caret_and_keeps_the_way_back() {
        let mut history = History {
            back: vec![location("a", 1), location("b", 2)],
            ..History::default()
        };
        assert_eq!(
            history.step(true, Some(location("b", 2))),
            Some(location("a", 1))
        );
        assert_eq!(history.forward, [location("b", 2)]);
        assert_eq!(history.step(true, None), None);
        assert_eq!(
            history.step(false, Some(location("a", 1))),
            Some(location("b", 2))
        );
        assert_eq!(history.back, [location("a", 1)]);
    }

    #[test]
    fn places_of_a_moved_folder_lead_to_the_new_one() {
        let mut history = History {
            back: vec![location("/p/dir/a.rs", 3), location("/p/other.rs", 1)],
            forward: vec![location("/p/dir/b.rs", 0)],
            root: None,
        };
        history.move_locations(Path::new("/p/dir"), Path::new("/p/new"));
        assert_eq!(
            history.back,
            [location("/p/new/a.rs", 3), location("/p/other.rs", 1)]
        );
        assert_eq!(history.forward, [location("/p/new/b.rs", 0)]);
    }
}
