//! Тексты строки статуса и шапок: фоновая работа, выделение, шапка панели файлов, шаги
//! просмотра ветки, итоги записи.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use crate::{
    app::App,
    search::prompt::{Ask, Prompt},
};
use crate::{files::save::Refused, paint::Tone};

/// Фоновая работа: пока она идёт, её подпись - в строке статуса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Work {
    Opening,
    Listing,
    Saving,
    Choosing,
    Searching,
    Tuning,
    Chatting,
    Branching,
    Viewing,
    Switching,
    Connecting,
    Defining,
    Providing,
    Indexing,
    Referencing,
    Framing,
    Moving,
    Copying,
}

impl Work {
    /// Короткая подпись работы в строке статуса.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Work::Opening => "Открытие",
            Work::Listing => "Чтение папки",
            Work::Saving => "Запись",
            Work::Choosing => "Выбор папки",
            Work::Searching => "Поиск",
            Work::Tuning => "Запись настроек",
            Work::Chatting => "Claude",
            Work::Branching => "Ветки",
            Work::Viewing => "Загрузка",
            Work::Switching => "Смена ветки",
            Work::Connecting => "Проверка подключений",
            Work::Defining => "Вопрос серверу",
            Work::Providing => "Установка сервера",
            Work::Indexing => "Индексация",
            Work::Referencing => "Индекс использований",
            Work::Framing => "Кадр видео",
            Work::Moving => "Перенос",
            Work::Copying => "Копирование",
        }
    }
}

/// Кадры знака фоновой работы и время одного кадра.
const SPINNER: [char; 4] = ['|', '/', '-', '\\'];
const SPIN: Duration = Duration::from_millis(120);

impl App {
    /// Высота шапки панели файлов: без проекта шапки нет.
    pub(crate) fn head_height(&self, scale: f32) -> usize {
        match self.has_project() {
            true => crate::paint::footer_height(scale),
            false => 0,
        }
    }

    /// Шапка панели файлов: дерево проекта и, в окне просмотра, изменённые файлы; над списком
    /// найденного - дерево и список. Кнопка нового файла - над деревом проекта. Без проекта
    /// шапки нет.
    pub(crate) fn head(&self) -> PanelHead {
        if !self.has_project() {
            return PanelHead::default();
        }
        let files = ("Файлы".to_owned(), None);
        let reviewed = self.review.label.is_some() && self.review.base.is_some();
        let second = match reviewed {
            true => ("Изменения".to_owned(), Some(self.review.reviewed_files)),
            false => ("Список".to_owned(), Some(self.find.hits.len())),
        };
        let segments = match reviewed || self.find.listing {
            true => vec![files, second],
            false => vec![files],
        };

        PanelHead {
            segments,
            on: usize::from(self.find.listing),
            add: !reviewed && !self.find.listing,
        }
    }

    /// Строки окна с шагами подготовки просмотра: пройденные, идущий `step` и предстоящие.
    pub(crate) fn steps(&self, step: usize) -> Vec<(String, String)> {
        let spent = self.busy.spent(Work::Viewing);
        let sign = SPINNER[self.spin().map_or(0, |(frame, _)| frame) % SPINNER.len()];
        let rows = crate::vcs::branch_review::STEPS
            .iter()
            .enumerate()
            .map(|(index, text)| match index.cmp(&step) {
                std::cmp::Ordering::Less => (format!("+ {text}"), String::new()),
                std::cmp::Ordering::Equal => (format!("{sign} {text}…"), format!("{spent} с")),
                std::cmp::Ordering::Greater => (format!("  {text}"), String::new()),
            });

        rows.collect()
    }

    /// Кадр вращающегося знака фоновой работы и время следующего кадра.
    pub(crate) fn spin(&self) -> Option<(usize, Instant)> {
        let since = self.busy.since.filter(|_| !self.busy.is_empty())?;
        let frame = (since.elapsed().as_millis() / SPIN.as_millis()) as u32;

        Some((frame as usize, since + SPIN * (frame + 1)))
    }

    /// Строка ввода на месте строки статуса: все, кроме окошек поиска в файле, по проекту,
    /// файлов и символов и поля имени в дереве.
    pub(crate) fn status_prompt(&self) -> Option<&Prompt> {
        let modal =
            self.find
                .asking(&[Ask::Grep, Ask::Find, Ask::File, Ask::Checkout, Ask::Branch]);
        // Имя нового и новое имя правятся в строке дерева.
        let tree = self.find.asking(&[Ask::Create, Ask::Rename]);

        // Значение настройки правится в поле на экране настроек.
        let inline = self.setup.shown.is_some() && self.find.asking(&[Ask::Gitlab]);

        self.find
            .prompt
            .as_ref()
            .filter(|_| !modal && !inline && !tree)
    }

    /// Идущая фоновая работа для строки статуса: подпись, проценты индексации и кадр кольца.
    fn job(&self) -> Option<(String, Option<u64>, usize)> {
        let (work, _) = self.busy.shown()?;
        let indexing = matches!(work, Work::Indexing | Work::Referencing);
        let percent = self.lsp.indexed.filter(|_| indexing);
        let turn = self.spin().map_or(0, |(frame, _)| frame);

        Some((work.label().to_owned(), percent, turn))
    }

    /// Запрос разрешения Claude для строки статуса.
    fn permit_line(&self) -> Option<String> {
        (self.talk.permits.front()).map(|permit| {
            format!(
                "Ctrl+Enter - да, Ctrl+Delete - нет: Claude просит разрешения на {}",
                permit.about
            )
        })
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
        let notice = match (self.guard.notice(), &self.notice, &self.guard.failure) {
            (Some(warning), ..) => Some((warning.to_owned(), Tone::Plain)),
            (None, Some(notice), _) => Some((notice.clone(), self.tone)),
            (None, None, Some(failure)) => Some((failure.clone(), Tone::Error)),
            (None, None, None) => None,
        };
        let mut line = StatusLine {
            text: self.permit_line().unwrap_or_default(),
            notice,
            job: self.job(),
            ..StatusLine::default()
        };
        let Some(editor) = self.shown_tab() else {
            return line;
        };
        let path = editor.buffer().path();
        let path = crate::infra::util::relative(path, self.tree.root());
        let parts: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
        line.path = parts.join(" / ");
        if let Some(view) = self.pdf(editor.buffer().path()) {
            let pages = view.document.pages.len();
            line.position = format!("стр. {} из {pages}", view.current + 1);
            return line;
        }
        if !editor.buffer().is_supported() {
            let view = self.picture_view(editor.buffer().path());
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
        if let Some((start, end)) = editor.selection().filter(|_| self.find.prompt.is_none()) {
            let lines = end.line - start.line + 1;
            let lines = match lines {
                1 => String::new(),
                lines => format!(", строк: {lines}"),
            };
            line.items
                .push(format!("выделено: {}{lines}", editor.selected_len()));
        }
        if let Some(language) = self.language(self.active) {
            let server = (self.lsp.provided.get(&language.module()))
                .filter(|command| (self.lsp.services.get(*command)).is_some_and(|it| it.ready))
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
            "\t" => "Таб".to_owned(),
            spaces => spaces.len().to_string(),
        };
        line.items.push(format!("UTF-8 · {ending} · {indent}"));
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
    /// Фоновая работа: подпись, проценты, кадр кольца.
    pub(crate) job: Option<(String, Option<u64>, usize)>,
    pub(crate) items: Vec<String>,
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

/// Итоги записи файлов: записанные (файл и состояние редактора, попавшее на диск) и отказ.
/// Отказ назван по первому файлу; остальные сосчитаны, чтобы повторное сохранение не затёрло
/// их молча.
pub(crate) fn tally(
    saved: Vec<(PathBuf, Result<u64, Refused>)>,
) -> (Vec<(PathBuf, u64)>, Vec<PathBuf>, Option<String>) {
    let (mut written, mut changed, mut failures) = (Vec::new(), Vec::new(), Vec::new());
    for (path, result) in saved {
        match result {
            Ok(state) => written.push((path, state)),
            Err(Refused::Changed) => {
                failures.push(format!(
                    "{} изменён на диске вне редактора: не записан",
                    path.display()
                ));
                changed.push(path);
            }
            Err(Refused::Failed(error)) => {
                log!("{error}");
                failures.push(error);
            }
        }
    }
    let failure = match failures.len() {
        0 => None,
        1 => failures.pop(),
        count => Some(format!("{}; не записано файлов: {count}", failures[0])),
    };

    (written, changed, failure)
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
        app.guard.failure = Some("нет прав".into());
        assert_eq!(
            app.status_line().notice,
            Some(("нет прав".into(), Tone::Error))
        );
        app.busy.start(Work::Indexing);
        app.lsp.indexed = Some(72);
        let (label, percent, _) = app.status_line().job.unwrap();
        assert_eq!((label.as_str(), percent), ("Индексация", Some(72)));
        app.busy.start(Work::Saving);
        assert!(app.busy.finish(Work::Indexing));
        assert_eq!(
            app.status_line().job.map(|job| (job.0, job.1)),
            Some(("Запись".into(), None))
        );
    }

    #[test]
    fn saving_results_name_the_first_failure_and_count_the_rest() {
        let ok = |name: &str, state| (PathBuf::from(name), Ok(state));
        let bad =
            |name: &str, error: &str| (PathBuf::from(name), Err(Refused::Failed(error.to_owned())));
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
        let changed = (PathBuf::from("c"), Err(Refused::Changed));
        let (_, asked, failure) = tally(vec![changed]);
        assert_eq!(asked, vec![PathBuf::from("c")]);
        assert_eq!(
            failure.as_deref(),
            Some("c изменён на диске вне редактора: не записан")
        );
    }
}
