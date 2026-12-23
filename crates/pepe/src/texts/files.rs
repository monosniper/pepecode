//! Файлы текстов: чтение, запись, переезд и закрытие.

use std::path::{Path, PathBuf};

use pepe_core::{Command, IndentationLayer};
use pepe_lib::{infra::util::path_after_move, session::file_view_states::FileViewState};
use pepe_ui::text::Phrase;

use super::{
    Opening, Texts, is_unsaved, msg,
    msg::{
        FileIndentation, JumpCause, JumpTarget, Loaded, LoadedFile, OpenParams, TextsEvent,
        TextsMsg,
    },
    open::{OpenText, PendingSave},
    opening_slot,
    places::OpeningLayer,
};
use crate::{
    disk::{msg::Overwrite, view::PendingWrite},
    exec::{
        Cx,
        view::{EDITOR, Place, PlaceId, WorkIndicator},
        work::{Answer, Query, RequestSlot, WorkQueue},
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

const EDITORCONFIG: RequestSlot = RequestSlot::new("editorconfig");

impl Texts {
    /// Ставит слой открытия, пока хоть один файл читается, и убирает его потом.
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

    /// Записывает текст, если он правлен. Если файл уже пишется, запоминает просьбу, чтобы записать
    /// его ещё раз; `emits_saving` - сообщить остальным, что текст записывают.
    pub(super) fn save(
        &mut self,
        path: &PathBuf,
        (overwrite, emits_saving): (Overwrite, bool),
        cx: &mut Cx<Self>,
    ) {
        let writing_version = cx.views().version::<PendingWrite>(path);
        let Some(open_text) = self.open_texts.get_mut(path, cx) else {
            return;
        };
        if emits_saving {
            cx.emit(TextsEvent::Saving);
        }
        open_text.pending_save = writing_version.map(|writing_version| PendingSave {
            overwrite: (open_text.pending_save)
                .map_or(overwrite, |pending| pending.overwrite.or(overwrite)),
            write_version: writing_version,
        });
        if writing_version.is_none() && open_text.editor().is_dirty() {
            open_text.write(overwrite, cx);
        }
    }

    /// Записывает файл ещё раз, если об этом просили, пока он писался. Просьба забывается, когда
    /// началась следующая запись или писать нечего.
    pub(super) fn save_again(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(pending_save) = self
            .open_texts
            .get(path)
            .and_then(|open_text| open_text.pending_save)
        else {
            return;
        };
        let writing_version = cx.views().version::<PendingWrite>(path);
        if writing_version == Some(pending_save.write_version) {
            return;
        }
        if let Some(open_text) = self.open_texts.get_mut(path, cx) {
            match writing_version {
                None if open_text.editor().is_dirty() => {
                    open_text.write(pending_save.overwrite, cx)
                }
                _ => open_text.pending_save = None,
            }
        }
    }

    /// Открывает файл; файл, который уже читается, второй раз не читает. Предпросмотр открытого
    /// файла только показывает место в нём, а вкладок не меняет. Если файл читается не ради
    /// предпросмотра, просьба предпросмотра ничего не меняет.
    pub(super) fn read(
        &mut self,
        path: PathBuf,
        target: Option<JumpTarget>,
        params: OpenParams,
        cx: &mut Cx<Self>,
    ) {
        if params.for_preview && self.open_texts.get(&path).is_some() {
            return self.jump(&path, (target, true), JumpCause::NoHistory, cx);
        }
        if params.for_preview
            && self
                .opening
                .get(&path)
                .is_some_and(|it| !it.params.for_preview)
        {
            return;
        }
        let rescued_text = None;
        if self.open_texts.get(&path).is_some() {
            return self.show(
                path,
                Opening {
                    target,
                    params,
                    rescued_text,
                },
                cx,
            );
        }
        // Клавиши получает редактор сразу, не дожидаясь чтения файла.
        if params.show && !params.keep_focus && !params.for_preview {
            cx.focus(EDITOR);
        }
        if let Some(opening) = self.opening.get_mut(&path) {
            (opening.target, opening.params) = (target, params);
            return;
        }
        self.opening.insert(
            path.clone(),
            Opening {
                target,
                params,
                rescued_text,
            },
        );
        self.update_opening_layer(cx);
        let (file_path, encoding, template) = (
            path.clone(),
            self.encodings.get(&path).copied(),
            params.template,
        );
        let query = Query::new(WorkQueue::Reads, move |system| {
            let creation = template.map_or(Ok(()), |template| system.create(&file_path, template));
            let loaded = creation.and_then(|()| {
                let (buffer, stamp) = system.read(&file_path, encoding)?;
                let indentation = FileIndentation {
                    editorconfig: system.editorconfig(&file_path),
                    detected: IndentationLayer::detect(&buffer.snapshot()),
                };

                Ok(LoadedFile {
                    buffer,
                    stamp,
                    indentation,
                })
            });

            loaded.map_err(|error: std::io::Error| format!("{}: {error}", file_path.display()))
        });
        let query = query
            .in_slot(opening_slot(&path))
            .indicator(WorkIndicator::Opening);
        cx.query(query, move |answer| {
            let path = path.clone();

            TextsMsg::Loaded { path, answer }
        });
    }

    /// Заводит текст из прочитанного файла. Если файла больше не ждут, прочитанное отбрасывается.
    pub(super) fn loaded(&mut self, path: PathBuf, answer: Answer<Loaded>, cx: &mut Cx<Self>) {
        let Some(opening) = self.opening.remove(&path) else {
            return;
        };
        self.update_opening_layer(cx);
        let file = match answer {
            Answer::Fresh(Ok(loaded)) => loaded,
            Answer::Fresh(Err(error)) => return cx.send(StatusMsg::Fail(error)),
            Answer::Cached(_) | Answer::Failed => {
                let message = Phrase::ReadFailed(&path.display()).to_string();

                return cx.send(StatusMsg::Fail(message));
            }
        };
        let mut open_text = OpenText::new(file, opening.params.for_preview);
        open_text.update_indentation(&path, &cx.views(), cx.now);
        open_text.wraps = self.wraps.remove(&path);
        if let Some(text) = &opening.rescued_text {
            open_text.replace(text);
        }
        // Сначала восстанавливается место, где файл закрыли; если просили другое, `show` перейдёт к
        // нему.
        if let Some(view_state) = cx.read::<ClosedFileState>(&path) {
            open_text.apply_view_state(view_state);
        }
        self.open_texts.insert(path.clone(), open_text, cx);
        self.add_places(&path, cx);
        self.update_layout(&path, cx);
        self.show(path, opening, cx);
    }

    /// Читает `.editorconfig` всех открытых файлов заново.
    pub(super) fn read_editorconfig(&mut self, cx: &mut Cx<Self>) {
        let paths: Vec<PathBuf> = self.open_texts.ids();
        if paths.is_empty() {
            return;
        }
        let query = Query::new(WorkQueue::Reads, move |system| {
            let layers = (paths.iter()).map(|path| (path.clone(), system.editorconfig(path)));

            layers.collect()
        });
        cx.query(query.in_slot(EDITORCONFIG), TextsMsg::EditorconfigRead);
    }

    pub(super) fn editorconfig_read(
        &mut self,
        answer: Answer<Vec<(PathBuf, IndentationLayer)>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Fresh(layers) | Answer::Cached(layers)) = answer else {
            return;
        };
        for (path, layer) in layers {
            let views = cx.views();
            let now = cx.now;
            if let Some(open_text) = self.open_texts.get_mut(&path, cx) {
                open_text.set_editorconfig(layer);
                open_text.update_indentation(&path, &views, now);
            }
        }
    }

    /// Открывает вкладки прошлого сеанса. В пустом окне восстанавливаются раскладка панелей,
    /// показанные файлы и доля панелей, иначе только порядок вкладок. Файлы читаются в прежней
    /// кодировке, открываются с прежним переносом и не попадают в историю переходов. Показанные
    /// читаются первыми, чтобы не ждать остальных.
    pub(super) fn restore_tabs(&mut self, saved_tabs: msg::SavedTabs, cx: &mut Cx<Self>) {
        let msg::SavedTabs {
            tabs,
            right_tabs,
            shown,
            shown_in_other,
            share,
            encodings,
            wraps,
        } = saved_tabs;
        let all_tabs: Vec<PathBuf> = tabs.iter().chain(&right_tabs).cloned().collect();
        let is_empty = self.open_texts.iter().next().is_none() && self.opening.is_empty();
        let order = match is_empty {
            true => TabOrder {
                tabs: [tabs, right_tabs],
                shown,
                other: shown_in_other,
            },
            false => TabOrder {
                tabs: [all_tabs.clone(), Vec::new()],
                ..TabOrder::default()
            },
        };
        if !all_tabs.is_empty() {
            if let Some(share) = share.filter(|_| is_empty) {
                cx.send(LayoutMsg::SetLeftShare(share));
            }
            cx.send(PanesMsg::RestoreOrder(order.clone()));
        }
        self.encodings = encodings;
        self.wraps.extend(wraps);
        let params = OpenParams {
            cause: JumpCause::NoHistory,
            ..OpenParams::default()
        };
        let shown_files = [&order.shown, &order.other].into_iter().flatten();
        let shown_tabs: Vec<PathBuf> = (shown_files.filter(|path| all_tabs.contains(path)))
            .cloned()
            .collect();
        let other_tabs = all_tabs
            .into_iter()
            .filter(|path| !shown_tabs.contains(path));
        for path in shown_tabs.clone().into_iter().chain(other_tabs) {
            self.read(path, None, params, cx);
        }
    }

    /// Ставит спасённый после сбоя текст: в открытом файле он заменяет текст, а остальной файл
    /// открывается сразу с ним и не попадает в историю переходов.
    pub(super) fn rescued(&mut self, path: PathBuf, text: String, cx: &mut Cx<Self>) {
        if let Some(open_text) = self.open_texts.get_mut(&path, cx) {
            open_text.stop_animations(cx.now);
            open_text.replace(&text);
            return self.update_layout(&path, cx);
        }
        let params = OpenParams {
            show: true,
            cause: JumpCause::NoHistory,
            ..OpenParams::default()
        };
        self.read(path.clone(), None, params, cx);
        if let Some(opening) = self.opening.get_mut(&path) {
            opening.rescued_text = Some(text);
        }
    }

    /// Показывает открытый файл: ставит курсор на просимое место и вкладку в панель.
    fn show(&mut self, path: PathBuf, Opening { target, params, .. }: Opening, cx: &mut Cx<Self>) {
        if let Some(open_text) = self.open_texts.get_mut(&path, cx) {
            open_text.temporary &= params.for_preview;
        }
        let OpenParams {
            in_other_pane,
            show,
            keep_focus,
            cause,
            for_preview,
            ..
        } = params;
        // Предпросмотр не считается уходом с прежнего места.
        let cause = if for_preview {
            JumpCause::NoHistory
        } else {
            cause
        };
        self.jump(&path, (target, for_preview), cause, cx);
        let restore_done = self.opening.is_empty();
        cx.send(PanesMsg::PlaceTab {
            path,
            in_other_pane,
            show,
            keep_focus,
            restore_done,
        });
    }

    /// Закрывает текст, открытый только ради предпросмотра, или отменяет его чтение, если
    /// предпросмотра этого файла больше нет.
    pub(super) fn close_preview_text(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let is_opening = self
            .opening
            .get(path)
            .is_some_and(|it| it.params.for_preview);
        if !is_opening
            && !self
                .open_texts
                .get(path)
                .is_some_and(|open_text| open_text.temporary)
        {
            return;
        }
        let area = text_area(path.clone());
        let is_preview = |id: &&PlaceId| {
            id.area == area && cx.read::<Place>(id).is_some_and(|place| place.on_top)
        };
        if cx.ids::<Place>().find(is_preview).is_none() {
            self.close_discarding(std::slice::from_ref(path), cx);
        }
    }

    /// Файл или папка `old` переехали в `new`: тексты продолжаются под новым путём. Если под ним
    /// уже открыт текст с правками, он не замещается: остаются оба, и об изменении на диске каждого
    /// спросит `Disk`.
    pub(super) fn moved(&mut self, old: &Path, new: &Path, cx: &mut Cx<Self>) {
        let new_path =
            |(path, _): (&PathBuf, _)| Some((path.clone(), path_after_move(path, old, new)?));
        let is_kept = |to: &PathBuf| {
            self.open_texts
                .get(to)
                .is_some_and(|it| is_unsaved(to, it, cx))
        };
        let moves = self.open_texts.iter().filter_map(new_path);
        let moves = moves.filter(|(_, to)| !is_kept(to));
        let mut has_moved = false;
        for (from, to) in moves.collect::<Vec<_>>() {
            self.remove_places(&from, cx);
            self.add_places(&to, cx);
            if let Some(open_text) = self.open_texts.rename(&from, to.clone(), cx) {
                open_text.apply(Command::SetPath(to));
                has_moved = true;
            }
        }
        if has_moved {
            self.read_editorconfig(cx);
        }
    }

    pub(super) fn close(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        let is_dirty = |path: &PathBuf| {
            self.open_texts
                .get(path)
                .is_some_and(|it| is_unsaved(path, it, cx))
        };
        let (dirty_paths, clean_paths): (Vec<_>, Vec<_>) = paths.into_iter().partition(is_dirty);
        self.close_discarding(&clean_paths, cx);
        if !dirty_paths.is_empty() {
            cx.send(UnsavedChangesMsg::Close(dirty_paths));
        }
    }

    pub(super) fn close_discarding(&mut self, paths: &[PathBuf], cx: &mut Cx<Self>) {
        for path in paths {
            if self.opening.remove(path).is_some() {
                cx.cancel(opening_slot(path));
            }
            self.remove_places(path, cx);
            let Some(open_text) = self.open_texts.remove(path, cx) else {
                continue;
            };
            if let Some(wraps) = open_text.wraps {
                self.wraps.insert(path.clone(), wraps);
            }
            let (path, view_state) = (path.clone(), FileViewState::of(open_text.editor()));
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
