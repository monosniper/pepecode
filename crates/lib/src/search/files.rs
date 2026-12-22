//! Файлы проекта: список по git или обходом каталогов, место в набранном пути, поиск по хвосту
//! пути.

use std::{
    fs,
    path::{Path, PathBuf},
};

use pepe_core::TextPosition;

use crate::{infra::process::LOCAL_TIMEOUT, vcs::git};

/// Каталоги, в которые не заходит обход проекта без git.
const IGNORED_DIRS: [&str; 3] = ["target", "node_modules", "vendor"];

/// Больше стольких файлов обход проекта без git не собирает.
pub const MAX_FILES: usize = 200_000;

/// Собирает файлы каталога `dir` (путь от корня `root`) и его подкаталогов, кроме скрытых
/// и каталогов из `IGNORED_DIRS`, но не больше `MAX_FILES`, по порядку имён; `stale` - обход больше не
/// нужен.
pub fn walk(root: &Path, dir: &Path, files: &mut Vec<PathBuf>, stale: &dyn Fn() -> bool) {
    let Ok(entries) = fs::read_dir(root.join(dir)) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        if files.len() >= MAX_FILES || stale() {
            return;
        }
        let name = entry.file_name();
        let known = name
            .to_str()
            .is_some_and(|name| !name.starts_with('.') && !IGNORED_DIRS.contains(&name));
        match entry.file_type() {
            Ok(kind) if kind.is_dir() && known => walk(root, &dir.join(name), files, stale),
            Ok(kind) if kind.is_file() => files.push(dir.join(name)),
            _ => {}
        }
    }
}

/// Файлы проекта `root`, пути от корня: в репозитории git - отслеживаемые и неотслеживаемые не
/// из `.gitignore`, без git - обход каталогов; обрезан ли обход.
pub fn project_files(root: &Path, stale: &dyn Fn() -> bool) -> (Vec<PathBuf>, bool) {
    let listed = ["ls-files", "-c", "-o", "--exclude-standard", "-z"];
    let Ok(listed) = git::output(root, &listed, LOCAL_TIMEOUT) else {
        let mut files = Vec::new();
        walk(root, Path::new(""), &mut files, stale);
        let cut = files.len() >= MAX_FILES;

        return (files, cut);
    };
    let mut files: Vec<PathBuf> = (listed.split(|&byte| byte == 0))
        .filter(|path| !path.is_empty())
        .map(|file| PathBuf::from(crate::platform::os_str(file)))
        .collect();
    // Файл с конфликтом слияния git перечисляет по разу на каждую сторону.
    files.dedup();

    (files, false)
}

/// Наибольшее число файлов в списке быстрого открытия.
pub const MAX_RESULTS: usize = 200;

/// Файлы из `names`, у которых совпадает с концом пути `typed` хотя бы имя: путь с другой машины
/// или из стектрейса. Первыми - с самым длинным совпавшим хвостом по каталогам, при равных -
/// короче и раньше по алфавиту; не больше `FILES`.
pub fn by_path_suffix<'a>(names: &'a [String], typed: &str) -> Vec<&'a String> {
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
    found.truncate(MAX_RESULTS);

    found.into_iter().map(|(_, file)| file).collect()
}

/// Набранное в поиске файла без хвоста места (`путь:строка`, `путь:строка:колонка`,
/// `путь(строка)`, `путь#Lстрока`; строка и колонка с единицы) и место с нуля. Путь внутри
/// проекта `root` и путь от его корня с `/` в начале - от корня.
pub fn split_position<'a>(typed: &'a str, root: &Path) -> (&'a str, Option<TextPosition>) {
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
        Some((path, line, column)) => (path, Some(TextPosition { line, column })),
        None => (typed, None),
    };
    let inside = (root.to_str())
        .and_then(|root| path.strip_prefix(root.trim_end_matches('/')))
        .filter(|rest| rest.starts_with('/'));
    let path = inside.unwrap_or(path).trim_start_matches('/');

    (path, place)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::fuzzy::rank;

    #[test]
    fn place_tail_is_split_off_the_typed_path() {
        let root = Path::new("/home/me/proj");
        let at = |line, column| Some(TextPosition { line, column });
        let split = |typed| split_position(typed, root);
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
    fn foreign_path_finds_project_files_by_the_longest_tail() {
        let names = [
            "app/libs/x.php",
            "old/libs/x.php",
            "src/x.php",
            "x.php",
            "app/libs/y.php",
        ]
        .map(String::from);
        let tail = |typed| by_path_suffix(&names, typed);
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
