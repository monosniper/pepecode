//! Тексты строки статуса и шапок: фоновая работа, выделение, шапка панели файлов, шаги
//! просмотра ветки, итоги записи.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use super::{
    App,
    prompt::{Ask, Prompt},
};

/// Фоновая работа: пока она идёт, её подпись - в строке статуса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Work {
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
}

impl Work {
    pub(super) fn label(self) -> &'static str {
        match self {
            Work::Opening => "открываю файл",
            Work::Listing => "читаю каталог",
            Work::Saving => "сохраняю",
            Work::Choosing => "жду выбора папки",
            Work::Searching => "ищу",
            Work::Tuning => "записываю настройки",
            Work::Chatting => "Claude работает",
            Work::Branching => "обновляю ветки",
            Work::Viewing => "загружаю с сервера",
            Work::Switching => "переключаю ветку",
            Work::Connecting => "проверяю подключения",
            Work::Defining => "спрашиваю языковой сервер",
            Work::Providing => "готовлю языковой сервер",
            Work::Indexing => "языковой сервер индексирует проект",
            Work::Referencing => "строится индекс использований",
            Work::Framing => "достаю кадр видео",
        }
    }
}

/// Кадры знака фоновой работы и время одного кадра.
const SPINNER: [char; 4] = ['|', '/', '-', '\\'];
const SPIN: Duration = Duration::from_millis(120);

impl App {
    /// Высота шапки панели файлов: без проекта шапки нет.
    pub(super) fn head_height(&self, scale: f32) -> usize {
        match self.has_project() {
            true => crate::paint::footer_height(scale),
            false => 0,
        }
    }

    /// Шапка панели файлов: дерево проекта и, в окне просмотра, изменённые файлы; над списком
    /// найденного - дерево и список. Кнопка нового файла - над деревом проекта. Без проекта
    /// шапки нет.
    pub(super) fn head(&self) -> PanelHead {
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
    pub(super) fn steps(&self, step: usize) -> Vec<(String, String)> {
        let spent = self.busy.spent(Work::Viewing);
        let sign = SPINNER[self.spin().map_or(0, |(frame, _)| frame) % SPINNER.len()];
        let rows = crate::review::STEPS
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
    pub(super) fn spin(&self) -> Option<(usize, Instant)> {
        let since = self.busy.since.filter(|_| !self.busy.is_empty())?;
        let frame = (since.elapsed().as_millis() / SPIN.as_millis()) as u32;

        Some((frame as usize, since + SPIN * (frame + 1)))
    }

    /// Строка ввода на месте строки статуса: все, кроме окошек поиска в файле, по проекту,
    /// файлов и символов.
    pub(super) fn status_prompt(&self) -> Option<&Prompt> {
        let modal = self
            .find
            .asking(&[Ask::Grep, Ask::Find, Ask::File, Ask::Symbol]);

        self.find.prompt.as_ref().filter(|_| !modal)
    }

    /// Подпись идущей фоновой работы для строки статуса: "знак подпись…" или пусто.
    fn work(&self) -> String {
        let shown = self.busy.shown();

        working(Working {
            work: shown.map(|(work, _)| work),
            spent: shown.map_or(0, |(_, spent)| spent),
            frame: self.spin().map_or(0, |(frame, _)| frame),
            indexed: self.lsp.indexed,
            permit: (self.talk.permits.front()).map(|permit| permit.about.as_str()),
        })
    }

    /// Тексты строки статуса. При строке ввода слева - только её подпись (поле рисуется
    /// следом), справа - фоновая работа.
    pub(super) fn status_line(&self) -> StatusLine {
        let work = self.work();
        if let Some(prompt) = self.status_prompt() {
            return StatusLine {
                text: format!("{}: ", prompt.ask.label()),
                items: Some(work)
                    .filter(|work| !work.is_empty())
                    .into_iter()
                    .collect(),
                ..StatusLine::default()
            };
        }
        let work = Some(work.as_str()).filter(|work| !work.is_empty());
        let notice = self.guard.notice().or(self.notice.as_deref());
        let failure = self.guard.failure.as_deref().filter(|_| notice.is_none());
        let text: Vec<&str> = notice.into_iter().chain(failure).chain(work).collect();
        let mut line = StatusLine {
            text: text.join(" · "),
            ..StatusLine::default()
        };
        let Some(editor) = self.tabs.get(self.active) else {
            return line;
        };
        let path = editor.buffer().path();
        let path = path.strip_prefix(self.tree.root()).unwrap_or(path);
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
pub(super) struct PanelHead {
    pub(super) segments: Vec<(String, Option<usize>)>,
    pub(super) on: usize,
    pub(super) add: bool,
}

impl PanelHead {
    pub(super) fn view(&self) -> crate::paint::Head<'_> {
        crate::paint::Head {
            segments: &self.segments,
            on: self.on,
            add: self.add,
        }
    }
}

/// Тексты строки статуса, из которых рисуется `paint::Status`.
#[derive(Default)]
pub(super) struct StatusLine {
    pub(super) path: String,
    pub(super) text: String,
    pub(super) items: Vec<String>,
    pub(super) served: bool,
    pub(super) position: String,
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

/// Что идёт в фоне - для хвоста строки статуса.
#[derive(Clone, Copy)]
struct Working<'a> {
    work: Option<Work>,
    /// Сколько секунд идёт работа.
    spent: u64,
    /// Кадр знака работы.
    frame: usize,
    /// Сколько процентов проекта проиндексировал языковой сервер.
    indexed: Option<u64>,
    /// О чём Claude просит разрешения.
    permit: Option<&'a str>,
}

/// Подпись фоновой работы без разделителя (пусто - работы нет): видна при любом содержимом
/// строки статуса, разделитель ставит тот, кто её вставляет. Знак вращается, а после первых
/// секунд рядом идёт счёт времени: видно, что работа жива. Индексация показывает ещё и полосу
/// сделанного; запрос разрешения Claude стоит первым.
fn working(state: Working) -> String {
    let spent = match state.spent {
        0 | 1 => String::new(),
        spent => format!(" {spent} с"),
    };
    let sign = SPINNER[state.frame % SPINNER.len()];
    let indexing = matches!(state.work, Some(Work::Indexing | Work::Referencing));
    let done = (state.indexed.filter(|_| indexing)).map_or(String::new(), |done| {
        let filled = (done as usize).min(100) / 10;

        format!(" {}{} {done}%", "█".repeat(filled), "░".repeat(10 - filled))
    });
    let work = (state.work).map(|work| format!("{sign} {}…{done}{spent}", work.label()));
    let permit = (state.permit).map(|about| {
        format!("Ctrl+Enter - да, Ctrl+Delete - нет: Claude просит разрешения на {about}")
    });

    permit
        .into_iter()
        .chain(work)
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Итоги записи файлов: записанные (файл и состояние редактора, попавшее на диск) и отказ.
/// Отказ назван по первому файлу; остальные сосчитаны, чтобы повторное сохранение не затёрло
/// их молча.
pub(super) fn tally(
    saved: Vec<(PathBuf, Result<u64, String>)>,
) -> (Vec<(PathBuf, u64)>, Option<String>) {
    let (mut written, mut failures) = (Vec::new(), Vec::new());
    for (path, result) in saved {
        match result {
            Ok(state) => written.push((path, state)),
            Err(error) => {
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

    (written, failure)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_tail_tells_what_runs_in_the_background() {
        let idle = Working {
            work: None,
            spent: 0,
            frame: 0,
            indexed: Some(40),
            permit: None,
        };
        assert_eq!(working(Working { ..idle }), "");
        let sign = SPINNER[0];
        let label = Work::Saving.label();
        let saving = Working {
            work: Some(Work::Saving),
            spent: 1,
            ..idle
        };
        assert_eq!(working(saving), format!("{sign} {label}…"));
        let long = Working {
            work: Some(Work::Saving),
            spent: 5,
            ..idle
        };
        assert_eq!(working(long), format!("{sign} {label}… 5 с"));
        let indexing = working(Working {
            work: Some(Work::Indexing),
            ..idle
        });
        assert!(indexing.ends_with(" ████░░░░░░ 40%"), "{indexing}");
        let asking = working(Working {
            permit: Some("запись"),
            ..idle
        });
        assert!(
            asking.starts_with("Ctrl+Enter") && asking.ends_with("на запись"),
            "{asking}"
        );
        let both = working(Working {
            work: Some(Work::Saving),
            permit: Some("запись"),
            ..idle
        });
        assert!(
            both.ends_with(&format!("на запись · {sign} {label}…")),
            "{both}"
        );
    }

    #[test]
    fn saving_results_name_the_first_failure_and_count_the_rest() {
        let ok = |name: &str, state| (PathBuf::from(name), Ok(state));
        let bad = |name: &str, error: &str| (PathBuf::from(name), Err(error.to_owned()));
        assert_eq!(
            tally(vec![ok("a", 1), ok("b", 2)]),
            (vec![(PathBuf::from("a"), 1), (PathBuf::from("b"), 2)], None)
        );
        assert_eq!(
            tally(vec![ok("a", 1), bad("b", "нет места")]),
            (vec![(PathBuf::from("a"), 1)], Some("нет места".into()))
        );
        let (written, failure) = tally(vec![bad("a", "нет прав"), bad("b", "нет места")]);
        assert!(written.is_empty());
        assert_eq!(failure.as_deref(), Some("нет прав; не записано файлов: 2"));
    }
}
