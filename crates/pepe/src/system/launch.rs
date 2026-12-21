//! Запуск: разбор аргументов командной строки, каталоги настроек и состояния.

use std::{ffi::OsString, fs, path::PathBuf};

use pepe_lib::platform;
use pepe_ui::text::Phrase;

/// Каталоги настроек и состояния.
pub fn dirs() -> (Option<PathBuf>, Option<PathBuf>) {
    (platform::config(), platform::state())
}

/// Что открыть.
#[derive(Debug, Default, PartialEq)]
pub struct Launch {
    /// Корень проекта; пустой - проекта нет.
    pub root: PathBuf,
    pub file: Option<PathBuf>,
    /// Ревизия git, от которой окно показывает изменения: её полный хеш.
    pub base: Option<String>,
    /// Подпись того, что просматривается: ветка или запрос на слияние.
    pub label: Option<String>,
}

/// Почему не запустились: слова и код выхода.
#[derive(Debug, PartialEq)]
pub struct LaunchError(pub String, pub u8);

/// Хеш коммита: 40 или 64 шестнадцатеричных символа.
fn is_revision(base: &str) -> bool {
    matches!(base.len(), 40 | 64) && base.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl Launch {
    /// `arguments` - путь (каталог проекта или файл, тогда проект - его каталог), ревизия и
    /// подпись; без пути - проект `last`.
    pub fn parse(
        arguments: impl IntoIterator<Item = OsString>,
        last: impl FnOnce() -> Option<PathBuf>,
    ) -> Result<Launch, LaunchError> {
        let mut arguments = arguments.into_iter();
        let path = arguments.next().map(PathBuf::from);
        let mut word = || Some(arguments.next()?.to_string_lossy().into_owned());
        let (base, label) = (word(), word());
        if let Some(base) = base.as_ref().filter(|base| !is_revision(base)) {
            return Err(LaunchError(Phrase::NotRevision(&base).to_string(), 2));
        }
        let launch = Launch {
            base,
            label,
            ..Launch::default()
        };
        let Some(path) = path else {
            let root = last().unwrap_or_default();

            return Ok(Launch { root, ..launch });
        };
        let refused = |error| LaunchError(format!("pepe: {}: {error}", path.display()), 1);
        let path = fs::canonicalize(&path).map_err(refused)?;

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
        let last = || Some(PathBuf::from("/last"));

        Launch::parse(words.iter().map(OsString::from), last)
    }

    #[test]
    fn path_is_a_project_or_a_file_in_it() {
        let dir = TempDir::new("launch");
        let root = fs::canonicalize(&dir).unwrap();
        fs::write(dir.join("a.rs"), "").unwrap();
        let shown = dir.display().to_string();
        let project = Launch {
            root: root.clone(),
            ..Launch::default()
        };
        assert_eq!(parse(&[&shown]), Ok(project));
        let file = Launch {
            file: Some(root.join("a.rs")),
            root,
            ..Launch::default()
        };
        assert_eq!(
            parse(&[&format!(
                "{shown}/../{}/a.rs",
                dir.file_name().unwrap().display()
            )]),
            Ok(file)
        );
        assert_eq!(parse(&[]).unwrap().root, PathBuf::from("/last"));
        let missing = parse(&[&format!("{shown}/b")]).unwrap_err();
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
