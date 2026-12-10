//! Тексты строки статуса и шапок: фоновая работа, выделение, шапка панели файлов, шаги
//! просмотра ветки, итоги записи.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use crate::text::{CountNoun, Phrase, Text, t};
use crate::{
    app::App,
    search::prompt::{Prompt, PromptKind},
};
use crate::{files::save::SaveError, paint::Tone};

/// Фоновая работа: пока она идёт, её подпись - в строке статуса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum BackgroundWork {
    Opening,
    Listing,
    Saving,
    Choosing,
    Searching,
    Replacing,
    SavingSettings,
    Chatting,
    Branching,
    Viewing,
    Switching,
    Connecting,
    Defining,
    Providing,
    Indexing,
    Referencing,
    ReadingVideoFrame,
    Moving,
    Copying,
    CheckingEnvironment,
    Installing,
}

impl BackgroundWork {
    /// Короткая подпись работы в строке статуса.
    pub(crate) fn label(self) -> &'static str {
        match self {
            BackgroundWork::Opening => t(Text::WorkOpening),
            BackgroundWork::Listing => t(Text::WorkListing),
            BackgroundWork::Saving => t(Text::WorkSaving),
            BackgroundWork::Choosing => t(Text::WorkChoosing),
            BackgroundWork::Searching => t(Text::WorkSearching),
            BackgroundWork::Replacing => t(Text::WorkReplacing),
            BackgroundWork::SavingSettings => t(Text::WorkSavingSettings),
            BackgroundWork::Chatting => "Claude",
            BackgroundWork::Branching => t(Text::WorkBranching),
            BackgroundWork::Viewing => t(Text::WorkViewing),
            BackgroundWork::Switching => t(Text::WorkSwitching),
            BackgroundWork::Connecting => t(Text::WorkConnecting),
            BackgroundWork::Defining => t(Text::WorkDefining),
            BackgroundWork::Providing => t(Text::WorkProviding),
            BackgroundWork::Indexing => t(Text::WorkIndexing),
            BackgroundWork::Referencing => t(Text::WorkReferencing),
            BackgroundWork::ReadingVideoFrame => t(Text::WorkReadingVideoFrame),
            BackgroundWork::Moving => t(Text::WorkMoving),
            BackgroundWork::Copying => t(Text::WorkCopying),
            BackgroundWork::CheckingEnvironment => t(Text::WorkCheckingEnvironment),
            BackgroundWork::Installing => t(Text::WorkInstalling),
        }
    }
}

/// Кадры знака фоновой работы и время одного кадра.
const SPINNER: [char; 4] = ['|', '/', '-', '\\'];
const SPIN: Duration = Duration::from_millis(120);

impl App {
    /// Высота шапки панели файлов: без проекта шапки нет.
    pub(crate) fn head_height(&self, scale: f32) -> usize {
        match self.files.has_project() {
            true => crate::paint::footer_height(scale),
            false => 0,
        }
    }

    /// Шапка панели файлов: дерево проекта и, в окне просмотра, изменённые файлы; над списком
    /// найденного - дерево и список. Кнопка нового файла - над деревом проекта. Без проекта
    /// шапки нет.
    pub(crate) fn head(&self) -> PanelHead {
        if !self.files.has_project() {
            return PanelHead::default();
        }
        let files = (t(Text::Files).to_owned(), None);
        let reviewed = self.review.label().is_some() && self.review.base().is_some();
        let second = match reviewed {
            true => (
                t(Text::Changes).to_owned(),
                Some(self.review.reviewed_files()),
            ),
            false => (t(Text::List).to_owned(), Some(self.find.hits().len())),
        };
        let segments = match reviewed || self.find.listing() {
            true => vec![files, second],
            false => vec![files],
        };

        PanelHead {
            segments,
            on: usize::from(self.find.listing()),
            add: !reviewed && !self.find.listing(),
        }
    }

    /// Строка ввода на месте строки статуса: все, кроме окошек поиска в файле, по проекту,
    /// файлов и символов и поля имени в дереве.
    pub(crate) fn status_prompt(&self) -> Option<&Prompt> {
        let modal = self.find.asking(&[
            PromptKind::Grep,
            PromptKind::Find,
            PromptKind::File,
            PromptKind::Checkout,
            PromptKind::Branch,
        ]);
        // Имя нового и новое имя правятся в строке дерева.
        let tree = self.find.asking(&[PromptKind::Create, PromptKind::Rename]);

        // Значение настройки правится в поле на экране настроек.
        let inline = self.chrome.setup.shown.is_some() && self.find.asking(&[PromptKind::Gitlab]);

        self.find.prompt().filter(|_| !modal && !inline && !tree)
    }

    /// Идущая фоновая работа для строки статуса: подпись, проценты индексации и кадр кольца.
    fn job(&self) -> Option<(String, Option<u64>, usize)> {
        let (work, _) = self.busy.shown()?;
        let indexing = matches!(work, BackgroundWork::Indexing | BackgroundWork::Referencing);
        let percent = self.lsp.indexed().filter(|_| indexing);
        let turn = self.busy.spinner_frame().map_or(0, |(frame, _)| frame);

        Some((work.label().to_owned(), percent, turn))
    }

    /// Тексты строки статуса. При строке ввода слева - только её подпись (поле рисуется
    /// следом), справа - фоновая работа.
    pub(crate) fn status_line(&self) -> StatusLine {
        if let Some(prompt) = self.status_prompt() {
            return StatusLine {
                text: format!("{}: ", prompt.ask.label()),
                ..StatusLine::default()
            };
        }
        // Предупреждение о закрытии - от охраны записи, отказ записи - ошибкой.
        let notice = match (self.guard.notice(), &self.notice, self.guard.failure()) {
            (Some(warning), ..) => Some((warning.to_owned(), Tone::Plain)),
            (None, Some(notice), _) => Some((notice.clone(), self.tone)),
            (None, None, Some(failure)) => Some((failure.clone(), Tone::Error)),
            (None, None, None) => None,
        };
        let link = (notice.as_ref()).is_some_and(|(text, _)| *text == crate::infra::guard::NOTICE);
        let mut line = StatusLine {
            text: self.talk.permit_line().unwrap_or_default(),
            notice,
            link,
            job: self.job(),
            ..StatusLine::default()
        };
        let Some(editor) = self.tabs.shown() else {
            return line;
        };
        let path = editor.buffer().path();
        let path = crate::infra::util::relative(path, self.files.tree().root());
        let parts: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
        line.path = parts.join(" / ");
        if let Some(view) = self.viewers.pdf(editor.buffer().path()) {
            let pages = view.document.pages.len();
            line.position = Phrase::PageOf {
                page: view.current + 1,
                pages,
            }
            .to_string();
            return line;
        }
        if !editor.buffer().is_supported() {
            let view = self.viewers.picture(editor.buffer().path());
            let percent = self.picture_zoom().map(|zoom| zoom.scale * 100.0);
            line.position = view.map_or(String::new(), |view| {
                let percent = percent.map_or(String::new(), |percent| format!(" · {percent:.0}%"));
                let video =
                    (view.video.as_ref()).map_or(String::new(), |info| format!(" · {info}"));
                let picture = &view.picture;
                format!("{}x{}{video}{percent}", picture.width, picture.height)
            });
            return line;
        }
        if editor.caret_count() > 1 {
            let carets = Phrase::Count(CountNoun::Carets, editor.caret_count());
            line.items.push(carets.to_string());
        } else if let Some((start, end)) =
            editor.selection().filter(|_| self.find.prompt().is_none())
        {
            let selected = Phrase::Selected {
                chars: editor.selected_len(),
                lines: end.line - start.line + 1,
            };
            line.items.push(selected.to_string());
        }
        if let Some(language) = self.language(self.tabs.active()) {
            let server = (self.lsp.ready_command(language.module()))
                .and_then(|command| server_name(command));
            line.served = server.is_some();
            line.items.push(match server {
                Some(server) => format!("{} · {server}", language.title()),
                None => language.title().to_owned(),
            });
        }
        let ending = match editor.buffer().line_break() {
            "\r\n" => "CRLF",
            "\r" => "CR",
            _ => "LF",
        };
        let indent = match editor.indent_unit() {
            "\t" => t(Text::Tab).to_owned(),
            spaces => spaces.len().to_string(),
        };
        line.encoding = Some(line.items.len());
        line.items.push(editor.buffer().encoding().name());
        line.items.push(format!("{ending} · {indent}"));
        let cursor = editor.cursor();
        line.position = format!("{}:{}", cursor.line + 1, cursor.column + 1);

        line
    }
}

/// Шапка панели файлов: надписи переключателя со счётчиками, включённый, есть ли кнопка
/// нового файла.
#[derive(Default)]
pub(crate) struct PanelHead {
    pub(crate) segments: Vec<(String, Option<usize>)>,
    pub(crate) on: usize,
    pub(crate) add: bool,
}

impl PanelHead {
    pub(crate) fn view(&self) -> crate::paint::Head<'_> {
        crate::paint::Head {
            segments: &self.segments,
            on: self.on,
            add: self.add,
        }
    }
}

/// Тексты строки статуса, из которых рисуется `paint::Status`.
#[derive(Default)]
pub(crate) struct StatusLine {
    pub(crate) path: String,
    pub(crate) text: String,
    pub(crate) notice: Option<(String, Tone)>,
    /// Сообщение нажимается: открывает журнал или раздел окружения.
    pub(crate) link: bool,
    /// Фоновая работа: подпись, проценты, кадр кольца.
    pub(crate) job: Option<(String, Option<u64>, usize)>,
    pub(crate) items: Vec<String>,
    /// Номер пункта с кодировкой: он нажимается.
    pub(crate) encoding: Option<usize>,
    pub(crate) served: bool,
    pub(crate) position: String,
}

/// Имя языкового сервера по команде запуска: имя файла последнего слова не ключа.
fn server_name(command: &[std::ffi::OsString]) -> Option<String> {
    let word = command
        .iter()
        .rev()
        .find(|word| !word.to_string_lossy().starts_with('-'))?;
    let name = std::path::Path::new(word).file_name()?;

    Some(name.to_string_lossy().into_owned())
}

/// Записанные файлы, отказы с вопросом и отказ.
type SaveSummary = (
    Vec<(PathBuf, u64)>,
    Vec<(PathBuf, SaveError)>,
    Option<String>,
);

/// Итоги записи файлов: записанные (файл и состояние редактора, попавшее на диск), отказы
/// с вопросом (файл изменён на диске, знака нет в кодировке) и отказ. Отказ назван по первому
/// файлу; остальные сосчитаны, чтобы повторное сохранение не затёрло их молча.
pub(crate) fn tally(saved: Vec<(PathBuf, Result<u64, SaveError>)>) -> SaveSummary {
    let (mut written, mut asked, mut failures) = (Vec::new(), Vec::new(), Vec::new());
    for (path, result) in saved {
        match result {
            Ok(state) => written.push((path, state)),
            Err(SaveError::Changed) => {
                failures.push(Phrase::ChangedOutside(&path.display()).to_string());
                asked.push((path, SaveError::Changed));
            }
            Err(SaveError::Unencodable(sign)) => {
                failures.push(Phrase::Unencodable(&path.display(), sign).to_string());
                asked.push((path, SaveError::Unencodable(sign)));
            }
            Err(SaveError::Failed(error)) => {
                log!("{error}");
                failures.push(error);
            }
        }
    }
    let failure = match failures.len() {
        0 => None,
        1 => failures.pop(),
        count => Some(
            Phrase::NotWrittenFiles {
                first: &failures[0],
                count,
            }
            .to_string(),
        ),
    };

    (written, asked, failure)
}

impl App {
    /// Началась фоновая работа: её подпись стоит в строке статуса, пока не придёт её событие.
    pub(crate) fn begin(&mut self, work: BackgroundWork) {
        self.busy.start(work);
        self.redraw();
    }

    /// Показывает сообщение в строке статуса до следующего действия и пишет его в лог.
    pub(crate) fn show_notice(&mut self, notice: String) {
        self.notify(notice, Tone::Plain);
    }

    /// Сообщает об отказе или ошибке: красным со значком.
    pub(crate) fn fail(&mut self, notice: String) {
        self.notify(notice, Tone::Error);
    }

    /// Итог работы владельца: ошибка - в строку статуса, без неё - новый кадр.
    pub(crate) fn report(&mut self, failure: Option<String>) {
        match failure {
            Some(failure) => self.fail(failure),
            None => self.redraw(),
        }
    }

    /// Сообщает о сделанном: с галочкой.
    pub(crate) fn done(&mut self, notice: String) {
        self.notify(notice, Tone::Done);
    }

    fn notify(&mut self, notice: String, tone: Tone) {
        log!("сообщение: {notice}");
        (self.notice, self.tone) = (Some(notice), tone);
        self.redraw();
    }
}

impl crate::chrome::busy::Busy {
    /// Кадр вращающегося знака фоновой работы и время следующего кадра.
    pub(crate) fn spinner_frame(&self) -> Option<(usize, Instant)> {
        let since = self.since().filter(|_| !self.is_empty())?;
        let frame = (since.elapsed().as_millis() / SPIN.as_millis()) as u32;

        Some((frame as usize, since + SPIN * (frame + 1)))
    }
    /// Строки окна с шагами подготовки просмотра: пройденные, идущий `step` и предстоящие.
    pub(crate) fn steps(&self, step: usize) -> Vec<(String, String)> {
        let spent = self.spent(BackgroundWork::Viewing);
        let sign = SPINNER[self.spinner_frame().map_or(0, |(frame, _)| frame) % SPINNER.len()];
        let rows = crate::vcs::branch_review::STEPS
            .iter()
            .enumerate()
            .map(|(index, text)| match index.cmp(&step) {
                std::cmp::Ordering::Less => (format!("+ {text}"), String::new()),
                std::cmp::Ordering::Equal => (
                    format!("{sign} {text}…"),
                    Phrase::Seconds(&spent).to_string(),
                ),
                std::cmp::Ordering::Greater => (format!("  {text}"), String::new()),
            });

        rows.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_tells_messages_by_their_tone_and_work_by_a_short_label() {
        let (mut app, _events) = crate::app::tests::with_tab("tone.php", "<?php\n");
        app.fail("не распаковано: нет места".into());
        let line = app.status_line();
        assert_eq!(
            line.notice,
            Some(("не распаковано: нет места".into(), Tone::Error))
        );
        assert_eq!(line.job, None);
        app.done("распаковано: a/".into());
        assert_eq!(
            app.status_line().notice.map(|(_, tone)| tone),
            Some(Tone::Done)
        );
        app.notice = None;
        app.guard.failed("нет прав".into());
        assert_eq!(
            app.status_line().notice,
            Some(("нет прав".into(), Tone::Error))
        );
        app.busy.start(BackgroundWork::Indexing);
        app.lsp.set_indexed(Some(72));
        let (label, percent, _) = app.status_line().job.unwrap();
        assert_eq!((label.as_str(), percent), ("Индексация", Some(72)));
        app.busy.start(BackgroundWork::Saving);
        assert!(app.busy.finish(BackgroundWork::Indexing));
        assert_eq!(
            app.status_line().job.map(|job| (job.0, job.1)),
            Some(("Запись".into(), None))
        );
    }

    #[test]
    fn saving_results_name_the_first_failure_and_count_the_rest() {
        let ok = |name: &str, state| (PathBuf::from(name), Ok(state));
        let bad = |name: &str, error: &str| {
            (
                PathBuf::from(name),
                Err(SaveError::Failed(error.to_owned())),
            )
        };
        assert_eq!(
            tally(vec![ok("a", 1), ok("b", 2)]),
            (
                vec![(PathBuf::from("a"), 1), (PathBuf::from("b"), 2)],
                vec![],
                None
            )
        );
        assert_eq!(
            tally(vec![ok("a", 1), bad("b", "нет места")]),
            (
                vec![(PathBuf::from("a"), 1)],
                vec![],
                Some("нет места".into())
            )
        );
        let (written, _, failure) = tally(vec![bad("a", "нет прав"), bad("b", "нет места")]);
        assert!(written.is_empty());
        assert_eq!(failure.as_deref(), Some("нет прав; не записано файлов: 2"));
        // Изменённый на диске файл - отказ и вопрос о нём.
        let changed = (PathBuf::from("c"), Err(SaveError::Changed));
        let (_, asked, failure) = tally(vec![changed]);
        assert_eq!(asked, vec![(PathBuf::from("c"), SaveError::Changed)]);
        assert_eq!(
            failure.as_deref(),
            Some("c изменён на диске вне редактора: не записан")
        );
        // Знака нет в кодировке файла - отказ и вопрос о кодировке.
        let unencodable = (PathBuf::from("d"), Err(SaveError::Unencodable('✓')));
        let (_, asked, failure) = tally(vec![unencodable]);
        assert_eq!(
            asked,
            vec![(PathBuf::from("d"), SaveError::Unencodable('✓'))]
        );
        assert_eq!(
            failure.as_deref(),
            Some("d: знака \"✓\" нет в кодировке файла: не записан")
        );
    }
}
