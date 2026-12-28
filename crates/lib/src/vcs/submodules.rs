//! Подмодули репозитория: разбирает `.gitmodules` и записанные в индексе коммиты, сравнивает
//! записанный коммит с текущим.

use std::path::{Path, PathBuf};

use pepe_ui::git_status::SubmoduleState;

use super::status::StatusEntry;

pub const FILE_NAME: &str = ".gitmodules";

/// Команда, которая печатает пути и адреса подмодулей из `.gitmodules`; разбирает её `listed`.
pub const LIST_COMMAND: [&str; 6] = [
    "config",
    "--file",
    FILE_NAME,
    "-z",
    "--get-regexp",
    r"^submodule\..*\.(path|url)$",
];

/// Начало команды, которая печатает, что записано в индексе по путям, стоящим за ней.
pub const INDEX_COMMAND: [&str; 5] = ["--literal-pathspecs", "ls-files", "-s", "-z", "--"];

/// Подмодуль на диске.
#[derive(Clone, Debug, PartialEq)]
pub struct Submodule {
    /// Его корень на диске.
    pub root: PathBuf,
    /// Путь от корня репозитория, в котором он записан.
    pub path: String,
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
            Checkout::Missing => None,
        }
    }

    pub fn git_dir(&self) -> Option<&PathBuf> {
        match &self.checkout {
            Checkout::Present { git_dir, .. } => git_dir.as_ref(),
            Checkout::Missing => None,
        }
    }

    pub fn entries(&self) -> &[StatusEntry] {
        match &self.checkout {
            Checkout::Present { entries, .. } => entries,
            Checkout::Missing => &[],
        }
    }

    pub fn state(&self) -> SubmoduleState {
        match (&self.checkout, self.commit()) {
            (Checkout::Missing, _) => SubmoduleState::Missing,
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

/// Пути и адреса подмодулей из вывода `LIST_COMMAND`.
pub fn listed(output: &str) -> Vec<(String, String)> {
    let mut submodules: Vec<(&str, Option<&str>, &str)> = Vec::new();
    for record in output.split_terminator('\0') {
        let (key, value) = record.split_once('\n').unwrap_or((record, ""));
        let Some((name, variable)) = key.rsplit_once('.') else {
            continue;
        };
        let index = submodules
            .iter()
            .position(|(known_name, ..)| *known_name == name);
        let index = index.unwrap_or_else(|| {
            submodules.push((name, None, ""));

            submodules.len() - 1
        });
        match variable {
            "path" => submodules[index].1 = Some(value),
            _ => submodules[index].2 = value,
        }
    }
    let submodules = submodules.into_iter();

    submodules
        .filter_map(|(_, path, url)| Some((path?.trim_end_matches('/').to_owned(), url.to_owned())))
        .collect()
}

/// Коммиты подмодулей из вывода `INDEX_COMMAND`: путь и хеш. Прочие файлы пропускаются.
pub fn recorded_commits(output: &str) -> Vec<(&str, &str)> {
    let records = output.split_terminator('\0').filter_map(|record| {
        let (fields, path) = record.split_once('\t')?;
        let hash = fields.strip_prefix("160000 ")?.split(' ').next()?;

        Some((path, hash))
    });

    records.collect()
}

/// Текущий коммит из вывода `git status --porcelain=v2 --branch -z`; `None` - коммитов нет.
pub fn current_commit(output: &str) -> Option<&str> {
    let mut records = output.split('\0');
    let commit = records.find_map(|record| record.strip_prefix("# branch.oid "))?;

    (commit != "(initial)").then_some(commit)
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

    #[test]
    fn paths_and_urls_come_in_pairs() {
        let output = "submodule.a.b.path\nlib/a b\0submodule.a.b.url\ngit@h:x.git\0\
                      submodule.no-path.url\nu\0submodule.c.path\nc/\0";
        assert_eq!(
            listed(output),
            [
                ("lib/a b".to_owned(), "git@h:x.git".to_owned()),
                ("c".to_owned(), String::new()),
            ]
        );
    }

    #[test]
    fn only_commits_are_taken_from_the_index() {
        let output = "160000 1234 0\tlib/a b\0\
                      100644 5678 0\tfile\0";
        assert_eq!(recorded_commits(output), [("lib/a b", "1234")]);
        assert_eq!(
            current_commit("# branch.oid 99\0# branch.head x\0"),
            Some("99")
        );
        assert_eq!(current_commit("# branch.oid (initial)\0"), None);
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
