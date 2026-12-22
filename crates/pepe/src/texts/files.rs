//! Чтение, запись, переезд и закрытие файлов текстов.

use std::path::{Path, PathBuf};

use pepe_core::Command;
use pepe_lib::{infra::util::path_after_move, session::file_view_states::FileViewState};
use pepe_ui::text::Phrase;

use super::{
    Opening, Texts, msg,
    msg::{JumpCause, JumpTarget, Loaded, OpenParams, TextsEvent, TextsMsg},
    open::{OpenText, PendingSave},
    opening_slot,
    places::OpeningLayer,
    unsaved,
};
use crate::{
    disk::{msg::Overwrite, view::PendingWrite},
    exec::{
        Cx,
        view::{EDITOR, Place, PlaceId, WorkIndicator},
        work::{Answer, Query, WorkQueue},
    },
    layout::msg::LayoutMsg,
    panes::{
        msg::{PanesMsg, TabOrder},
        view::text_area,
    },
    session::view::ClosedFileState,
    status::msg::StatusMsg,
    unsaved_changes::msg::UnsavedChangesMsg,
};

impl Texts {
    /// Слой открытия стоит, пока что-то читается.
    pub(super) fn update_opening_layer(&mut self, cx: &mut Cx<Self>) {
        match (
            self.opening.is_empty(),
            self.opening_layer.get(&()).is_some(),
        ) {
            (false, false) => _ = self.opening_layer.insert((), OpeningLayer, cx),
            (true, true) => _ = self.opening_layer.remove(&(), cx),
            _ => {}
        }
    }

    /// Запись нынешнего текста, если он правлен; файл уже пишется - ещё раз после неё.
    pub(super) fn save(
        &mut self,
        path: &PathBuf,
        (overwrite, asked): (Overwrite, bool),
        cx: &mut Cx<Self>,
    ) {
        let during = cx.views().version::<PendingWrite>(path);
        let Some(open) = self.open.get_mut(path, cx) else {
            return;
        };
        if asked {
            cx.emit(TextsEvent::Saving);
        }
        open.pending_save = during.map(|during| PendingSave {
            overwrite: (open.pending_save).map_or(overwrite, |again| again.overwrite.or(overwrite)),
            write_version: during,
        });
        if during.is_none() && open.editor().is_dirty() {
            open.write(overwrite, cx);
        }
    }

    /// Запись файла кончилась, а просили ещё раз, - пишется; просьба отменена, когда видно, что
    /// следующая запись началась или писать нечего.
    pub(super) fn save_again(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(again) = self.open.get(path).and_then(|open| open.pending_save) else {
            return;
        };
        let writing = cx.views().version::<PendingWrite>(path);
        if writing == Some(again.write_version) {
            return;
        }
        if let Some(open) = self.open.get_mut(path, cx) {
            match writing {
                None if open.editor().is_dirty() => open.write(again.overwrite, cx),
                _ => open.pending_save = None,
            }
        }
    }

    /// Открывает файл: второго чтения читаемого нет. Предпросмотр открытого ставит его на место и
    /// вкладок не меняет, читаемого не ради него - не трогает.
    pub(super) fn read(
        &mut self,
        path: PathBuf,
        at: Option<JumpTarget>,
        how: OpenParams,
        cx: &mut Cx<Self>,
    ) {
        if how.for_preview && self.open.get(&path).is_some() {
            return self.jump(&path, (at, true), JumpCause::NoHistory, cx);
        }
        if how.for_preview
            && self
                .opening
                .get(&path)
                .is_some_and(|it| !it.how.for_preview)
        {
            return;
        }
        let rescued = None;
        if self.open.get(&path).is_some() {
            return self.show(path, Opening { at, how, rescued }, cx);
        }
        // Клавиши - редактору сразу, а не когда файл прочтут.
        if how.show && !how.keep_focus && !how.for_preview {
            cx.focus(EDITOR);
        }
        if let Some(opening) = self.opening.get_mut(&path) {
            (opening.at, opening.how) = (at, how);
            return;
        }
        self.opening
            .insert(path.clone(), Opening { at, how, rescued });
        self.update_opening_layer(cx);
        let (file, wanted, template) = (
            path.clone(),
            self.encodings.get(&path).copied(),
            how.template,
        );
        let read = Query::new(WorkQueue::Reads, move |system| {
            let created = template.map_or(Ok(()), |template| system.create(&file, template));
            let read = created.and_then(|()| system.read(&file, wanted));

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
        self.update_opening_layer(cx);
        let (buffer, stamp) = match answer {
            Answer::Fresh(Ok(read)) => read,
            Answer::Fresh(Err(error)) => return cx.send(StatusMsg::Fail(error)),
            Answer::Cached(_) | Answer::Failed => {
                let failed = Phrase::ReadFailed(&path.display()).to_string();

                return cx.send(StatusMsg::Fail(failed));
            }
        };
        let mut open = OpenText::new(buffer, Some(stamp), opening.how.for_preview);
        open.wraps = self.wraps.remove(&path);
        if let Some(text) = &opening.rescued {
            open.replace(text);
        }
        // Место прошлого закрытия; цель перехода важнее его курсора.
        if let Some(placement) = cx.read::<ClosedFileState>(&path) {
            open.put(placement);
        }
        self.open.insert(path.clone(), open, cx);
        self.add_places(&path, cx);
        self.update_layout(&path, cx);
        self.show(path, opening, cx);
    }

    /// Вкладки прошлого сеанса: окно пустое - раскладка панелей, показанное и доля сеанса, иначе
    /// только порядок; кодировки и перенос - свои. Файлы открываются без истории переходов,
    /// показанный - первым: его чтение не ждёт остальных.
    pub(super) fn resume(&mut self, resume: msg::SavedTabs, cx: &mut Cx<Self>) {
        let msg::SavedTabs {
            tabs,
            right_tabs: sides,
            shown,
            shown_in_other: other,
            share,
            encodings,
            wraps,
        } = resume;
        let all: Vec<PathBuf> = tabs.iter().chain(&sides).cloned().collect();
        let empty = self.open.iter().next().is_none() && self.opening.is_empty();
        let order = match empty {
            true => TabOrder {
                tabs: [tabs, sides],
                shown,
                other,
            },
            false => TabOrder {
                tabs: [all.clone(), Vec::new()],
                ..TabOrder::default()
            },
        };
        if !all.is_empty() {
            if let Some(share) = share.filter(|_| empty) {
                cx.send(LayoutMsg::SetLeftShare(share));
            }
            cx.send(PanesMsg::RestoreOrder(order.clone()));
        }
        self.encodings = encodings;
        self.wraps.extend(wraps);
        let how = OpenParams {
            cause: JumpCause::NoHistory,
            ..OpenParams::default()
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
            open.stop_animations(cx.now);
            open.replace(&text);
            return self.update_layout(&path, cx);
        }
        let how = OpenParams {
            show: true,
            cause: JumpCause::NoHistory,
            ..OpenParams::default()
        };
        self.read(path.clone(), None, how, cx);
        if let Some(opening) = self.opening.get_mut(&path) {
            opening.rescued = Some(text);
        }
    }

    /// Открытый файл - на место в нём и во вкладку.
    fn show(&mut self, path: PathBuf, Opening { at, how, .. }: Opening, cx: &mut Cx<Self>) {
        if let Some(open) = self.open.get_mut(&path, cx) {
            open.temporary &= how.for_preview;
        }
        let OpenParams {
            in_other_pane: aside,
            show,
            keep_focus: stay,
            cause,
            for_preview: peek,
            ..
        } = how;
        // Предпросмотр клавиш не уводит.
        let cause = if peek { JumpCause::NoHistory } else { cause };
        self.jump(&path, (at, peek), cause, cx);
        let settled = self.opening.is_empty();
        cx.send(PanesMsg::PlaceTab {
            path,
            in_other_pane: aside,
            show,
            keep_focus: stay,
            restore_done: settled,
        });
    }

    /// Предпросмотра у файла нет: открытое только ради него закрыто, чтение отменено.
    pub(super) fn close_preview_text(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let opening = self.opening.get(path).is_some_and(|it| it.how.for_preview);
        if !opening && !self.open.get(path).is_some_and(|open| open.temporary) {
            return;
        }
        let area = text_area(path.clone());
        let peeked = |id: &&PlaceId| {
            id.area == area && cx.read::<Place>(id).is_some_and(|place| place.on_top)
        };
        if cx.ids::<Place>().find(peeked).is_none() {
            self.close_discarding(std::slice::from_ref(path), cx);
        }
    }

    /// Файл или папка `old` переехали в `new`. Текст с правками, который уже открыт под новым
    /// путём, не замещается: оба остаются, и об изменении на диске каждого спросит `Disk`.
    pub(super) fn moved(&mut self, old: &Path, new: &Path, cx: &mut Cx<Self>) {
        let moves =
            |(path, _): (&PathBuf, _)| Some((path.clone(), path_after_move(path, old, new)?));
        let kept = |to: &PathBuf| self.open.get(to).is_some_and(|it| unsaved(to, it, cx));
        let moves = self.open.iter().filter_map(moves);
        let moves = moves.filter(|(_, to)| !kept(to));
        for (from, to) in moves.collect::<Vec<_>>() {
            self.remove_places(&from, cx);
            self.add_places(&to, cx);
            if let Some(open) = self.open.rename(&from, to.clone(), cx) {
                open.apply(Command::SetPath(to));
            }
        }
    }

    pub(super) fn close(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        let dirty = |path: &PathBuf| self.open.get(path).is_some_and(|it| unsaved(path, it, cx));
        let (dirty, clean): (Vec<_>, Vec<_>) = paths.into_iter().partition(dirty);
        self.close_discarding(&clean, cx);
        if !dirty.is_empty() {
            cx.send(UnsavedChangesMsg::Close(dirty));
        }
    }

    pub(super) fn close_discarding(&mut self, paths: &[PathBuf], cx: &mut Cx<Self>) {
        for path in paths {
            if self.opening.remove(path).is_some() {
                cx.cancel(opening_slot(path));
            }
            self.remove_places(path, cx);
            let Some(open) = self.open.remove(path, cx) else {
                continue;
            };
            if let Some(wraps) = open.wraps {
                self.wraps.insert(path.clone(), wraps);
            }
            let (path, view_state) = (path.clone(), FileViewState::of(open.editor()));
            let root = self.root.clone().unwrap_or_default();
            cx.emit(TextsEvent::Closed {
                path,
                view_state,
                root,
            });
        }
        self.update_opening_layer(cx);
    }
}
