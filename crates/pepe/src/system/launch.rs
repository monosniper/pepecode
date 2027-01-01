//! Запуск: разбор аргументов командной строки, каталоги настроек и состояния.

use std::{
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
};

use pepe_core::visible_path;

use pepe_lib::{platform, updates::app_version::AppVersion};
use pepe_ui::text::{Phrase, UiText, shown, t};

pub fn dirs() -> (Option<PathBuf>, Option<PathBuf>) {
    (platform::config(), platform::state())
}

/// Что открыть.
#[derive(Debug, Default, PartialEq)]
pub struct Launch {
    /// Корень проекта; пустой - окно без проекта.
    pub root: PathBuf,
    pub file: Option<PathBuf>,
    pub review: LeftReview,
}

/// Открыть ли вместо проекта запрос на слияние, с которым окно закрыли.
#[derive(Debug, Default, PartialEq)]
pub enum LeftReview {
    /// Нет: открыть просили сам проект, файл или пустое окно.
    #[default]
    Skip,
    /// Да, если проект закрыли с открытым запросом.
    Remembered,
    /// Запрос по этой ссылке: он был открыт в окне, которое перезапустили.
    Link(String),
}

/// Почему редактор не запустился: текст и код выхода.
#[derive(Debug, PartialEq)]
pub struct LaunchError(pub String, pub u8);

/// Ключ режима отладки: с ним журнал подробнее.
const DEBUG_FLAG: &str = "--debug";

/// Убирает из `arguments` ключ режима отладки; `true` - он там был.
pub fn take_debug_flag(arguments: &mut Vec<OsString>) -> bool {
    let count = arguments.len();
    arguments.retain(|argument| argument != DEBUG_FLAG);

    arguments.len() < count
}

/// Ответ на ключ `argument`, после которого редактор завершается: версия, справка или отказ.
/// `None` - это не ключ, а путь.
pub fn flag_answer(argument: Option<&OsStr>) -> Option<Result<String, LaunchError>> {
    let argument = visible_path(argument?).text;
    match &*argument {
        "--version" => Some(Ok(format!("pepe {}", AppVersion::current()))),
        "--help" => Some(Ok(
            t(UiText::CommandHelp).replace("{state}", platform::SHOWN_STATE)
        )),
        EMPTY_WINDOW_FLAG | REQUEST_FLAG => None,
        flag if flag.starts_with('-') => {
            let error = Phrase::UnknownFlag(shown(flag)).to_string();

            Some(Err(LaunchError(error, 2)))
        }
        _ => None,
    }
}

/// Ближайший к файлу `file` каталог с `.git` вверх от него. У рабочей копии git `.git` - файл.
fn repository_root(file: &Path) -> Option<&Path> {
    file.ancestors()
        .skip(1)
        .find(|folder| folder.join(".git").exists())
}

/// Просьба открыть окно без проекта: с ней перезапускается пустое окно.
pub(crate) const EMPTY_WINDOW_FLAG: &str = "--empty-window";
/// Просьба открыть вместо проекта запрос на слияние: дальше идут ссылка на него и каталог проекта.
/// С ней перезапускается окно с открытым запросом.
pub(crate) const REQUEST_FLAG: &str = "--request";

/// Аргументы перезапуска: те же `arguments`, а если их путь тем временем пропал - просьба открыть
/// пустое окно. С пропавшим путём редактор не запускается, а прежнее окно уже закрыто.
pub(super) fn restart_arguments(arguments: Vec<OsString>) -> Vec<OsString> {
    let can_open = |path: &OsString| path == EMPTY_WINDOW_FLAG || fs::canonicalize(path).is_ok();

    match arguments.last().is_none_or(can_open) {
        true => arguments,
        false => vec![EMPTY_WINDOW_FLAG.into()],
    }
}

impl Launch {
    /// Разбирает аргументы. Путь - каталог проекта или файл, тогда
    /// проект - его репозиторий git, а без репозитория файл открывается без проекта. Без пути
    /// открывается проект `last_project` и запрос, с которым его закрыли, а с `EMPTY_WINDOW_FLAG` -
    /// пустое окно.
    pub fn parse(
        arguments: impl IntoIterator<Item = OsString>,
        last_project: impl FnOnce() -> Option<PathBuf>,
    ) -> Result<Launch, LaunchError> {
        let mut arguments = arguments.into_iter();
        let mut path = arguments.next().map(PathBuf::from);
        let mut review = LeftReview::Skip;
        if path.as_deref() == Some(Path::new(REQUEST_FLAG)) {
            let link = arguments.next().unwrap_or_default();
            review = LeftReview::Link(link.into_string().unwrap_or_default());
            path = arguments.next().map(PathBuf::from);
        }
        if let Some(extra) = arguments.next() {
            let message = t(UiText::OnePathOnly);

            return Err(LaunchError(
                format!("pepe: {}: {message}", visible_path(&extra)),
                2,
            ));
        }
        if path.as_deref() == Some(Path::new(EMPTY_WINDOW_FLAG)) {
            return Ok(Launch::default());
        }
        let Some(path) = path else {
            let root = last_project().unwrap_or_default();

            return Ok(Launch {
                root,
                file: None,
                review: LeftReview::Remembered,
            });
        };
        let to_error = |error| LaunchError(format!("pepe: {}: {error}", visible_path(&path)), 1);
        let path = fs::canonicalize(&path).map_err(to_error)?;

        if path.is_dir() {
            return Ok(Launch {
                root: path,
                file: None,
                review,
            });
        }

        Ok(Launch {
            root: repository_root(&path)
                .map(Path::to_owned)
                .unwrap_or_default(),
            file: Some(path),
            review: LeftReview::Skip,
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
        let missing_error = parse(&[&format!("{dir_path}/b")]).unwrap_err();
        assert_eq!(missing_error.1, 1);
        assert!(missing_error.0.contains("/b: "), "{}", missing_error.0);
    }

    /// Файл или каталог проекта удалили, пока окно было открыто: перезапуск всё равно его открывает.
    #[test]
    fn window_restarts_without_its_path() {
        let dir = TempDir::new("launch-restart");
        let existing = dir.display().to_string();
        let missing = dir.join("нет").display().to_string();
        let link = "https://git.x/a/b/-/merge_requests/1";
        let restarted = |words: &[&str]| -> Vec<OsString> {
            restart_arguments(words.iter().map(OsString::from).collect())
        };
        for words in [
            &[&*existing][..],
            &[REQUEST_FLAG, link, &existing],
            &[EMPTY_WINDOW_FLAG],
        ] {
            assert_eq!(restarted(words), words);
        }
        for words in [&[&*missing][..], &[REQUEST_FLAG, link, &missing]] {
            let arguments = restarted(words);
            assert_eq!(arguments, [EMPTY_WINDOW_FLAG]);
            let launch = Launch::parse(arguments, || unreachable!("проект назван"));
            assert_eq!(launch, Ok(Launch::default()));
        }
    }

    #[test]
    fn flags_are_answered_without_a_window() {
        let answer = |argument: &str| flag_answer(Some(argument.as_ref()));
        let version = answer("--version").unwrap().unwrap();
        assert_eq!(version, format!("pepe {}", AppVersion::current()));
        let help = answer("--help").unwrap().unwrap();
        assert!(
            ["--version", "--help", DEBUG_FLAG]
                .iter()
                .all(|flag| help.contains(flag))
        );
        let log_path = format!("{}/pepe.log", platform::SHOWN_STATE);
        assert!(help.contains(&log_path), "{help}");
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
    fn debug_flag_goes_with_any_other_argument() {
        for (words, others) in [
            (&["--debug"][..], &[][..]),
            (&["--debug", "проект"], &["проект"]),
            (&["проект", "--debug"], &["проект"]),
        ] {
            let mut arguments: Vec<OsString> = words.iter().map(OsString::from).collect();
            assert!(take_debug_flag(&mut arguments), "{words:?}");
            assert_eq!(arguments, others);
        }
        assert!(!take_debug_flag(&mut vec!["./--debug".into()]));
    }

    #[test]
    fn second_path_is_refused_and_not_ignored() {
        let dir = TempDir::new("launch-many");
        let path = dir.to_str().unwrap();
        let error = parse(&[path, "лишний.rs"]).unwrap_err();
        assert!(error.0.contains("лишний.rs"), "{}", error.0);
        assert_eq!(error.1, 2);
    }

    /// Запрос возвращается, только когда редактору не сказали, что открыть.
    #[test]
    fn named_path_is_opened_without_the_request() {
        let dir = TempDir::new("launch-request");
        let root = fs::canonicalize(&dir).unwrap();
        fs::write(root.join("a.rs"), "").unwrap();
        assert_eq!(parse(&[]).unwrap().review, LeftReview::Remembered);
        for path in [root.clone(), root.join("a.rs")] {
            let launch = parse(&[path.to_str().unwrap()]).unwrap();
            assert_eq!(launch.review, LeftReview::Skip);
        }
        let launch = parse(&[REQUEST_FLAG, "https://h/1", root.to_str().unwrap()]).unwrap();
        assert_eq!((launch.root, launch.file), (root, None));
        assert_eq!(launch.review, LeftReview::Link("https://h/1".into()));
        assert!(flag_answer(Some(REQUEST_FLAG.as_ref())).is_none());
    }

    /// Окно без проекта перезапускается таким же, а не открывает последний проект.
    #[test]
    fn empty_window_stays_empty() {
        let launch = parse(&[EMPTY_WINDOW_FLAG]).unwrap();
        assert_eq!((launch.root, launch.file), (PathBuf::new(), None));
        assert!(flag_answer(Some(EMPTY_WINDOW_FLAG.as_ref())).is_none());
    }
}
