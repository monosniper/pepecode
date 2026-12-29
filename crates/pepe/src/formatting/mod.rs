//! Форматирование текста по команде и при сохранении: выбирает по настройкам языка, чем
//! форматировать, просит сервер языка или программу и вносит итог одной правкой.

pub mod msg;
mod toast;
pub mod view;

use std::{
    collections::BTreeMap,
    ops::Range,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use msg::FormattingMsg;
use pepe_core::{
    Command,
    diff::{TextEdits, text_edits},
};
use pepe_lib::{
    format::{self, FormatError, FormatJob, FormatSource},
    infra::{
        panics::internal_error,
        util::{name, path_after_move},
    },
};
use pepe_ui::{
    draw::{DrawList, UiStyle},
    text::{Phrase, UiText, t},
};
use toast::{FORMAT_TOAST, FormatToast, ToastAction, nothing_formats};
use view::{formats_ranges, selected_lines, server_name, source_name};

use crate::{
    config::view::{FileFormat, FormatSettings, Language, Languages},
    disk::{
        msg::{DiskEvent, Overwrite},
        view::PendingWrite,
    },
    exec::{
        Component, ComponentId, Cx, Deadline, Event, RedrawNeed, Reply, TrackedMap, ViewId,
        ViewReader, ViewTypeId,
        input::{HitInfo, Input},
        view::{Area, AreaId, Place, PlaceId, Point, Rect, WorkIndicator},
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    file_ops::msg::FileOpsEvent,
    panes::view::ShownFiles,
    servers::{
        Servers,
        msg::{NoAnswerReason, QuestionKind, ServerQuestion, ServerResponse},
    },
    status::msg::StatusMsg,
    system::ServerAnswer,
    texts::{
        msg::TextsMsg,
        view::{Caret, Text, is_read_only},
    },
    unsaved_changes::msg::UnsavedChangesMsg,
    vcs::view::OpenedRequest,
};

const FORMAT: &str = "format";
const TOAST_DEADLINE: &str = "уведомление о форматировании";
const SAVE_DEADLINE: &str = "ожидание сервера перед записью";
/// Сколько запись файла ждёт сервер языка: он бывает ещё не готов или ставится.
const SERVER_SAVE_LIMIT: Duration = Duration::from_secs(5);

/// Ради чего форматируют.
#[derive(Clone, Copy, Debug)]
enum Purpose {
    /// По команде.
    Asked,
    /// Перед записью: файл запишется, чем бы форматирование ни кончилось.
    Save(Overwrite),
}

/// Начатое форматирование текста.
struct Run {
    serial: u64,
    purpose: Purpose,
    revision: u64,
    /// Чем форматируют: имя для сообщений.
    source: String,
    /// Когда файл пора записать, не дожидаясь ответа.
    save_at: Option<Instant>,
}

/// Почему текст не отформатирован.
enum Refusal {
    /// Нечем: причина словами и модуль языка, который можно настроить.
    Nothing {
        subject: String,
        reason: String,
        module: Option<usize>,
    },
    Failed(FormatError),
    TextChanged,
}

#[derive(Default)]
pub struct Formatting {
    runs: BTreeMap<PathBuf, Run>,
    serial: u64,
    toast: TrackedMap<FormatToast>,
    /// Что сказать о файле, когда он запишется: форматирование перед записью не удалось.
    notes_after_save: BTreeMap<PathBuf, String>,
}

views_from_state! { Formatting {
    toast: FormatToast[id: ()] => {
        Area(FORMAT_TOAST),
        Place(PlaceId { area: FORMAT_TOAST, parent: FORMAT_TOAST }),
    }
} }

/// Почему сервер не отформатировал, словами.
fn server_refusal(reason: NoAnswerReason) -> Result<UiText, String> {
    Ok(match reason {
        NoAnswerReason::NoServer => UiText::NoLanguageServer,
        NoAnswerReason::NoProject => UiText::ServerNoProject,
        NoAnswerReason::Unable | NoAnswerReason::NotTrigger => UiText::ServerCannotFormat,
        NoAnswerReason::NotReady => UiText::ServerNotReady,
        NoAnswerReason::Died => UiText::ServerDied,
        NoAnswerReason::Stale => UiText::TextChangedMeanwhile,
        NoAnswerReason::Failed(error) => return Err(error),
    })
}

/// Причина и напоминание, что текст прежний.
fn untouched_note(reason: &str) -> String {
    format!("{reason} · {}", t(UiText::TextNotTouched))
}

impl Formatting {
    /// Форматирует показанный текст. Пока его форматируют перед записью, новая просьба не нужна.
    fn format_shown(&mut self, cx: &mut Cx<Self>) {
        let active_path = cx.read::<ShownFiles>(&()).and_then(|shown| shown.active());
        let Some(path) = active_path.cloned() else {
            return;
        };
        let is_saving =
            (self.runs.get(&path)).is_some_and(|run| matches!(run.purpose, Purpose::Save(_)));
        if is_saving {
            return;
        }
        // Чужой код не запускает программ своего проекта.
        let is_foreign = cx
            .read::<OpenedRequest>(&())
            .is_some_and(|request| path.starts_with(&request.worktree));
        if is_foreign || is_read_only(&path, &cx.views()) {
            return cx.refuse(UiText::EditNotEditable);
        }
        let selection = cx.read::<Caret>(&path).and_then(|caret| caret.selection);
        self.toast.remove(&(), cx);
        self.start(&path, selection.map(selected_lines), Purpose::Asked, cx);
    }

    /// Форматирует текст `path` или его строки `lines`.
    fn start(
        &mut self,
        path: &PathBuf,
        lines: Option<Range<usize>>,
        purpose: Purpose,
        cx: &mut Cx<Self>,
    ) {
        let Some(text) = cx.read::<Text>(path) else {
            return;
        };
        self.serial += 1;
        let serial = self.serial;
        let mut run = Run {
            serial,
            purpose,
            revision: text.revision(),
            source: String::new(),
            save_at: None,
        };
        let format = cx
            .read::<FormatSettings>(&())
            .and_then(|settings| settings.of_file(path));
        let (source, language) = match self.source(path, format, cx) {
            Ok(found) => found,
            Err(refusal) => return self.refuse(path, &run, refusal, cx),
        };
        run.source = source_name(&source, language, &cx.views());
        run.save_at = (source == FormatSource::Server && matches!(purpose, Purpose::Save(_)))
            .then_some(cx.now + SERVER_SAVE_LIMIT);
        self.runs.insert(path.clone(), run);
        let lines = lines.filter(|_| formats_ranges(&source, language, &cx.views()));
        let slot = RequestSlot::for_file(FORMAT, path);
        let path = path.clone();
        if source == FormatSource::Server {
            let question = ServerQuestion {
                path: path.clone(),
                revision: text.revision(),
                kind: QuestionKind::Format {
                    lines,
                    indentation: text.indentation,
                },
            };

            return cx.ask::<Servers>(question, slot, move |reply| {
                let path = path.clone();

                FormattingMsg::ServerAnswered {
                    path,
                    serial,
                    reply,
                }
            });
        }
        let job = FormatJob {
            source,
            root: cx.views().project().cloned(),
            text: text.snapshot.clone(),
            lines,
        };
        let query = Query::new(WorkQueue::Programs, move |system| {
            let formatted = system.format(&job)?;

            Ok(text_edits(&job.text, &formatted))
        });
        let query = query.in_slot(slot).indicator(WorkIndicator::Formatting);
        cx.query(query, move |answer| FormattingMsg::Finished {
            path: path.clone(),
            serial,
            answer,
        });
    }

    /// Чем форматировать файл `path`.
    fn source(
        &self,
        path: &Path,
        format: Option<FileFormat>,
        cx: &Cx<Self>,
    ) -> Result<(FormatSource, Language), Refusal> {
        let Some(FileFormat {
            language, source, ..
        }) = format
        else {
            return Err(Refusal::Nothing {
                subject: name(path),
                reason: t(UiText::FileHasNoLanguage).into(),
                module: None,
            });
        };
        let is_enabled =
            (cx.read::<Languages>(&())).is_some_and(|languages| languages.has(language));
        let no_server = || match server_name(language, &cx.views()) {
            Some(server) => Phrase::ServerIsOff(&server).to_string(),
            None => t(UiText::NoLanguageServer).to_owned(),
        };
        let reason = match source {
            Some(FormatSource::Off) => t(UiText::FormatIsOff).to_owned(),
            Some(FormatSource::Server) if !is_enabled => {
                format!("{}, {}", no_server(), t(UiText::NoFormatProgram))
            }
            None => format!("{}, {}", no_server(), t(UiText::NoFormatProgram)),
            Some(source) => return Ok((source, language)),
        };

        Err(Refusal::Nothing {
            subject: language.title().into(),
            reason,
            module: Some(language.module()),
        })
    }

    /// Говорит, почему текст не отформатирован. Перед записью это скажет строка статуса, когда файл
    /// запишется.
    fn refuse(&mut self, path: &Path, run: &Run, refusal: Refusal, cx: &mut Cx<Self>) {
        if let Purpose::Save(overwrite) = run.purpose {
            let reason = match refusal {
                Refusal::Nothing { reason, .. } => reason,
                Refusal::Failed(error) => error.message,
                Refusal::TextChanged => t(UiText::TextChangedMeanwhile).into(),
            };
            let note = Phrase::SavedNotFormatted(&reason).to_string();
            self.notes_after_save.insert(path.to_owned(), note);

            return cx.send(TextsMsg::SaveFormatted {
                path: path.to_owned(),
                overwrite,
            });
        }
        let source = &run.source;
        let toast = match refusal {
            Refusal::TextChanged => {
                let reason = t(UiText::TextChangedMeanwhile);

                return cx.send(StatusMsg::Fail(Phrase::NotFormatted(&reason).to_string()));
            }
            Refusal::Nothing {
                subject,
                reason,
                module,
            } => nothing_formats(&subject, &reason, module, cx.now),
            Refusal::Failed(error) => {
                let title = Phrase::NotFormatted(source).to_string();
                let line = error.line.map(|line| line + 1);
                let note = match line {
                    Some(line) => Phrase::ErrorAtLine {
                        line,
                        error: &error.message,
                    }
                    .to_string(),
                    None => error.message,
                };
                let to_line = line.map(|line| {
                    (
                        Phrase::ToLine(line).to_string(),
                        ToastAction::ToLine(path.to_owned(), line - 1),
                    )
                });
                let show_output = (!error.output.is_empty()).then(|| {
                    let action = ToastAction::ShowOutput {
                        title: title.clone(),
                        output: error.output,
                    };

                    (t(UiText::ProgramOutput).to_owned(), action)
                });

                FormatToast {
                    is_error: true,
                    title,
                    note: untouched_note(&note),
                    actions: to_line.into_iter().chain(show_output).collect(),
                    closes_at: None,
                }
            }
        };
        self.toast.insert((), toast, cx);
    }

    /// Начатое форматирование текста `path`, если его ждут.
    fn take_run(&mut self, path: &PathBuf, serial: u64) -> Option<Run> {
        let is_awaited = self.runs.get(path).is_some_and(|run| run.serial == serial);

        is_awaited.then(|| self.runs.remove(path)).flatten()
    }

    /// Вносит правки одной командой: одна отмена возвращает прежний текст, а курсор и выделение
    /// остаются у своих слов.
    fn apply_result(
        &mut self,
        (path, serial): (PathBuf, u64),
        answer: Answer<Result<TextEdits, FormatError>>,
        cx: &mut Cx<Self>,
    ) {
        let Some(run) = self.take_run(&path, serial) else {
            return;
        };
        let result = match answer {
            Answer::Fresh(result) | Answer::Cached(result) => result,
            Answer::Failed => Err(internal_error().to_owned().into()),
        };
        let edits = match result {
            Ok(edits) => edits,
            Err(error) => return self.refuse(&path, &run, Refusal::Failed(error), cx),
        };
        let revision = cx.read::<Text>(&path).map(|text| text.revision());
        if revision.is_none() {
            return;
        }
        if revision != Some(run.revision) || is_read_only(&path, &cx.views()) {
            return self.refuse(&path, &run, Refusal::TextChanged, cx);
        }
        let TextEdits { edits, line_count } = edits;
        if !edits.is_empty() {
            if let Purpose::Save(_) = run.purpose {
                cx.send(UnsavedChangesMsg::Reformatting(path.clone()));
            }
            cx.send(TextsMsg::Edit {
                path: path.clone(),
                revision: run.revision,
                command: Command::ReplaceElsewhere(edits),
                reveal: false,
            });
        }
        let message = Phrase::Formatted {
            source: &run.source,
            lines: line_count,
        };
        match run.purpose {
            Purpose::Asked => cx.send(StatusMsg::Done(message.to_string())),
            Purpose::Save(overwrite) => {
                if line_count > 0 {
                    cx.send(StatusMsg::Done(message.to_string()));
                }
                cx.send(TextsMsg::SaveFormatted { path, overwrite });
            }
        }
    }

    /// Сервер прислал правки или отказался. Правки сводятся к изменённым словам вне потока окна.
    fn server_answered(
        &mut self,
        (path, serial): (PathBuf, u64),
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        if self.runs.get(&path).is_none_or(|run| run.serial != serial) {
            return;
        }
        let answer = match reply {
            Reply::Answered(ServerResponse::Fresh(answer) | ServerResponse::Cached(answer)) => {
                Ok(answer)
            }
            Reply::Answered(ServerResponse::Refused(reason)) => Err(server_refusal(reason)),
            _ => Err(Ok(UiText::ServerDied)),
        };
        let edits = match answer {
            Ok(text_answer) => match &*text_answer.answer {
                ServerAnswer::Formatted(edits) => edits.clone(),
                _ => return,
            },
            Err(reason) => {
                let Some(run) = self.take_run(&path, serial) else {
                    return;
                };
                let format =
                    (cx.read::<FormatSettings>(&())).and_then(|settings| settings.of_file(&path));
                let refusal = match (reason, format) {
                    (Ok(reason), Some(format)) => Refusal::Nothing {
                        subject: format.language.title().into(),
                        reason: t(reason).into(),
                        module: Some(format.language.module()),
                    },
                    (Ok(reason), None) => Refusal::Failed(t(reason).to_owned().into()),
                    (Err(error), _) => Refusal::Failed(error.into()),
                };

                return self.refuse(&path, &run, refusal, cx);
            }
        };
        let Some(text) = cx.read::<Text>(&path).map(|text| text.snapshot.clone()) else {
            self.runs.remove(&path);
            return;
        };
        let query = Query::new(WorkQueue::Programs, move |_| {
            let formatted = format::with_edits(&text, &edits);

            Ok(text_edits(&text, &formatted))
        });
        let slot = RequestSlot::for_file(FORMAT, &path);
        cx.query(query.in_slot(slot), move |answer| FormattingMsg::Finished {
            path: path.clone(),
            serial,
            answer,
        });
    }

    /// Записывает как есть файлы, которые не дождались сервера.
    fn save_overdue(&mut self, cx: &mut Cx<Self>) {
        let is_overdue = |run: &Run| run.save_at.is_some_and(|at| at <= cx.now);
        let overdue_paths: Vec<PathBuf> = (self.runs.iter())
            .filter(|(_, run)| is_overdue(run))
            .map(|(path, _)| path.clone())
            .collect();
        for path in overdue_paths {
            cx.cancel(RequestSlot::for_file(FORMAT, &path));
            if let Some(run) = self.runs.remove(&path) {
                let reason = t(UiText::ServerNotReady).to_owned();
                self.refuse(&path, &run, Refusal::Failed(reason.into()), cx);
            }
        }
    }

    /// Файл или директория `old` теперь `new`: итог форматирования относится к прежнему пути,
    /// поэтому ждавшие его файлы записываются как есть.
    fn save_moved(&mut self, old: &Path, new: &Path, cx: &mut Cx<Self>) {
        let moved_paths: Vec<(PathBuf, PathBuf)> = (self.runs.keys())
            .filter_map(|path| Some((path.clone(), path_after_move(path, old, new)?)))
            .collect();
        for (old_path, path) in moved_paths {
            cx.cancel(RequestSlot::for_file(FORMAT, &old_path));
            if let Some(Run {
                purpose: Purpose::Save(overwrite),
                ..
            }) = self.runs.remove(&old_path)
            {
                cx.send(TextsMsg::SaveFormatted { path, overwrite });
            }
        }
    }

    /// Записывает файлы, которые форматировались перед записью: итога уже не будет.
    fn save_waiting(&mut self, cx: &mut Cx<Self>) {
        for (path, run) in std::mem::take(&mut self.runs) {
            if let Purpose::Save(overwrite) = run.purpose {
                cx.send(TextsMsg::SaveFormatted { path, overwrite });
            }
        }
    }
}

impl Component for Formatting {
    const ID: ComponentId = ComponentId::Formatting;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::Text];
    type Msg = FormattingMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: FormattingMsg, cx: &mut Cx<Self>) {
        match msg {
            FormattingMsg::Format => self.format_shown(cx),
            FormattingMsg::BeforeSave { path, overwrite } => {
                // Запись уже ждёт форматирования: согласия обеих просьб складываются.
                if let Some(Run {
                    purpose: Purpose::Save(waiting_overwrite),
                    ..
                }) = self.runs.get_mut(&path)
                {
                    *waiting_overwrite = waiting_overwrite.or(overwrite);
                    return;
                }
                self.start(&path, None, Purpose::Save(overwrite), cx);
            }
            FormattingMsg::Finished {
                path,
                serial,
                answer,
            } => self.apply_result((path, serial), answer, cx),
            FormattingMsg::ServerAnswered {
                path,
                serial,
                reply,
            } => self.server_answered((path, serial), reply, cx),
        }
    }

    /// Файл записан без форматирования: говорит почему. О неудавшейся записи скажет `Status`.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        if let Event::FileOps(FileOpsEvent::Moved { old, new }) = event {
            self.save_moved(old, new, cx);
        }
        if let Event::Disk(DiskEvent::Written { path, failure }) = event
            // Пока файл пишется снова, пояснение - о той записи, а не о кончившейся.
            && (failure.is_some() || cx.read::<PendingWrite>(path).is_none())
            && let Some(note) = self.notes_after_save.remove(path)
            && failure.is_none()
        {
            cx.send(StatusMsg::Fail(note));
        }
    }

    /// Текст закрыт: форматировать больше нечего.
    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        if let ViewId::Text(path) = view_id
            && cx.read::<Text>(path).is_none()
        {
            self.notes_after_save.remove(path);
            if self.runs.remove(path).is_some() {
                cx.cancel(RequestSlot::for_file(FORMAT, path));
            }
        }
    }

    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        self.toast_input(input, cx);
    }

    fn hit_test(&self, _: &AreaId, at: Point, _: Instant, views: &ViewReader) -> Option<HitInfo> {
        self.toast_hit_test(at, views)
    }

    fn paint(
        &self,
        _: &AreaId,
        rect: Rect,
        _: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        self.toast_paint(rect, (style, views), out);
    }

    fn next_deadline(&self, _: Instant, _: &ViewReader) -> Option<Deadline> {
        let toast_end = self.toast.get(&()).and_then(|toast| toast.closes_at);
        let save_at = self.runs.values().filter_map(|run| run.save_at).min();
        let deadlines = [(toast_end, TOAST_DEADLINE), (save_at, SAVE_DEADLINE)];
        let nearest = (deadlines.into_iter()).filter_map(|(at, name)| Some((at?, name)));

        nearest.min().map(|(at, name)| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        let is_over = |toast: &FormatToast| toast.closes_at.is_some_and(|at| at <= cx.now);
        if self.toast.get(&()).is_some_and(is_over) {
            self.toast.remove(&(), cx);
        }
        self.save_overdue(cx);
    }

    /// Ждавшие форматирования файлы записываются как есть.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Formatting {
            runs: std::mem::take(&mut self.runs),
            serial: self.serial,
            ..Formatting::default()
        };
        self.save_waiting(cx);
    }
}
