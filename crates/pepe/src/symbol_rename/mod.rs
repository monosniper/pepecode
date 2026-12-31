//! Переименование символа по всему проекту: спрашивает у сервера, что переименовать, показывает поле
//! на месте имени, предпросмотр мест в других файлах, затем правит открытые тексты и пишет закрытые
//! файлы. Отмена возвращает имя во всех файлах разом.

mod field;
mod live;
pub mod msg;
mod plan;
mod preview;
mod undo;

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    time::Instant,
};

use field::{ForeseenPlaces, RenameField};
use msg::{
    ClosedFile, PlaceKind, PlannedFile, PlannedPlace, PreparedRename, RecordedFile, RenamePlan,
    RenameRequest, RestoreRequest, SymbolRenameMsg,
};
use pepe_core::{Command, Snapshot, TextPosition, visible_path};
use pepe_lib::{
    diag::{fixes::edits_from_end, marks::chars},
    infra::failure::Failure,
    lsp::rename::{FileEdits, RenameTarget, UnsupportedEdit},
};
use pepe_ui::{
    draw::{DrawList, UiStyle, parts::Tone},
    keys::KeyAction,
    text::{Phrase, UiText, Wording, shown, t},
};

use plan::{Edit, is_in_text};
use preview::{PREVIEW_AREA, Preview};
use undo::RenameRecord;

use crate::{
    config::view::Languages,
    disk::{
        Disk,
        msg::{AskedFile, ClosedFileWrite, DiskReply, DiskRequest, WriteResult},
    },
    exec::{
        Component, ComponentId, Cx, Deadline, Event, RedrawNeed, Reply, TrackedMap, ViewId,
        ViewReader, ViewTypeId,
        input::{HitInfo, Input},
        view::{Area, AreaId, AreaKey, FileQuestion, Place, PlaceId, Point, Rect, WorkRank},
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    highlighting::{
        Highlighting,
        msg::{FileColorsRequest, FileLineColors},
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
    status::msg::{Notice, NoticeAction, Offers, Origin, StatusEvent, StatusMsg},
    system::ServerAnswer,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Caret, Text, TextView, decorations},
    },
    vcs::view::is_in_request,
    widget::field::FieldOutcome,
};

const TARGET: RequestSlot = RequestSlot::new("rename target");
const EDITS: RequestSlot = RequestSlot::new("rename edits");
const PLAN: RequestSlot = RequestSlot::new("rename plan");
const PLACES: RequestSlot = RequestSlot::new("rename places");
const COLORS: &str = "rename colors";
const OVERWRITE: RequestSlot = RequestSlot::new("rename overwrite");
const WRITE: &str = "rename write";
const PREVIEW_DEADLINE: &str = "движение списка мест";

/// Кнопки окошка о чужих изменениях: отказ, затем согласие.
const CANCEL: usize = 0;
const APPLY: usize = 1;

const FIELD_AREA: AreaKey = AreaKey {
    component: ComponentId::SymbolRename,
    area: AreaId::NameField,
};

/// Ради чего пишутся закрытые файлы.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum WritesPurpose {
    #[default]
    Rename,
    /// Отмена переименования или его возврат.
    Restore { is_redo: bool },
}

/// Идущая запись закрытых файлов.
#[derive(Default)]
struct PendingWrites {
    /// Номер переименования, в запись которого попадают записанные файлы.
    group: u64,
    purpose: WritesPurpose,
    /// Файлы, итога записи которых ещё нет.
    files_to_write: Vec<ClosedFile>,
    /// Файлы, которые тем временем изменила другая программа.
    changed_files: Vec<ClosedFile>,
    /// В скольких файлах сделано.
    files: usize,
    errors: Vec<Failure>,
}

/// План, для файлов которого ещё ждут цветов.
struct ColoredPlan {
    plan: RenamePlan,
    colors: HashMap<PathBuf, FileLineColors>,
}

#[derive(Default)]
pub struct SymbolRename {
    field: TrackedMap<RenameField>,
    preview: TrackedMap<Preview>,
    /// Номер последней просьбы.
    serial: u64,
    plan: Option<ColoredPlan>,
    writes: Option<PendingWrites>,
    /// Сделанные переименования, которые затронули несколько файлов.
    records: BTreeMap<u64, RenameRecord>,
    /// Просьба отменить переименование, файлы которого ещё пишутся.
    waiting_restore: Option<RestoreRequest>,
    /// Готовое переименование с этим номером ждёт, пока запишутся файлы прошлого.
    waiting_rename: Option<(u64, Answer<PreparedRename>)>,
    /// Переименование, которое отменяет кнопка уведомления.
    offers: Offers<u64>,
}

views_from_state! { SymbolRename {
    field: RenameField[id: ()] => {
        Area(FIELD_AREA),
        Place(PlaceId { area: FIELD_AREA, parent: FIELD_AREA }),
    }
    preview: Preview[id: ()] => {
        Area(PREVIEW_AREA),
        Place(PlaceId { area: PREVIEW_AREA, parent: PREVIEW_AREA }),
    }
} }

fn fail(reason: impl Into<Failure>, cx: &mut Cx<SymbolRename>) {
    let failure = reason.into().of(UiText::SymbolNotRenamed);
    cx.tell_failure(UiText::Rename, failure);
}

/// Убирает сообщение о переименовании: оно кончилось или отменено.
fn withdraw_message(cx: &mut Cx<SymbolRename>) {
    let origin = Origin::new(ComponentId::SymbolRename, UiText::Rename);
    cx.send(StatusMsg::Withdraw(origin));
}

/// Почему сервер не ответил, словами; `None` - об этом уже сказано.
fn refusal_of(reason: NoAnswerReason) -> Option<Failure> {
    let text = match reason {
        NoAnswerReason::NoServer | NoAnswerReason::NoProject => return None,
        NoAnswerReason::Failed(error) => return Some(error),
        NoAnswerReason::NotReady => UiText::ServerNotReady,
        NoAnswerReason::Unable | NoAnswerReason::NotTrigger => UiText::ServerCannotRename,
        NoAnswerReason::Stale => UiText::FilesChangedMeanwhile,
        NoAnswerReason::Died => UiText::ServerDied,
    };

    Some(text.into())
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
        if is_in_request(&path, &cx.views()) {
            return cx.refuse(UiText::RequestReadOnly);
        }
        let (Some(text), Some(caret)) = (cx.read::<Text>(&path), cx.read::<Caret>(&path)) else {
            return;
        };
        if let Some(reason) = text.server_refusal() {
            return cx.tell(
                UiText::Rename,
                Wording::from(UiText::ServerNotAsked).because(reason),
            );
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
        self.field.remove(&(), cx);
        self.preview.remove(&(), cx);
        cx.cancel(TARGET);
        cx.cancel(PLACES);
        self.cancel_requests(cx);
    }

    /// Отзывает имя, отправленное серверу.
    fn cancel_requests(&mut self, cx: &mut Cx<Self>) {
        self.plan = None;
        cx.cancel(EDITS);
        cx.cancel(PLAN);
    }

    fn close_field(&mut self, cx: &mut Cx<Self>) {
        if self.field.remove(&(), cx).is_some() {
            withdraw_message(cx);
            cx.cancel(PLACES);
            self.cancel_requests(cx);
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
                if let Some(reason) = refusal_of(reason) {
                    fail(reason, cx);
                }
                return;
            }
            Reply::ServiceReset => return fail(UiText::InternalError, cx),
            Reply::Withdrawn => return,
        };
        let ServerAnswer::RenameTarget(target) = &*answer.answer else {
            return;
        };
        let is_same_text = |text: &&TextView| text.revision() == request.revision;
        let Some(text) = cx.read::<Text>(&request.path).filter(is_same_text) else {
            return fail(UiText::FilesChangedMeanwhile, cx);
        };
        let Some((start, name)) = name_at(&text.snapshot, request.at, target) else {
            return fail(UiText::NothingToRename, cx);
        };
        self.ask_places(&request, start, &name, cx);
        self.field
            .insert((), RenameField::new(request, start, name), cx);
    }

    /// Заранее узнаёт, какие места затронет переименование: спрашивает о нём с пробным именем.
    fn ask_places(
        &self,
        request: &RenameRequest,
        at: TextPosition,
        old_name: &str,
        cx: &mut Cx<Self>,
    ) {
        let serial = request.serial;
        let question = ServerQuestion {
            path: request.path.clone(),
            revision: request.revision,
            kind: QuestionKind::Rename {
                at,
                new_name: format!("{old_name}_"),
            },
        };
        cx.ask::<Servers>(question, PLACES, move |reply| {
            SymbolRenameMsg::PlacesForeseen { serial, reply }
        });
    }

    /// Запоминает места имени: в своём тексте они меняются вместе с набором, об остальных говорит
    /// подсказка под полем. Отказ здесь молчит: о нём скажет сама просьба переименовать.
    fn places_foreseen(&mut self, serial: u64, reply: &Reply<ServerResponse>, cx: &mut Cx<Self>) {
        let Reply::Answered(ServerResponse::Fresh(answer) | ServerResponse::Cached(answer)) = reply
        else {
            return;
        };
        let ServerAnswer::Renamed(Ok(files)) = &*answer.answer else {
            return;
        };
        if serial != self.serial {
            return;
        }
        let Some(path) = self.field.get(&()).map(|it| it.request.path.clone()) else {
            return;
        };
        let Some(snapshot) = cx.read::<Text>(&path).map(|text| text.snapshot.clone()) else {
            return;
        };
        let (own_files, other_files): (Vec<_>, Vec<_>) =
            files.iter().partition(|file| file.path == path);
        let own_edits = own_files
            .into_iter()
            .flat_map(|file| file.edits.iter().cloned());
        let mut own_places = edits_from_end(&snapshot, own_edits.collect());
        own_places.reverse();
        // Комментарии и строки имя сменит, только если их отметят: до того оно в них прежнее.
        let colors = decorations(&path, &cx.views()).syntax_colors;
        let is_code = |(start, ..): &Edit| {
            let line = snapshot.line(start.line);

            !(colors.as_ref()).is_some_and(|colors| is_in_text(colors, &line, *start))
        };
        own_places.retain(is_code);
        if let Some(rename_field) = self.field.get_mut(&(), cx) {
            rename_field.places = Some(ForeseenPlaces {
                own_places: (own_places.into_iter())
                    .map(|(start, end, _)| (start, end))
                    .collect(),
                other_count: other_files.iter().map(|file| file.edits.len()).sum(),
                other_files: other_files.len(),
            });
        }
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
        cx.cancel(PLACES);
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
    fn show_error(&mut self, error: impl Into<Failure>, cx: &mut Cx<Self>) {
        let error = error.into().into();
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
                let error = refusal_of(reason);
                let error = error.unwrap_or_else(|| UiText::ServerDied.into());

                return self.show_error(error, cx);
            }
            Reply::ServiceReset => return self.show_error(UiText::InternalError, cx),
            Reply::Withdrawn => return,
        };
        let ServerAnswer::Renamed(files) = &*answer.answer else {
            return;
        };
        let files = match files {
            Ok(files) if files.is_empty() => {
                return self.show_error(UiText::NothingToRename, cx);
            }
            Ok(files) => files.clone(),
            Err(UnsupportedEdit::FileOperation) => {
                return self.show_error(UiText::RenameMovesFiles, cx);
            }
            Err(UnsupportedEdit::NotFile) => {
                return self.show_error(UiText::RenamesOutsideFiles, cx);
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
            return self.show_error(UiText::FilesChangedMeanwhile, cx);
        }
        // Переименование, начатое в файле со стороны, дошло до файлов запроса на слияние.
        let views = cx.views();
        if files.iter().any(|file| is_in_request(&file.path, &views)) {
            return self.show_error(UiText::RequestReadOnly, cx);
        }
        let open_texts = files.iter().filter_map(|file| {
            // Вкладка не с текстом не правится: о таком файле скажет план.
            let text = cx
                .read::<Text>(&file.path)
                .filter(|text| text.is_supported)?;

            Some((file.path.clone(), text.snapshot.clone()))
        });
        let open_texts: HashMap<PathBuf, Snapshot> = open_texts.collect();
        let query = Query::new(WorkQueue::Reads, move |system| {
            RenamePlan::new(system, files.clone(), &open_texts)
        });
        let query = query
            .in_slot(PLAN)
            .shown(UiText::WorkDefining, WorkRank::Requested);
        cx.query(query, move |answer| {
            SymbolRenameMsg::Planned(serial, answer)
        });
    }

    /// Файлы плана прочитаны: осталось узнать, какие места стоят в строках и комментариях.
    fn planned(
        &mut self,
        serial: u64,
        answer: Answer<Result<RenamePlan, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        if serial != self.serial || self.field.get(&()).is_none() {
            return;
        }
        let plan = match answer {
            Answer::Fresh(Ok(plan)) => plan,
            Answer::Fresh(Err(error)) => return self.show_error(error, cx),
            Answer::Cached(_) | Answer::Failed => {
                return self.show_error(UiText::InternalError, cx);
            }
        };
        for file in plan.files.iter().rev() {
            let path = file.path.clone();
            let question = FileColorsRequest {
                path: path.clone(),
                from_tabs: false,
                text: Some(file.snapshot.clone()),
            };
            cx.ask::<Highlighting>(
                question,
                RequestSlot::for_file(COLORS, &path),
                move |reply| SymbolRenameMsg::ColorsReceived {
                    serial,
                    path: path.clone(),
                    reply,
                },
            );
        }
        self.plan = Some(ColoredPlan {
            plan,
            colors: HashMap::new(),
        });
    }

    /// Когда известны цвета всех файлов, показывает предпросмотр. Если других мест нет, заменяет
    /// сразу.
    fn colors_received(
        &mut self,
        (serial, path): (u64, PathBuf),
        reply: Reply<FileLineColors>,
        cx: &mut Cx<Self>,
    ) {
        let Some(colored) = self.plan.as_mut().filter(|_| serial == self.serial) else {
            return;
        };
        let colors = match reply {
            Reply::Answered(colors) => colors,
            Reply::Withdrawn | Reply::ServiceReset => None,
        };
        colored.colors.insert(path, colors);
        if colored.colors.len() < colored.plan.files.len() {
            return;
        }
        let Some((ColoredPlan { mut plan, colors }, rename_field)) =
            (self.plan.take()).zip(self.field.remove(&(), cx))
        else {
            return;
        };
        let languages = (cx.read::<Languages>(&()))
            .map(|languages| languages.files().clone())
            .unwrap_or_default();
        for file in &mut plan.files {
            file.sort_places(colors[&file.path].as_deref(), &languages);
        }
        // Имя, на котором стоит поле, переименовывают всегда, где бы оно ни стояло.
        let at = rename_field.start;
        let own_path = &rename_field.request.path;
        if let Some(own_place) = plan.place_at(own_path, at) {
            own_place.is_checked = true;
        }
        let is_here = |file: &PlannedFile| file.path == *own_path;
        let is_elsewhere = plan.files.iter().any(|file| {
            let in_text = |place: &PlannedPlace| place.kind == PlaceKind::Text && place.start != at;

            !is_here(file) || file.places.iter().any(in_text)
        });
        if !is_elsewhere {
            return self.prepare(plan, (own_path.clone(), at), cx);
        }
        let preview = Preview::new(rename_field, plan, colors);
        self.preview.insert((), preview, cx);
        cx.focus(PREVIEW_AREA);
    }

    /// Готовит отмеченные замены вне потока окна.
    fn prepare(&mut self, plan: RenamePlan, own_caret: (PathBuf, TextPosition), cx: &mut Cx<Self>) {
        let serial = self.serial;
        let query = Query::new(WorkQueue::Reads, move |_| plan.prepare_rename(&own_caret));
        let query = query
            .in_slot(PLAN)
            .shown(UiText::WorkSaving, WorkRank::Requested);
        cx.query(query, move |answer| {
            SymbolRenameMsg::Prepared(serial, answer)
        });
    }

    /// Правит открытые тексты, каждый одной записью отмены, и пишет закрытые файлы. Если открытый
    /// текст сменился или закрытый файл открыли, не правится ничего.
    fn apply(&mut self, serial: u64, answer: Answer<PreparedRename>, cx: &mut Cx<Self>) {
        if serial != self.serial {
            return;
        }
        // У каждой записи файлов свой итог и своя запись отмены.
        if self.writes.is_some() {
            self.waiting_rename = Some((serial, answer));
            return;
        }
        let Answer::Fresh(rename) = answer else {
            return fail(UiText::InternalError, cx);
        };
        let is_text_ready = |file: &RecordedFile| {
            let text = cx.read::<Text>(&file.path);
            let question = cx.read::<FileQuestion>(&(ComponentId::Disk, file.path.clone()));

            text.is_some_and(|text| text.revision() == file.old_snapshot.revision())
                && question.is_none()
        };
        let is_ready = rename.texts.iter().all(is_text_ready)
            && (rename.closed.iter()).all(|file| cx.read::<Text>(&file.entry().0).is_none());
        if !is_ready {
            return fail(UiText::FilesChangedMeanwhile, cx);
        }
        let is_shared = rename.texts.len() + rename.closed.len() > 1;
        self.writes = Some(PendingWrites {
            group: serial,
            files: rename.texts.len(),
            ..PendingWrites::default()
        });
        for text in &rename.texts {
            let (path, revision) = (text.path.clone(), text.old_snapshot.revision());
            let edits = text.changes.iter().rev();
            let edits = edits.map(|change| (change.old.0, change.old.1, change.new_text.clone()));
            let command = Command::ReplaceElsewhere(edits.collect());
            cx.send(match is_shared {
                true => TextsMsg::EditTogether {
                    path,
                    revision,
                    command,
                    group: serial,
                },
                false => TextsMsg::Edit {
                    path,
                    revision,
                    command,
                    reveal: false,
                },
            });
        }
        if let Some((path, at)) = rename.caret {
            cx.send(TextsMsg::MoveCaret {
                path,
                at: (at.line, at.column).into(),
                cause: JumpCause::NoHistory,
            });
        }
        // У одного открытого текста отмена своя. Когда открытых нет, отменяет кнопка уведомления.
        if is_shared || rename.texts.is_empty() {
            let record = RenameRecord {
                has_open_texts: !rename.texts.is_empty(),
                files: rename.texts,
                is_undone: false,
            };
            self.records.insert(serial, record);
        }
        self.write_files(rename.closed, cx);
    }

    fn write_files(&mut self, files: Vec<ClosedFile>, cx: &mut Cx<Self>) {
        for file in &files {
            let path = file.path().to_owned();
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
        let is_this = |file: &ClosedFile| file.path() == path;
        let Some(index) = writes.files_to_write.iter().position(is_this) else {
            return;
        };
        let file = writes.files_to_write.remove(index);
        let failure = |reason: Failure| reason.of(Phrase::OfFile(shown(visible_path(path))));
        match reply {
            Reply::Answered(DiskReply::ClosedFile(WriteResult::Done(_))) => {
                writes.files += 1;
                if writes.purpose == WritesPurpose::Rename
                    && let Some(record) = self.records.get_mut(&writes.group)
                {
                    record.files.push(file.record);
                }
            }
            // Файл удалён: согласие писать поверх создало бы его заново.
            Reply::Answered(DiskReply::ClosedFile(WriteResult::Refused(None))) => {
                writes
                    .errors
                    .push(Phrase::Gone(shown(visible_path(path))).into());
            }
            Reply::Answered(DiskReply::ClosedFile(WriteResult::Refused(stamp @ Some(_)))) => {
                match writes.purpose {
                    // Согласие будет на эту версию файла, а не на любую следующую.
                    WritesPurpose::Rename => writes.changed_files.push(ClosedFile {
                        write: ClosedFileWrite {
                            read_file: AskedFile(stamp),
                            ..file.write
                        },
                        ..file
                    }),
                    WritesPurpose::Restore { .. } => {
                        writes.errors.push(failure(UiText::ChangedOnDisk.into()));
                    }
                }
            }
            Reply::Answered(DiskReply::ClosedFile(WriteResult::ReadOnly { .. })) => {
                writes.errors.push(failure(UiText::ReadOnlyFile.into()));
            }
            Reply::Answered(DiskReply::ClosedFile(WriteResult::Unencodable(character))) => {
                let message = Phrase::Unencodable(shown(visible_path(path)), character);
                writes.errors.push(message.into());
            }
            Reply::Answered(DiskReply::ClosedFile(WriteResult::Failed(error))) => {
                writes.errors.push(failure(error));
            }
            Reply::Answered(DiskReply::Settings(_)) | Reply::Withdrawn | Reply::ServiceReset => {
                writes.errors.push(failure(UiText::InternalError.into()));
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
            let settled_writes = self
                .writes
                .as_ref()
                .filter(|it| it.files_to_write.is_empty());
            let Some(writes) = settled_writes else {
                return;
            };
            let (text, accept) = match writes.purpose {
                WritesPurpose::Rename => (
                    UiText::WriteOverChanges,
                    QuestionOption::danger(t(UiText::OverwriteForeign)),
                ),
                WritesPurpose::Restore { is_redo } => (
                    UiText::RestoreInChanged,
                    QuestionOption::new(t(match is_redo {
                        true => UiText::RenameAnyway,
                        false => UiText::RestoreName,
                    })),
                ),
            };
            let question = PopupQuestion {
                title: t(UiText::FileChangedOnDisk).into(),
                text: t(text).into(),
                files: writes.changed_files.iter().map(ClosedFile::entry).collect(),
                options: vec![QuestionOption::new(t(UiText::Skip)), accept],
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
        let done = self.done_text(&writes, cx);
        let (tone, failure) = match writes.errors.is_empty() {
            true => (Tone::Done, Failure::from(done)),
            false => {
                let done = done.into();
                let text = |failures| Phrase::NotReplaced { done, failures };

                (Tone::Error, Failure::joined(&writes.errors, text))
            }
        };
        let origin = Origin::new(ComponentId::SymbolRename, UiText::Rename);
        let mut notice = Notice {
            tone,
            ..Notice::failure(origin.clone(), failure)
        };
        // Клавишу отмены нажимают в тексте, а его среди изменённых нет.
        let needs_button = writes.purpose == WritesPurpose::Rename
            && self.records.contains_key(&writes.group)
            && !self.is_undone_by_key(writes.group)
            && writes.files > 0;
        if needs_button {
            notice.actions = vec![NoticeAction::new(UiText::RestoreName)];
        }
        let offered_groups = needs_button.then_some(writes.group).into_iter().collect();
        self.offers.offer(&origin, offered_groups);
        cx.tell_notice(notice);
        if let Some(request) = self.waiting_restore.take() {
            self.restore(request, cx);
        }
        if let Some((serial, answer)) = self.waiting_rename.take() {
            self.apply(serial, answer, cx);
        }
    }

    /// Отменяет ли переименование `group` клавиша: о нём помнит история хотя бы одного текста.
    fn is_undone_by_key(&self, group: u64) -> bool {
        (self.records.get(&group)).is_some_and(|record| record.has_open_texts)
    }

    /// Итог записи одной строкой.
    fn done_text(&self, writes: &PendingWrites, cx: &Cx<Self>) -> Phrase {
        let files = writes.files;
        match writes.purpose {
            WritesPurpose::Restore { is_redo: false } => Phrase::RenameUndone(files),
            WritesPurpose::Restore { is_redo: true } => Phrase::RenameRedone(files),
            WritesPurpose::Rename => Phrase::Renamed {
                files,
                // Одним разом отменяется только переименование в нескольких файлах.
                undo: match self.is_undone_by_key(writes.group) {
                    true => shown(cx.style().keys.get(KeyAction::EditUndo)),
                    false => "".into(),
                },
            },
        }
    }

    fn overwrite_answered(&mut self, reply: Reply<PopupAnswer>, cx: &mut Cx<Self>) {
        let Some(writes) = &mut self.writes else {
            return;
        };
        let changed_files = std::mem::take(&mut writes.changed_files);
        if let Reply::Answered(PopupAnswer::Button { option: APPLY, .. }) = reply {
            return self.write_files(changed_files, cx);
        }
        let skipped_files = changed_files.iter().map(|file| {
            let path = Phrase::OfFile(shown(visible_path(file.path())));

            Failure::from(UiText::ChangedOnDisk).of(path)
        });
        writes.errors.extend(skipped_files);
        self.finish_writes(cx);
    }
}

impl Component for SymbolRename {
    const ID: ComponentId = ComponentId::SymbolRename;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Text,
        ViewTypeId::ShownFiles,
        ViewTypeId::Project,
    ];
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
            SymbolRenameMsg::PlacesForeseen { serial, reply } => {
                self.places_foreseen(serial, &reply, cx);
            }
            SymbolRenameMsg::ColorsReceived {
                serial,
                path,
                reply,
            } => self.colors_received((serial, path), reply, cx),
            SymbolRenameMsg::Prepared(serial, answer) => self.apply(serial, answer, cx),
            SymbolRenameMsg::Restore(request) => self.restore(request, cx),
            SymbolRenameMsg::RestoreEdited(request) => self.restore_edited(&request, cx),
            SymbolRenameMsg::Restored(answer) => self.restored(answer, cx),
            SymbolRenameMsg::FileWritten(path, reply) => self.file_written(&path, reply, cx),
            SymbolRenameMsg::OverwriteAnswered(reply) => self.overwrite_answered(reply, cx),
            SymbolRenameMsg::Pasted(serial, clipboard) => match clipboard {
                Ok(Some(clip)) if serial == self.serial => self.edit(cx, |field, _| {
                    field.paste(&clip.text);

                    FieldOutcome::Edited
                }),
                Ok(_) => {}
                Err(error) => cx.tell_failure(UiText::Paste, error.of(UiText::Clipboard)),
            },
        }
    }

    /// Нажата кнопка уведомления: переименование отменяется.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        if let Event::Status(StatusEvent::ActionChosen { origin, action }) = event
            && origin.component == ComponentId::SymbolRename
            && let Some(group) = self.offers.chosen(origin, *action)
        {
            let request = RestoreRequest {
                group,
                path: PathBuf::new(),
                is_redo: false,
            };
            self.restore(request, cx);
        }
    }

    /// Поле закрывается, если имя в тексте уже могло уехать или показан другой файл, предпросмотр -
    /// если закрыт текст, из которого он открыт. С другим проектом переименования забываются.
    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        if let ViewId::Project(()) = view_id {
            self.records.clear();
            self.waiting_restore = None;
            self.waiting_rename = None;
        }
        let is_preview_lost = (self.preview.get(&()))
            .is_some_and(|preview| cx.read::<Text>(preview.own_path()).is_none());
        if is_preview_lost {
            self.preview.remove(&(), cx);
        }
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

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match area {
            AreaId::RenamePreview => self.preview_input(input, cx),
            _ => self.field_input(input, cx),
        }
    }

    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        match area {
            AreaId::RenamePreview => self.preview_hit_test(at, now, views),
            _ => self.field_hit_test(at, now, views),
        }
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        match area {
            AreaId::RenamePreview => self.paint_preview(rect, now, (style, views), out),
            _ => self.paint_field(now, style, views, out),
        }
    }

    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        Some(Deadline {
            at: self.preview.get(&())?.animation_end(now)?,
            redraw: RedrawNeed::UntilDeadline,
            name: PREVIEW_DEADLINE,
        })
    }

    /// Поле и предпросмотр закрываются. Начатая запись файлов идёт до конца, но её итога не будет.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = SymbolRename {
            serial: self.serial + 1,
            records: std::mem::take(&mut self.records),
            offers: std::mem::take(&mut self.offers),
            ..SymbolRename::default()
        };
    }
}
