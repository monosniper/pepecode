//! Быстрое открытие файла и список найденного в панели: обход проекта, ранжирование имён,
//! выбор строки клавишами и нажатием.

use std::{
    fs,
    path::{Path, PathBuf},
};

use pepe_core::Cursor;

use crate::{infra::process::LOCAL, search::fuzzy, vcs::git};

/// Наибольшее число файлов в списке быстрого открытия.
pub(crate) const FILES: usize = 200;
/// Каталоги, в которые не заходит обход проекта без git.
const SKIPPED: [&str; 3] = ["target", "node_modules", "vendor"];
/// Больше стольких файлов обход проекта без git не собирает.
pub(crate) const WALKED: usize = 200_000;

/// Не больше `limit` имён из `names`, подходящих к набранному `typed`, лучшие первыми; при
/// равных - короче и раньше по алфавиту. Если буквы по порядку не нашлись нигде, а `typos`, -
/// имена файлов, близкие к набранному: возможно, в нём опечатка.
pub(crate) fn rank<'a>(
    names: &'a [String],
    typed: &str,
    typos: bool,
    limit: usize,
) -> Vec<&'a String> {
    let query = fuzzy::Query::new(typed);
    let scored = names
        .iter()
        .filter_map(|file| Some((query.path(file)?, file)));
    let mut scored: Vec<_> = scored.collect();
    if scored.is_empty() && typed.chars().count() >= 3 && typos {
        let close = names.iter().filter_map(|file| {
            let name = file.rsplit('/').next().unwrap_or(file);
            let distance = fuzzy::typo_distance(typed, name)?;

            Some((-(distance as i32), file))
        });
        scored = close.collect();
    }
    let order = |a: &(i32, &String), b: &(i32, &String)| {
        (b.0.cmp(&a.0))
            .then_with(|| a.1.len().cmp(&b.1.len()))
            .then_with(|| a.1.cmp(b.1))
    };
    if scored.len() > limit {
        scored.select_nth_unstable_by(limit, order);
        scored.truncate(limit);
    }
    scored.sort_by(order);

    scored.into_iter().map(|(_, file)| file).collect()
}

/// Файлы из `names`, у которых совпадает с концом пути `typed` хотя бы имя: путь с другой машины
/// или из стектрейса. Первыми - с самым длинным совпавшим хвостом по каталогам, при равных -
/// короче и раньше по алфавиту; не больше `FILES`.
pub(crate) fn by_tail<'a>(names: &'a [String], typed: &str) -> Vec<&'a String> {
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
pub(crate) fn split_place<'a>(typed: &'a str, root: &Path) -> (&'a str, Option<Cursor>) {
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
pub(crate) fn files(root: &Path) -> (Vec<PathBuf>, bool) {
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

#[cfg(test)]
mod tests {
    use super::super::Line;
    use super::*;
    use crate::app::App;
    use crate::paint;
    use crate::search::prompt::msg::Hit;
    use crate::search::prompt::msg::PromptKind;

    #[test]
    fn shift_click_in_quick_open_opens_aside_and_closes_the_window() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        let path = app.parts.panes[0].to_owned();
        let dir = crate::infra::util::TempDir::new("prompt");
        let other = dir.join("b.txt");
        fs::write(&other, "b").unwrap();
        crate::app::tests::add_tab(
            &mut app,
            pepe_core::Editor::new(pepe_core::Buffer::open(&other).unwrap()),
        );
        app.parts.prompt.line = Some(Line::new(PromptKind::File, String::new()));
        app.parts.prompt.hits = vec![Hit::file("a.txt".into(), path.clone(), None)];
        app.parts
            .mouse
            .modifiers_changed(winit::keyboard::ModifiersState::SHIFT);
        app.parts.mouse.set_hot(paint::Target::Line(0));
        assert!(app.list_click());
        assert!(app.parts.prompt.line.is_none());
        // Файл уехал в соседнюю панель, как по Shift+Enter.
        let index = app.parts.panes.index_of(&path).unwrap();
        assert!(app.parts.panes.sides().right(index) != app.parts.panes.sides().right(1 - index));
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

    /// Окошко поиска файла с набранным `typed` и одной строкой - файлом вкладки `0`.
    fn quick_open(app: &mut App, typed: &str) {
        let path = app.parts.texts[&app.parts.panes[0]]
            .buffer()
            .path()
            .to_string_lossy()
            .into_owned();
        app.parts.prompt.line = Some(Line::new(PromptKind::File, typed.into()));
        app.parts.search.ranked += 1;
        app.ranked(app.parts.search.ranked, vec![path]);
    }

    #[test]
    fn path_with_line_and_column_jumps_there_and_past_the_end_stops_at_the_edge() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "one\ntwo\nthree\n");
        quick_open(&mut app, "a.txt:2:3");
        let row = app.parts.prompt.hit_row(0, "");
        assert_eq!(row.place, Some(Cursor { line: 1, column: 2 }));
        app.open_hit(0, false);
        assert!(app.parts.prompt.line.is_none());
        assert_eq!(
            crate::app::tests::tab(&app, 0).cursor(),
            Cursor { line: 1, column: 2 }
        );
        // Переход в уже открытом файле - в истории, как обычный.
        app.go_back_or_forward(true);
        assert_eq!(
            crate::app::tests::tab(&app, 0).cursor(),
            Cursor { line: 0, column: 0 }
        );
        // Колонка за концом строки - конец строки; строка за концом файла - последняя.
        quick_open(&mut app, "a.txt:1:99");
        app.open_hit(0, false);
        assert_eq!(
            crate::app::tests::tab(&app, 0).cursor(),
            Cursor { line: 0, column: 3 }
        );
        quick_open(&mut app, "a.txt:99");
        app.open_hit(0, false);
        assert_eq!(crate::app::tests::tab(&app, 0).cursor().line, 3);
    }

    #[test]
    fn path_with_line_opens_a_closed_file_on_that_line() {
        let (mut app, _events) = crate::app::tests::headless();
        let dir = crate::infra::util::TempDir::new("prompt");
        let path = dir.join("b.txt");
        fs::write(&path, "a\nb\nc\n").unwrap();
        app.parts.prompt.line = Some(Line::new(PromptKind::File, "b.txt(3)".into()));
        app.parts.search.ranked += 1;
        app.ranked(
            app.parts.search.ranked,
            vec![path.to_string_lossy().into_owned()],
        );
        app.open_hit(0, false);
        crate::app::tests::loaded(&mut app, pepe_core::Buffer::open(&path).unwrap());
        assert_eq!(
            crate::app::tests::tab(&app, app.parts.panes.active()).cursor(),
            Cursor { line: 2, column: 0 }
        );
    }

    #[test]
    fn any_listing_close_gives_the_keys_to_the_editor() {
        let (mut app, _events) = crate::app::tests::headless();
        app.parts.prompt.listing = true;
        app.focus(true);
        app.parts
            .mouse
            .set_hot(paint::Target::Head(paint::HeadSpot::Segment(0)));
        app.pick();
        assert!(!app.parts.prompt.listing && !app.parts.panes.browsing());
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
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "one\ntwo\nthree\n");
        let path = app.parts.texts[&app.parts.panes[0]]
            .buffer()
            .path()
            .to_string_lossy()
            .into_owned();
        let name = path.rsplit('/').next().unwrap().to_owned();
        let found = by_tail(std::slice::from_ref(&path), &format!("/var/www/{name}"));
        assert_eq!(found, [&path]);
        app.parts.prompt.line = Some(Line::new(PromptKind::File, format!("/var/www/{name}:2")));
        app.parts.search.ranked += 1;
        app.ranked(app.parts.search.ranked, vec![path]);
        app.open_hit(0, false);
        assert_eq!(
            crate::app::tests::tab(&app, 0).cursor(),
            Cursor { line: 1, column: 0 }
        );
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
