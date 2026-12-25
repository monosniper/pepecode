//! Переименование символа по всему проекту: спрашивает у сервера, что переименовать, показывает поле
//! на месте имени и список файлов с правками, затем правит открытые тексты и пишет закрытые файлы.

mod field;
pub mod msg;
mod plan;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Instant,
};

use field::RenameField;
use msg::{ClosedFile, RenamePlan, RenameRequest, SymbolRenameMsg};
use pepe_core::{Command, Snapshot, TextPosition};
use pepe_lib::{
    diag::marks::chars,
    infra::panics::internal_error,
    lsp::rename::{FileEdits, RenameTarget, UnsupportedEdit},
};
use pepe_ui::{
    draw::{DrawList, UiStyle},
    text::{Phrase, UiText, t},
};

use crate::{
    disk::{
        Disk,
        msg::{ClosedFileWrite, DiskReply, DiskRequest, WriteResult},
    },
    exec::{
        Component, ComponentId, Cx, Reply, TrackedMap, ViewId, ViewReader, ViewTypeId,
        input::{HitInfo, Input},
        view::{Area, AreaId, AreaKey, FileQuestion, Place, PlaceId, Point, Rect, WorkIndicator},
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::ShownFiles,
    popup::{
        Popup,
        msg::{DialogWidth, PopupAnswer, PopupQuestion, PopupRequest, QuestionOption},
    },
    servers::{
        Servers,
        msg::{NoAnswerReason, QuestionKind, ServerQuestion, ServerResponse},
    },
    status::msg::StatusMsg,
    system::ServerAnswer,
    texts::{
        msg::TextsMsg,
        view::{Caret, Text, TextView},
    },
    widget::field::FieldOutcome,
};

const TARGET: RequestSlot = RequestSlot::new("rename target");
const EDITS: RequestSlot = RequestSlot::new("rename edits");
const PLAN: RequestSlot = RequestSlot::new("rename plan");
const CONFIRMATION: RequestSlot = RequestSlot::new("rename files");
const OVERWRITE: RequestSlot = RequestSlot::new("rename overwrite");
const WRITE: &str = "rename write";

/// Кнопки окошка со списком файлов и окошка о чужих изменениях: отказ, затем согласие.
const CANCEL: usize = 0;
const APPLY: usize = 1;

const FIELD_AREA: AreaKey = AreaKey {
    component: ComponentId::SymbolRename,
    area: AreaId::NameField,
};

/// Идущая запись закрытых файлов.
#[derive(Default)]
struct PendingWrites {
    /// Файлы, итога записи которых ещё нет.
    files_to_write: Vec<ClosedFile>,
    /// Файлы, которые тем временем изменила другая программа.
    changed_files: Vec<ClosedFile>,
    /// Сколько правок и в скольких файлах сделано.
    count: usize,
    files: usize,
    errors: Vec<String>,
}

#[derive(Default)]
pub struct SymbolRename {
    field: TrackedMap<RenameField>,
    /// Номер последней просьбы.
    serial: u64,
    /// План, о котором спрашивает окошко.
    plan: Option<RenamePlan>,
    writes: Option<PendingWrites>,
}

views_from_state! { SymbolRename {
    field: RenameField[id: ()] => {
        Area(FIELD_AREA),
        Place(PlaceId { area: FIELD_AREA, parent: FIELD_AREA }),
    }
} }

fn fail(reason: &str, cx: &mut Cx<SymbolRename>) {
    cx.send(StatusMsg::Fail(Phrase::NotRenamed(&reason).to_string()));
}

/// Почему сервер не ответил, словами; `None` - об этом уже сказано.
fn refusal_text(reason: NoAnswerReason) -> Option<String> {
    let text = match reason {
        NoAnswerReason::NoServer | NoAnswerReason::NoProject => return None,
        NoAnswerReason::Failed(error) => return Some(error),
        NoAnswerReason::NotReady => UiText::ServerNotReady,
        NoAnswerReason::Unable | NoAnswerReason::NotTrigger => UiText::ServerCannotRename,
        NoAnswerReason::Stale => UiText::FilesChangedMeanwhile,
        NoAnswerReason::Died => UiText::ServerDied,
    };

    Some(t(text).to_owned())
}

/// Символы строки `line` от `start` до `end`.
fn name_between(line: &str, start: usize, end: usize) -> String {
    line.chars()
        .skip(start)
        .take(end.saturating_sub(start))
        .collect()
}

/// Где в тексте имя и какое оно; `None` - переименовывать нечего.
fn name_at(
    snapshot: &Snapshot,
    at: TextPosition,
    target: &RenameTarget,
) -> Option<(TextPosition, String)> {
    let (start, end, placeholder) = match target {
        RenameTarget::Nothing => return None,
        RenameTarget::Word => {
            let (start, end) = snapshot
                .word_at(at.line, at.column)
                .or_else(|| snapshot.word_at(at.line, at.column.checked_sub(1)?))?;
            let on_line = |column| TextPosition {
                line: at.line,
                column,
            };

            (on_line(start), on_line(end), None)
        }
        RenameTarget::Range {
            start,
            end,
            placeholder,
        } => {
            let mut lines = HashMap::new();
            let start = chars(snapshot, *start, &mut lines);

            (
                start,
                chars(snapshot, *end, &mut lines),
                placeholder.clone(),
            )
        }
    };
    if start.line != end.line || start.line >= snapshot.line_count() {
        return None;
    }
    let name = placeholder
        .unwrap_or_else(|| name_between(&snapshot.line(start.line), start.column, end.column));

    (!name.is_empty()).then_some((start, name))
}

impl SymbolRename {
    /// Спрашивает сервер, что переименовать у курсора показанного текста.
    fn start(&mut self, cx: &mut Cx<Self>) {
        self.forget(cx);
        let Some(path) = cx
            .read::<ShownFiles>(&())
            .and_then(|shown_files| shown_files.active().cloned())
        else {
            return;
        };
        let (Some(text), Some(caret)) = (cx.read::<Text>(&path), cx.read::<Caret>(&path)) else {
            return;
        };
        if text.served_as().is_none() || !text.is_supported {
            let reason = t(UiText::NoLanguageForFile);
            return cx.send(StatusMsg::Show(Phrase::ServerNotAsked(&reason).to_string()));
        }
        let request = RenameRequest {
            serial: self.serial,
            path: path.clone(),
            revision: text.revision(),
            at: caret.position,
        };
        let question = ServerQuestion {
            path,
            revision: request.revision,
            kind: QuestionKind::PrepareRename(request.at),
        };
        cx.ask::<Servers>(question, TARGET, move |reply| {
            SymbolRenameMsg::TargetReceived(request.clone(), reply)
        });
    }

    /// Бросает начатое, кроме записи файлов: дальше идёт новая просьба.
    fn forget(&mut self, cx: &mut Cx<Self>) {
        self.serial += 1;
        self.plan = None;
        self.field.remove(&(), cx);
        cx.cancel(TARGET);
        cx.cancel(CONFIRMATION);
        Self::cancel_requests(cx);
    }

    /// Отзывает имя, отправленное серверу.
    fn cancel_requests(cx: &mut Cx<Self>) {
        cx.cancel(EDITS);
        cx.cancel(PLAN);
    }

    fn close_field(&mut self, cx: &mut Cx<Self>) {
        if self.field.remove(&(), cx).is_some() {
            Self::cancel_requests(cx);
        }
    }

    /// Ставит поле на место имени, которое назвал сервер.
    fn target_received(
        &mut self,
        request: RenameRequest,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        if request.serial != self.serial {
            return;
        }
        let answer = match reply {
            Reply::Answered(ServerResponse::Fresh(answer) | ServerResponse::Cached(answer)) => {
                answer
            }
            Reply::Answered(ServerResponse::Refused(reason)) => {
                if let Some(reason) = refusal_text(reason) {
                    fail(&reason, cx);
                }
                return;
            }
            Reply::ServiceReset => return fail(internal_error(), cx),
            Reply::Withdrawn => return,
        };
        let ServerAnswer::RenameTarget(target) = &*answer.answer else {
            return;
        };
        let is_same_text = |text: &&TextView| text.revision() == request.revision;
        let Some(text) = cx.read::<Text>(&request.path).filter(is_same_text) else {
            return fail(t(UiText::FilesChangedMeanwhile), cx);
        };
        let Some((start, name)) = name_at(&text.snapshot, request.at, target) else {
            return fail(t(UiText::NothingToRename), cx);
        };
        self.field
            .insert((), RenameField::new(request, start, name), cx);
    }

    /// Enter: пустое имя - ошибка под полем, прежнее закрывает поле, другое уходит серверу.
    fn submit(&mut self, cx: &mut Cx<Self>) {
        let Some(rename_field) = self.field.get_mut(&(), cx) else {
            return;
        };
        let new_name = rename_field.field.text().trim().to_owned();
        if new_name.is_empty() {
            rename_field.error = Some(t(UiText::NeedName).to_owned());
            return;
        }
        if new_name == rename_field.old_name {
            return self.close_field(cx);
        }
        if std::mem::replace(&mut rename_field.is_waiting, true) {
            return;
        }
        let RenameRequest {
            serial,
            path,
            revision,
            ..
        } = rename_field.request.clone();
        let question = ServerQuestion {
            path,
            revision,
            kind: QuestionKind::Rename {
                at: rename_field.start,
                new_name,
            },
        };
        // Правки ответа - к этим текстам: пока сервер считает, любой из них могут изменить.
        let revisions = cx.ids::<Text>().filter_map(|path| {
            let text = cx.read::<Text>(path)?;

            Some((path.clone(), text.revision()))
        });
        let revisions: HashMap<PathBuf, u64> = revisions.collect();
        cx.ask::<Servers>(question, EDITS, move |reply| {
            SymbolRenameMsg::EditsReceived {
                serial,
                revisions: revisions.clone(),
                reply,
            }
        });
    }

    /// Показывает под полем, почему символ не переименован.
    fn show_error(&mut self, error: String, cx: &mut Cx<Self>) {
        if let Some(rename_field) = self.field.get_mut(&(), cx) {
            (rename_field.error, rename_field.is_waiting) = (Some(error), false);
        }
    }

    /// Раскладывает правки сервера по открытым текстам и файлам на диске.
    /// `revisions` - ревизии открытых текстов в момент вопроса.
    fn edits_received(
        &mut self,
        serial: u64,
        revisions: &HashMap<PathBuf, u64>,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        if serial != self.serial || self.field.get(&()).is_none() {
            return;
        }
        let answer = match reply {
            Reply::Answered(ServerResponse::Fresh(answer) | ServerResponse::Cached(answer)) => {
                answer
            }
            Reply::Answered(ServerResponse::Refused(reason)) => {
                let error = refusal_text(reason);
                let error = error.unwrap_or_else(|| t(UiText::ServerDied).to_owned());

                return self.show_error(error, cx);
            }
            Reply::ServiceReset => return self.show_error(internal_error().into(), cx),
            Reply::Withdrawn => return,
        };
        let ServerAnswer::Renamed(files) = &*answer.answer else {
            return;
        };
        let files = match files {
            Ok(files) if files.is_empty() => {
                return self.show_error(t(UiText::NothingToRename).into(), cx);
            }
            Ok(files) => files.clone(),
            Err(UnsupportedEdit::FileOperation) => {
                return self.show_error(t(UiText::RenameMovesFiles).into(), cx);
            }
            Err(UnsupportedEdit::NotFile) => {
                return self.show_error(t(UiText::RenamesOutsideFiles).into(), cx);
            }
        };
        let is_outdated = |file: &FileEdits| {
            cx.read::<Text>(&file.path)
                .is_some_and(|text| match revisions.get(&file.path) {
                    Some(&revision) => revision != text.revision(),
                    // Открыт уже после вопроса: сервер знает его таким, как на диске.
                    None => text.is_dirty,
                })
        };
        if files.iter().any(is_outdated) {
            return self.show_error(t(UiText::FilesChangedMeanwhile).into(), cx);
        }
        let open_texts = files.iter().filter_map(|file| {
            let text = cx.read::<Text>(&file.path)?;

            Some((file.path.clone(), text.snapshot.clone()))
        });
        let open_texts: HashMap<PathBuf, Snapshot> = open_texts.collect();
        let query = Query::new(WorkQueue::Reads, move |system| {
            RenamePlan::new(system, files.clone(), &open_texts)
        });
        let query = query.in_slot(PLAN).indicator(WorkIndicator::QueryingServer);
        cx.query(query, move |answer| {
            SymbolRenameMsg::Planned(serial, answer)
        });
    }

    /// Показывает, в каких файлах сколько правок.
    fn planned(
        &mut self,
        serial: u64,
        answer: Answer<Result<RenamePlan, String>>,
        cx: &mut Cx<Self>,
    ) {
        if serial != self.serial {
            return;
        }
        let plan = match answer {
            Answer::Fresh(Ok(plan)) => plan,
            Answer::Fresh(Err(error)) => return self.show_error(error, cx),
            Answer::Cached(_) | Answer::Failed => {
                return self.show_error(internal_error().into(), cx);
            }
        };
        let Some(rename_field) = self.field.remove(&(), cx) else {
            return;
        };
        let files = plan.files();
        let new_name = rename_field.field.text().trim();
        let text = Phrase::RenameTo {
            name: &new_name,
            count: files.iter().map(|(_, count)| count).sum(),
            files: files.len(),
        };
        let question = PopupQuestion {
            title: t(UiText::SymbolRename).into(),
            name: rename_field.old_name.clone(),
            text: text.to_string(),
            files,
            options: vec![
                QuestionOption::new(t(UiText::Cancel)),
                QuestionOption::new(t(UiText::ApplyRename)),
            ],
            primary: APPLY,
            cancel: Some(CANCEL),
            size: DialogWidth::Wide,
            ..PopupQuestion::default()
        };
        self.plan = Some(plan);
        cx.ask::<Popup>(
            PopupRequest::Question(question),
            CONFIRMATION,
            move |reply| SymbolRenameMsg::PlanAnswered(serial, reply),
        );
    }

    fn plan_answered(&mut self, serial: u64, reply: Reply<PopupAnswer>, cx: &mut Cx<Self>) {
        if serial != self.serial {
            return;
        }
        let plan = self.plan.take();
        if let Reply::Answered(PopupAnswer::Button { option: APPLY, .. }) = reply
            && let Some(plan) = plan
        {
            self.apply(plan, cx);
        }
    }

    /// Правит открытые тексты, каждый одной записью отмены, и пишет закрытые файлы. Если открытый
    /// текст сменился, а закрытый файл открыли, не правится ничего.
    fn apply(&mut self, plan: RenamePlan, cx: &mut Cx<Self>) {
        let is_text_ready = |path: &PathBuf, revision: u64| {
            let text = cx.read::<Text>(path);
            let question = cx.read::<FileQuestion>(&(ComponentId::Disk, path.clone()));

            text.is_some_and(|text| text.revision() == revision) && question.is_none()
        };
        let is_ready = (plan.texts.iter()).all(|text| is_text_ready(&text.path, text.revision))
            && (plan.closed.iter()).all(|file| cx.read::<Text>(&file.entry().0).is_none());
        if !is_ready {
            return fail(t(UiText::FilesChangedMeanwhile), cx);
        }
        // Файлы прошлого переименования могут ещё писаться: итог у них будет общий.
        let writes = self.writes.get_or_insert_default();
        for text in plan.texts {
            writes.count += text.edits.len();
            writes.files += 1;
            cx.send(TextsMsg::Edit {
                path: text.path,
                revision: text.revision,
                command: Command::ReplaceElsewhere(text.edits),
                reveal: false,
            });
        }
        self.write_files(plan.closed, cx);
    }

    fn write_files(&mut self, files: Vec<ClosedFile>, cx: &mut Cx<Self>) {
        for file in &files {
            let (path, _) = file.entry();
            let slot = RequestSlot::for_file(WRITE, &path);
            let request = DiskRequest::ClosedFile(file.write.clone());
            cx.ask::<Disk>(request, slot, move |reply| {
                SymbolRenameMsg::FileWritten(path.clone(), reply)
            });
        }
        if let Some(writes) = &mut self.writes {
            writes.files_to_write.extend(files);
        }
        self.finish_writes(cx);
    }

    fn file_written(&mut self, path: &Path, reply: Reply<DiskReply>, cx: &mut Cx<Self>) {
        let Some(writes) = &mut self.writes else {
            return;
        };
        let is_this = |file: &ClosedFile| file.write.snapshot.path() == path;
        let Some(index) = writes.files_to_write.iter().position(is_this) else {
            return;
        };
        let file = writes.files_to_write.remove(index);
        let failure = |reason: &str| format!("{}: {reason}", path.display());
        match reply {
            Reply::Answered(DiskReply::ClosedFile(WriteResult::Done(_))) => {
                writes.count += file.count;
                writes.files += 1;
            }
            Reply::Answered(DiskReply::ClosedFile(WriteResult::Refused)) => {
                writes.changed_files.push(file);
            }
            Reply::Answered(DiskReply::ClosedFile(WriteResult::ReadOnly { .. })) => {
                let reason = t(UiText::FileIsReadOnly).to_lowercase();
                writes.errors.push(failure(&reason));
            }
            Reply::Answered(DiskReply::ClosedFile(WriteResult::Unencodable(character))) => {
                let message = Phrase::Unencodable(&path.display(), character);
                writes.errors.push(message.to_string());
            }
            Reply::Answered(DiskReply::ClosedFile(WriteResult::Failed(error))) => {
                writes.errors.push(failure(&error));
            }
            Reply::Answered(DiskReply::Settings(_)) | Reply::Withdrawn | Reply::ServiceReset => {
                writes.errors.push(failure(internal_error()));
            }
        }
        self.finish_writes(cx);
    }

    /// Когда записаны все файлы, спрашивает о тех, что изменила другая программа, а если таких нет,
    /// сообщает итог.
    fn finish_writes(&mut self, cx: &mut Cx<Self>) {
        let Some(writes) = self
            .writes
            .take_if(|writes| writes.files_to_write.is_empty() && writes.changed_files.is_empty())
        else {
            let changed_files = self
                .writes
                .as_ref()
                .filter(|it| it.files_to_write.is_empty());
            let Some(changed_files) = changed_files.map(|writes| &writes.changed_files) else {
                return;
            };
            let question = PopupQuestion {
                title: t(UiText::FileChangedOnDisk).into(),
                text: t(UiText::WriteOverChanges).into(),
                files: changed_files.iter().map(ClosedFile::entry).collect(),
                options: vec![
                    QuestionOption::new(t(UiText::Skip)),
                    QuestionOption::danger(t(UiText::OverwriteForeign)),
                ],
                primary: CANCEL,
                cancel: Some(CANCEL),
                warning: true,
                size: DialogWidth::Wide,
                ..PopupQuestion::default()
            };
            return cx.ask::<Popup>(
                PopupRequest::Question(question),
                OVERWRITE,
                SymbolRenameMsg::OverwriteAnswered,
            );
        };
        let done = Phrase::Renamed {
            count: writes.count,
            files: writes.files,
        }
        .to_string();
        cx.send(match writes.errors.is_empty() {
            true => StatusMsg::Done(done),
            false => {
                let (done, errors) = (&done, &writes.errors.join(", "));

                StatusMsg::Fail(
                    Phrase::NotReplaced {
                        done,
                        failed: errors,
                    }
                    .to_string(),
                )
            }
        });
    }

    fn overwrite_answered(&mut self, reply: Reply<PopupAnswer>, cx: &mut Cx<Self>) {
        let Some(writes) = &mut self.writes else {
            return;
        };
        let changed_files = std::mem::take(&mut writes.changed_files);
        if let Reply::Answered(PopupAnswer::Button { option: APPLY, .. }) = reply {
            let files = changed_files.into_iter().map(|file| ClosedFile {
                write: ClosedFileWrite {
                    read_stamp: None,
                    ..file.write
                },
                ..file
            });
            return self.write_files(files.collect(), cx);
        }
        let reason = t(UiText::FileChangedOnDisk).to_lowercase();
        let skipped_files = changed_files.iter().map(|file| {
            let (path, _) = file.entry();

            format!("{}: {reason}", path.display())
        });
        writes.errors.extend(skipped_files);
        self.finish_writes(cx);
    }
}

impl Component for SymbolRename {
    const ID: ComponentId = ComponentId::SymbolRename;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::Text, ViewTypeId::ShownFiles];
    type Msg = SymbolRenameMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: SymbolRenameMsg, cx: &mut Cx<Self>) {
        match msg {
            SymbolRenameMsg::Start => self.start(cx),
            SymbolRenameMsg::TargetReceived(request, reply) => {
                self.target_received(request, reply, cx)
            }
            SymbolRenameMsg::EditsReceived {
                serial,
                revisions,
                reply,
            } => self.edits_received(serial, &revisions, reply, cx),
            SymbolRenameMsg::Planned(serial, answer) => self.planned(serial, answer, cx),
            SymbolRenameMsg::PlanAnswered(serial, reply) => self.plan_answered(serial, reply, cx),
            SymbolRenameMsg::FileWritten(path, reply) => self.file_written(&path, reply, cx),
            SymbolRenameMsg::OverwriteAnswered(reply) => self.overwrite_answered(reply, cx),
            SymbolRenameMsg::Pasted(serial, clipboard) => match clipboard {
                Ok(Some(clip)) if serial == self.serial => self.edit(cx, |field, _| {
                    field.paste(&clip.text);

                    FieldOutcome::Edited
                }),
                Ok(_) => {}
                Err(error) => cx.send(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
            },
        }
    }

    /// Поле закрывается, если имя в тексте уже могло уехать или показан другой файл.
    fn changed(&mut self, _: &ViewId, cx: &mut Cx<Self>) {
        let Some(request) = self.field.get(&()).map(|it| &it.request) else {
            return;
        };
        let text = cx.read::<Text>(&request.path);
        let shown_path = cx
            .read::<ShownFiles>(&())
            .and_then(|shown_files| shown_files.active());
        let is_current = text.is_some_and(|text| text.revision() == request.revision)
            && shown_path == Some(&request.path);
        if !is_current {
            self.close_field(cx);
        }
    }

    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        self.field_input(input, cx);
    }

    fn hit_test(&self, _: &AreaId, at: Point, now: Instant, views: &ViewReader) -> Option<HitInfo> {
        self.field_hit_test(at, now, views)
    }

    fn paint(
        &self,
        _: &AreaId,
        _: Rect,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        self.paint_field(now, style, views, out);
    }

    /// Поле и окошко закрываются. Начатая запись файлов идёт до конца, но её итога не будет.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = SymbolRename {
            serial: self.serial + 1,
            ..SymbolRename::default()
        };
    }
}
