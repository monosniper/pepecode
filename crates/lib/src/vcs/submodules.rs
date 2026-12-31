//! Подмодули репозитория: какие записаны в индексе и на каких коммитах, адреса из `.gitmodules`,
//! сравнение записанного коммита с текущим.

use std::path::{Path, PathBuf};

use pepe_ui::git_status::SubmoduleState;

use super::{
    output::GitOutput,
    path::RepoPath,
    status::{SUBMODULE_MODE, StatusEntry},
};
use crate::platform;

pub const FILE_NAME: &str = ".gitmodules";

/// Подмодуль на диске.
#[derive(Clone, Debug, PartialEq)]
pub struct Submodule {
    /// Его корень на диске.
    pub root: PathBuf,
    /// Путь от корня репозитория, в котором он записан.
    pub path: RepoPath,
    pub url: String,
    /// Коммит, записанный в последнем коммите основного репозитория, а у нового подмодуля - в
    /// индексе.
    pub recorded: String,
    pub checkout: Checkout,
}

/// Рабочая копия подмодуля.
#[derive(Clone, Debug, PartialEq)]
pub enum Checkout {
    /// Подмодуль не инициализирован, его директория пуста.
    Missing,
    /// Подмодуль на месте, но о своих файлах его git не ответил.
    Unknown { git_dir: Option<PathBuf> },
    Present {
        /// Текущий коммит; `None` - git его не назвал.
        commit: Option<String>,
        /// Каталог git подмодуля: за ним надо следить отдельно.
        git_dir: Option<PathBuf>,
        /// Состояния его файлов, пути от его корня.
        entries: Vec<StatusEntry>,
    },
}

impl Submodule {
    /// Текущий коммит; `None` - подмодуль не скачан или git не ответил.
    pub fn commit(&self) -> Option<&str> {
        match &self.checkout {
            Checkout::Present { commit, .. } => commit.as_deref(),
            Checkout::Missing | Checkout::Unknown { .. } => None,
        }
    }

    pub fn git_dir(&self) -> Option<&PathBuf> {
        match &self.checkout {
            Checkout::Present { git_dir, .. } | Checkout::Unknown { git_dir } => git_dir.as_ref(),
            Checkout::Missing => None,
        }
    }

    pub fn entries(&self) -> &[StatusEntry] {
        match &self.checkout {
            Checkout::Present { entries, .. } => entries,
            Checkout::Missing | Checkout::Unknown { .. } => &[],
        }
    }

    pub fn state(&self) -> SubmoduleState {
        match (&self.checkout, self.commit()) {
            (Checkout::Missing, _) => SubmoduleState::Missing,
            (Checkout::Unknown { .. }, _) => SubmoduleState::Unknown,
            (_, Some(commit)) if commit != self.recorded => SubmoduleState::Shifted,
            _ => SubmoduleState::Recorded,
        }
    }
}

/// Подмодуль с корнем `path`.
pub fn at<'a>(submodules: &'a [Submodule], path: &Path) -> Option<&'a Submodule> {
    submodules.iter().find(|submodule| submodule.root == path)
}

/// Подмодуль, внутри которого лежит `path`; из вложенных друг в друга - самый глубокий. Сам корень
/// подмодуля принадлежит основному репозиторию.
pub fn containing<'a>(submodules: &'a [Submodule], path: &Path) -> Option<&'a Submodule> {
    let is_inside =
        |submodule: &&Submodule| path != submodule.root && path.starts_with(&submodule.root);
    let depth = |submodule: &&Submodule| submodule.root.components().count();

    submodules.iter().filter(is_inside).max_by_key(depth)
}

/// Начало хеша, каким коммит показан в интерфейсе.
pub fn short_hash(hash: &str) -> &str {
    const LEN: usize = 7;

    hash.get(..LEN).unwrap_or(hash)
}

/// Записи `.gitmodules` о подмодулях.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SubmoduleSettings(Vec<SubmoduleSetting>);

#[derive(Clone, Debug, Default, PartialEq)]
struct SubmoduleSetting {
    name: Vec<u8>,
    /// `None` - путь не записан или ведёт за корень репозитория.
    path: Option<RepoPath>,
    url: String,
}

impl SubmoduleSettings {
    /// Разбирает настройки: записи "ключ, перевод строки, значение". В имени подмодуля бывают точки,
    /// поэтому ключ - это `submodule.`, имя и название настройки в конце.
    pub(super) fn parse(output: &GitOutput) -> Self {
        let mut settings: Vec<SubmoduleSetting> = Vec::new();
        for record in output.records() {
            let key_end = record.iter().position(|&byte| byte == b'\n');
            let (key, value) = record.split_at(key_end.unwrap_or(record.len()));
            let value = value.strip_prefix(b"\n").unwrap_or(value);
            let Some(key) = key.strip_prefix(b"submodule.") else {
                continue;
            };
            let (name, is_path) = match (key.strip_suffix(b".path"), key.strip_suffix(b".url")) {
                (Some(name), _) => (name, true),
                (None, Some(name)) => (name, false),
                (None, None) => continue,
            };
            let index = settings.iter().position(|setting| setting.name == name);
            let index = index.unwrap_or_else(|| {
                settings.push(SubmoduleSetting {
                    name: name.to_owned(),
                    ..SubmoduleSetting::default()
                });

                settings.len() - 1
            });
            match is_path {
                true => {
                    let path = value.strip_prefix(b"./").unwrap_or(value);
                    settings[index].path = RepoPath::from_git(path);
                }
                false => settings[index].url = String::from_utf8_lossy(value).into_owned(),
            }
        }

        SubmoduleSettings(settings)
    }

    /// Адрес подмодуля `path` с каталогом git `git_dir`. Записанный путь бывает прежним, если
    /// подмодуль перенесли без правки `.gitmodules`: тогда его имя говорит каталог git.
    pub fn url_of(&self, path: &RepoPath, git_dir: Option<&Path>) -> String {
        let has_name = |setting: &&SubmoduleSetting| {
            let name = Some(&*setting.name).and_then(platform::os_str);

            (git_dir.zip(name))
                .is_some_and(|(git_dir, name)| git_dir.ends_with(Path::new("modules").join(name)))
        };
        let settings = || self.0.iter();
        let setting = settings().find(|setting| setting.path.as_ref() == Some(path));
        let setting = setting.or_else(|| settings().find(has_name));

        setting.map_or_else(String::new, |setting| setting.url.clone())
    }
}

/// Коммиты подмодулей из вывода `git ls-files -s -z`: путь и хеш. Прочие файлы пропускаются.
pub(super) fn recorded_commits(output: &GitOutput) -> Vec<(RepoPath, String)> {
    let records = output.records().filter_map(|record| {
        let record = record.strip_prefix(SUBMODULE_MODE)?.strip_prefix(b" ")?;
        let tab = record.iter().position(|&byte| byte == b'\t')?;
        let hash = record[..tab].split(|&byte| byte == b' ').next()?;

        Some((
            RepoPath::from_git(&record[tab + 1..])?,
            std::str::from_utf8(hash).ok()?.to_owned(),
        ))
    });

    records.collect()
}

/// Текущий коммит из вывода `git status --porcelain=v2 --branch -z`; `None` - коммитов нет.
pub(super) fn current_commit(output: &GitOutput) -> Option<String> {
    let mut records = output.records();
    let commit = records.find_map(|record| record.strip_prefix(b"# branch.oid "))?;

    (commit != b"(initial)").then(|| String::from_utf8_lossy(commit).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn submodule(root: &str, checkout: Checkout) -> Submodule {
        Submodule {
            root: root.into(),
            path: root.trim_start_matches('/').into(),
            url: String::new(),
            recorded: "a".repeat(40),
            checkout,
        }
    }

    fn present(commit: Option<&str>) -> Checkout {
        Checkout::Present {
            commit: commit.map(str::to_owned),
            git_dir: None,
            entries: Vec::new(),
        }
    }

    fn settings(output: &str) -> SubmoduleSettings {
        SubmoduleSettings::parse(&output.as_bytes().to_vec().into())
    }

    #[test]
    fn url_is_found_by_the_path_or_by_the_name() {
        let settings = settings(
            "submodule.a.b.path\nlib/a b\0submodule.a.b.url\ngit@h:x.git\0\
             submodule.no-path.url\nu\0submodule.c.path\n./c/\0submodule.c.url\nc\0\
             submodule.out.path\n../x\0submodule.out.url\nout\0",
        );
        let url = |path: &str, git_dir: Option<&str>| {
            settings.url_of(&path.into(), git_dir.map(Path::new))
        };
        assert_eq!(url("lib/a b", None), "git@h:x.git");
        assert_eq!(url("c", None), "c", "путь записан с точкой и косой чертой");
        assert_eq!(url("moved", Some("/r/.git/modules/a.b")), "git@h:x.git");
        assert_eq!(url("moved", Some("/r/.git/modules/x")), "");
        assert_eq!(url("x", None), "", "путь за корнем ничей");
    }

    #[test]
    fn only_commits_are_taken_from_the_index() {
        let output = |text: &[u8]| GitOutput::from(text.to_vec());
        let index = output(b"160000 1234 0\tlib/a\tb\xff\x00100644 5678 0\tfile\0");
        assert_eq!(
            recorded_commits(&index),
            [(RepoPath::from_git(b"lib/a\tb\xff").unwrap(), "1234".into())]
        );
        assert_eq!(
            current_commit(&output(b"# branch.oid 99\0# branch.head x\0")).as_deref(),
            Some("99")
        );
        assert_eq!(current_commit(&output(b"# branch.oid (initial)\0")), None);
        assert_eq!(short_hash("0123456789"), "0123456");
        assert_eq!(short_hash("012"), "012");
    }

    #[test]
    fn state_compares_the_recorded_commit_with_the_current_one() {
        let recorded = "a".repeat(40);
        let state = |checkout| submodule("/r/s", checkout).state();
        assert_eq!(state(present(Some(&recorded))), SubmoduleState::Recorded);
        assert_eq!(state(present(Some("b"))), SubmoduleState::Shifted);
        assert_eq!(state(present(None)), SubmoduleState::Recorded);
        assert_eq!(state(Checkout::Missing), SubmoduleState::Missing);
        let unknown = Checkout::Unknown { git_dir: None };
        assert_eq!(state(unknown), SubmoduleState::Unknown);
    }

    #[test]
    fn file_belongs_to_the_deepest_submodule() {
        let submodules = [
            submodule("/r/s", present(None)),
            submodule("/r/s/deep", present(None)),
        ];
        let root = |path: &str| containing(&submodules, Path::new(path)).map(|it| &*it.root);
        assert_eq!(root("/r/s/a"), Some(Path::new("/r/s")));
        assert_eq!(root("/r/s/deep/a"), Some(Path::new("/r/s/deep")));
        assert_eq!(root("/r/s/deep"), Some(Path::new("/r/s")));
        assert_eq!(root("/r/s"), None);
        assert_eq!(root("/r/sa"), None);
        assert!(at(&submodules, Path::new("/r/s")).is_some());
    }
}
