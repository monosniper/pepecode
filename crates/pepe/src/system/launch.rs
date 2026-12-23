//! Запуск: разбор аргументов командной строки, каталоги настроек и состояния.

use std::{
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
};

use pepe_lib::{platform, updates::app_version::AppVersion};
use pepe_ui::text::{Phrase, UiText, t};

pub fn dirs() -> (Option<PathBuf>, Option<PathBuf>) {
    (platform::config(), platform::state())
}

/// Что открыть.
#[derive(Debug, Default, PartialEq)]
pub struct Launch {
    /// Корень проекта; пустой - окно без проекта.
    pub root: PathBuf,
    pub file: Option<PathBuf>,
    /// Ревизия git, от которой окно показывает изменения: её полный хеш.
    pub base: Option<String>,
    /// Подпись просмотра: имя ветки или запроса на слияние.
    pub label: Option<String>,
}

/// Почему редактор не запустился: текст и код выхода.
#[derive(Debug, PartialEq)]
pub struct LaunchError(pub String, pub u8);

/// Ответ на ключ `argument`, после которого редактор завершается: версия, справка или отказ.
/// `None` - это не ключ, а путь.
pub fn flag_answer(argument: Option<&OsStr>) -> Option<Result<String, LaunchError>> {
    let argument = argument?.to_string_lossy();
    match &*argument {
        "--version" => Some(Ok(format!("pepe {}", AppVersion::current()))),
        "--help" => Some(Ok(t(UiText::CommandHelp).into())),
        flag if flag.starts_with('-') => {
            let error = Phrase::UnknownFlag(&flag).to_string();

            Some(Err(LaunchError(error, 2)))
        }
        _ => None,
    }
}

/// Полный ли это хеш коммита: 40 или 64 шестнадцатеричных символа.
fn is_revision(base: &str) -> bool {
    matches!(base.len(), 40 | 64) && base.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Ближайший к файлу `file` каталог с `.git` вверх от него. У рабочей копии git `.git` - файл.
fn repository_root(file: &Path) -> Option<&Path> {
    file.ancestors()
        .skip(1)
        .find(|folder| folder.join(".git").exists())
}

impl Launch {
    /// Разбирает аргументы: путь, ревизия и подпись. Путь - каталог проекта или файл, тогда
    /// проект - его репозиторий git, а без репозитория файл открывается без проекта. Без пути
    /// открывается проект `last_project`.
    pub fn parse(
        arguments: impl IntoIterator<Item = OsString>,
        last_project: impl FnOnce() -> Option<PathBuf>,
    ) -> Result<Launch, LaunchError> {
        let mut arguments = arguments.into_iter();
        let path = arguments.next().map(PathBuf::from);
        let mut next_argument = || Some(arguments.next()?.to_string_lossy().into_owned());
        let (base, label) = (next_argument(), next_argument());
        if let Some(base) = base.as_ref().filter(|base| !is_revision(base)) {
            return Err(LaunchError(Phrase::NotRevision(&base).to_string(), 2));
        }
        let launch = Launch {
            base,
            label,
            ..Launch::default()
        };
        let Some(path) = path else {
            let root = last_project().unwrap_or_default();

            return Ok(Launch { root, ..launch });
        };
        let to_error = |error| LaunchError(format!("pepe: {}: {error}", path.display()), 1);
        let path = fs::canonicalize(&path).map_err(to_error)?;

        if path.is_dir() {
            return Ok(Launch {
                root: path,
                ..launch
            });
        }

        Ok(Launch {
            root: repository_root(&path)
                .map(Path::to_owned)
                .unwrap_or_default(),
            file: Some(path),
            ..launch
        })
    }
}

#[cfg(test)]
mod tests {
    use pepe_lib::infra::util::TempDir;

    use super::*;

    fn parse(words: &[&str]) -> Result<Launch, LaunchError> {
        let last_project = || Some(PathBuf::from("/last"));

        Launch::parse(words.iter().map(OsString::from), last_project)
    }

    #[test]
    fn project_of_a_file_is_its_nearest_repository() {
        let dir = TempDir::new("launch-file");
        let root = fs::canonicalize(&dir).unwrap();
        let (repository, nested) = (root.join("repo"), root.join("repo/src/deep"));
        let worktree = root.join("repo/worktree");
        fs::create_dir_all(repository.join(".git")).unwrap();
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir_all(&worktree).unwrap();
        fs::write(worktree.join(".git"), "gitdir: ../.git/worktrees/w").unwrap();
        let project_of = |file: PathBuf| {
            fs::write(&file, "").unwrap();
            let launch = parse(&[file.to_str().unwrap()]).unwrap();
            assert_eq!(launch.file, Some(file));

            launch.root
        };

        assert_eq!(project_of(nested.join("a.rs")), repository);
        assert_eq!(project_of(repository.join("b.rs")), repository);
        assert_eq!(project_of(worktree.join("c.rs")), worktree);
        assert_eq!(project_of(root.join("alone.rs")), PathBuf::new());
    }

    #[test]
    fn path_is_a_project_or_a_file() {
        let dir = TempDir::new("launch");
        let root = fs::canonicalize(&dir).unwrap();
        fs::write(dir.join("a.rs"), "").unwrap();
        let dir_path = dir.display().to_string();
        let project = Launch {
            root: root.clone(),
            ..Launch::default()
        };
        assert_eq!(parse(&[&dir_path]), Ok(project));
        let file = Launch {
            file: Some(root.join("a.rs")),
            ..Launch::default()
        };
        assert_eq!(
            parse(&[&format!(
                "{dir_path}/../{}/a.rs",
                dir.file_name().unwrap().display()
            )]),
            Ok(file)
        );
        assert_eq!(parse(&[]).unwrap().root, PathBuf::from("/last"));
        let missing = parse(&[&format!("{dir_path}/b")]).unwrap_err();
        assert_eq!(missing.1, 1);
        assert!(missing.0.contains("/b: "), "{}", missing.0);
    }

    #[test]
    fn flags_are_answered_without_a_window() {
        let answer = |argument: &str| flag_answer(Some(argument.as_ref()));
        let version = answer("--version").unwrap().unwrap();
        assert_eq!(version, format!("pepe {}", AppVersion::current()));
        let help = answer("--help").unwrap().unwrap();
        assert!(help.contains("--version") && help.contains("--help"));
        for flag in ["-", "-v", "--versions"] {
            let error = answer(flag).unwrap().unwrap_err();
            assert!(
                error.0.contains(flag) && error.0.contains("--help"),
                "{}",
                error.0
            );
            assert_eq!(error.1, 2);
        }
        assert_eq!(answer("проект"), None);
        assert_eq!(answer("./-v"), None);
        assert_eq!(flag_answer(None), None);
    }

    #[test]
    fn revision_is_a_whole_hash() {
        let hash = "0123456789abcdef0123456789abcdef01234567";
        let launch = parse(&["/", hash, "ветка"]).unwrap();
        assert_eq!(launch.base.as_deref(), Some(hash));
        assert_eq!(launch.label.as_deref(), Some("ветка"));
        assert_eq!(parse(&["/", "main"]).unwrap_err().1, 2);
        assert_eq!(parse(&["/", &hash[1..]]).unwrap_err().1, 2);
    }
}
