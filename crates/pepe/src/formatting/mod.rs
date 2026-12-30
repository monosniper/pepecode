//! Форматирование текста по команде и при сохранении: выбирает по настройкам языка, чем
//! форматировать, просит сервер языка или программу и вносит итог одной правкой.

pub mod msg;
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
    infra::failure::Failure,
    infra::util::{name, path_after_move},
};
use pepe_ui::{
    draw::parts::Tone,
    text::{Phrase, UiText, Wording, shown},
};
use view::{formats_ranges, selected_lines, server_name, source_name};

use crate::{
    config::view::{FileFormat, FormatSettings, Language, Languages},
    disk::{
        msg::{DiskEvent, Overwrite},
        view::PendingWrite,
    },
    exec::{
        Component, ComponentId, Cx, Deadline, Event, RedrawNeed, Reply, ViewId, ViewReader,
        ViewTypeId,
        view::{EDITOR, WorkRank},
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    file_ops::msg::FileOpsEvent,
    panes::view::ShownFiles,
    servers::{
        Servers,
        msg::{NoAnswerReason, QuestionKind, ServerQuestion, ServerResponse},
    },
    settings_screen::msg::SettingsScreenMsg,
    status::msg::{Notice, NoticeAction, Offers, Origin, StatusEvent, StatusMsg},
    system::ServerAnswer,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Caret, Text, edit_refusal},
    },
    unsaved_changes::msg::UnsavedChangesMsg,
};

const FORMAT: &str = "format";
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
        reason: Wording,
        module: Option<usize>,
    },
    Failed(FormatError),
    TextChanged,
}

/// Что предлагает сообщение о форматировании.
#[derive(Clone, Debug)]
enum Offer {
    /// Открыть форматирование языка этого модуля в настройках.
    SetUp(usize),
    /// Поставить курсор на строку.
    ToLine(PathBuf, usize),
}

#[derive(Default)]
pub struct Formatting {
    runs: BTreeMap<PathBuf, Run>,
    serial: u64,
    /// Действия, предложенные сообщениями о форматировании.
    offers: Offers<Offer>,
    /// Что сказать о файле, когда он запишется: форматирование перед записью не удалось.
    notes_after_save: BTreeMap<PathBuf, Failure>,
}

views_from_state! { Formatting {} }

/// Почему сервер не отформатировал, словами.
fn server_refusal(reason: NoAnswerReason) -> Result<UiText, Failure> {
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

/// Форматирование файла `path`.
fn origin(path: &Path) -> Origin {
    Origin::new(ComponentId::Formatting, UiText::WorkFormatting).about(path)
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
        if let Some(refusal) = edit_refusal(&path, &cx.views()) {
            return cx.refuse(refusal);
        }
        let selection = cx.read::<Caret>(&path).and_then(|caret| caret.selection);
        cx.send(StatusMsg::Withdraw(origin(&path)));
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
        let query = query
            .in_slot(slot)
            .shown(UiText::WorkFormatting, WorkRank::Requested);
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
                reason: UiText::FileHasNoLanguage.into(),
                module: None,
            });
        };
        let is_enabled =
            (cx.read::<Languages>(&())).is_some_and(|languages| languages.has(language));
        let no_server = || match server_name(language, &cx.views()) {
            Some(server) => Phrase::ServerIsOff(shown(server)).into(),
            None => UiText::NoLanguageServer.into(),
        };
        let reason = match source {
            Some(FormatSource::Off) => UiText::FormatIsOff.into(),
            Some(FormatSource::Server) if !is_enabled => {
                Phrase::NoProgramEither(no_server()).into()
            }
            None => Phrase::NoProgramEither(no_server()).into(),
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
            let failure = match refusal {
                Refusal::Nothing { reason, .. } => reason.into(),
                Refusal::Failed(error) => error.failure,
                Refusal::TextChanged => UiText::TextChangedMeanwhile.into(),
            };
            let note = failure.of(UiText::SavedNotFormatted);
            self.notes_after_save.insert(path.to_owned(), note);

            return cx.send(TextsMsg::SaveFormatted {
                path: path.to_owned(),
                overwrite,
            });
        }
        let (notice, offer) = match refusal {
            Refusal::TextChanged => {
                let failure = Failure::from(UiText::TextChangedMeanwhile);
                let notice = Notice::failure(origin(path), failure.of(UiText::NotFormatted));

                (notice, None)
            }
            Refusal::Nothing {
                subject,
                reason,
                module,
            } => {
                let subject = shown(subject);
                let text = Wording::from(Phrase::NothingFormats(subject.clone())).because(reason);
                let label = Phrase::SetUpFormatting(subject);

                (
                    Notice::new(origin(path), Tone::Warning, text),
                    module.map(|module| (label, Offer::SetUp(module))),
                )
            }
            Refusal::Failed(error) => {
                let title = Wording::from(Phrase::NotFormatted(shown(&run.source)));
                let line = error.line.map(|line| line + 1);
                // Что сказала программа, показывают подробности.
                let reason =
                    line.map_or(error.failure.text, |line| Phrase::ErrorAtLine(line).into());
                let untouched = Phrase::TextUntouched(reason.into());
                let detail = match error.output.is_empty() {
                    true => error.failure.detail.unwrap_or_default(),
                    false => error.output.into(),
                };
                let failure = Failure::new(title.because(untouched), detail);
                let notice = Notice::failure(origin(path), failure);
                let to_line = |line| {
                    let place = Offer::ToLine(path.to_owned(), line - 1);

                    (Phrase::ToLine(line), place)
                };

                (
                    notice.with_output_button(UiText::ProgramOutput),
                    line.map(to_line),
                )
            }
        };
        let (label, offer) = offer.unzip();
        self.offers
            .offer(&notice.origin, offer.into_iter().collect());
        cx.tell_notice(Notice {
            actions: label.map(NoticeAction::new).into_iter().collect(),
            ..notice
        });
    }

    /// Выбрано действие с номером `action` в сообщении о деле `origin`.
    fn offer_chosen(&mut self, origin: &Origin, action: usize, cx: &mut Cx<Self>) {
        match self.offers.chosen(origin, action) {
            None => {}
            Some(Offer::SetUp(module)) => cx.send(SettingsScreenMsg::ShowFormat(module)),
            Some(Offer::ToLine(path, line)) => {
                cx.focus(EDITOR);
                cx.send(TextsMsg::MoveCaret {
                    path,
                    at: (line, 0).into(),
                    cause: JumpCause::Jump,
                });
            }
        }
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
            Answer::Failed => Err(UiText::InternalError.into()),
        };
        let edits = match result {
            Ok(edits) => edits,
            Err(error) => return self.refuse(&path, &run, Refusal::Failed(error), cx),
        };
        let revision = cx.read::<Text>(&path).map(|text| text.revision());
        if revision.is_none() {
            return;
        }
        if revision != Some(run.revision) || edit_refusal(&path, &cx.views()).is_some() {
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
            source: shown(run.source),
            lines: line_count,
        };
        match run.purpose {
            Purpose::Asked => cx.tell_notice(Notice::new(origin(&path), Tone::Done, message)),
            Purpose::Save(overwrite) => {
                if line_count > 0 {
                    cx.tell_notice(Notice::new(origin(&path), Tone::Done, message));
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
                        reason: reason.into(),
                        module: Some(format.language.module()),
                    },
                    (Ok(reason), None) => Refusal::Failed(reason.into()),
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
                let reason = Refusal::Failed(UiText::ServerNotReady.into());
                self.refuse(&path, &run, reason, cx);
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
        if let Event::Status(StatusEvent::ActionChosen { origin, action }) = event
            && origin.component == ComponentId::Formatting
        {
            self.offer_chosen(origin, *action, cx);
        }
        if let Event::Disk(DiskEvent::Written { path, failure }) = event
            // Пока файл пишется снова, пояснение - о той записи, а не о кончившейся.
            && (failure.is_some() || cx.read::<PendingWrite>(path).is_none())
            && let Some(note) = self.notes_after_save.remove(path)
            && failure.is_none()
        {
            cx.tell_notice(Notice::failure(origin(path), note));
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

    fn next_deadline(&self, _: Instant, _: &ViewReader) -> Option<Deadline> {
        let save_at = self.runs.values().filter_map(|run| run.save_at).min();

        save_at.map(|at| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name: SAVE_DEADLINE,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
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
