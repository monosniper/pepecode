//! Открытые тексты: правки, курсор, перенос, прокрутка.

mod journal;
pub mod msg;
mod open;
pub mod view;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Command, Motion};

use crate::{
    disk::msg::DiskMsg,
    exec::{
        Component, Cx, Display, Due, Family, KeyRef, Part, Seen, Tracked, feeds,
        input::{Act, Button, Cursor, Input, Source, Under},
        view::{Area, AreaId, AreaRef, EDITOR, Place, Point, Rect},
        work::{Answer, Lane, Query},
    },
    panes::text_area,
};
use msg::{TextsEvent, TextsMsg};
use open::Open;
use view::{Caret, Journal, Text, Viewport};

#[derive(Default)]
pub struct Texts {
    open: Tracked<Open>,
    /// У каких текстов идёт доезд.
    gliding: BTreeSet<PathBuf>,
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
        _ => return None,
    })
}

impl Texts {
    /// Место текста во вкладке; есть и до того, как текст открыт.
    fn place(path: &Path, cx: &Cx<Self>) -> Option<Rect> {
        let place = cx.see::<Place>(&(EDITOR.part, text_area(path.to_owned())))?;

        Some(*place).filter(|place| !place.is_empty())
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

    /// Команда тексту; курсор остаётся на экране.
    fn run(&mut self, path: &PathBuf, command: Command, cx: &mut Cx<Self>) {
        let page = Self::page(path, cx);
        if let Some(open) = self.open.get_mut(path, cx) {
            open.apply(command);
            open.reveal(page);
            self.gliding.remove(path);
        }
    }

    fn save(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if let Some(open) = self.open.get_mut(path, cx) {
            let (state, snapshot) = (open.editor().state(), open.editor_mut().snapshot());
            cx.to(DiskMsg::Write { snapshot, state });
        }
    }
}

impl Component for Texts {
    const PART: Part = Part::Texts;
    const WATCHES: &'static [Family] = &[Family::Place];
    type Msg = TextsMsg;
    type Event = TextsEvent;

    fn handle(&mut self, msg: TextsMsg, cx: &mut Cx<Self>) {
        match msg {
            TextsMsg::Open(path) if self.open.get(&path).is_none() => {
                let file = path.clone();
                let read = Query::new(Lane::Reads, move |world| {
                    world.read(&file).map_err(|error| error.to_string())
                });
                cx.query(read, move |answer| TextsMsg::Loaded(path.clone(), answer));
            }
            TextsMsg::Open(_) => {}
            TextsMsg::Loaded(path, Answer::Fresh(Ok((buffer, stamp)))) => {
                cx.to(DiskMsg::Stamped { path, stamp });
                cx.to(TextsMsg::Insert(buffer));
            }
            TextsMsg::Loaded(path, _) => cx.to(crate::panes::msg::PanesMsg::Close(path)),
            TextsMsg::Insert(buffer) => {
                let path = buffer.path().to_owned();
                self.open.insert(path.clone(), Open::new(buffer), cx);
                self.lay(&path, cx);
            }
            TextsMsg::Close(path) => {
                self.gliding.remove(&path);
                self.open.remove(&path, cx);
            }
            TextsMsg::Reload(buffer) => {
                let path = buffer.path().to_owned();
                if let Some(open) = self.open.get_mut(&path, cx) {
                    open.apply(Command::Reload(buffer));
                }
            }
            TextsMsg::Save(paths) => paths.iter().for_each(|path| self.save(path, cx)),
            TextsMsg::Saved { path, state } => {
                if let Some(open) = self.open.get_mut(&path, cx) {
                    open.apply(Command::Saved(state));
                }
            }
        }
    }

    /// Текст получил место: перенос по его ширине, курсор на экране.
    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        if let KeyRef::Place((
            _,
            AreaRef {
                part: Part::Texts,
                area: AreaId::Text(path),
            },
        )) = key
        {
            self.lay(path, cx);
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
            Input::Act(Act::Save, _) => self.save(path, cx),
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
                    self.gliding.insert(path.clone());
                }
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

    fn paint(&self, area: &AreaId, now: Instant, seen: &Seen, out: &mut Display) {
        let AreaId::Text(path) = area else {
            return;
        };
        let place = seen.place(&text_area(path.clone()));
        if let Some((place, open)) = place.zip(self.open.get(path)) {
            out.extend(open.paint(*place, now, seen.fonts()));
        }
    }

    /// Конец ближайшего доезда.
    fn next_deadline(&self) -> Option<Due> {
        let end = |path| Some(self.open.get(path)?.glide()?.end());
        let at = self.gliding.iter().filter_map(end).min()?;

        Some(Due {
            at,
            frames: true,
            why: "доезд прокрутки",
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        let open = &self.open;
        let end = |path: &PathBuf| Some(open.get(path)?.glide()?.end());
        self.gliding
            .retain(|path| end(path).is_some_and(|end| end > cx.now));
    }

    /// Тексты остаются, доезды прерваны.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        for path in std::mem::take(&mut self.gliding) {
            if let Some(open) = self.open.get_mut(&path, cx) {
                open.stop();
            }
        }
    }
}
