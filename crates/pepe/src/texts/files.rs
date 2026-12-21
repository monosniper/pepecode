//! Чтение, запись, переезд и закрытие файлов текстов.

use std::path::{Path, PathBuf};

use pepe_core::Command;
use pepe_lib::{infra::util::moved, session::places::Placement};
use pepe_ui::text::Phrase;

use super::{
    Opening, Texts, msg,
    msg::{Aim, Cause, How, Loaded, TextsEvent, TextsMsg},
    open::{Again, Open},
    opening_slot,
    places::Waits,
    unsaved,
};
use crate::{
    disk::view::PendingWrite,
    exec::{
        Cx,
        view::{EDITOR, Place, PlaceId, WorkIndicator},
        work::{Answer, Query, WorkQueue},
    },
    guard::msg::GuardMsg,
    layout::msg::LayoutMsg,
    panes::{
        msg::{Order, PanesMsg},
        view::text_area,
    },
    session::view::ClosedFilePlacement,
    status::msg::StatusMsg,
};

impl Texts {
    /// Слой открытия стоит, пока что-то читается.
    pub(super) fn wait(&mut self, cx: &mut Cx<Self>) {
        match (self.opening.is_empty(), self.waits.get(&()).is_some()) {
            (false, false) => _ = self.waits.insert((), Waits, cx),
            (true, true) => _ = self.waits.remove(&(), cx),
            _ => {}
        }
    }

    /// Запись нынешнего текста, если он правлен; файл уже пишется - ещё раз после неё.
    pub(super) fn save(&mut self, path: &PathBuf, (over, asked): (bool, bool), cx: &mut Cx<Self>) {
        let during = cx.views().version::<PendingWrite>(path);
        let Some(open) = self.open.get_mut(path, cx) else {
            return;
        };
        if asked {
            cx.emit(TextsEvent::Saving);
        }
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
    pub(super) fn save_again(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(again) = self.open.get(path).and_then(|open| open.again) else {
            return;
        };
        let writing = cx.views().version::<PendingWrite>(path);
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

    /// Открывает файл: второго чтения читаемого нет. Предпросмотр открытого ставит его на место и
    /// вкладок не меняет, читаемого не ради него - не трогает.
    pub(super) fn read(&mut self, path: PathBuf, at: Option<Aim>, how: How, cx: &mut Cx<Self>) {
        if how.peek && self.open.get(&path).is_some() {
            return self.jump(&path, (at, true), Cause::Quiet, cx);
        }
        if how.peek && self.opening.get(&path).is_some_and(|it| !it.how.peek) {
            return;
        }
        let rescued = None;
        if self.open.get(&path).is_some() {
            return self.show(path, Opening { at, how, rescued }, cx);
        }
        // Клавиши - редактору сразу, а не когда файл прочтут.
        if how.show && !how.stay && !how.peek {
            cx.focus(EDITOR);
        }
        if let Some(opening) = self.opening.get_mut(&path) {
            (opening.at, opening.how) = (at, how);
            return;
        }
        self.opening
            .insert(path.clone(), Opening { at, how, rescued });
        self.wait(cx);
        let (file, wanted, template) = (
            path.clone(),
            self.encodings.get(&path).copied(),
            how.template,
        );
        let read = Query::new(WorkQueue::Reads, move |world| {
            let created = template.map_or(Ok(()), |template| world.create(&file, template));
            let read = created.and_then(|()| world.read(&file, wanted));

            read.map_err(|error| format!("{}: {error}", file.display()))
        });
        let read = read
            .in_slot(opening_slot(&path))
            .indicator(WorkIndicator::Opening);
        cx.query(read, move |answer| {
            let path = path.clone();

            TextsMsg::Loaded { path, answer }
        });
    }

    /// Файл прочитан; не ждали - итог отброшен.
    pub(super) fn loaded(&mut self, path: PathBuf, answer: Answer<Loaded>, cx: &mut Cx<Self>) {
        let Some(opening) = self.opening.remove(&path) else {
            return;
        };
        self.wait(cx);
        let (buffer, stamp) = match answer {
            Answer::Fresh(Ok(read)) => read,
            Answer::Fresh(Err(error)) => return cx.send(StatusMsg::Fail(error)),
            Answer::Cached(_) | Answer::Failed => {
                let failed = Phrase::ReadFailed(&path.display()).to_string();

                return cx.send(StatusMsg::Fail(failed));
            }
        };
        let mut open = Open::new(buffer, Some(stamp), opening.how.peek);
        open.wraps = self.wraps.remove(&path);
        if let Some(text) = &opening.rescued {
            open.replace(text);
        }
        // Место прошлого закрытия; цель перехода важнее его курсора.
        if let Some(placement) = cx.read::<ClosedFilePlacement>(&path) {
            open.put(placement);
        }
        self.open.insert(path.clone(), open, cx);
        self.cover(&path, cx);
        self.lay(&path, cx);
        self.show(path, opening, cx);
    }

    /// Вкладки прошлого сеанса: окно пустое - раскладка панелей, показанное и доля сеанса, иначе
    /// только порядок; кодировки и перенос - свои. Файлы открываются без истории переходов,
    /// показанный - первым: его чтение не ждёт остальных.
    pub(super) fn resume(&mut self, resume: msg::Resume, cx: &mut Cx<Self>) {
        let msg::Resume {
            tabs,
            sides,
            shown,
            other,
            share,
            encodings,
            wraps,
        } = resume;
        let all: Vec<PathBuf> = tabs.iter().chain(&sides).cloned().collect();
        let empty = self.open.iter().next().is_none() && self.opening.is_empty();
        let order = match empty {
            true => Order {
                rows: [tabs, sides],
                shown,
                other,
            },
            false => Order {
                rows: [all.clone(), Vec::new()],
                ..Order::default()
            },
        };
        if !all.is_empty() {
            if let Some(share) = share.filter(|_| empty) {
                cx.send(LayoutMsg::Share(share));
            }
            cx.send(PanesMsg::Resume(order.clone()));
        }
        self.encodings = encodings;
        self.wraps.extend(wraps);
        let how = How {
            cause: Cause::Quiet,
            ..How::default()
        };
        let first = [&order.shown, &order.other].into_iter().flatten();
        let first: Vec<PathBuf> = first.filter(|path| all.contains(path)).cloned().collect();
        let rest = all.into_iter().filter(|path| !first.contains(path));
        for path in first.clone().into_iter().chain(rest) {
            self.read(path, None, how, cx);
        }
    }

    /// Спасённый после сбоя текст файла `path`: открытому - вместо его текста, остальной
    /// открывается с ним, без истории переходов.
    pub(super) fn rescued(&mut self, path: PathBuf, text: String, cx: &mut Cx<Self>) {
        if let Some(open) = self.open.get_mut(&path, cx) {
            open.stop(cx.now);
            open.replace(&text);
            return self.lay(&path, cx);
        }
        let how = How {
            show: true,
            cause: Cause::Quiet,
            ..How::default()
        };
        self.read(path.clone(), None, how, cx);
        if let Some(opening) = self.opening.get_mut(&path) {
            opening.rescued = Some(text);
        }
    }

    /// Открытый файл - на место в нём и во вкладку.
    fn show(&mut self, path: PathBuf, Opening { at, how, .. }: Opening, cx: &mut Cx<Self>) {
        if let Some(open) = self.open.get_mut(&path, cx) {
            open.temporary &= how.peek;
        }
        let How {
            aside,
            show,
            stay,
            cause,
            peek,
            ..
        } = how;
        // Предпросмотр клавиш не уводит.
        let cause = if peek { Cause::Quiet } else { cause };
        self.jump(&path, (at, peek), cause, cx);
        let settled = self.opening.is_empty();
        cx.send(PanesMsg::Put {
            path,
            aside,
            show,
            stay,
            settled,
        });
    }

    /// Предпросмотра у файла нет: открытое только ради него закрыто, чтение отменено.
    pub(super) fn unpeek(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let opening = self.opening.get(path).is_some_and(|it| it.how.peek);
        if !opening && !self.open.get(path).is_some_and(|open| open.temporary) {
            return;
        }
        let area = text_area(path.clone());
        let peeked = |id: &&PlaceId| {
            id.area == area && cx.read::<Place>(id).is_some_and(|place| place.on_top)
        };
        if cx.ids::<Place>().find(peeked).is_none() {
            self.drop_all(std::slice::from_ref(path), cx);
        }
    }

    /// Файл или папка `old` переехали в `new`. Текст с правками, который уже открыт под новым
    /// путём, не замещается: оба остаются, и о перемене на диске каждого спросит `Disk`.
    pub(super) fn moved(&mut self, old: &Path, new: &Path, cx: &mut Cx<Self>) {
        let moves = |(path, _): (&PathBuf, _)| Some((path.clone(), moved(path, old, new)?));
        let kept = |to: &PathBuf| self.open.get(to).is_some_and(|it| unsaved(to, it, cx));
        let moves = self.open.iter().filter_map(moves);
        let moves = moves.filter(|(_, to)| !kept(to));
        for (from, to) in moves.collect::<Vec<_>>() {
            self.uncover(&from, cx);
            self.cover(&to, cx);
            if let Some(open) = self.open.rename(&from, to.clone(), cx) {
                open.apply(Command::Retarget(to));
            }
        }
    }

    pub(super) fn close(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        let dirty = |path: &PathBuf| self.open.get(path).is_some_and(|it| unsaved(path, it, cx));
        let (dirty, clean): (Vec<_>, Vec<_>) = paths.into_iter().partition(dirty);
        self.drop_all(&clean, cx);
        if !dirty.is_empty() {
            cx.send(GuardMsg::Close(dirty));
        }
    }

    pub(super) fn drop_all(&mut self, paths: &[PathBuf], cx: &mut Cx<Self>) {
        for path in paths {
            if self.opening.remove(path).is_some() {
                cx.cancel(opening_slot(path));
            }
            self.uncover(path, cx);
            let Some(open) = self.open.remove(path, cx) else {
                continue;
            };
            if let Some(wraps) = open.wraps {
                self.wraps.insert(path.clone(), wraps);
            }
            let (path, placement) = (path.clone(), Placement::of(open.editor()));
            let root = self.root.clone().unwrap_or_default();
            cx.emit(TextsEvent::Closed {
                path,
                placement,
                root,
            });
        }
        self.wait(cx);
    }
}
