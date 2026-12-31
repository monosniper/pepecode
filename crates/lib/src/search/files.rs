//! Собирает список файлов проекта по git или обходом каталогов, ищет в нём файл по концу пути и
//! отделяет от набранного пути место в файле.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use pepe_core::TextPosition;
use pepe_ui::project_files::LIBRARY_DIRS;

use crate::{
    infra::{failure::Failure, process::LOCAL_TIMEOUT},
    lang::languages::Language,
    search::scope::SearchScope,
    text::UiText,
    vcs::{
        git,
        queries::{self, ListedFiles},
    },
};

/// Больше стольких файлов обход проекта без git не собирает.
pub const MAX_FILES: usize = 200_000;

/// Обход каталогов проекта там, где списка файлов у git нет.
struct Walk<'a> {
    root: &'a Path,
    scope: &'a SearchScope,
    max_files: usize,
    is_stale: &'a dyn Fn() -> bool,
    files: Vec<PathBuf>,
    /// Пропущенные директории с библиотеками и собранным (`library_dirs` и `build_dirs` языков).
    library_dirs: Vec<PathBuf>,
}

impl<'a> Walk<'a> {
    fn new(
        (root, scope): (&'a Path, &'a SearchScope),
        max_files: usize,
        is_stale: &'a dyn Fn() -> bool,
    ) -> Self {
        Walk {
            root,
            scope,
            max_files,
            is_stale,
            files: Vec::new(),
            library_dirs: Vec::new(),
        }
    }

    /// Добавляет файлы области по порядку имён, начиная с каталога `directory` (путь от корня), пока
    /// их не больше предела. Скрытые каталоги пропускаются, а без `enters_libraries` - и библиотеки с
    /// собранным. Обход прекращается, как только он больше не нужен.
    fn visit(&mut self, directory: &Path, enters_libraries: bool) {
        let Ok(entries) = fs::read_dir(self.root.join(directory)) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            if self.files.len() >= self.max_files || (self.is_stale)() {
                return;
            }
            let name = entry.file_name();
            let shown_name = name.to_str().filter(|name| !name.starts_with('.'));
            let is_library = shown_name.is_some_and(|name| {
                LIBRARY_DIRS.contains(&name) || Language::BUILD_DIRS.contains(&name)
            });
            let path = directory.join(&name);
            match entry.file_type() {
                Ok(kind) if kind.is_dir() && shown_name.is_some() && self.scope.is_nested() => {
                    match is_library && !enters_libraries {
                        true => self.library_dirs.push(path),
                        false => self.visit(&path, enters_libraries),
                    }
                }
                Ok(kind) if kind.is_file() && self.scope.has_masked(&path) => self.files.push(path),
                _ => {}
            }
        }
    }

    /// Обходит область целиком. Библиотеки и собранное, если ищут и в них, стоят после остального:
    /// предел сначала расходуют свои файлы.
    fn visit_scope(&mut self) {
        self.visit(self.scope.base(), false);
        if self.scope.has_vendor {
            for directory in std::mem::take(&mut self.library_dirs) {
                self.visit(&directory, true);
            }
        }
    }
}

/// Файлы проекта путями от его корня.
#[derive(Debug, Default, PartialEq)]
pub struct ProjectFiles {
    pub paths: Vec<PathBuf>,
    /// Файлов больше, чем в `paths`.
    pub is_truncated: bool,
}

/// Файлы области `scope` проекта `root`. В репозитории git это отслеживаемые файлы и
/// неотслеживаемые, которых нет в `.gitignore`; если в выбранной директории git таких не видит
/// (`vendor`), то все её файлы. Если ищут и в библиотеках (`has_vendor`), после своих файлов стоят
/// те, что прячет `.gitignore`. Без git каталоги обходит `Walk`. Символьных ссылок в списке нет: их
/// цель бывает и вне проекта. Ошибка - git не ответил или отказал в самом репозитории: обход вместо
/// него отдал бы и игнорируемые файлы. Если `is_stale` ответил "да", обход обрывается, и список
/// неполон.
pub fn project_files(
    root: &Path,
    scope: &SearchScope,
    is_stale: &dyn Fn() -> bool,
) -> Result<ProjectFiles, Failure> {
    files_within((root, scope), is_stale, (MAX_FILES, LOCAL_TIMEOUT))
}

/// `project_files` с пределом числа файлов для обхода и сроком для git.
fn files_within(
    (root, scope): (&Path, &SearchScope),
    is_stale: &dyn Fn() -> bool,
    (max_files, timeout): (usize, Duration),
) -> Result<ProjectFiles, Failure> {
    let base = root.join(scope.base());
    if scope.directory.is_some() && !base.is_dir() {
        return Ok(ProjectFiles::default());
    }
    // Команда идёт в самой директории: git обходит только её, а у подмодуля отвечает его
    // репозиторий.
    let list = |listed| {
        let query = queries::files(listed, scope.base());

        git::answer_in_repository(&base, &query, timeout)
    };
    let Some(mut paths) = list(ListedFiles::Own)? else {
        if git::is_installed() && git::is_in_working_copy(&base) {
            return Err(UiText::GitRefusedFiles.into());
        }
        // Лишний файл отличает обрезанный список от полного.
        let mut walk = Walk::new((root, scope), max_files + 1, is_stale);
        walk.visit_scope();
        let mut paths = walk.files;
        let is_truncated = paths.len() > max_files;
        paths.truncate(max_files);

        return Ok(ProjectFiles {
            paths,
            is_truncated,
        });
    };
    let is_unseen_directory = paths.is_empty() && !scope.base().as_os_str().is_empty();
    let hidden_paths = match () {
        () if is_unseen_directory => list(ListedFiles::Untracked)?,
        () if scope.has_vendor => list(ListedFiles::Ignored)?,
        () => None,
    };
    paths.retain(|path| scope.contains(path));
    // Свои файлы в списке все, а скрытых - сколько осталось до предела и лишний.
    let max_files = max_files.max(paths.len());
    let mut walk = Walk::new((root, scope), max_files + 1 - paths.len(), is_stale);
    for path in hidden_paths.unwrap_or_default() {
        // Вложенный репозиторий git называет одной строкой со слэшем в конце.
        match path.as_os_str().as_encoded_bytes().ends_with(b"/") {
            true if scope.is_nested() => walk.visit(&path, true),
            false if scope.contains(&path) => walk.files.push(path),
            _ => {}
        }
    }
    paths.append(&mut walk.files);
    let is_truncated = paths.len() > max_files;
    paths.truncate(max_files);
    // Файл с конфликтом слияния git перечисляет несколько раз - по разу на каждую сторону.
    paths.dedup();
    let is_link = |path: &PathBuf| {
        let metadata = fs::symlink_metadata(root.join(path));

        metadata.is_ok_and(|metadata| metadata.is_symlink())
    };
    paths.retain(|path| is_stale() || !is_link(path));

    Ok(ProjectFiles {
        paths,
        is_truncated,
    })
}

/// Наибольшее число файлов в списке быстрого открытия.
pub const MAX_RESULTS: usize = 200;

/// Файлы из `names`, у которых конец пути совпадает с концом набранного `typed_text`, хотя бы одно
/// имя: так находится путь с другой машины или из стектрейса. Имя подходит и без расширения: так
/// находится файл класса `App\Models\User`. Чем длиннее совпавший хвост каталогов, тем файл выше;
/// при равном выше тот, чей путь короче и раньше по алфавиту. Не больше `MAX_RESULTS`.
pub fn by_path_suffix<'a>(names: &'a [String], typed_text: &str) -> Vec<&'a String> {
    let typed_parts: Vec<&str> = typed_text
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let matched_parts = |file: &String| {
        let parts = file.split('/').rev().zip(typed_parts.iter().rev());
        parts
            .enumerate()
            .take_while(|(index, (file_part, typed_part))| {
                let stem = file_part.rsplit_once('.').map(|(stem, _)| stem);

                file_part == *typed_part || *index == 0 && stem == Some(**typed_part)
            })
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

/// Искомое поиска файла по выделенному в тексте `selected_text`. Имя остаётся как есть, а путь и имя
/// класса с пространством имён (`App\Models\User`) становятся путём с `/` в начале: по нему файл
/// находится и тогда, когда начало пути в проекте другое. Части `.` и `..` отбрасываются. `None` -
/// имени в выделенном нет.
pub fn selected_file_query(selected_text: &str) -> Option<String> {
    let selected_text = selected_text.trim();
    let is_separator = |char| matches!(char, '/' | '\\');
    let parts: Vec<&str> = (selected_text.split(is_separator))
        .filter(|part| !matches!(*part, "" | "." | ".."))
        .collect();
    if parts.is_empty() {
        return None;
    }

    Some(match selected_text.contains(is_separator) {
        true => format!("/{}", parts.join("/")),
        false => selected_text.to_owned(),
    })
}

/// Отделяет от набранного в поиске файла место: `путь:строка`, `путь:строка:колонка`,
/// `путь(строка)`, `путь#Lстрока`. Набирают строку и колонку с единицы, возвращаются они с нуля.
/// Абсолютный путь внутри проекта `root` и путь с `/` в начале становятся путями от корня проекта.
pub fn split_position<'a>(typed_text: &'a str, root: &Path) -> (&'a str, Option<TextPosition>) {
    let typed_text = typed_text.trim();
    // Переводит номер с единицы в номер с нуля.
    let parse_index = |text: &str| {
        let is_number = text.bytes().all(|byte| byte.is_ascii_digit());
        is_number
            .then(|| text.parse::<usize>().ok())?
            .map(|n| n.saturating_sub(1))
    };
    let position_after_path =
        |rest: &'a str, line: Option<usize>, column| Some((rest, line?, column));
    let path_and_position = typed_text
        .strip_suffix(')')
        .and_then(|head| head.rsplit_once('('))
        .and_then(|(rest, line)| position_after_path(rest, parse_index(line), 0))
        .or_else(|| {
            let (rest, line) = typed_text.rsplit_once("#L")?;
            position_after_path(rest, parse_index(line), 0)
        })
        .or_else(|| {
            let (rest, last_number) = typed_text.rsplit_once(':')?;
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
        None => (typed_text, None),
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
    use crate::search::scope::{FileMask, ScopeDirectory};
    use crate::vcs::{
        test_repository::{OddRepository, odd_paths},
        user_command,
    };
    use crate::{infra::util::TempDir, search::fuzzy::rank};

    #[test]
    fn place_tail_is_split_off_the_typed_path() {
        let root = Path::new("/home/me/proj");
        let position = |line, column| Some(TextPosition { line, column });
        let split = |typed_text| split_position(typed_text, root);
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
    fn full_list_of_the_limit_is_not_called_truncated() {
        let root = TempDir::new("walk-limit");
        for name in ["a", "b", "c"] {
            fs::write(root.join(name), "").unwrap();
        }
        let list = |max_files| {
            files_within(
                (&root, &SearchScope::default()),
                &|| false,
                (max_files, LOCAL_TIMEOUT),
            )
            .unwrap()
        };
        let full_list = list(3);
        assert_eq!((full_list.paths.len(), full_list.is_truncated), (3, false));
        let cut_list = list(2);
        assert_eq!((cut_list.paths.len(), cut_list.is_truncated), (2, true));
    }

    /// Без git имена библиотек и собранного известны из описаний языков.
    #[test]
    fn libraries_and_build_results_are_left_out_without_git() {
        let root = TempDir::new("walk-dirs");
        for directory in ["vendor", "web/node_modules", "target", ".hidden", "src"] {
            fs::create_dir_all(root.join(directory)).unwrap();
            fs::write(root.join(directory).join("a"), "").unwrap();
        }
        let files = project_files(&root, &SearchScope::default(), &|| false).unwrap();
        assert_eq!(files.paths, [PathBuf::from("src/a")]);
    }

    #[test]
    fn links_are_left_out_with_git_and_without_it() {
        let root = TempDir::new("links");
        let outside = TempDir::new("links-outside");
        fs::write(outside.join("чужой.txt"), "x").unwrap();
        fs::write(root.join("свой.txt"), "x").unwrap();
        std::os::unix::fs::symlink(outside.join("чужой.txt"), root.join("ссылка.txt")).unwrap();
        let list = || {
            project_files(&root, &SearchScope::default(), &|| false)
                .unwrap()
                .paths
        };
        assert_eq!(list(), [PathBuf::from("свой.txt")], "без git");
        for arguments in [&["init", "-q"][..], &["add", "."]] {
            user_command::call_for_user(&root, arguments, LOCAL_TIMEOUT).unwrap();
        }
        assert_eq!(list(), [PathBuf::from("свой.txt")], "с git");
    }

    #[test]
    fn every_name_of_the_repository_is_listed() {
        let repository = OddRepository::new("odd-files");
        let files = project_files(&repository.root, &SearchScope::default(), &|| false).unwrap();
        let expected = odd_paths();
        let expected = expected
            .iter()
            .map(|path| path.on_disk(Path::new("")).unwrap());
        assert_eq!(files.paths, expected.collect::<Vec<_>>());
    }

    /// Пути файлов директории `directory`, с вложенными или без них, подошедших под маску `mask`.
    fn scoped_files(root: &Path, (directory, is_nested): (&str, bool), mask: &str) -> Vec<String> {
        let scope = SearchScope {
            directory: Some(ScopeDirectory {
                path: directory.into(),
                is_nested,
            }),
            mask: FileMask::parse(mask).unwrap(),
            ..SearchScope::default()
        };
        let files = project_files(root, &scope, &|| false).unwrap().paths;

        (files.iter())
            .map(|path| path.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn scope_is_listed_alike_with_git_and_without_it() {
        let root = TempDir::new("scoped-files");
        for file in ["app/a.php", "app/b.txt", "app/deep/c.php", "lib/d.php"] {
            fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            fs::write(root.join(file), "x").unwrap();
        }
        let check = |case: &str| {
            let list = |directory, mask| scoped_files(&root, directory, mask);
            let nested = list(("app", true), "*.php");
            assert_eq!(nested, ["app/a.php", "app/deep/c.php"], "{case}");
            assert_eq!(list(("app", false), "*.php"), ["app/a.php"], "{case}");
            assert_eq!(list(("app/deep", true), ""), ["app/deep/c.php"], "{case}");
            assert!(list(("нет", true), "").is_empty(), "{case}");
        };
        check("без git");
        user_command::call_for_user(&root, &["init", "-q"], LOCAL_TIMEOUT).unwrap();
        check("с git");
    }

    /// С библиотеками список длиннее, но свои файлы стоят раньше: без git пропущены директории
    /// языков, а с ним - то, что прячет `.gitignore`.
    #[test]
    fn libraries_come_after_own_files_when_they_are_searched() {
        let root = TempDir::new("vendor-files");
        for file in [
            "node_modules/a/node_modules/b.js",
            "src/c.js",
            "vendor/pkg/d.js",
            "vendor/pkg/e.md",
            ".cache/f.js",
        ] {
            fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            fs::write(root.join(file), "x").unwrap();
        }
        let files = |has_vendor, max_files| {
            let scope = SearchScope {
                mask: FileMask::parse("*.js").unwrap(),
                has_vendor,
                ..SearchScope::default()
            };
            let files =
                files_within((&root, &scope), &|| false, (max_files, LOCAL_TIMEOUT)).unwrap();
            let paths = files.paths.iter().map(|path| path.to_str().unwrap().into());

            (paths.collect::<Vec<String>>(), files.is_truncated)
        };
        let libraries = ["node_modules/a/node_modules/b.js", "vendor/pkg/d.js"];
        assert_eq!(files(false, 9), (vec!["src/c.js".into()], false));
        let expected = ["src/c.js", libraries[0], libraries[1]].map(String::from);
        assert_eq!(files(true, 9), (expected.to_vec(), false));
        assert_eq!(files(true, 2), (expected[..2].to_vec(), true), "предел");

        user_command::call_for_user(&root, &["init", "-q"], LOCAL_TIMEOUT).unwrap();
        fs::write(root.join(".gitignore"), "vendor/\nnode_modules\n.cache\n").unwrap();
        // Библиотека со своим репозиторием видна целиком.
        user_command::call_for_user(&root.join("vendor/pkg"), &["init", "-q"], LOCAL_TIMEOUT)
            .unwrap();
        assert_eq!(files(false, 9), (vec!["src/c.js".into()], false));
        let expected = ["src/c.js", ".cache/f.js", libraries[0], libraries[1]].map(String::from);
        assert_eq!(files(true, 9), (expected.to_vec(), false));
        assert_eq!(files(true, 4), (expected.to_vec(), false), "ровно предел");
        assert_eq!(files(true, 3), (expected[..3].to_vec(), true), "предел");
    }

    /// Предел обхода считает только подошедшие под маску.
    #[test]
    fn mask_does_not_spend_the_limit_of_the_walk() {
        let root = TempDir::new("masked-limit");
        for name in ["a.txt", "b.txt", "c.php"] {
            fs::write(root.join(name), "").unwrap();
        }
        let scope = SearchScope {
            mask: FileMask::parse("*.php").unwrap(),
            ..SearchScope::default()
        };
        let files = files_within((&root, &scope), &|| false, (1, LOCAL_TIMEOUT)).unwrap();
        assert_eq!(
            (files.paths, files.is_truncated),
            (vec!["c.php".into()], false)
        );
    }

    /// Директорию выбрали сами, поэтому файлы в ней находятся, даже если git их не видит.
    #[test]
    fn ignored_directory_is_listed_when_it_is_chosen() {
        let root = TempDir::new("ignored-scope");
        user_command::call_for_user(&root, &["init", "-q"], LOCAL_TIMEOUT).unwrap();
        fs::write(root.join(".gitignore"), "vendor/\n*.log\n").unwrap();
        fs::create_dir_all(root.join("vendor/pkg")).unwrap();
        fs::create_dir_all(root.join("app")).unwrap();
        for file in ["vendor/pkg/a.php", "app/b.php", "app/c.log"] {
            fs::write(root.join(file), "x").unwrap();
        }
        assert_eq!(
            scoped_files(&root, ("vendor", true), ""),
            ["vendor/pkg/a.php"]
        );
        assert_eq!(scoped_files(&root, ("app", true), ""), ["app/b.php"]);
        assert_eq!(
            scoped_files(&root, ("", true), ""),
            [".gitignore", "app/b.php"]
        );
    }

    /// Git отказал в самом репозитории: обходом в список попали бы игнорируемые файлы.
    #[test]
    fn refusal_inside_a_repository_is_an_error() {
        let root = TempDir::new("files-refused");
        fs::write(root.join("a"), "").unwrap();
        assert!(
            project_files(&root, &SearchScope::default(), &|| false).is_ok(),
            "репозитория нет"
        );
        fs::create_dir(root.join(".git")).unwrap();
        fs::write(root.join(".git/HEAD"), "испорчен").unwrap();
        fs::create_dir(root.join("src")).unwrap();
        assert!(project_files(&root, &SearchScope::default(), &|| false).is_err());
        assert!(project_files(&root.join("src"), &SearchScope::default(), &|| false).is_err());
        assert!(project_files(&root.join(".git"), &SearchScope::default(), &|| false).is_ok());
    }

    #[test]
    fn silent_git_is_an_error_and_not_a_walk() {
        let root = TempDir::new("silent-git");
        user_command::call_for_user(&root, &["init", "-q"], LOCAL_TIMEOUT).unwrap();
        fs::write(root.join(".gitignore"), "dist.js\n").unwrap();
        fs::write(root.join("dist.js"), "").unwrap();
        let list = |timeout| {
            files_within(
                (&root, &SearchScope::default()),
                &|| false,
                (MAX_FILES, timeout),
            )
        };
        assert!(list(Duration::ZERO).is_err());
        let files = list(LOCAL_TIMEOUT).unwrap();
        assert_eq!(files.paths, [PathBuf::from(".gitignore")]);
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
        let find = |typed_text| by_path_suffix(&names, typed_text);
        // Однозначный хвост: файл первым.
        assert_eq!(find("var/www/project/app/libs/x.php")[0], "app/libs/x.php");
        // Одинаковый хвост у нескольких: все первыми, дальше - по длине совпадения.
        assert_eq!(
            find("var/www/libs/x.php"),
            ["app/libs/x.php", "old/libs/x.php", "x.php", "src/x.php"]
        );
        assert!(find("var/www/z.php").is_empty());
        // Без расширения подходит только имя файла, а не директория.
        assert_eq!(find("App/libs/x")[0], "app/libs/x.php");
        assert!(find("x/libs").is_empty());
    }

    #[test]
    fn selected_path_or_class_becomes_a_path_and_a_name_stays() {
        let query = |selected_text| selected_file_query(selected_text);
        let cases = [
            ("User.php", "User.php"),
            (" User.php:12 ", "User.php:12"),
            ("app/Models/User.php:3:7", "/app/Models/User.php:3:7"),
            ("App\\Models\\User", "/App/Models/User"),
            ("\\App\\\\Models\\\\User", "/App/Models/User"),
            ("../../Models/./User.php", "/Models/User.php"),
            ("/home/me/proj/app/x.php", "/home/me/proj/app/x.php"),
        ];
        for (selected_text, expected) in cases {
            assert_eq!(query(selected_text).as_deref(), Some(expected));
        }
        for blank_text in ["", "  ", "/", "..", "../"] {
            assert_eq!(query(blank_text), None, "{blank_text:?}");
        }
    }

    #[test]
    fn files_are_ranked_best_first_and_cut_to_the_limit() {
        let names = ["src/b.rs", "src/a.rs", "lib/deep/a.rs", "readme.md"].map(String::from);
        assert_eq!(
            rank(&names, "a.rs", true, 10, &|| false),
            ["src/a.rs", "lib/deep/a.rs"]
        );
        assert_eq!(rank(&names, "rs", true, 2, &|| false).len(), 2);
        // Опечатка: близкое имя файла, но не у веток.
        assert_eq!(rank(&names, "raedme", true, 10, &|| false), ["readme.md"]);
        assert!(rank(&names, "raedme", false, 10, &|| false).is_empty());
    }
}
