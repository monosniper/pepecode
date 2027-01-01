//! Файлы текстов: чтение, запись, переезд и закрытие.

use std::path::{Path, PathBuf};

use pepe_core::{Buffer, Command, IndentationLayer, visible_path};
use pepe_lib::{
    files::untitled::{free_untitled_path, is_untitled},
    infra::{
        failure::Failure,
        util::{path_after_move, relative},
    },
};
use pepe_ui::text::{Phrase, UiText, shown};

use super::{
    Opening, Texts, is_unsaved, msg,
    msg::{
        FileIndentation, JumpCause, JumpTarget, Loaded, LoadedFile, OpenParams, RescuedText,
        TextsEvent, TextsMsg,
    },
    open::{OpenText, PendingSave},
    opening_slot,
    places::OpeningLayer,
};
use crate::{
    config::view::FormatSettings,
    disk::{
        msg::{DiskMsg, Overwrite},
        view::PendingWrite,
    },
    exec::{
        Cx,
        view::{EDITOR, Place, PlaceId, Project, WorkRank},
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    files::msg::FilesMsg,
    formatting::msg::FormattingMsg,
    layout::view::FilesPanelWidth,
    panes::{
        msg::{PanesMsg, TabOrder},
        view::{PaneTabs, text_area},
    },
    session::view::ClosedFileState,
    system::FileStamp,
    unsaved_changes::msg::UnsavedChangesMsg,
};

const EDITORCONFIG: RequestSlot = RequestSlot::new("editorconfig");

/// Сообщает, встал ли на место спасённый текст файла `path`: копия, которая не пригодилась, остаётся.
fn report_rescued(path: &Path, is_replaced: bool, cx: &mut Cx<Texts>) {
    match is_replaced {
        true => cx.emit(TextsEvent::Rescued {
            path: path.to_owned(),
        }),
        false => cx.tell_failure(
            UiText::WorkOpening,
            Phrase::RescueNotText(shown(visible_path(path))),
        ),
    }
}

impl Texts {
    /// Ставит слой открытия, пока хоть один файл читается, и убирает его потом.
    pub(super) fn update_opening_layer(&mut self, cx: &mut Cx<Self>) {
        match (
            self.pending_openings.is_empty(),
            self.opening_layer.get(&()).is_some(),
        ) {
            (false, false) => _ = self.opening_layer.insert((), OpeningLayer, cx),
            (true, true) => _ = self.opening_layer.remove(&(), cx),
            _ => {}
        }
    }

    /// Записывает правленый текст, а если его язык форматируется при сохранении, сначала отдаёт
    /// `Formatting`: оно вернёт просьбу сообщением `SaveFormatted`.
    pub(super) fn format_and_save(
        &mut self,
        path: &PathBuf,
        (overwrite, emits_saving): (Overwrite, bool),
        cx: &mut Cx<Self>,
    ) {
        let is_edited = |open_text: &OpenText| open_text.editor().is_dirty();
        let formats = cx
            .read::<FormatSettings>(&())
            .and_then(|settings| settings.of_file(path))
            .is_some_and(|format| format.on_save);
        if !formats || !self.open_texts.get(path).is_some_and(is_edited) {
            return self.save(path, (overwrite, emits_saving), cx);
        }
        if emits_saving {
            cx.emit(TextsEvent::Saving);
        }
        cx.send(FormattingMsg::BeforeSave {
            path: path.clone(),
            overwrite,
        });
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
        if is_untitled(path) {
            return cx.send(DiskMsg::SaveAs(path.clone()));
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

    /// Просит записать текст под новым именем. Картинки и страницы текстом не пишутся.
    pub(super) fn save_as(&mut self, path: PathBuf, cx: &mut Cx<Self>) {
        let Some(open_text) = self.open_texts.get(&path) else {
            return;
        };
        if !open_text.editor().buffer().is_supported() {
            return cx.refuse(UiText::NothingToSaveAs);
        }
        cx.emit(TextsEvent::Saving);
        cx.send(DiskMsg::SaveAs(path));
    }

    /// Открывает вкладку без файла с наименьшим свободным номером; окно сохранения откроется в
    /// директории `folder`.
    pub(super) fn open_untitled(&mut self, folder: Option<PathBuf>, cx: &mut Cx<Self>) {
        let path = free_untitled_path(|path| {
            self.open_texts.get(path).is_some() || self.pending_openings.contains_key(path)
        });
        let params = OpenParams {
            show: true,
            ..OpenParams::default()
        };
        self.read(path.clone(), None, params, cx);
        if let Some(open_text) = self.open_texts.get_mut(&path, cx) {
            open_text.save_folder = folder;
        }
    }

    /// Текст `source` записан в файл `target`: вкладка с её курсором и историей правок становится
    /// этим файлом, а прежняя вкладка этого файла закрывается.
    pub(super) fn saved_as(
        &mut self,
        (source, target): (PathBuf, PathBuf),
        (revision, state): (u64, u64),
        stamp: FileStamp,
        cx: &mut Cx<Self>,
    ) {
        let is_in_history = |open_text: &OpenText| open_text.is_in_history(revision);
        if !self.open_texts.get(&source).is_some_and(is_in_history) {
            return;
        }
        if source != target {
            self.close_discarding(std::slice::from_ref(&target), cx);
            self.remove_places(&source, cx);
            if let Some(open_text) = self.open_texts.rename(&source, target.clone(), cx) {
                open_text.apply(Command::SetPath(target.clone()));
            }
            self.add_places(&target, cx);
        }
        let (views, now) = (cx.views(), cx.now);
        if let Some(open_text) = self.open_texts.get_mut(&target, cx) {
            open_text.apply_disk_state(Command::Saved(state), Some(stamp), now);
            open_text.update_indentation(&target, &views, now);
        }
        self.wrap_rest(&target, cx);
        self.read_editorconfig(cx);
        let root = cx.read::<Project>(&());
        let shown_path = root.map_or(&*target, |root| relative(&target, root));
        let message = Phrase::SavedTo(shown(visible_path(shown_path)));
        cx.tell_done(UiText::SaveAsDots, message);
        let is_panel_shown = |width: &f32| *width != 0.0;
        if cx.read::<FilesPanelWidth>(&()).is_some_and(is_panel_shown) {
            cx.send(FilesMsg::Reveal(target.clone()));
        }
        cx.emit(match source == target {
            true => TextsEvent::Saved { path: target },
            false => TextsEvent::SavedAs {
                old: source,
                new: target,
            },
        });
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
                .pending_openings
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
                    encoding: None,
                },
                cx,
            );
        }
        // Клавиши получает редактор сразу, не дожидаясь чтения файла.
        if params.show && !params.keep_focus && !params.for_preview {
            cx.focus(EDITOR);
        }
        if let Some(pending_opening) = self.pending_openings.get_mut(&path) {
            (pending_opening.target, pending_opening.params) = (target, params);
            return;
        }
        // Кодировка прошлого сеанса годится один раз: потом её могли сменить.
        let encoding = self.encodings.remove(&path);
        self.pending_openings.insert(
            path.clone(),
            Opening {
                target,
                params,
                rescued_text,
                encoding,
            },
        );
        if is_untitled(&path) {
            return self.load_untitled(path, cx);
        }
        self.update_opening_layer(cx);
        self.read_opening(path, cx);
    }

    /// Читает файл, который открывают.
    pub(super) fn read_opening(&mut self, path: PathBuf, cx: &mut Cx<Self>) {
        let opening = self.pending_openings.get(&path);
        let (template, encoding) =
            opening.map_or((None, None), |it| (it.params.template, it.encoding));
        let file_path = path.clone();
        let query = Query::new(WorkQueue::Reads, move |system| {
            let creation = template.map_or(Ok(()), |template| system.create(&file_path, template));
            let load_result = creation.and_then(|()| {
                let (buffer, stamp) = system.read(&file_path, encoding)?;
                let indentation = FileIndentation {
                    editorconfig: system.editorconfig(&file_path),
                    detected_indentation: IndentationLayer::detect(&buffer.snapshot()),
                };

                Ok(LoadedFile {
                    buffer,
                    stamp: Some(stamp),
                    indentation,
                })
            });

            load_result.map_err(|error: std::io::Error| {
                Failure::from(error).of(Phrase::OfFile(shown(visible_path(&file_path))))
            })
        });
        let query = query
            .in_slot(opening_slot(&path))
            .shown(UiText::WorkOpening, WorkRank::Requested);
        cx.query(query, move |answer| {
            let path = path.clone();

            TextsMsg::Loaded { path, answer }
        });
    }

    /// Заводит пустой безымянный текст `path`, который уже числится открываемым.
    fn load_untitled(&mut self, path: PathBuf, cx: &mut Cx<Self>) {
        let file = LoadedFile {
            buffer: Buffer::empty(&path),
            stamp: None,
            indentation: FileIndentation::default(),
        };
        self.handle_load(path, Answer::Fresh(Ok(file)), cx);
    }

    /// Читать больше нечего, а показывать не вышло: порядок вкладок сеанса панелям уже не нужен.
    fn finish_restore(&self, cx: &mut Cx<Self>) {
        if self.pending_openings.is_empty() {
            cx.send(PanesMsg::RestoreDone);
        }
    }

    /// Заводит текст из прочитанного файла. Если файла больше не ждут, прочитанное отбрасывается.
    /// Спасённый после сбоя текст открывается, даже когда сам файл не прочитан.
    pub(super) fn handle_load(&mut self, path: PathBuf, answer: Answer<Loaded>, cx: &mut Cx<Self>) {
        let Some(pending_opening) = self.pending_openings.remove(&path) else {
            return;
        };
        self.update_opening_layer(cx);
        let read_result = match answer {
            Answer::Fresh(loaded_text) => loaded_text,
            Answer::Cached(_) | Answer::Failed => {
                Err(Phrase::ReadFailed(shown(visible_path(&path))).into())
            }
        };
        let file = match read_result {
            Ok(file) => file,
            Err(error) => {
                cx.tell_failure(UiText::WorkOpening, error);
                if pending_opening.rescued_text.is_none() {
                    return self.finish_restore(cx);
                }
                // Файл может быть на месте и не читаться: о нём спросит `Disk`.
                cx.send(DiskMsg::Recheck(path.clone()));

                LoadedFile {
                    buffer: Buffer::empty(&path),
                    stamp: None,
                    indentation: FileIndentation::default(),
                }
            }
        };
        let mut open_text = OpenText::new(file, pending_opening.params.for_preview);
        open_text.update_indentation(&path, &cx.views(), cx.now);
        open_text.wraps = self.wraps.remove(&path);
        if let Some(text) = &pending_opening.rescued_text {
            report_rescued(&path, open_text.restore(text), cx);
        }
        // Сначала восстанавливается место, где файл закрыли; если просили другое, `show` перейдёт к
        // нему.
        if let Some(view_state) = cx.read::<ClosedFileState>(&path) {
            open_text.apply_view_state(view_state);
        }
        self.open_texts.insert(path.clone(), open_text, cx);
        self.add_places(&path, cx);
        self.update_layout(&path, false, cx);
        self.show(path, pending_opening, cx);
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
            self.wrap_rest(&path, cx);
        }
    }

    /// Открывает вкладки прошлого сеанса. В пустом окне восстанавливаются разрезы редактора и
    /// показанные файлы, иначе только порядок вкладок. Файлы читаются в прежней кодировке,
    /// открываются с прежним переносом и не попадают в историю переходов. Показанные читаются
    /// первыми, чтобы не ждать остальных.
    pub(super) fn restore_tabs(&mut self, saved_tabs: msg::SavedTabs, cx: &mut Cx<Self>) {
        let msg::SavedTabs {
            tabs: saved_order,
            encodings,
            wraps,
        } = saved_tabs;
        let all_tabs: Vec<PathBuf> = saved_order.paths().cloned().collect();
        let is_empty = self.open_texts.iter().next().is_none() && self.pending_openings.is_empty();
        let order = match is_empty {
            true => saved_order,
            false => TabOrder {
                panes: vec![PaneTabs {
                    tabs: all_tabs.clone(),
                    ..PaneTabs::default()
                }],
                ..TabOrder::default()
            },
        };
        if !all_tabs.is_empty() {
            cx.send(PanesMsg::RestoreOrder(order.clone()));
        }
        self.encodings = encodings;
        self.wraps.extend(wraps);
        let params = OpenParams {
            cause: JumpCause::NoHistory,
            ..OpenParams::default()
        };
        let shown_in_panes = order
            .panes
            .iter()
            .filter_map(|pane| pane.shown_path.as_ref());
        let shown_in_panes = shown_in_panes.filter(|path| Some(*path) != order.shown_path.as_ref());
        let shown_files = order.shown_path.iter().chain(shown_in_panes);
        let shown_tabs: Vec<PathBuf> = (shown_files.filter(|path| all_tabs.contains(path)))
            .cloned()
            .collect();
        let other_tabs = all_tabs
            .into_iter()
            .filter(|path| !shown_tabs.contains(path));
        // Безымянные открываются сразу, поэтому последними: порядок сеанса нужен, пока открыты не все.
        let (untitled_tabs, file_tabs): (Vec<_>, Vec<_>) =
            (shown_tabs.clone().into_iter().chain(other_tabs)).partition(|path| is_untitled(path));
        for path in file_tabs {
            self.read(path, None, params, cx);
        }
        // Под этим номером успели открыть новую вкладку: её текст остаётся.
        let untitled_tabs: Vec<PathBuf> = (untitled_tabs.into_iter())
            .filter(|path| self.open_texts.get(path).is_none())
            .collect();
        for path in &untitled_tabs {
            let opening = Opening {
                target: None,
                params,
                rescued_text: None,
                encoding: None,
            };
            self.pending_openings.insert(path.clone(), opening);
        }
        for path in untitled_tabs {
            self.load_untitled(path, cx);
        }
    }

    /// Ставит спасённый после сбоя текст: в открытом файле он заменяет текст, а остальной файл
    /// открывается сразу с ним и не попадает в историю переходов.
    ///
    /// Вкладку безымянного открывает сразу, поэтому текст встаёт в неё и тогда, а курсор - на место
    /// из сеанса.
    pub(super) fn restore_rescued(&mut self, path: PathBuf, text: RescuedText, cx: &mut Cx<Self>) {
        let is_open = self.open_texts.get(&path).is_some();
        let params = OpenParams {
            show: true,
            cause: JumpCause::NoHistory,
            ..OpenParams::default()
        };
        if is_untitled(&path) && !is_open {
            let params = OpenParams {
                cause: JumpCause::NoHistory,
                ..OpenParams::default()
            };
            self.read(path.clone(), None, params, cx);
        }
        if let Some(open_text) = self.open_texts.get_mut(&path, cx) {
            open_text.stop_animations(cx.now);
            report_rescued(&path, open_text.restore(&text), cx);
            if is_untitled(&path)
                && let Some(view_state) = cx.read::<ClosedFileState>(&path)
            {
                open_text.apply_view_state(view_state);
            }
            let is_preview = open_text.temporary;
            self.update_layout(&path, false, cx);
            if is_preview {
                // Текст предпросмотра закрылся бы вместе с ним, и правки пропали бы.
                let opening = Opening {
                    target: None,
                    params,
                    rescued_text: None,
                    encoding: None,
                };
                self.show(path, opening, cx);
            }

            return;
        }
        self.read(path.clone(), None, params, cx);
        if let Some(pending_opening) = self.pending_openings.get_mut(&path) {
            pending_opening.rescued_text = Some(text);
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
        let restore_done = self.pending_openings.is_empty();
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
            .pending_openings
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

    /// Файл или директория `old` переехали в `new`: тексты продолжаются под новым путём. Если под ним
    /// уже открыт текст с правками, он не замещается: остаются оба, и об изменении на диске каждого
    /// спросит `Disk`.
    pub(super) fn rename_texts(&mut self, old: &Path, new: &Path, cx: &mut Cx<Self>) {
        self.move_unread(old, new, cx);
        let closed_paths: Vec<PathBuf> = self.wraps.keys().cloned().collect();
        for path in closed_paths {
            if let Some(new_path) = path_after_move(&path, old, new)
                && let Some(wraps) = self.wraps.remove(&path)
            {
                self.wraps.insert(new_path, wraps);
            }
        }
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
            // Под новым путём вид докблоков выбирается заново.
            self.raw_docblocks.remove(&from);
            self.raw_docblocks.remove(&to);
            if let Some(open_text) = self.open_texts.rename(&from, to.clone(), cx) {
                open_text.apply(Command::SetPath(to.clone()));
                has_moved = true;
            }
            self.add_places(&to, cx);
        }
        if has_moved {
            self.read_editorconfig(cx);
        }
    }

    /// Файлы, которые переехали, пока открывались, читаются по новому пути.
    fn move_unread(&mut self, old: &Path, new: &Path, cx: &mut Cx<Self>) {
        let moved_paths: Vec<(PathBuf, PathBuf)> = (self.pending_openings.keys())
            .filter_map(|path| Some((path.clone(), path_after_move(path, old, new)?)))
            .collect();
        for (from, to) in moved_paths {
            cx.cancel(opening_slot(&from));
            let Some(opening) = self.pending_openings.remove(&from) else {
                continue;
            };
            if self.open_texts.get(&to).is_some() {
                self.finish_restore(cx);
                continue;
            }
            if let Some(known_opening) = self.pending_openings.get_mut(&to) {
                let rescued_text = &mut known_opening.rescued_text;
                *rescued_text = rescued_text.take().or(opening.rescued_text);
                continue;
            }
            self.pending_openings.insert(to.clone(), opening);
            self.read_opening(to, cx);
        }
        self.update_opening_layer(cx);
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
            if self.pending_openings.remove(path).is_some() {
                cx.cancel(opening_slot(path));
                self.finish_restore(cx);
            }
            self.remove_places(path, cx);
            let Some(open_text) = self.open_texts.remove(path, cx) else {
                continue;
            };
            // Номер безымянного текста достанется другому.
            if let Some(wraps) = open_text.wraps.filter(|_| !is_untitled(path)) {
                self.wraps.insert(path.clone(), wraps);
            }
            let (path, view_state) = (path.clone(), open_text.view_state());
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
