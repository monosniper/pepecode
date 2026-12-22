//! Действия с файлами: создание, переименование, перенос, копия, корзина, отмена. Вопросы и отказы
//! раньше работы с диском, а за сделанным идут тексты (`FileOpsEvent::Moved`) и дерево.

mod field;
pub mod msg;
mod name_field;
pub mod view;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_lib::{
    files::{
        file_moves::{CollisionPolicy, Transfer, check, plan},
        file_ops::{act, create, rename_path, transfer_paths, transferred_what, trash, valid_name},
        file_undo::{FileOpResult, FileUndoHistory, UndoOutcome, UndoRecord, UndoStep, run},
    },
    infra::{panics::NOTICE, util::name},
};
use pepe_ui::{
    keys::Mods,
    text::{Phrase, UiText, t},
};

use crate::{
    exec::{
        Component, ComponentId, ComputeView, Cx, Reply, TrackedMap, TrackingReader, ViewReader,
        ViewTypeId,
        input::{Button, HitInfo, Input, KeyAction, PointerCapture},
        view::{Area, AreaId, AreaKey, HeldModifiers, Place, PlaceId, Point, WorkIndicator},
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    files::msg::FilesMsg,
    popup::{
        Popup,
        msg::{DialogWidth, PopupAnswer, PopupQuestion, PopupRequest, QuestionOption},
    },
    status::msg::StatusMsg,
    system::ClipboardRead,
    texts::{
        msg::{OpenParams, TextsMsg},
        view::Text,
    },
    widget::field::{Field, FieldOutcome},
};
use msg::{FileOpsEvent, FileOpsMsg, NameFieldNumber};
use name_field::NameFieldState;
use view::{FileClipboard, FileClipboardView, NAME, NameField};

/// Запомненное до вставки.
struct FileClipboardState(FileClipboardView);

#[derive(Default)]
pub struct FileOps {
    name_field: TrackedMap<NameFieldState>,
    clipboard: TrackedMap<FileClipboardState>,
    history: FileUndoHistory,
    /// Отмена или повтор на диске: работа, которая запаниковала, не сделала ничего, и запись
    /// вернётся.
    undo_in_progress: Option<UndoRecord>,
    /// Переносы, о занятых местах которых спрошено.
    pending_transfers: BTreeMap<u64, (Option<NameFieldNumber>, Transfer)>,
    /// Последний номер поля имени и переноса.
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

/// Варианты вопроса о занятом месте; не выбран ни один - весь перенос отменён.
const COLLISION_OPTIONS: [CollisionPolicy; 3] = [
    CollisionPolicy::Replace,
    CollisionPolicy::Skip,
    CollisionPolicy::Copy,
];

/// Вопрос, убрать ли `path` в корзину.
fn trash_question(path: &Path, dir: bool) -> PopupQuestion {
    let text = match dir {
        true => UiText::TrashGoesWithContents,
        false => UiText::TrashGoes,
    };
    let options = [UiText::Cancel, UiText::ToTrash];

    PopupQuestion {
        title: t(UiText::TrashQuestion).into(),
        name: name(path),
        text: t(text).into(),
        options: options.map(|label| QuestionOption::new(t(label))).into(),
        primary: 1,
        cancel: Some(0),
        ..PopupQuestion::default()
    }
}

/// Вопрос о первом занятом месте переноса; флажок - ответ для всех занятых.
fn collision_question(transfer: &Transfer) -> PopupQuestion {
    let job = transfer
        .first_collision()
        .and_then(|at| transfer.jobs.get(at));
    let left = transfer.unresolved_count();
    let text = match transfer.copy {
        true => UiText::TakenWhereCopied,
        false => UiText::TakenWhereMoved,
    };
    let all = (left > 1).then(|| (Phrase::ForAllTaken(left).to_string(), false));

    PopupQuestion {
        title: t(UiText::NameTaken).into(),
        name: job.map_or_else(String::new, |job| name(&job.to)),
        text: t(text).into(),
        checks: all.into_iter().collect(),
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

/// Файл с несохранёнными правками под путём `path`.
fn has_unsaved_edits(path: &Path, cx: &Cx<FileOps>) -> bool {
    let dirty = |open: &&PathBuf| cx.read::<Text>(open).is_some_and(|text| text.dirty);

    cx.ids::<Text>()
        .filter(|open| open.starts_with(path))
        .any(|open| dirty(&open))
}

/// Отказ: в `path` несохранённые правки.
fn refuse_unsaved(path: &Path, cx: &mut Cx<FileOps>) {
    let said = Phrase::UnsavedIn(&name(path)).to_string();
    cx.send(StatusMsg::Show(said));
}

/// Работа с диском `job`: ни повтор, ни сброс её не отменяют, окно ждёт её конца.
fn disk_job<V: Send + 'static>(
    name: &'static str,
    job: impl FnOnce(&dyn crate::system::System) -> V + Send + 'static,
) -> Query<V> {
    Query::new(WorkQueue::FileOps, job)
        .in_slot(RequestSlot::new(name))
        .must_finish()
}

/// Корзина, перенос, буфер файлов, отмена.
impl FileOps {
    fn ask_trash(&mut self, path: PathBuf, dir: bool, cx: &mut Cx<Self>) {
        if has_unsaved_edits(&path, cx) {
            return refuse_unsaved(&path, cx);
        }
        let (question, slot) = (
            trash_question(&path, dir),
            RequestSlot::for_file("trash", &path),
        );
        cx.ask::<Popup>(PopupRequest::Question(question), slot, move |answer| {
            let path = path.clone();

            FileOpsMsg::TrashAnswered { path, answer }
        });
    }

    fn transfer(&mut self, paths: &[PathBuf], dir: &Path, copy: bool, cx: &mut Cx<Self>) {
        match plan(paths, dir, copy) {
            Err(refusal) => cx.send(StatusMsg::Show(refusal.into())),
            Ok(jobs) if jobs.is_empty() => {}
            Ok(jobs) => {
                let jobs = disk_job("places", move |_| {
                    let jobs = check(jobs);

                    Ok(Transfer { copy, jobs })
                });
                let name = None;
                cx.query(jobs, move |answer| FileOpsMsg::TransferPlan {
                    name,
                    answer,
                });
            }
        }
    }

    fn put_in_clipboard(&mut self, paths: Vec<PathBuf>, cut: bool, cx: &mut Cx<Self>) {
        if paths.is_empty() {
            return;
        }
        let said = Phrase::Clipped {
            cut,
            count: paths.len(),
            paste: &cx.style().keys.get(KeyAction::EditPaste),
        };
        cx.send(StatusMsg::Show(said.to_string()));
        self.clipboard
            .insert((), FileClipboardState(FileClipboardView { paths, cut }), cx);
    }

    /// Скопированное ложится в папку `dir` копией, вырезанное переносится и забывается.
    fn paste(&mut self, dir: &Path, cx: &mut Cx<Self>) {
        let Some(FileClipboardState(FileClipboardView { paths, cut })) = self.clipboard.get(&())
        else {
            let keys = &cx.style().keys;
            let said = Phrase::NothingToPaste {
                copy: &keys.get(KeyAction::EditCopy),
                cut: &keys.get(KeyAction::EditCut),
            };
            return cx.send(StatusMsg::Show(said.to_string()));
        };
        let (paths, cut) = (paths.clone(), *cut);
        if cut {
            self.clipboard.remove(&(), cx);
        }
        self.transfer(&paths, dir, !cut, cx);
    }

    /// Места проверены или о занятом ответили: вопрос о следующем занятом, а без вопросов -
    /// перенос. Правленого текста перенос не замещает: в корзине лёг бы файл без правок.
    fn continue_transfer(
        &mut self,
        name: Option<NameFieldNumber>,
        transfer: Transfer,
        cx: &mut Cx<Self>,
    ) {
        if transfer.first_collision().is_some() {
            let (question, number) = (collision_question(&transfer), self.number());
            let slot = RequestSlot::for_file("taken", Path::new(&number.to_string()));
            self.pending_transfers.insert(number, (name, transfer));
            return cx.ask::<Popup>(PopupRequest::Question(question), slot, move |answer| {
                FileOpsMsg::CollisionAnswered { number, answer }
            });
        }
        let replaced = transfer
            .jobs
            .iter()
            .filter(|job| job.policy == CollisionPolicy::Replace);
        if let Some(job) = replaced
            .into_iter()
            .find(|job| has_unsaved_edits(&job.to, cx))
        {
            return refuse_unsaved(&job.to, cx);
        }
        let sign = match transfer.copy {
            true => WorkIndicator::Copying,
            false => WorkIndicator::Moving,
        };
        let job = disk_job("transfer", move |system| {
            Ok(transfer_paths(transfer, system))
        });
        cx.query(job.indicator(sign), move |answer| FileOpsMsg::Done {
            name,
            answer,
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
        if let Some(&take) = COLLISION_OPTIONS.get(option) {
            transfer.answer(take, checks.first() == Some(&true));
            self.continue_transfer(name, transfer, cx);
        }
    }

    fn undo(&mut self, is_undo: bool, cx: &mut Cx<Self>) {
        if self.history.busy {
            return cx.send(StatusMsg::Show(t(UiText::UndoBusy).into()));
        }
        let stack = match is_undo {
            true => &mut self.history.undo,
            false => &mut self.history.redo,
        };
        let Some(record) = stack.last() else {
            let nothing = match is_undo {
                true => UiText::NothingToUndo,
                false => UiText::NothingToRedo,
            };
            return cx.send(StatusMsg::Show(t(nothing).into()));
        };
        let lost = record.steps.iter().find_map(|step| match step {
            UndoStep::Trash { path, .. } if has_unsaved_edits(path, cx) => Some(path),
            _ => None,
        });
        if let Some(path) = lost {
            return refuse_unsaved(path, cx);
        }
        let Some(record) = stack.pop() else {
            return;
        };
        self.undo_in_progress = Some(record.clone());
        self.history.busy = true;
        let job = disk_job("undo", move |system| {
            FileOpResult::Undone(run(record, is_undo, system))
        });
        cx.query(job, move |answer| FileOpsMsg::Undone {
            redo: !is_undo,
            answer,
        });
    }

    /// Отмена или повтор сделаны: дерево и тексты следуют за каждым шагом, обратные шаги ложатся в
    /// другую историю, несделанные остаются.
    fn finish_undo(&mut self, is_undo: bool, answer: Answer<FileOpResult>, cx: &mut Cx<Self>) {
        let running = self.undo_in_progress.take();
        self.history.busy = false;
        let ran = match answer {
            Answer::Fresh(FileOpResult::Undone(ran)) => ran,
            _ => {
                let Some(UndoRecord { what, steps }) = running else {
                    return;
                };

                UndoOutcome {
                    what,
                    is_undo,
                    effects: Vec::new(),
                    inverse: Vec::new(),
                    remaining: steps,
                    failed: Some(NOTICE.into()),
                }
            }
        };
        let what = ran.what;
        let history = &mut self.history;
        let (same, other) = match is_undo {
            true => (&mut history.undo, &mut history.redo),
            false => (&mut history.redo, &mut history.undo),
        };
        for (stack, steps) in [(same, ran.remaining), (other, ran.inverse)] {
            if !steps.is_empty() {
                let what = what.clone();
                stack.push(UndoRecord { what, steps });
            }
        }
        for effect in ran.effects {
            self.apply_result(None, effect, cx);
        }
        let what = &what;
        cx.send(match ran.failed {
            Some(reason) => {
                let reason = &reason;

                StatusMsg::Fail(
                    Phrase::NotDone {
                        is_undo,
                        what,
                        reason,
                    }
                    .to_string(),
                )
            }
            None => StatusMsg::Show(Phrase::Done { is_undo, what }.to_string()),
        });
    }

    fn finish_job(
        &mut self,
        name: Option<NameFieldNumber>,
        answer: Answer<Result<FileOpResult, String>>,
        cx: &mut Cx<Self>,
    ) {
        match answer {
            Answer::Fresh(Ok(done)) => self.apply_result(name, done, cx),
            Answer::Fresh(Err(error)) => self.show_refusal(name, error, cx),
            _ => self.show_refusal(name, NOTICE.into(), cx),
        }
    }

    /// Сделано на диске: запись отмены, тексты и дерево - за диском.
    fn apply_result(
        &mut self,
        name: Option<NameFieldNumber>,
        done: FileOpResult,
        cx: &mut Cx<Self>,
    ) {
        match done {
            FileOpResult::Created(path, dir, undo) => {
                log!("создан {}", path.display());
                self.history.record(act(UiText::ActCreating, &path), undo);
                self.close_name(name, cx);
                let (changed, chosen) = (vec![path.clone()], vec![path.clone()]);
                cx.send(FilesMsg::Done {
                    changed,
                    paths_to_select: chosen,
                });
                if !dir {
                    let (at, show) = (None, true);
                    let how = OpenParams {
                        show,
                        ..OpenParams::default()
                    };
                    cx.send(TextsMsg::Open { path, at, how });
                }
            }
            FileOpResult::Transferred {
                copy,
                pairs,
                failed,
                undo,
            } => {
                self.history.record(transferred_what(copy, &pairs), undo);
                let mut changed = Vec::new();
                for (old, new) in &pairs {
                    let (from, to) = (old.display(), new.display());
                    if copy {
                        log!("скопирован {from} в {to}");
                    } else {
                        log!("перенесён {from} в {to}");
                        let (old, new) = (old.clone(), new.clone());
                        changed.push(old.clone());
                        cx.emit(FileOpsEvent::Moved { old, new });
                    }
                    changed.push(new.clone());
                }
                let chosen = pairs.into_iter().map(|(_, new)| new).collect();
                cx.send(FilesMsg::Done {
                    changed,
                    paths_to_select: chosen,
                });
                match failed.is_empty() {
                    true => self.close_name(name, cx),
                    false => self.show_refusal(name, failed.join("; "), cx),
                }
            }
            FileOpResult::Trashed(path, undo) => {
                log!("убран в корзину {}", path.display());
                self.history.record(act(UiText::ActDeleting, &path), undo);
                // Текст, в котором тем временем появились правки, остаётся: они больше нигде.
                let clean = cx.ids::<Text>().filter(|open| {
                    open.starts_with(&path) && cx.read::<Text>(open).is_some_and(|it| !it.dirty)
                });
                let paths: Vec<PathBuf> = clean.cloned().collect();
                if !paths.is_empty() {
                    cx.send(TextsMsg::Close { paths });
                }
                let (changed, chosen) = (vec![path], Vec::new());
                cx.send(FilesMsg::Done {
                    changed,
                    paths_to_select: chosen,
                });
            }
            FileOpResult::DestinationsChecked(_) | FileOpResult::Undone(_) => {}
        }
    }
}

impl Component for FileOps {
    const ID: ComponentId = ComponentId::FileOps;
    const WATCHES: &'static [ViewTypeId] = &[];
    type Msg = FileOpsMsg;
    type Event = FileOpsEvent;

    fn handle(&mut self, msg: FileOpsMsg, cx: &mut Cx<Self>) {
        match msg {
            FileOpsMsg::Create { base, folder } => {
                let name = NameFieldState::create(self.number(), base, folder);
                self.name_field.insert((), name, cx);
            }
            FileOpsMsg::Rename { path, dir } => {
                let name = NameFieldState::rename(self.number(), path, dir);
                self.name_field.insert((), name, cx);
            }
            FileOpsMsg::Trash { path, dir } => self.ask_trash(path, dir, cx),
            FileOpsMsg::TrashAnswered { path, answer } => {
                if !matches!(
                    answer,
                    Reply::Answered(PopupAnswer::Button { option: 1, .. })
                ) {
                    return;
                }
                let job = disk_job("trash", move |system| trash(path, system));
                let name = None;
                cx.query(job, move |answer| FileOpsMsg::Done { name, answer });
            }
            FileOpsMsg::Transfer { paths, dir, copy } => self.transfer(&paths, &dir, copy, cx),
            FileOpsMsg::Clip { paths, cut } => self.put_in_clipboard(paths, cut, cx),
            FileOpsMsg::Paste { dir } => self.paste(&dir, cx),
            FileOpsMsg::Undo => self.undo(true, cx),
            FileOpsMsg::Redo => self.undo(false, cx),
            FileOpsMsg::TransferPlan { name, answer } => match answer {
                Answer::Fresh(Ok(transfer)) => self.continue_transfer(name, transfer, cx),
                Answer::Fresh(Err(error)) => self.show_refusal(name, error, cx),
                _ => self.show_refusal(name, NOTICE.into(), cx),
            },
            FileOpsMsg::CollisionAnswered { number, answer } => {
                self.apply_collision_answer(number, answer, cx)
            }
            FileOpsMsg::Done { name, answer } => self.finish_job(name, answer, cx),
            FileOpsMsg::Undone { redo, answer } => self.finish_undo(!redo, answer, cx),
            FileOpsMsg::Pasted(number, pasted) => self.pasted(number, pasted, cx),
        }
    }

    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(KeyAction::ListAccept, _) => self.submit_name(cx),
            Input::Action(KeyAction::CommonCancel, _) | Input::Close => {
                _ = self.name_field.remove(&(), cx)
            }
            Input::Text(text) => self.edit(cx, |field| field.insert_typed(&text)),
            Input::Action(act, _) => {
                let Some(name) = self.name_field.get_mut(&(), cx) else {
                    return;
                };
                let number = name.number;
                let pasted = move |pasted| FileOpsMsg::Pasted(number, pasted);
                if name.field.act_with_clipboard(act, pasted, cx) == FieldOutcome::Edited {
                    name.error = None;
                }
            }
            Input::Pointer {
                at,
                button: Button::Left,
                clicks,
                ..
            } => {
                let extend = cx
                    .read::<HeldModifiers>(&())
                    .is_some_and(|it| it.has(Mods::SHIFT));
                self.with_field_at(at, cx, |field, at, by| {
                    field.press(at, (clicks, extend), by);
                });
                cx.capture_pointer(PointerCapture::FieldSelection);
            }
            Input::Drag { at, .. } => self.with_field_at(at, cx, Field::drag_selection),
            _ => {}
        }
    }

    fn hit_test(&self, _: &AreaId, at: Point, now: Instant, views: &ViewReader) -> Option<HitInfo> {
        self.under_name(at, now, views)
    }

    /// Запомненное и история остаются; поле имени убрано, вопросы отменены. Начатое на диске
    /// доходит до конца, и его итог придёт.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = FileOps {
            clipboard: std::mem::take(&mut self.clipboard),
            history: std::mem::take(&mut self.history),
            last_number: self.last_number,
            ..FileOps::default()
        };
        self.history.busy = false;
    }
}
