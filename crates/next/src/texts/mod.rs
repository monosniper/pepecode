//! Открытые тексты: правки, курсор, перенос, прокрутка.

mod journal;
pub mod msg;
mod open;
pub mod view;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Command, Motion};

use crate::{
    disk::msg::DiskMsg,
    exec::{
        Component, Cx, Display, Due, Family, KeyRef, Part, Seen, Tracked, feeds,
        input::{Act, Button, Cursor, Input, Source, Under},
        view::{Area, AreaId, AreaRef, Origin, PlaceId, Point, Project, Rect, Standing},
        work::{Answer, Lane, Query, Slot},
    },
    guard::msg::GuardMsg,
    panes::{msg::PanesMsg, text_area},
    popup::msg::PopupMsg,
};
use msg::{How, Loaded, TextsEvent, TextsMsg};
use open::Open;
use view::{Caret, Journal, Text, Viewport};

#[derive(Default)]
pub struct Texts {
    open: Tracked<Open>,
    /// Читаемые файлы и как их показать.
    opening: HashMap<PathBuf, How>,
}

feeds! { Texts {
    open: Open[path: PathBuf] => {
        Text(path),
        Viewport(path),
        Caret(path),
        Journal(path),
        Area(AreaRef { part: Part::Texts, area: AreaId::Text(path) }),
    }
} }

/// Команда текста по действию.
fn command(act: Act, page: f64) -> Option<Command> {
    let motion = |motion| Command::Move {
        motion,
        select: false,
    };

    Some(match act {
        Act::Enter => Command::NewLine,
        Act::Left => motion(Motion::Left),
        Act::Right => motion(Motion::Right),
        Act::Up => motion(Motion::Lines(-1)),
        Act::Down => motion(Motion::Lines(1)),
        Act::PageDown => motion(Motion::Lines(page.max(1.0) as isize)),
        Act::Backspace => Command::Delete(Motion::Left),
        Act::Undo => Command::Undo,
        Act::Redo => Command::Redo,
        Act::SelectNext => Command::SelectNext,
        Act::Cancel => Command::SingleCaret,
        _ => return None,
    })
}

impl Texts {
    /// Место текста, кто бы его ни дал; есть и до того, как текст открыт.
    fn place(path: &Path, cx: &Cx<Self>) -> Option<Rect> {
        let (_, place) = cx.seen().place(&text_area(path.to_owned()))?;

        Some(place.rect)
    }

    /// Рядов в области текста.
    fn page(path: &Path, cx: &Cx<Self>) -> f64 {
        Self::place(path, cx).map_or(0.0, |place| (place.height / cx.fonts().line).floor())
    }

    /// Перенос по ширине места, курсор на экране.
    fn lay(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(place) = Self::place(path, cx) else {
            return;
        };
        let width = (place.width / cx.fonts().cell).floor() as usize;
        if self
            .open
            .get(path)
            .is_some_and(|open| open.editor().wrap_width() != width)
        {
            self.run(path, Command::Wrap(width), cx);
        }
    }

    /// Команда тексту; курсор остаётся на экране. Текст под вопросом о диске не правится.
    fn run(&mut self, path: &PathBuf, command: Command, cx: &mut Cx<Self>) {
        let held = |cx: &Cx<Self>| cx.see::<Standing>(&(Part::Disk, path.clone())).is_some();
        if command.changes_text() && held(cx) {
            return;
        }
        let page = Self::page(path, cx);
        if let Some(open) = self.open.get_mut(path, cx) {
            open.stop(cx.now);
            open.apply(command);
            open.reveal(page);
        }
    }

    fn save(&mut self, path: &PathBuf, over: bool, cx: &mut Cx<Self>) {
        if let Some(open) = self.open.get_mut(path, cx) {
            let (state, snapshot) = (open.editor().state(), open.editor_mut().snapshot());
            cx.to(DiskMsg::Write {
                snapshot,
                state,
                over,
            });
        }
    }

    /// Открывает файл: второго чтения читаемого нет.
    fn read(&mut self, path: PathBuf, how: How, cx: &mut Cx<Self>) {
        if self.open.get(&path).is_some() {
            return cx.to(PanesMsg::Show(path));
        }
        if self.opening.insert(path.clone(), how).is_some() {
            return;
        }
        let file = path.clone();
        let read = Query::new(Lane::Reads, move |world| {
            world.read(&file).map_err(|error| error.to_string())
        });
        let read = read.at(Slot::of("открытие", &path));
        cx.query(read, move |answer| {
            let path = path.clone();

            TextsMsg::Loaded { path, answer }
        });
    }

    /// Файл прочитан; не ждали - итог отброшен.
    fn loaded(&mut self, path: PathBuf, answer: Answer<Loaded>, cx: &mut Cx<Self>) {
        let Some(How { aside, show }) = self.opening.remove(&path) else {
            return;
        };
        if let Answer::Fresh(Ok((buffer, stamp))) = answer {
            self.open.insert(path.clone(), Open::new(buffer, stamp), cx);
            self.lay(&path, cx);
            cx.to(PanesMsg::Put { path, aside, show });
        }
    }

    fn close(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        let dirty = |path: &PathBuf| {
            let open = self.open.get(path);

            open.is_some_and(|open| open.editor().is_dirty())
        };
        let (dirty, clean): (Vec<_>, Vec<_>) = paths.into_iter().partition(dirty);
        self.drop_all(&clean, cx);
        if !dirty.is_empty() {
            cx.to(GuardMsg::Close(dirty));
        }
    }

    fn drop_all(&mut self, paths: &[PathBuf], cx: &mut Cx<Self>) {
        for path in paths {
            self.opening.remove(path);
            self.open.remove(path, cx);
        }
    }

    /// Доезд у одного текста: у остальных он прерван.
    fn stop_others(&mut self, but: &PathBuf, cx: &mut Cx<Self>) {
        let now = cx.now;
        let moving = |open: &Open| open.glide().is_some_and(|glide| glide.end() > now);
        let others = self
            .open
            .iter()
            .filter(|(path, open)| *path != but && moving(open));
        for path in others.map(|(path, _)| path.clone()).collect::<Vec<_>>() {
            if let Some(open) = self.open.get_mut(&path, cx) {
                open.stop(now);
            }
        }
    }
}

impl Component for Texts {
    const PART: Part = Part::Texts;
    const WATCHES: &'static [Family] = &[Family::Project, Family::Place];
    type Msg = TextsMsg;
    type Event = TextsEvent;

    fn handle(&mut self, msg: TextsMsg, cx: &mut Cx<Self>) {
        match msg {
            TextsMsg::Open { path, how } => self.read(path, how, cx),
            TextsMsg::Loaded { path, answer } => self.loaded(path, answer, cx),
            TextsMsg::Close { paths } => self.close(paths, cx),
            TextsMsg::Drop { paths } => self.drop_all(&paths, cx),
            TextsMsg::Reload {
                path,
                revision,
                buffer,
                stamp,
                force,
            } => {
                let same = |open: &Open| match force {
                    true => open.owns(revision),
                    false => open.editor().buffer().revision() == revision,
                };
                if self.open.get(&path).is_some_and(same)
                    && let Some(open) = self.open.get_mut(&path, cx)
                {
                    open.synced(Command::Reload(buffer), stamp);
                }
            }
            TextsMsg::Save { paths, over } => {
                paths.iter().for_each(|path| self.save(path, over, cx));
            }
            TextsMsg::Saved {
                path,
                revision,
                state,
                stamp,
            } => {
                let own = |open: &Open| open.owns(revision);
                if self.open.get(&path).is_some_and(own)
                    && let Some(open) = self.open.get_mut(&path, cx)
                {
                    open.synced(Command::Saved(state), stamp);
                }
            }
            TextsMsg::Go {
                path,
                at: (line, column),
            } => {
                let cursor = pepe_core::Cursor { line, column };
                let select = false;
                self.run(&path, Command::Place { cursor, select }, cx);
            }
        }
    }

    /// Текст получил место: перенос по его ширине, курсор на экране. Проект другой: файлы
    /// прежнего не открываются.
    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        match key {
            KeyRef::Place(PlaceId {
                area:
                    AreaRef {
                        part: Part::Texts,
                        area: AreaId::Text(path),
                    },
                ..
            }) => self.lay(path, cx),
            KeyRef::Project(()) => {
                let root = cx.see::<Project>(&());
                self.opening
                    .retain(|path, _| root.is_some_and(|root| path.starts_with(root)));
            }
            _ => {}
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let AreaId::Text(path) = area else {
            return;
        };
        let locate = |open: &Open, at: Point, cx: &Cx<Self>| {
            Some(open.locate(at, Self::place(path, cx)?, cx.now, cx.fonts()))
        };
        match input {
            Input::Text(text) => self.run(path, Command::Type(text), cx),
            Input::Act(Act::Save, _) => self.save(path, false, cx),
            Input::Act(act @ Act::Fixes, source) => {
                let cursor = self.open.get(path).map(|open| open.editor().cursor());
                cx.to(PopupMsg::Menu {
                    origin: Origin { act, source },
                    at: text_area(path.clone()),
                    anchor: cursor.map(|it| (path.clone(), (it.line, it.column))),
                });
            }
            Input::Act(act, _) => {
                if let Some(command) = command(act, Self::page(path, cx)) {
                    self.run(path, command, cx);
                }
            }
            Input::Pointer {
                at,
                button: Button::Left,
                clicks,
            } => {
                let cursor = self.open.get(path).and_then(|open| locate(open, at, cx));
                if let Some((cursor, open)) = cursor.zip(self.open.get_mut(path, cx)) {
                    open.apply(match clicks {
                        1 => Command::Place {
                            cursor,
                            select: false,
                        },
                        _ => Command::SelectWord(cursor),
                    });
                }
            }
            Input::Moved { at } => {
                let at = self.open.get(path).and_then(|open| locate(open, at, cx));
                let at = at.map(|at| (path.clone(), (at.line, at.column)));
                cx.emit(TextsEvent::Pointed(at));
            }
            Input::Leave => cx.emit(TextsEvent::Pointed(None)),
            Input::Wheel { lines } => {
                if let Some(open) = self.open.get_mut(path, cx) {
                    open.scroll(lines, cx.now);
                }
                self.stop_others(path, cx);
            }
            _ => {}
        }
    }

    fn under(&self, _: &AreaId, _: Point, _: Instant, _: &Seen) -> Under {
        Under {
            act: None,
            menu: Some(Act::TextMenu),
            source: Source::Text,
            cursor: Cursor::Text,
        }
    }

    fn paint(&self, area: &AreaId, rect: Rect, now: Instant, seen: &Seen, out: &mut Display) {
        let AreaId::Text(path) = area else {
            return;
        };
        if let Some(open) = self.open.get(path) {
            out.extend(open.paint(rect, now, seen.fonts()));
        }
    }

    /// Конец ближайшего доезда, пока он впереди.
    fn next_deadline(&self, now: Instant) -> Option<Due> {
        let ends = self
            .open
            .iter()
            .filter_map(|(_, open)| Some(open.glide()?.end()));
        let at = ends.filter(|end| *end > now).min()?;

        Some(Due {
            at,
            frames: true,
            why: "доезд прокрутки",
        })
    }

    /// Тексты остаются, доезды прерваны.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Texts {
            open: std::mem::take(&mut self.open),
            ..Texts::default()
        };
        self.stop_others(&PathBuf::new(), cx);
    }
}
