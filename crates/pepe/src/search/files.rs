//! Поиск файла по имени (`Search`, C17): файлы проекта обходом или по git, ранжирование имён,
//! место из набранного (`путь:строка`); список - строке ввода у `Prompt` по вопросу.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::Cursor;

use crate::app::ask::Ticket;
use crate::app::{Answer, Cx, Fx};
use crate::chrome::busy::msg::{BackgroundWork, BusyMsg};
use crate::chrome::notice::msg::NoticeMsg;
use crate::editor::texts::msg::{Aim, How, TextsMsg};
use crate::files::disk::msg::DiskEventBatch;
use crate::search::Search;
use crate::search::fuzzy;
use crate::search::msg::{SearchKind, SearchMsg};
use crate::search::prompt::Prompt;
use crate::search::prompt::msg::{Hit, PromptAnswer, PromptKind, PromptMsg, RowTarget};
use crate::text::Phrase;
use crate::{infra::process::LOCAL, vcs::git};

/// Поток обхода проекта в трассе.
const INDEX_THREAD: &str = "индекс файлов";
/// Поток ранжирования файлов в трассе.
const RANK_THREAD: &str = "ранжирование";

/// Наибольшее число файлов в списке быстрого открытия.
pub(crate) const FILES: usize = 200;
/// Каталоги, в которые не заходит обход проекта без git.
const SKIPPED: [&str; 3] = ["target", "node_modules", "vendor"];
/// Больше стольких файлов обход проекта без git не собирает.
pub(crate) const WALKED: usize = 200_000;

/// Файлы из `names`, у которых совпадает с концом пути `typed` хотя бы имя: путь с другой машины
/// или из стектрейса. Первыми - с самым длинным совпавшим хвостом по каталогам, при равных -
/// короче и раньше по алфавиту; не больше `FILES`.
fn by_tail<'a>(names: &'a [String], typed: &str) -> Vec<&'a String> {
    let typed: Vec<&str> = typed.split('/').filter(|part| !part.is_empty()).collect();
    let tail = |file: &String| {
        let parts = file.split('/').rev().zip(typed.iter().rev());
        parts.take_while(|(part, typed)| part == *typed).count()
    };
    let mut found: Vec<_> = (names.iter())
        .map(|file| (tail(file), file))
        .filter(|(tail, _)| *tail > 0)
        .collect();
    found.sort_by(|a, b| {
        (b.0.cmp(&a.0))
            .then_with(|| a.1.len().cmp(&b.1.len()))
            .then_with(|| a.1.cmp(b.1))
    });
    found.truncate(FILES);

    found.into_iter().map(|(_, file)| file).collect()
}

/// Набранное в поиске файла без хвоста места (`путь:строка`, `путь:строка:колонка`,
/// `путь(строка)`, `путь#Lстрока`; строка и колонка с единицы) и место с нуля. Путь внутри
/// проекта `root` и путь от его корня с `/` в начале - от корня.
fn split_place<'a>(typed: &'a str, root: &Path) -> (&'a str, Option<Cursor>) {
    let typed = typed.trim();
    let number = |text: &str| {
        let digits = text.bytes().all(|byte| byte.is_ascii_digit());
        digits
            .then(|| text.parse::<usize>().ok())?
            .map(|n| n.saturating_sub(1))
    };
    let tail = |rest: &'a str, line: Option<usize>, column| Some((rest, line?, column));
    let split = typed
        .strip_suffix(')')
        .and_then(|head| head.rsplit_once('('))
        .and_then(|(rest, line)| tail(rest, number(line), 0))
        .or_else(|| {
            let (rest, line) = typed.rsplit_once("#L")?;
            tail(rest, number(line), 0)
        })
        .or_else(|| {
            let (rest, last) = typed.rsplit_once(':')?;
            match rest
                .rsplit_once(':')
                .map(|(path, line)| (path, number(line)))
            {
                Some((path, Some(line))) => tail(path, Some(line), number(last)?),
                _ => tail(rest, number(last), 0),
            }
        });
    let (path, place) = match split {
        Some((path, line, column)) => (path, Some(Cursor { line, column })),
        None => (typed, None),
    };
    let inside = (root.to_str())
        .and_then(|root| path.strip_prefix(root.trim_end_matches('/')))
        .filter(|rest| rest.starts_with('/'));
    let path = inside.unwrap_or(path).trim_start_matches('/');

    (path, place)
}

/// Файлы проекта, пути от его корня: по git, если это репозиторий (с учётом `.gitignore`),
/// иначе обходом каталогов.
fn files(root: &Path) -> (Vec<PathBuf>, bool) {
    let listed = ["ls-files", "-co", "--exclude-standard", "-z"];
    match git::output(root, &listed, LOCAL) {
        Ok(listed) => {
            let paths = listed.split(|&byte| byte == 0);
            let paths = paths.filter(|path| !path.is_empty());

            let paths = paths.map(|path| PathBuf::from(crate::platform::os_str(path)));

            (paths.collect(), false)
        }
        _ => {
            let mut files = Vec::new();
            walk(root, Path::new(""), &mut files, &|| false);
            let cut = files.len() >= WALKED;

            (files, cut)
        }
    }
}

/// Собирает файлы каталога `dir` (путь от корня `root`) и его подкаталогов, кроме скрытых
/// и каталогов из `SKIPPED`, но не больше `WALKED`; `stale` - обход больше не нужен.
pub(crate) fn walk(root: &Path, dir: &Path, files: &mut Vec<PathBuf>, stale: &dyn Fn() -> bool) {
    let Ok(entries) = fs::read_dir(root.join(dir)) else {
        return;
    };
    for entry in entries.flatten() {
        if files.len() >= WALKED || stale() {
            return;
        }
        let name = entry.file_name();
        let known = name
            .to_str()
            .is_some_and(|name| !name.starts_with('.') && !SKIPPED.contains(&name));
        match entry.file_type() {
            Ok(kind) if kind.is_dir() && known => walk(root, &dir.join(name), files, stale),
            Ok(kind) if kind.is_file() => files.push(dir.join(name)),
            _ => {}
        }
    }
}

/// Строка поиска файла по имени (C17): индекс файлов проекта и ранжирование по набранному -
/// своими потоками, список - строке по её билету и номеру набора.
impl Search {
    /// Сообщение строки поиска файла: открыть, файлы проекта, ранжирование, ответ строки.
    pub(super) fn file_msg(&mut self, msg: SearchMsg, cx: &Cx, fx: &mut Fx<Self>) {
        match msg {
            SearchMsg::Files { root, files, cut } => self.files_read((root, files, cut), cx, fx),
            SearchMsg::Ranked { id, files } => self.ranked(id, files, cx, fx),
            SearchMsg::Answered(ticket, Answer::Prompt(answer)) => {
                self.file_answered(ticket, *answer, cx, fx);
            }
            _ => self.open_file(cx, fx),
        }
    }

    /// Ctrl+Shift+N: строка поиска файла, файлы проекта заново и список по пустому; без
    /// проекта - ничего, открытая - закрывается.
    fn open_file(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        if let Some(ticket) = self.file_ticket() {
            self.find.asked.take(ticket);
            return fx.to(PromptMsg::Close(ticket));
        }
        let Some(root) = cx.root.as_deref() else {
            return;
        };
        let (ticket, asker) = fx.ask::<Prompt>();
        fx.to(PromptMsg::Ask {
            kind: PromptKind::File,
            text: String::new(),
            select: None,
            replace: None,
            close_on_submit: true,
            asker,
        });
        self.find.asked.wait(ticket, SearchKind::File);
        self.typed_file = Default::default();
        self.index(root, fx);
        self.rank(root, fx);
    }

    /// Билет открытой строки поиска файла.
    fn file_ticket(&self) -> Option<Ticket> {
        self.find.asked.find(|kind| *kind == SearchKind::File)
    }

    /// Набранное - список заново; Enter - выбранный файл (`back` - в соседней панели) открыт.
    fn file_answered(&mut self, ticket: Ticket, answer: PromptAnswer, cx: &Cx, fx: &mut Fx<Self>) {
        match answer {
            PromptAnswer::Typing { text, seq, .. } => {
                self.typed_file = (text, seq);
                if let Some(root) = cx.root.as_deref() {
                    self.rank(root, fx);
                }
            }
            PromptAnswer::Typed { picked, back, .. } => {
                self.find.asked.take(ticket);
                let Some(RowTarget::File { path, place }) = picked.map(|hit| hit.aim) else {
                    return;
                };
                fx.to(TextsMsg::Open {
                    path,
                    at: place.map(|place| Aim::center(place, false)),
                    how: How::jump(true, back),
                });
            }
            PromptAnswer::Dismissed => _ = self.find.asked.take(ticket),
        }
    }

    /// Файлы проекта `root` - потоком обхода, ответ `Files`; упавший - пустой список.
    fn index(&mut self, root: &Path, fx: &mut Fx<Self>) {
        let by = fx.by();
        fx.to(BusyMsg::Begin {
            work: BackgroundWork::Searching,
            by,
        });
        let root = root.to_owned();
        let lost = SearchMsg::Files {
            root: root.clone(),
            files: Vec::new(),
            cut: false,
        };
        let job = move || {
            let (files, cut) = files(&root);
            let files = (files.into_iter())
                .map(|file| file.to_string_lossy().into_owned())
                .collect();
            SearchMsg::Files { root, files, cut }
        };
        fx.background(INDEX_THREAD, job, lost);
    }

    /// Файлы проекта `root`, подходящие под набранное в строке поиска файла, лучшие первыми, -
    /// потоком, ответ `Ranked`: на 50 тыс. путей это десятки миллисекунд (замер в
    /// `rank_time_on_a_project`).
    fn rank(&mut self, root: &Path, fx: &mut Fx<Self>) {
        self.ranked += 1;
        let (id, files) = (self.ranked, Arc::clone(&self.files));
        let text = &self.typed_file.0;
        let absolute = text.trim_start().starts_with('/');
        let typed = split_place(text, root).0.to_owned();
        let job = move || {
            let mut found = match absolute {
                true => by_tail(&files, &typed),
                false => Vec::new(),
            };
            for file in fuzzy::rank(&files, &typed, true, FILES) {
                if found.len() < FILES && !found.contains(&file) {
                    found.push(file);
                }
            }
            let files = found.into_iter().cloned().collect();
            SearchMsg::Ranked { id, files }
        };
        let lost = SearchMsg::Ranked {
            id,
            files: Vec::new(),
        };
        fx.background(RANK_THREAD, job, lost);
    }

    /// Файлы проекта `root` прочитаны: знак гаснет; список проекта, сменённого за время чтения,
    /// отбрасывается; сменился и строка открыта - ранжирование заново.
    fn files_read(
        &mut self,
        (root, files, cut): (PathBuf, Vec<String>, bool),
        cx: &Cx,
        fx: &mut Fx<Self>,
    ) {
        let (work, by) = (BackgroundWork::Searching, fx.by());
        fx.to(BusyMsg::End { work, by });
        if cx.root.as_deref() != Some(root.as_path()) {
            return;
        }
        if cut {
            fx.to(NoticeMsg::Show(Phrase::WalkLimit(WALKED).to_string()));
        }
        // Прежний список совпал с прочитанным: показанный список и выбор в нём остаются.
        let changed = *self.files != files;
        self.files = Arc::new(files);
        if changed && self.file_ticket().is_some() {
            self.rank(&root, fx);
        }
    }

    /// Файлы ранжирования `id`, лучшие первыми, - список строки поиска файла с местом из
    /// набранного и буквами набранного в именах; устаревшие и после закрытия строки - нет.
    fn ranked(&mut self, id: u64, files: Vec<String>, cx: &Cx, fx: &mut Fx<Self>) {
        let (Some(to), Some(root)) = (self.file_ticket(), cx.root.as_deref()) else {
            return;
        };
        if id != self.ranked {
            return;
        }
        let (typed, place) = split_place(&self.typed_file.0, root);
        let query = fuzzy::Query::new(typed);
        let hits = (files.into_iter())
            .map(|file| {
                let path = root.join(&file);
                let mut hit = Hit::file(file, path, place);
                let found = query.find(hit.parts("").0);
                hit.letters = found.map_or(Vec::new(), |found| found.letters());
                hit
            })
            .collect();
        let seq = self.typed_file.1;
        fx.to(PromptMsg::Offer { to, seq, hits });
    }

    /// Файлы появились, пропали или переименованы (`batch` - на диске, `None` - перенос в
    /// дереве), строка поиска файла открыта - файлы проекта заново.
    pub(super) fn files_moved(
        &mut self,
        batch: Option<&DiskEventBatch>,
        cx: &Cx,
        fx: &mut Fx<Self>,
    ) {
        if let Some(root) = cx.root.as_deref()
            && batch.is_none_or(|batch| !batch.moved.is_empty())
            && self.file_ticket().is_some()
        {
            self.index(root, fx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::harness::{Harness, Part, Scene, scenario};
    use crate::chat::msg::TalkMsg;
    use crate::editor::{Texts, panes::Panes};
    use crate::search::fuzzy::rank;
    use crate::search::prompt::msg::{PromptKey, PromptMsg};

    /// Строка поиска файла с набранным `typed`; файлы прочитаны, список предложен.
    fn typed(h: &mut Harness, typed: &str) {
        h.key("Ctrl+Shift+N");
        let key = PromptKey {
            act: None,
            text: Some(typed.into()),
            repeat: false,
            mods: pepe_ui::keys::Mods::NONE,
        };
        h.send(Part::Keymap, PromptMsg::Key(key));
        h.run_all();
    }

    /// Курсор текста `path` проекта.
    fn cursor(h: &Harness, path: &str) -> Cursor {
        h.view::<Texts>()[h.path(path).as_path()].cursor()
    }

    #[test]
    fn shift_click_in_quick_open_opens_aside_and_closes_the_window() {
        let scene = |s: Scene| s.project(&[("a.txt", "a"), ("b.txt", "b")]).open("a.txt");
        let steps = |h: &mut Harness| {
            typed(h, "b.txt");
            h.send(
                Part::Mouse,
                PromptMsg::HitPress {
                    row: 0,
                    shift: true,
                },
            );
            h.run_all();
        };
        let h = scenario!(C17, scene: scene, steps: steps);
        assert!(h.view::<Prompt>().line().is_none());
        // Файл открыт в соседней панели, как по Shift+Enter.
        let panes = h.view::<Panes>();
        let (a, b) = (h.path("a.txt"), h.path("b.txt"));
        let side = |path| panes.sides().right(panes.index_of(path).unwrap());
        assert_ne!(side(&a), side(&b));
    }

    #[test]
    fn place_tail_is_split_off_the_typed_path() {
        let root = Path::new("/home/me/proj");
        let at = |line, column| Some(Cursor { line, column });
        let split = |typed| split_place(typed, root);
        assert_eq!(split("app/x.php:158"), ("app/x.php", at(157, 0)));
        assert_eq!(split(" x.php:3:7 "), ("x.php", at(2, 6)));
        assert_eq!(split("x.php(12)"), ("x.php", at(11, 0)));
        assert_eq!(split("x.php#L5"), ("x.php", at(4, 0)));
        assert_eq!(split("x.php:0"), ("x.php", at(0, 0)));
        // Абсолютный путь внутри проекта и путь от корня с `/` - от корня проекта.
        assert_eq!(split("/home/me/proj/app/x.php:2"), ("app/x.php", at(1, 0)));
        assert_eq!(split("/app/x.php"), ("app/x.php", None));
        assert_eq!(
            split("/home/me/project/x.php"),
            ("home/me/project/x.php", None)
        );
        // Без числа хвоста нет.
        assert_eq!(split("std::fs"), ("std::fs", None));
        assert_eq!(split("x.php:"), ("x.php:", None));
        assert_eq!(split("f(a)"), ("f(a)", None));
    }

    #[test]
    fn path_with_line_and_column_jumps_there_and_past_the_end_stops_at_the_edge() {
        let scene = |s: Scene| s.project(&[("a.txt", "one\ntwo\nthree\n")]).open("a.txt");
        let steps = |h: &mut Harness| {
            typed(h, "a.txt:2:3");
            let row = h.view::<Prompt>().hit_row(0, "").place;
            assert_eq!(row, Some(Cursor { line: 1, column: 2 }));
            h.key("Enter");
            assert!(h.view::<Prompt>().line().is_none());
            assert_eq!(cursor(h, "a.txt"), Cursor { line: 1, column: 2 });
            // Переход в уже открытом файле - в истории, как обычный.
            h.key("Alt+Left");
            assert_eq!(cursor(h, "a.txt"), Cursor { line: 0, column: 0 });
            // Колонка за концом строки - конец строки; строка за концом файла - последняя.
            typed(h, "a.txt:1:99");
            h.key("Enter");
            assert_eq!(cursor(h, "a.txt"), Cursor { line: 0, column: 3 });
            typed(h, "a.txt:99");
            h.key("Enter");
            assert_eq!(cursor(h, "a.txt").line, 3);
        };
        scenario!(C17, scene: scene, steps: steps);
    }

    #[test]
    fn path_with_line_opens_a_closed_file_on_that_line() {
        let scene = |s: Scene| s.project(&[("b.txt", "a\nb\nc\n")]);
        let steps = |h: &mut Harness| {
            typed(h, "b.txt(3)");
            h.key("Enter");
            h.run_all();
        };
        let h = scenario!(C17, scene: scene, steps: steps);
        assert_eq!(cursor(&h, "b.txt"), Cursor { line: 2, column: 0 });
    }

    #[test]
    fn any_listing_close_gives_the_keys_to_the_editor() {
        let scene = |s: Scene| s.project(&[("a.txt", "a")]);
        let steps = |h: &mut Harness| {
            let hits = vec![Hit::file("a.txt".into(), h.path("a.txt"), None)];
            h.send(Part::Talk, TalkMsg::Chats(hits));
            assert!(h.view::<Prompt>().listing() && h.view::<Panes>().browsing());
            h.send(Part::Mouse, PromptMsg::CloseListing);
        };
        let h = scenario!(C17, scene: scene, steps: steps);
        assert!(!h.view::<Prompt>().listing() && !h.view::<Panes>().browsing());
    }

    #[test]
    fn foreign_path_finds_project_files_by_the_longest_tail() {
        let names = [
            "app/libs/x.php",
            "old/libs/x.php",
            "src/x.php",
            "x.php",
            "app/libs/y.php",
        ]
        .map(String::from);
        let tail = |typed| by_tail(&names, typed);
        // Однозначный хвост: файл первым.
        assert_eq!(tail("var/www/project/app/libs/x.php")[0], "app/libs/x.php");
        // Одинаковый хвост у нескольких: все первыми, дальше - по длине совпадения.
        assert_eq!(
            tail("var/www/libs/x.php"),
            ["app/libs/x.php", "old/libs/x.php", "x.php", "src/x.php"]
        );
        assert!(tail("var/www/z.php").is_empty());
    }

    #[test]
    fn foreign_path_with_line_opens_the_project_file_there() {
        let scene = |s: Scene| s.project(&[("a.txt", "one\ntwo\n")]).open("a.txt");
        let steps = |h: &mut Harness| {
            typed(h, "/var/www/a.txt:2");
            h.key("Enter");
        };
        let h = scenario!(C17, scene: scene, steps: steps);
        assert_eq!(cursor(&h, "a.txt"), Cursor { line: 1, column: 0 });
    }

    #[test]
    fn files_are_ranked_best_first_and_cut_to_the_limit() {
        let names = ["src/b.rs", "src/a.rs", "lib/deep/a.rs", "readme.md"].map(String::from);
        assert_eq!(
            rank(&names, "a.rs", true, 10),
            ["src/a.rs", "lib/deep/a.rs"]
        );
        assert_eq!(rank(&names, "rs", true, 2).len(), 2);
        // Опечатка: близкое имя файла, но не у веток.
        assert_eq!(rank(&names, "raedme", true, 10), ["readme.md"]);
        assert!(rank(&names, "raedme", false, 10).is_empty());
    }
}
