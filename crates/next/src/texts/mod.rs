//! Открытые тексты: правки, курсор, перенос, прокрутка.

mod grid;
mod journal;
pub mod msg;
mod open;
mod paint;
pub mod view;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Command, Motion};
use pepe_lib::infra::util::moved;
use pepe_ui::draw::{Display, Look};

use crate::{
    disk::{msg::DiskEvent, view::Writing},
    exec::{
        Component, Cx, Due, Event, Family, Frames, KeyRef, Part, Seen, Tracked, feeds,
        input::{Act, Button, Cursor, Input, Source, Under},
        view::{Area, AreaId, AreaRef, Origin, Place, PlaceId, Point, Project, Rect, Standing},
        work::{Answer, Lane, Query, Slot},
    },
    file_ops::msg::FileOpsEvent,
    guard::msg::GuardMsg,
    panes::{msg::PanesMsg, view::text_area},
    popup::msg::PopupMsg,
};
use msg::{How, Loaded, TextsEvent, TextsMsg};
use open::{Again, Open};
use paint::Pane;
use view::{Caret, Journal, Text, Viewport, decor};

const GLIDE_DEADLINE: &str = "доезд прокрутки";

#[derive(Default)]
pub struct Texts {
    open: Tracked<Open>,
    /// Читаемые файлы.
    opening: HashMap<PathBuf, Opening>,
}

/// Куда поставить курсор прочитанного файла и как его показать.
struct Opening {
    at: Option<(usize, usize)>,
    how: How,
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
        Self::place(path, cx).map_or(0.0, |place| {
            (place.height / cx.look().line() as f64).floor()
        })
    }

    /// Перенос по ширине места, курсор на экране.
    fn lay(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(place) = Self::place(path, cx) else {
            return;
        };
        let Some(open) = self.open.get(path) else {
            return;
        };
        let width = open.columns(place, &cx.seen());
        if open.editor().wrap_width() != width {
            self.run(path, Command::Wrap(width), cx);
        }
    }

    /// Команда тексту; курсор остаётся на экране. Текст под вопросом о диске не правится.
    fn run(&mut self, path: &PathBuf, command: Command, cx: &mut Cx<Self>) {
        let held = |cx: &Cx<Self>| cx.see::<Standing>(&(Part::Disk, path.clone())).is_some();
        if command.changes_text() && held(cx) {
            return;
        }
        let (page, place) = (Self::page(path, cx), Self::place(path, cx));
        if let Some(open) = self.open.get_mut(path, cx) {
            let before = open.editor().buffer().revision();
            open.stop(cx.now);
            open.apply(command);
            // Ширина колонки номеров - от числа строк.
            if let Some(place) = place {
                open.apply(Command::Wrap(open.columns(place, &cx.seen())));
            }
            open.reveal(page);
            open.temporary &= open.editor().buffer().revision() == before;
        }
    }

    fn go(&mut self, path: &PathBuf, (line, column): (usize, usize), cx: &mut Cx<Self>) {
        let cursor = pepe_core::Cursor { line, column };
        let select = false;
        self.run(path, Command::Place { cursor, select }, cx);
    }

    /// Запись нынешнего текста, если он правлен; файл уже пишется - ещё раз после неё.
    fn save(&mut self, path: &PathBuf, over: bool, cx: &mut Cx<Self>) {
        let during = cx.seen().version::<Writing>(path);
        let Some(open) = self.open.get_mut(path, cx) else {
            return;
        };
        open.again = during.map(|during| Again {
            over: over || open.again.is_some_and(|again| again.over),
            during,
        });
        if during.is_none() && open.editor().is_dirty() {
            open.write(over, cx);
        }
    }

    /// Запись файла кончилась, а просили ещё раз, - пишется; просьба снята, когда видно, что
    /// следующая запись началась или писать нечего.
    fn save_again(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(again) = self.open.get(path).and_then(|open| open.again) else {
            return;
        };
        let writing = cx.seen().version::<Writing>(path);
        if writing == Some(again.during) {
            return;
        }
        if let Some(open) = self.open.get_mut(path, cx) {
            match writing {
                None if open.editor().is_dirty() => open.write(again.over, cx),
                _ => open.again = None,
            }
        }
    }

    /// Открывает файл: второго чтения читаемого нет. Предпросмотр открытого ничего не меняет.
    fn read(&mut self, path: PathBuf, at: Option<(usize, usize)>, how: How, cx: &mut Cx<Self>) {
        let known = self.open.get(&path).is_some() || self.opening.contains_key(&path);
        if known && how.peek {
            return;
        }
        if self.open.get(&path).is_some() {
            return self.show(path, Opening { at, how }, cx);
        }
        if self
            .opening
            .insert(path.clone(), Opening { at, how })
            .is_some()
        {
            return;
        }
        let file = path.clone();
        let read = Query::new(Lane::Reads, move |world| {
            world.read(&file, None).map_err(|error| error.to_string())
        });
        let read = read.at(Slot::of("open", &path));
        cx.query(read, move |answer| {
            let path = path.clone();

            TextsMsg::Loaded { path, answer }
        });
    }

    /// Файл прочитан; не ждали - итог отброшен.
    fn loaded(&mut self, path: PathBuf, answer: Answer<Loaded>, cx: &mut Cx<Self>) {
        let Some(opening) = self.opening.remove(&path) else {
            return;
        };
        if let Answer::Fresh(Ok((buffer, stamp))) = answer {
            let open = Open::new(buffer, Some(stamp), opening.how.peek);
            self.open.insert(path.clone(), open, cx);
            self.lay(&path, cx);
            self.show(path, opening, cx);
        }
    }

    /// Открытый файл - на место в нём и во вкладку.
    fn show(&mut self, path: PathBuf, Opening { at, how }: Opening, cx: &mut Cx<Self>) {
        if let Some(open) = self.open.get_mut(&path, cx) {
            open.temporary &= how.peek;
        }
        if let Some(at) = at {
            self.go(&path, at, cx);
        }
        let How { aside, show, .. } = how;
        cx.to(PanesMsg::Put { path, aside, show });
    }

    /// Предпросмотра у файла нет: открытое только ради него закрыто, чтение отменено.
    fn unpeek(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let opening = self.opening.get(path).is_some_and(|it| it.how.peek);
        if !opening && !self.open.get(path).is_some_and(|open| open.temporary) {
            return;
        }
        let area = text_area(path.clone());
        let peeked =
            |id: &&PlaceId| id.area == area && cx.see::<Place>(id).is_some_and(|place| place.over);
        if cx.ids::<Place>().find(peeked).is_none() {
            self.drop_all(std::slice::from_ref(path), cx);
        }
    }

    /// Файл или папка `old` переехали в `new`.
    fn moved(&mut self, old: &Path, new: &Path, cx: &mut Cx<Self>) {
        let moves = |(path, _): (&PathBuf, _)| Some((path.clone(), moved(path, old, new)?));
        for (from, to) in self.open.iter().filter_map(moves).collect::<Vec<_>>() {
            if let Some(open) = self.open.rename(&from, to.clone(), cx) {
                open.apply(Command::Retarget(to));
            }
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

    /// Доезды прерваны; у `but` - нет.
    fn stop(&mut self, but: Option<&PathBuf>, cx: &mut Cx<Self>) {
        let now = cx.now;
        let moving = |open: &Open| open.glide().is_some_and(|glide| glide.end() > now);
        let others = self
            .open
            .iter()
            .filter(|(path, open)| Some(*path) != but && moving(open));
        for path in others.map(|(path, _)| path.clone()).collect::<Vec<_>>() {
            if let Some(open) = self.open.get_mut(&path, cx) {
                open.stop(now);
            }
        }
    }
}

impl Component for Texts {
    const PART: Part = Part::Texts;
    const WATCHES: &'static [Family] = &[
        Family::Project,
        Family::Place,
        Family::Style,
        Family::Wraps,
        Family::Writing,
    ];
    type Msg = TextsMsg;
    type Event = TextsEvent;

    fn handle(&mut self, msg: TextsMsg, cx: &mut Cx<Self>) {
        match msg {
            TextsMsg::Open { path, at, how } => self.read(path, at, how, cx),
            TextsMsg::Loaded { path, answer } => self.loaded(path, answer, cx),
            TextsMsg::Close { paths } => self.close(paths, cx),
            TextsMsg::Drop { paths } => self.drop_all(&paths, cx),
            TextsMsg::Reload {
                path,
                revision,
                buffer,
                stamp,
            } => {
                let same = |open: &Open| open.editor().buffer().revision() == revision;
                if self.open.get(&path).is_some_and(same)
                    && let Some(open) = self.open.get_mut(&path, cx)
                {
                    open.reload(buffer, stamp);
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
            TextsMsg::Go { path, at } => self.go(&path, at, cx),
        }
    }

    /// Отказ записи снимает просьбу записать ещё раз; переехавший файл - тот же текст.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Disk(DiskEvent::Written { path, failed: true }) => {
                if let Some(open) = self.open.get_mut(path, cx) {
                    open.again = None;
                }
            }
            Event::FileOps(FileOpsEvent::Moved { old, new }) => self.moved(old, new, cx),
            _ => {}
        }
    }

    /// Место текста другое: перенос по его ширине, курсор на экране; предпросмотра нет - нет и
    /// открытого ради него. Запись кончилась - просили ли ещё раз. Проект другой: файлы прежнего
    /// не открываются.
    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        match key {
            KeyRef::Place(PlaceId {
                area:
                    AreaRef {
                        part: Part::Texts,
                        area: AreaId::Text(path),
                    },
                ..
            }) => {
                self.lay(path, cx);
                self.unpeek(path, cx);
            }
            KeyRef::Style(()) | KeyRef::Wraps(()) => {
                let paths: Vec<PathBuf> = self.open.iter().map(|(path, _)| path.clone()).collect();
                for path in &paths {
                    self.lay(path, cx);
                }
            }
            KeyRef::Writing(path) => self.save_again(path, cx),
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
            Some(open.locate(at, Self::place(path, cx)?, cx.now, &cx.seen()))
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
                let at = self.open.get(path).and_then(|open| {
                    Some(open.sign(at, Self::place(path, cx)?, cx.now, &cx.seen()))
                });
                let at = at.map(|at| (path.clone(), (at.line, at.column)));
                cx.emit(TextsEvent::Pointed(at));
            }
            Input::Leave => cx.emit(TextsEvent::Pointed(None)),
            Input::Wheel { lines } => {
                if let Some(open) = self.open.get_mut(path, cx) {
                    open.scroll(lines, cx.now);
                }
                self.stop(Some(path), cx);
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

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        now: Instant,
        _: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        let AreaId::Text(path) = area else {
            return;
        };
        if let Some(open) = self.open.get(path) {
            let pane = Pane {
                sheet: open.sheet(rect, seen),
                decor: &decor(path, seen),
                top: open.drawn(now),
                caret: true,
            };
            pane.paint(rect.area(), out);
        }
    }

    /// Конец ближайшего доезда, пока он впереди.
    fn next_deadline(&self, now: Instant, _: &Seen) -> Option<Due> {
        let ends = self
            .open
            .iter()
            .filter_map(|(_, open)| Some(open.glide()?.end()));
        let at = ends.filter(|end| *end > now).min()?;

        Some(Due {
            at,
            frames: Frames::Until,
            why: GLIDE_DEADLINE,
        })
    }

    /// Тексты остаются, доезды прерваны.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Texts {
            open: std::mem::take(&mut self.open),
            ..Texts::default()
        };
        self.stop(None, cx);
    }
}
