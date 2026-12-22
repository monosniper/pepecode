//! Собирает список файлов проекта по git или обходом каталогов, ищет в нём файл по концу пути и
//! отделяет от набранного пути место в файле.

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

/// Собирает файлы каталога `directory` (путь от корня `root`) и его подкаталогов по порядку имён,
/// но не больше `MAX_FILES`. Скрытые каталоги и каталоги из `IGNORED_DIRS` пропускаются. Обход
/// прекращается, как только `is_stale` скажет, что он больше не нужен.
pub fn walk(root: &Path, directory: &Path, files: &mut Vec<PathBuf>, is_stale: &dyn Fn() -> bool) {
    let Ok(entries) = fs::read_dir(root.join(directory)) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        if files.len() >= MAX_FILES || is_stale() {
            return;
        }
        let name = entry.file_name();
        let is_searched = name
            .to_str()
            .is_some_and(|name| !name.starts_with('.') && !IGNORED_DIRS.contains(&name));
        match entry.file_type() {
            Ok(kind) if kind.is_dir() && is_searched => {
                walk(root, &directory.join(name), files, is_stale)
            }
            Ok(kind) if kind.is_file() => files.push(directory.join(name)),
            _ => {}
        }
    }
}

/// Файлы проекта `root` путями от корня и признак, что список обрезан. В репозитории git это
/// отслеживаемые файлы и неотслеживаемые, которых нет в `.gitignore`; без git каталоги обходит
/// `walk`.
pub fn project_files(root: &Path, is_stale: &dyn Fn() -> bool) -> (Vec<PathBuf>, bool) {
    let arguments = ["ls-files", "-c", "-o", "--exclude-standard", "-z"];
    let Ok(output) = git::output(root, &arguments, LOCAL_TIMEOUT) else {
        let mut files = Vec::new();
        walk(root, Path::new(""), &mut files, is_stale);
        let is_truncated = files.len() >= MAX_FILES;

        return (files, is_truncated);
    };
    let mut files: Vec<PathBuf> = (output.split(|&byte| byte == 0))
        .filter(|path| !path.is_empty())
        .map(|file| PathBuf::from(crate::platform::os_str(file)))
        .collect();
    // Файл с конфликтом слияния git перечисляет несколько раз - по разу на каждую сторону.
    files.dedup();

    (files, false)
}

/// Наибольшее число файлов в списке быстрого открытия.
pub const MAX_RESULTS: usize = 200;

/// Файлы из `names`, у которых конец пути совпадает с концом набранного `typed`, хотя бы одно имя:
/// так находится путь с другой машины или из стектрейса. Чем длиннее совпавший хвост каталогов,
/// тем файл выше; при равном выше тот, чей путь короче и раньше по алфавиту. Не больше
/// `MAX_RESULTS`.
pub fn by_path_suffix<'a>(names: &'a [String], typed: &str) -> Vec<&'a String> {
    let typed_parts: Vec<&str> = typed.split('/').filter(|part| !part.is_empty()).collect();
    let matched_parts = |file: &String| {
        let parts = file.split('/').rev().zip(typed_parts.iter().rev());
        parts
            .take_while(|(file_part, typed_part)| file_part == *typed_part)
            .count()
    };
    let mut matches: Vec<_> = (names.iter())
        .map(|file| (matched_parts(file), file))
        .filter(|(part_count, _)| *part_count > 0)
        .collect();
    matches.sort_by(|a, b| {
        (b.0.cmp(&a.0))
            .then_with(|| a.1.len().cmp(&b.1.len()))
            .then_with(|| a.1.cmp(b.1))
    });
    matches.truncate(MAX_RESULTS);

    matches.into_iter().map(|(_, file)| file).collect()
}

/// Отделяет от набранного в поиске файла место: `путь:строка`, `путь:строка:колонка`,
/// `путь(строка)`, `путь#Lстрока`. Набирают строку и колонку с единицы, возвращаются они с нуля.
/// Абсолютный путь внутри проекта `root` и путь с `/` в начале становятся путями от корня проекта.
pub fn split_position<'a>(typed: &'a str, root: &Path) -> (&'a str, Option<TextPosition>) {
    let typed = typed.trim();
    // Переводит номер с единицы в номер с нуля.
    let parse_index = |text: &str| {
        let is_number = text.bytes().all(|byte| byte.is_ascii_digit());
        is_number
            .then(|| text.parse::<usize>().ok())?
            .map(|n| n.saturating_sub(1))
    };
    let position_after_path =
        |rest: &'a str, line: Option<usize>, column| Some((rest, line?, column));
    let path_and_position = typed
        .strip_suffix(')')
        .and_then(|head| head.rsplit_once('('))
        .and_then(|(rest, line)| position_after_path(rest, parse_index(line), 0))
        .or_else(|| {
            let (rest, line) = typed.rsplit_once("#L")?;
            position_after_path(rest, parse_index(line), 0)
        })
        .or_else(|| {
            let (rest, last_number) = typed.rsplit_once(':')?;
            match rest
                .rsplit_once(':')
                .map(|(path, line)| (path, parse_index(line)))
            {
                Some((path, Some(line))) => {
                    position_after_path(path, Some(line), parse_index(last_number)?)
                }
                _ => position_after_path(rest, parse_index(last_number), 0),
            }
        });
    let (path, position) = match path_and_position {
        Some((path, line, column)) => (path, Some(TextPosition { line, column })),
        None => (typed, None),
    };
    let path_in_project = (root.to_str())
        .and_then(|root| path.strip_prefix(root.trim_end_matches('/')))
        .filter(|rest| rest.starts_with('/'));
    let path = path_in_project.unwrap_or(path).trim_start_matches('/');

    (path, position)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::fuzzy::rank;

    #[test]
    fn place_tail_is_split_off_the_typed_path() {
        let root = Path::new("/home/me/proj");
        let position = |line, column| Some(TextPosition { line, column });
        let split = |typed| split_position(typed, root);
        assert_eq!(split("app/x.php:158"), ("app/x.php", position(157, 0)));
        assert_eq!(split(" x.php:3:7 "), ("x.php", position(2, 6)));
        assert_eq!(split("x.php(12)"), ("x.php", position(11, 0)));
        assert_eq!(split("x.php#L5"), ("x.php", position(4, 0)));
        assert_eq!(split("x.php:0"), ("x.php", position(0, 0)));
        // Абсолютный путь внутри проекта и путь от корня с `/` - от корня проекта.
        assert_eq!(
            split("/home/me/proj/app/x.php:2"),
            ("app/x.php", position(1, 0))
        );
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
        let find = |typed| by_path_suffix(&names, typed);
        // Однозначный хвост: файл первым.
        assert_eq!(find("var/www/project/app/libs/x.php")[0], "app/libs/x.php");
        // Одинаковый хвост у нескольких: все первыми, дальше - по длине совпадения.
        assert_eq!(
            find("var/www/libs/x.php"),
            ["app/libs/x.php", "old/libs/x.php", "x.php", "src/x.php"]
        );
        assert!(find("var/www/z.php").is_empty());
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
