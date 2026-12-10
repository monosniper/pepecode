//! Тексты строки статуса и шапок: фоновая работа, выделение, шапка панели файлов, шаги
//! просмотра ветки, итоги записи.

use std::path::PathBuf;

use crate::text::{Phrase, Text, t};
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
pub(crate) fn server_name(command: &[std::ffi::OsString]) -> Option<String> {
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

impl crate::chrome::busy::Busy {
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
        app.parts.notice.clear();
        app.parts.guard.failed("нет прав".into());
        assert_eq!(
            app.status_line().notice,
            Some(("нет прав".into(), Tone::Error))
        );
        app.parts.busy.start(BackgroundWork::Indexing);
        app.parts.lsp.set_indexed(Some(72));
        let (label, percent, _) = app.status_line().job.unwrap();
        assert_eq!((label.as_str(), percent), ("Индексация", Some(72)));
        app.parts.busy.start(BackgroundWork::Saving);
        assert!(app.parts.busy.finish(BackgroundWork::Indexing));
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
