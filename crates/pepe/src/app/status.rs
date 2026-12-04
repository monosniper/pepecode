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
    /// Сколько строк в шапке панели файлов: для попадания указателя.
    pub(super) fn head_rows(&self) -> usize {
        self.head().len()
    }

    /// Строки шапки панели файлов. В окне просмотра - что просматривается и сколько файлов
    /// изменено; над списком на месте дерева - как вернуть дерево. Иначе шапки нет.
    pub(super) fn head(&self) -> Vec<String> {
        let Some(label) = self
            .review
            .label
            .as_ref()
            .filter(|_| self.review.base.is_some())
        else {
            // Над списком на месте дерева - что это за список и как вернуть дерево.
            return match self.find.listing {
                true => vec![
                    format!("Список: {}", self.find.hits.len()),
                    "‹ к дереву проекта · Esc".into(),
                ],
                // Над деревом - имя проекта: щелчок по нему открывает список проектов.
                false => match self.tree.root().file_name() {
                    Some(name) => {
                        let project = format!("{} ▾", name.to_string_lossy());
                        // Вторая строка - текущая ветка: щелчок по ней открывает переключение.
                        let branch = (!self.review.head.is_empty())
                            .then(|| format!("ветка: {} ▾", self.review.head));

                        std::iter::once(project).chain(branch).collect()
                    }
                    None => Vec::new(),
                },
            };
        };
        let view = if self.find.listing {
            "только изменённые"
        } else {
            "весь проект"
        };

        vec![
            label.clone(),
            format!("изменено файлов: {} · {view}", self.review.reviewed_files),
        ]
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

    /// Правая часть строки статуса: сколько выделено символов и строк.
    /// При строке ввода - подпись фоновой работы.
    pub(super) fn aside(&self) -> String {
        if self.status_prompt().is_some() {
            return self.work();
        }
        let Some(editor) = self
            .tabs
            .get(self.active)
            .filter(|_| self.find.prompt.is_none())
        else {
            return String::new();
        };
        let Some((start, end)) = editor.selection() else {
            return String::new();
        };
        let lines = end.line - start.line + 1;
        let lines = if lines > 1 {
            format!(", строк: {lines}")
        } else {
            String::new()
        };

        format!("выделено: {}{lines}", editor.selected_len())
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

    /// Левая часть строки статуса. При строке ввода - только её подпись: поле рисуется следом.
    pub(super) fn status(&self) -> String {
        if let Some(prompt) = self.status_prompt() {
            return format!(" {}: ", prompt.ask.label());
        }
        let work = self.work();
        let work = Some(work.as_str()).filter(|work| !work.is_empty());
        let parts: Vec<&str> = (self.guard.failure.as_deref())
            .into_iter()
            .chain(work)
            .collect();
        let tail: String = parts.iter().map(|part| format!(" · {part}")).collect();
        let editor = match (
            self.guard.notice().or(self.notice.as_deref()),
            self.tabs.get(self.active),
        ) {
            (Some(notice), _) => {
                let work = work.map_or(String::new(), |work| format!(" · {work}"));
                return format!(" {notice}{work}");
            }
            (None, Some(editor)) => editor,
            (None, None) if parts.is_empty() => return String::new(),
            (None, None) => return format!(" {}", parts.join(" · ")),
        };
        let path = editor.buffer().path();
        let path = path
            .strip_prefix(self.tree.root())
            .unwrap_or(path)
            .display();
        if let Some(view) = self.pdf(editor.buffer().path()) {
            let pages = view.document.pages.len();

            return format!(" {path} · стр. {} из {pages}{tail}", view.current + 1);
        }
        if !editor.buffer().is_supported() {
            let view = self.picture_view(editor.buffer().path());
            let percent = self.picture_zoom().map(|zoom| zoom.scale * 100.0);
            let size = view.map_or(String::new(), |view| {
                let percent = percent.map_or(String::new(), |percent| format!(" · {percent:.0}%"));
                let video =
                    (view.video.as_ref()).map_or(String::new(), |info| format!(" · {info}"));
                let picture = &view.picture;
                format!(" · {}x{}{video}{percent}", picture.width, picture.height)
            });

            return format!(" {path}{size}{tail}");
        }

        format!(
            " {path}{} · {}:{} · строк: {}{tail}",
            if editor.is_dirty() {
                " · не сохранён"
            } else {
                ""
            },
            editor.cursor().line + 1,
            editor.cursor().column + 1,
            editor.buffer().line_count(),
        )
    }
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
