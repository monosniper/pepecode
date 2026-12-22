//! Запуск: разбор аргументов командной строки, каталоги настроек и состояния.

use std::{ffi::OsString, fs, path::PathBuf};

use pepe_lib::platform;
use pepe_ui::text::Phrase;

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

/// Полный ли это хеш коммита: 40 или 64 шестнадцатеричных символа.
fn is_revision(base: &str) -> bool {
    matches!(base.len(), 40 | 64) && base.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl Launch {
    /// Разбирает аргументы: путь, ревизия и подпись. Путь - каталог проекта или файл, тогда
    /// проект - его каталог. Без пути открывается проект `last_project`.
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

        Ok(match path.parent() {
            Some(parent) if !path.is_dir() => Launch {
                root: parent.to_owned(),
                file: Some(path),
                ..launch
            },
            _ => Launch {
                root: path,
                ..launch
            },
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
    fn path_is_a_project_or_a_file_in_it() {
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
            root,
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
    fn revision_is_a_whole_hash() {
        let hash = "0123456789abcdef0123456789abcdef01234567";
        let launch = parse(&["/", hash, "ветка"]).unwrap();
        assert_eq!(launch.base.as_deref(), Some(hash));
        assert_eq!(launch.label.as_deref(), Some("ветка"));
        assert_eq!(parse(&["/", "main"]).unwrap_err().1, 2);
        assert_eq!(parse(&["/", &hash[1..]]).unwrap_err().1, 2);
    }
}
