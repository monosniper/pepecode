//! Удалённые репозитории: какие настроены и с каким из них обменивается ветка.

use std::{collections::HashMap, fmt, path::Path};

use super::{
    args::GitArgs,
    git,
    output::{GitOutput, reference_name},
    queries,
};
use crate::infra::process::LOCAL_TIMEOUT;

/// Имя, которое git даёт удалённому репозиторию, если другого не назвали.
const DEFAULT_REMOTE: &str = "origin";

/// Удалённые репозитории проекта.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Remotes {
    /// Имена в порядке настроек.
    names: Vec<String>,
    /// Удалённый репозиторий ветки, если он у неё назван.
    by_branch: HashMap<String, String>,
}

impl Remotes {
    /// Удалённые репозитории, настроенные в `root`.
    pub fn read(root: &Path) -> Self {
        git::answer(root, &queries::remotes(), LOCAL_TIMEOUT).unwrap_or_default()
    }

    /// Разбирает настройки: записи "ключ, перевод строки, значение". Запись не в UTF-8
    /// пропускается: имя такого удалённого не передать ни в адрес, ни в поле ввода.
    pub(super) fn of_settings(output: &GitOutput) -> Self {
        let mut remotes = Self::default();
        let mut branches = Vec::new();
        for record in output.records().filter_map(reference_name) {
            let (key, value) = record.split_once('\n').unwrap_or((record, ""));
            let remote = (key.strip_prefix("remote.")).and_then(|key| key.strip_suffix(".url"));
            let branch = (key.strip_prefix("branch.")).and_then(|key| key.strip_suffix(".remote"));
            // Имя идёт в аргументы git: похожее на ключ программы туда попасть не должно.
            if let Some(name) = remote.filter(|name| git::is_branch(name))
                && !remotes.names.iter().any(|known_name| known_name == name)
            {
                remotes.names.push(name.to_owned());
            }
            if let Some(branch) = branch {
                branches.push((branch.to_owned(), value.to_owned()));
            }
        }
        // Вместо имени у ветки бывает адрес или точка - ветка того же репозитория.
        branches.retain(|(_, remote)| remotes.names.contains(remote));
        remotes.by_branch = branches.into_iter().collect();

        remotes
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// Удалённый репозиторий ветки `branch`: названный у неё, а без него - единственный, `origin`
    /// или первый. Если не настроено ни одного, `origin`: git сам скажет, что его нет.
    pub fn of(&self, branch: &str) -> &str {
        let default = || self.names.iter().find(|name| *name == DEFAULT_REMOTE);

        (self.by_branch.get(branch))
            .or_else(default)
            .or(self.names.first())
            .map_or(DEFAULT_REMOTE, String::as_str)
    }

    /// Выбирать удалённый репозиторий ветки `branch` должен человек: их несколько, и ни настройки,
    /// ни имена не говорят, который нужен.
    pub fn is_choice_needed(&self, branch: &str) -> bool {
        self.names.len() > 1
            && !self.by_branch.contains_key(branch)
            && !self.names.iter().any(|name| name == DEFAULT_REMOTE)
    }
}

/// Ветка удалённого репозитория.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteBranch {
    pub remote: String,
    pub name: String,
}

impl RemoteBranch {
    pub fn new(remote: impl Into<String>, name: impl Into<String>) -> Self {
        RemoteBranch {
            remote: remote.into(),
            name: name.into(),
        }
    }

    /// Ветка по ссылке `reference`, если это ветка репозитория `remote`.
    pub fn of_reference(remote: &str, reference: &str) -> Option<Self> {
        let name = (reference.strip_prefix("refs/remotes/"))
            .and_then(|reference| reference.strip_prefix(remote))
            .and_then(|reference| reference.strip_prefix('/'))?;

        // `HEAD` указывает на основную ветку, а сам не ветка.
        (!name.is_empty() && name != "HEAD").then(|| Self::new(remote, name))
    }

    /// Ссылка, под которой git помнит эту ветку локально.
    pub fn reference(&self) -> String {
        format!("refs/remotes/{self}")
    }

    /// Что забрать, чтобы обновить `reference`.
    pub fn refspec(&self) -> String {
        format!("+refs/heads/{}:{}", self.name, self.reference())
    }
}

/// Команда, которая спрашивает у сервера `remote` его ветки.
pub fn server_branches_args(remote: &str) -> GitArgs {
    GitArgs::new("ls-remote").option("--heads").word(remote)
}

/// Ветки сервера `remote` из вывода `server_branches_args`: в строке хеш и ссылка.
pub fn server_branches(output: &GitOutput, remote: &str) -> Vec<RemoteBranch> {
    let names = (output.references()).filter_map(|line| line.split_once("\trefs/heads/"));

    names
        .map(|(_, name)| RemoteBranch::new(remote, name))
        .collect()
}

/// Имя ветки вместе с именем репозитория: `upstream/main`.
impl fmt::Display for RemoteBranch {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}/{}", self.remote, self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{infra::util::TempDir, vcs::user_command::call_for_user};

    fn remotes(records: &[(&str, &str)]) -> Remotes {
        let records = records
            .iter()
            .map(|(key, value)| format!("{key}\n{value}\0"));

        Remotes::of_settings(&records.collect::<String>().into_bytes().into())
    }

    #[test]
    fn remote_of_the_branch_comes_before_the_only_one_origin_and_the_first() {
        let (fork, upstream) = (("remote.fork.url", "/f"), ("remote.upstream.url", "/u"));
        let origin = ("remote.origin.url", "/o");
        let own = ("branch.feature/a.b.remote", "upstream");
        for (records, expected, is_choice_needed) in [
            (&[][..], "origin", false),
            (&[upstream], "upstream", false),
            (&[fork, upstream], "fork", true),
            (&[fork, origin, upstream], "origin", false),
            (&[fork, origin, upstream, own], "upstream", false),
            (&[fork, own, upstream], "upstream", false),
        ] {
            let remotes = remotes(records);
            assert_eq!(remotes.of("feature/a.b"), expected, "{records:?}");
            assert_eq!(
                remotes.is_choice_needed("feature/a.b"),
                is_choice_needed,
                "{records:?}"
            );
        }
    }

    /// Настройки чужого репозитория не подсовывают git ключ вместо имени, а ветка, которая следит
    /// за соседней или за адресом, своего репозитория не имеет.
    #[test]
    fn unusable_names_are_left_out() {
        let remotes = remotes(&[
            ("remote.--upload-pack=x.url", "/x"),
            ("remote.team/main.url", "/m"),
            ("remote.team/main.url", "/mirror"),
            ("branch.local.remote", "."),
            ("branch.address.remote", "https://x.ru/a.git"),
            ("branch.option.remote", "--upload-pack=x"),
        ]);
        assert_eq!(remotes.names(), ["team/main"]);
        for branch in ["local", "address", "option"] {
            assert_eq!(remotes.of(branch), "team/main");
        }
    }

    #[test]
    fn settings_of_a_repository_are_read() {
        let root = TempDir::new("remotes");
        let run = |arguments: &[&str]| call_for_user(&root, arguments, LOCAL_TIMEOUT).unwrap();
        run(&["init", "-q"]);
        assert_eq!(Remotes::read(&root).names(), [] as [String; 0]);
        run(&["remote", "add", "upstream", "/u"]);
        run(&["remote", "add", "fork", "/f"]);
        run(&["config", "branch.main.remote", "fork"]);
        let remotes = Remotes::read(&root);
        assert_eq!(remotes.names(), ["upstream", "fork"]);
        assert_eq!((remotes.of("main"), remotes.of("x")), ("fork", "upstream"));
    }

    #[test]
    fn branch_is_read_from_its_reference() {
        let read = |reference| RemoteBranch::of_reference("team/a", reference);
        let branch = read("refs/remotes/team/a/feature/x").unwrap();
        assert_eq!(branch, RemoteBranch::new("team/a", "feature/x"));
        assert_eq!(branch.to_string(), "team/a/feature/x");
        assert_eq!(
            branch.refspec(),
            "+refs/heads/feature/x:refs/remotes/team/a/feature/x"
        );
        assert_eq!(read("refs/remotes/team/a/HEAD"), None);
        assert_eq!(read("refs/remotes/team/another/x"), None);
    }
}
