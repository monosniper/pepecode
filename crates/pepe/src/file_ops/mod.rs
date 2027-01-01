//! Действия с файлами: создание, переименование, перенос, копирование, корзина и отмена. Вопросы
//! пользователю задаются до работы с диском, а после неё о перемене узнают тексты
//! (`FileOpsEvent::Moved`) и дерево.

mod field;
pub mod msg;
mod name_field;
pub mod view;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_lib::{
    files::{
        file_moves::{CollisionPolicy, Transfer, check, plan},
        file_ops::{
            act, create_folder, rename_path, transfer_paths, transferred_what, trash, trashed_what,
            valid_name,
        },
        file_undo::{FileOpResult, FileUndoHistory, UndoOutcome, UndoRecord, UndoStep, run},
    },
    infra::{failure::Failure, util::name},
};
use pepe_ui::{
    keys::Mods,
    text::{Phrase, UiText, shown, t},
};

use crate::{
    exec::{
        Component, ComponentId, ComputeView, Cx, Reply, TrackedMap, TrackingReader, ViewReader,
        ViewTypeId,
        input::{Button, HitInfo, Input, KeyAction, PointerCapture},
        view::{Area, AreaId, AreaKey, HeldModifiers, Place, PlaceId, Point, WorkRank},
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    files::msg::FilesMsg,
    popup::{
        Popup,
        msg::{CheckLabel, DialogWidth, PopupAnswer, PopupQuestion, PopupRequest, QuestionOption},
    },
    system::ClipboardRead,
    texts::{
        msg::{OpenParams, TextsMsg},
        view::Text,
    },
    vcs::view::is_in_request,
    widget::field::{Field, FieldOutcome},
};
use msg::{FileOpsEvent, FileOpsMsg, NameFieldNumber};
use name_field::NameFieldState;
use view::{FileClipboard, FileClipboardView, NAME, NameField};

/// Файлы, скопированные или вырезанные в дереве, до вставки.
struct FileClipboardState(FileClipboardView);

#[derive(Default)]
pub struct FileOps {
    name_field: TrackedMap<NameFieldState>,
    clipboard: TrackedMap<FileClipboardState>,
    history: FileUndoHistory,
    /// Отмена или повтор, которые сейчас идут на диске. Если работа запаникует, она ничего не
    /// сделала, и запись вернётся в историю.
    undo_in_progress: Option<UndoRecord>,
    /// Переносы, которые ждут ответа о занятых местах, и поле имени, которое их просило.
    pending_transfers: BTreeMap<u64, (Option<NameFieldNumber>, Transfer)>,
    /// Последний выданный номер: их получают поля имени и переносы.
    last_number: u64,
}

views_from_state! { FileOps {
    name_field: NameFieldState[id: ()] => {
        NameField(id),
        Area(AreaKey { component: ComponentId::FileOps, area: AreaId::NameField }),
        Place(PlaceId { area: NAME, parent: NAME }),
    }
    clipboard: FileClipboardState[id: ()] => { FileClipboard(id) }
} }

impl ComputeView<FileClipboard> for FileClipboardState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> FileClipboardView {
        self.0.clone()
    }
}

/// Ответы на вопрос о занятом месте; если не выбран ни один, отменяется весь перенос.
const COLLISION_OPTIONS: [CollisionPolicy; 3] = [
    CollisionPolicy::Replace,
    CollisionPolicy::Skip,
    CollisionPolicy::Copy,
];

/// Место кнопки "В корзину" в вопросе `trash_question`.
const TRASH_OPTION: usize = 1;

/// Вопрос, убрать ли пути в корзину; у каждого - директория ли это.
fn trash_question(paths: &[(PathBuf, bool)]) -> PopupQuestion {
    let (text, title_name) = match paths {
        [(path, true)] => (UiText::TrashGoesWithContents, name(path)),
        [(path, false)] => (UiText::TrashGoes, name(path)),
        _ => {
            let names: Vec<String> = paths.iter().map(|(path, _)| name(path)).collect();

            (UiText::TrashAllGo, names.join(", "))
        }
    };
    let options = [UiText::Cancel, UiText::ToTrash];

    PopupQuestion {
        title: t(UiText::TrashQuestion).into(),
        name: title_name,
        text: t(text).into(),
        options: options.map(|label| QuestionOption::new(t(label))).into(),
        primary: TRASH_OPTION,
        cancel: Some(0),
        ..PopupQuestion::default()
    }
}

/// Вопрос о первом занятом месте переноса; флажок распространяет ответ на все остальные.
fn collision_question(transfer: &Transfer) -> PopupQuestion {
    let job = transfer
        .first_collision()
        .and_then(|index| transfer.jobs.get(index));
    let unresolved_count = transfer.unresolved_count();
    let text = match transfer.copy {
        true => UiText::TakenWhereCopied,
        false => UiText::TakenWhereMoved,
    };
    let for_all = (unresolved_count > 1).then(|| {
        let label = Phrase::ForAllTaken(unresolved_count).to_string();

        (CheckLabel::Text(label), false)
    });

    PopupQuestion {
        title: t(UiText::NameTaken).into(),
        name: job.map_or_else(String::new, |job| name(&job.to)),
        text: t(text).into(),
        checks: for_all.into_iter().collect(),
        options: vec![
            QuestionOption::danger(t(UiText::Replace)),
            QuestionOption::new(t(UiText::Skip)),
            QuestionOption::new(t(UiText::KeepBoth)),
        ],
        primary: 2,
        cancel: Some(COLLISION_OPTIONS.len()),
        warning: true,
        size: DialogWidth::Wide,
        ..PopupQuestion::default()
    }
}

/// Есть ли под путём `path` открытый файл с несохранёнными правками.
fn has_unsaved_edits(path: &Path, cx: &Cx<FileOps>) -> bool {
    let is_dirty = |file: &&PathBuf| cx.read::<Text>(file).is_some_and(|text| text.is_dirty);

    cx.ids::<Text>()
        .filter(|file| file.starts_with(path))
        .any(|file| is_dirty(&file))
}

/// Сообщает, что действие отменено: под `path` есть несохранённые правки.
fn refuse_unsaved(path: &Path, cx: &mut Cx<FileOps>) {
    let message = Phrase::UnsavedIn(shown(name(path)));
    cx.tell(UiText::WorkMoving, message);
}

/// Работа с диском: её не отменяют ни повтор, ни сброс компонента, и окно ждёт её конца.
fn disk_job<V: Send + 'static>(
    name: &'static str,
    job: impl FnOnce(&dyn crate::system::System) -> V + Send + 'static,
) -> Query<V> {
    Query::new(WorkQueue::FileOps, job)
        .in_slot(RequestSlot::new(name))
        .must_finish()
}

/// Просят ли изменить файлы запроса на слияние: копию просмотра только читают.
fn changes_request(msg: &FileOpsMsg, views: &ViewReader) -> bool {
    let is_inside = |path: &PathBuf| is_in_request(path, views);
    match msg {
        FileOpsMsg::CreateFolder { base } => is_inside(base),
        FileOpsMsg::Rename { path, .. } => is_inside(path),
        FileOpsMsg::Trash(paths) => paths.iter().any(|(path, _)| is_inside(path)),
        FileOpsMsg::Transfer { paths, dir, copy } => {
            is_inside(dir) || !copy && paths.iter().any(is_inside)
        }
        FileOpsMsg::Paste { dir } => is_inside(dir),
        FileOpsMsg::Clip { .. }
        | FileOpsMsg::Undo
        | FileOpsMsg::Redo
        | FileOpsMsg::TransferPlan { .. }
        | FileOpsMsg::Done { .. }
        | FileOpsMsg::Undone { .. }
        | FileOpsMsg::TrashAnswered { .. }
        | FileOpsMsg::CollisionAnswered { .. }
        | FileOpsMsg::Pasted(..) => false,
    }
}

impl FileOps {
    /// Спрашивает, убрать ли `paths` в корзину. Путь внутри другого уходит вместе с ним.
    fn ask_trash(&mut self, mut paths: Vec<(PathBuf, bool)>, cx: &mut Cx<Self>) {
        let all_paths: BTreeSet<PathBuf> = paths.iter().map(|(path, _)| path.clone()).collect();
        let is_inside_another =
            |path: &Path| (path.ancestors().skip(1)).any(|folder| all_paths.contains(folder));
        paths.retain(|(path, _)| !is_inside_another(path));
        let Some((first_path, _)) = paths.first() else {
            return;
        };
        if let Some((path, _)) = paths.iter().find(|(path, _)| has_unsaved_edits(path, cx)) {
            return refuse_unsaved(path, cx);
        }
        let slot = RequestSlot::for_file("trash", first_path);
        let question = trash_question(&paths);
        let paths: Vec<PathBuf> = paths.into_iter().map(|(path, _)| path).collect();
        cx.ask::<Popup>(PopupRequest::Question(question), slot, move |answer| {
            let paths = paths.clone();

            FileOpsMsg::TrashAnswered { paths, answer }
        });
    }

    fn transfer(&mut self, paths: &[PathBuf], dir: &Path, copy: bool, cx: &mut Cx<Self>) {
        match plan(paths, dir, copy) {
            Err(refusal) => cx.tell(UiText::WorkMoving, refusal),
            Ok(jobs) if jobs.is_empty() => {}
            Ok(jobs) => {
                let query = disk_job("places", move |_| {
                    let jobs = check(jobs);

                    Ok(Transfer { copy, jobs })
                });
                let name = None;
                cx.query(query, move |answer| FileOpsMsg::TransferPlan {
                    name,
                    answer,
                });
            }
        }
    }

    fn fill_clipboard(&mut self, paths: Vec<PathBuf>, is_cut: bool, cx: &mut Cx<Self>) {
        if paths.is_empty() {
            return;
        }
        let message = Phrase::Clipped {
            is_cut,
            count: paths.len(),
            paste: shown(cx.style().keys.get(KeyAction::EditPaste)),
        };
        cx.tell(UiText::WorkMoving, message);
        self.clipboard.insert(
            (),
            FileClipboardState(FileClipboardView { paths, is_cut }),
            cx,
        );
    }

    /// Кладёт в директорию `dir` копию скопированного или переносит вырезанное. Оно забывается,
    /// когда перенос удался.
    fn paste(&mut self, dir: &Path, cx: &mut Cx<Self>) {
        let Some(FileClipboardState(FileClipboardView { paths, is_cut })) = self.clipboard.get(&())
        else {
            let keys = &cx.style().keys;
            let message = Phrase::NothingToPaste {
                copy: shown(keys.get(KeyAction::EditCopy)),
                cut_shortcut: shown(keys.get(KeyAction::EditCut)),
            };
            return cx.tell(UiText::WorkMoving, message);
        };
        let (paths, is_cut) = (paths.clone(), *is_cut);
        self.transfer(&paths, dir, !is_cut, cx);
    }

    /// Забывает перенесённые пути вырезанного: на прежнем месте их больше нет.
    fn forget_moved(&mut self, pairs: &[(PathBuf, PathBuf)], cx: &mut Cx<Self>) {
        let Some(FileClipboardState(FileClipboardView {
            paths,
            is_cut: true,
        })) = self.clipboard.get(&())
        else {
            return;
        };
        let is_moved = |path: &PathBuf| pairs.iter().any(|(old, _)| old == path);
        let kept_paths: Vec<PathBuf> = (paths.iter())
            .filter(|path| !is_moved(path))
            .cloned()
            .collect();
        if kept_paths.len() == paths.len() {
            return;
        }
        if kept_paths.is_empty() {
            self.clipboard.remove(&(), cx);
        } else if let Some(FileClipboardState(clipboard)) = self.clipboard.get_mut(&(), cx) {
            clipboard.paths = kept_paths;
        }
    }

    /// Продолжает перенос, когда места проверены или о занятом ответили: спрашивает о следующем
    /// занятом месте, а если таких нет - переносит. Открытый файл с правками не замещается: в
    /// корзину попал бы файл без них.
    fn continue_transfer(
        &mut self,
        name: Option<NameFieldNumber>,
        transfer: Transfer,
        cx: &mut Cx<Self>,
    ) {
        if transfer.first_collision().is_some() {
            let (question, number) = (collision_question(&transfer), self.next_number());
            let slot = RequestSlot::for_file("taken", Path::new(&number.to_string()));
            self.pending_transfers.insert(number, (name, transfer));
            return cx.ask::<Popup>(PopupRequest::Question(question), slot, move |answer| {
                FileOpsMsg::CollisionAnswered { number, answer }
            });
        }
        let replacing_jobs = transfer
            .jobs
            .iter()
            .filter(|job| job.policy == CollisionPolicy::Replace);
        if let Some(job) = replacing_jobs
            .into_iter()
            .find(|job| has_unsaved_edits(&job.to, cx))
        {
            return refuse_unsaved(&job.to, cx);
        }
        let label = match transfer.copy {
            true => UiText::WorkCopying,
            false => UiText::WorkMoving,
        };
        let job = disk_job("transfer", move |system| {
            Ok(transfer_paths(transfer, system))
        });
        cx.query(job.shown(label, WorkRank::Requested), move |answer| {
            FileOpsMsg::Done { name, answer }
        });
    }

    fn apply_collision_answer(
        &mut self,
        number: u64,
        answer: Reply<PopupAnswer>,
        cx: &mut Cx<Self>,
    ) {
        let Some((name, mut transfer)) = self.pending_transfers.remove(&number) else {
            return;
        };
        let Reply::Answered(PopupAnswer::Button { option, checks }) = answer else {
            return;
        };
        if let Some(&policy) = COLLISION_OPTIONS.get(option) {
            transfer.answer(policy, checks.first() == Some(&true));
            self.continue_transfer(name, transfer, cx);
        }
    }

    fn undo(&mut self, is_undo: bool, cx: &mut Cx<Self>) {
        if self.history.busy {
            return cx.refuse(UiText::UndoBusy);
        }
        let stack = match is_undo {
            true => &mut self.history.undo,
            false => &mut self.history.redo,
        };
        let Some(record) = stack.last() else {
            let message = match is_undo {
                true => UiText::NothingToUndo,
                false => UiText::NothingToRedo,
            };
            return cx.tell(UiText::WorkMoving, message);
        };
        let unsaved_path = record.steps.iter().find_map(|step| match step {
            UndoStep::Trash { path, .. } if has_unsaved_edits(path, cx) => Some(path),
            _ => None,
        });
        if let Some(path) = unsaved_path {
            return refuse_unsaved(path, cx);
        }
        let record = record.clone();
        let started_record = record.clone();
        let job = disk_job("undo", move |system| {
            FileOpResult::Undone(run(record, is_undo, system))
        });
        cx.query(job, move |answer| FileOpsMsg::Undone { is_undo, answer });
        // Паника раньше этого места отбросила бы работу, и запись остаётся в истории.
        stack.pop();
        self.undo_in_progress = Some(started_record);
        self.history.busy = true;
    }

    /// Отмена или повтор кончились. Дерево и тексты узнают о каждом сделанном шаге; обратные шаги
    /// попадают в другую историю, а несделанные остаются в прежней.
    fn finish_undo(&mut self, is_undo: bool, answer: Answer<FileOpResult>, cx: &mut Cx<Self>) {
        let record = self.undo_in_progress.take();
        self.history.busy = false;
        let outcome = match answer {
            Answer::Fresh(FileOpResult::Undone(outcome)) => outcome,
            _ => {
                let Some(UndoRecord {
                    operation_name,
                    steps,
                }) = record
                else {
                    return;
                };

                UndoOutcome {
                    operation_name,
                    is_undo,
                    effects: Vec::new(),
                    inverse_steps: Vec::new(),
                    remaining_steps: steps,
                    error: Some(UiText::InternalError.into()),
                }
            }
        };
        let operation_name = outcome.operation_name;
        let history = &mut self.history;
        let (source, opposite) = match is_undo {
            true => (&mut history.undo, &mut history.redo),
            false => (&mut history.redo, &mut history.undo),
        };
        for (stack, steps) in [
            (source, outcome.remaining_steps),
            (opposite, outcome.inverse_steps),
        ] {
            if !steps.is_empty() {
                let operation_name = operation_name.clone();
                stack.push(UndoRecord {
                    operation_name,
                    steps,
                });
            }
        }
        for effect in outcome.effects {
            self.apply_result(None, effect, false, cx);
        }
        let operation = operation_name.into();
        match outcome.error {
            Some(reason) => {
                let text = Phrase::NotDone { is_undo, operation };
                cx.tell_failure(UiText::WorkMoving, reason.of(text));
            }
            None => cx.tell(UiText::WorkMoving, Phrase::Done { is_undo, operation }),
        }
    }

    fn finish_job(
        &mut self,
        name: Option<NameFieldNumber>,
        answer: Answer<Result<FileOpResult, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        match answer {
            Answer::Fresh(Ok(result)) => self.apply_result(name, result, true, cx),
            Answer::Fresh(Err(error)) => self.show_refusal(name, error, cx),
            _ => self.show_refusal(name, UiText::InternalError.into(), cx),
        }
    }

    /// Действие на диске сделано: добавляет запись в историю отмены и сообщает о перемене текстам и
    /// дереву. С `opens_created` созданный файл открывается: его только что попросили создать.
    fn apply_result(
        &mut self,
        name: Option<NameFieldNumber>,
        result: FileOpResult,
        opens_created: bool,
        cx: &mut Cx<Self>,
    ) {
        match result {
            FileOpResult::Created(path, is_dir, undo) => {
                log!("создан {}", path.display());
                self.history.record(act(UiText::ActCreating, &path), undo);
                self.close_name(name, cx);
                let (changed_paths, paths_to_select) = (vec![path.clone()], vec![path.clone()]);
                cx.send(FilesMsg::Done {
                    changed_paths,
                    paths_to_select,
                });
                if !is_dir && opens_created {
                    let (at, show) = (None, true);
                    let params = OpenParams {
                        show,
                        ..OpenParams::default()
                    };
                    cx.send(TextsMsg::Open { path, at, params });
                }
            }
            FileOpResult::Transferred {
                copy,
                pairs,
                errors,
                undo,
            } => {
                self.history.record(transferred_what(copy, &pairs), undo);
                if !copy {
                    self.forget_moved(&pairs, cx);
                }
                let mut changed_paths = Vec::new();
                for (old, new) in &pairs {
                    if copy {
                        log!("скопирован {} в {}", old.display(), new.display());
                    } else {
                        log!("перенесён {} в {}", old.display(), new.display());
                        let (old, new) = (old.clone(), new.clone());
                        changed_paths.push(old.clone());
                        cx.emit(FileOpsEvent::Moved { old, new });
                    }
                    changed_paths.push(new.clone());
                }
                let paths_to_select = pairs.into_iter().map(|(_, new)| new).collect();
                cx.send(FilesMsg::Done {
                    changed_paths,
                    paths_to_select,
                });
                match errors.is_empty() {
                    true => self.close_name(name, cx),
                    false => self.show_refusal(name, Failure::several(&errors), cx),
                }
            }
            FileOpResult::Trashed {
                paths,
                errors,
                undo,
                notice,
            } => {
                for path in &paths {
                    log!("убран в корзину {}", path.display());
                }
                match (errors.is_empty(), notice) {
                    (true, None) => {}
                    (true, Some(notice)) => cx.tell(UiText::ToTrash, notice),
                    (false, None) => cx.tell_failure(UiText::ToTrash, Failure::several(&errors)),
                    // Что из удалённого не вернуть, важно и тогда, когда удалилось не всё.
                    (false, Some(notice)) => {
                        cx.tell_failure(UiText::ToTrash, Failure::several(&errors).of(notice));
                    }
                }
                self.history.record(trashed_what(&paths), undo);
                // Текст, в котором тем временем появились правки, не закрывается: больше их нигде
                // нет.
                let unedited_files = cx.ids::<Text>().filter(|file| {
                    paths.iter().any(|path| file.starts_with(path))
                        && cx.read::<Text>(file).is_some_and(|it| !it.is_dirty)
                });
                let closed_files: Vec<PathBuf> = unedited_files.cloned().collect();
                if !closed_files.is_empty() {
                    cx.send(TextsMsg::Close {
                        paths: closed_files,
                    });
                }
                let (changed_paths, paths_to_select) = (paths, Vec::new());
                cx.send(FilesMsg::Done {
                    changed_paths,
                    paths_to_select,
                });
            }
            FileOpResult::Undone(_) => {}
        }
    }
}

impl Component for FileOps {
    const ID: ComponentId = ComponentId::FileOps;
    const WATCHES: &'static [ViewTypeId] = &[];
    type Msg = FileOpsMsg;
    type Event = FileOpsEvent;

    fn handle(&mut self, msg: FileOpsMsg, cx: &mut Cx<Self>) {
        if changes_request(&msg, &cx.views()) {
            return cx.refuse(UiText::RequestReadOnly);
        }
        match msg {
            FileOpsMsg::CreateFolder { base } => {
                let field = NameFieldState::create_folder(self.next_number(), base);
                self.name_field.insert((), field, cx);
            }
            FileOpsMsg::Rename { path, is_dir } => {
                let field = NameFieldState::rename(self.next_number(), path, is_dir);
                self.name_field.insert((), field, cx);
            }
            FileOpsMsg::Trash(paths) => self.ask_trash(paths, cx),
            FileOpsMsg::TrashAnswered { paths, answer } => {
                if !matches!(
                    answer,
                    Reply::Answered(PopupAnswer::Button {
                        option: TRASH_OPTION,
                        ..
                    })
                ) {
                    return;
                }
                let job = disk_job("trash", move |system| trash(paths, system));
                let name = None;
                cx.query(job, move |answer| FileOpsMsg::Done { name, answer });
            }
            FileOpsMsg::Transfer { paths, dir, copy } => self.transfer(&paths, &dir, copy, cx),
            FileOpsMsg::Clip { paths, is_cut } => self.fill_clipboard(paths, is_cut, cx),
            FileOpsMsg::Paste { dir } => self.paste(&dir, cx),
            FileOpsMsg::Undo => self.undo(true, cx),
            FileOpsMsg::Redo => self.undo(false, cx),
            FileOpsMsg::TransferPlan { name, answer } => match answer {
                Answer::Fresh(Ok(transfer)) => self.continue_transfer(name, transfer, cx),
                Answer::Fresh(Err(error)) => self.show_refusal(name, error, cx),
                _ => self.show_refusal(name, UiText::InternalError.into(), cx),
            },
            FileOpsMsg::CollisionAnswered { number, answer } => {
                self.apply_collision_answer(number, answer, cx)
            }
            FileOpsMsg::Done { name, answer } => self.finish_job(name, answer, cx),
            FileOpsMsg::Undone { is_undo, answer } => self.finish_undo(is_undo, answer, cx),
            FileOpsMsg::Pasted(number, clipboard) => self.text_pasted(number, clipboard, cx),
        }
    }

    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(KeyAction::ListAccept, _) => self.submit_name(cx),
            Input::Action(KeyAction::CommonCancel, _) | Input::Close => {
                _ = self.name_field.remove(&(), cx)
            }
            Input::Text(text) => self.edit_field(cx, |field| field.insert_typed(&text)),
            Input::Action(action, _) => {
                let Some(name_field) = self.name_field.get_mut(&(), cx) else {
                    return;
                };
                let number = name_field.number;
                let on_paste = move |clipboard| FileOpsMsg::Pasted(number, clipboard);
                if name_field.field.act_with_clipboard(action, on_paste, cx) == FieldOutcome::Edited
                {
                    name_field.error = None;
                }
            }
            Input::Pointer {
                at,
                button: Button::Left,
                clicks,
                ..
            } => {
                let is_shift_held = cx
                    .read::<HeldModifiers>(&())
                    .is_some_and(|it| it.has(Mods::SHIFT));
                self.with_field_at(at, cx, |field, pointer, font_metrics| {
                    field.press(pointer, (clicks, is_shift_held), font_metrics);
                });
                cx.capture_pointer(PointerCapture::FieldSelection);
            }
            Input::Drag { at, .. } => self.with_field_at(at, cx, Field::drag_selection),
            _ => {}
        }
    }

    fn hit_test(&self, _: &AreaId, at: Point, now: Instant, views: &ViewReader) -> Option<HitInfo> {
        self.name_hit_test(at, now, views)
    }

    /// Буфер файлов и история остаются; поле имени закрывается, вопросы отменяются. Начатая работа
    /// с диском идёт до конца, и её итог придёт: до него другая отмена не начинается.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = FileOps {
            clipboard: std::mem::take(&mut self.clipboard),
            history: std::mem::take(&mut self.history),
            undo_in_progress: self.undo_in_progress.take(),
            last_number: self.last_number,
            ..FileOps::default()
        };
    }
}

/// Вопросы окошек для сценариев: их вид сверяется с настоящими.
#[cfg(test)]
pub(crate) mod questions {
    use super::*;
    use pepe_lib::files::file_moves::TransferItem;

    pub(crate) fn trash(path: &Path, is_dir: bool) -> PopupQuestion {
        trash_question(&[(path.to_owned(), is_dir)])
    }

    /// Перенос (`copy` - копия), у которого заняты места `taken_paths`.
    pub(crate) fn collision(taken_paths: &[PathBuf], copy: bool) -> PopupQuestion {
        let job = |to: &PathBuf| TransferItem {
            from: to.clone(),
            to: to.clone(),
            policy: CollisionPolicy::Taken,
        };

        collision_question(&Transfer {
            copy,
            jobs: taken_paths.iter().map(job).collect(),
        })
    }
}
