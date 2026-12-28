//! Разбирает, что ответил сервер на отправку и загрузку: почему отказал и куда идти за запросом на
//! слияние.

/// Почему сервер отказал.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteRefusal {
    /// На сервере есть коммиты, которых нет локально.
    NewCommits,
    /// Сервер не принял ветку: она защищена или отказал его хук.
    Declined,
    /// Нет доступа: ключ не подошёл, а спрашивать пароль нельзя.
    NoAccess,
    /// До сервера не дозвониться.
    NoConnection,
    /// У репозитория нет удалённого с таким именем.
    NoServer,
    Other,
}

/// Причина отказа по сообщениям git `log`.
pub fn refusal(log: &str) -> RemoteRefusal {
    let has = |parts: &[&str]| parts.iter().any(|part| log.contains(part));
    match () {
        // Отказ хука сервера git тоже помечает словом `rejected`.
        () if has(&[
            "[remote rejected]",
            "pre-receive hook declined",
            "protected branch",
        ]) =>
        {
            RemoteRefusal::Declined
        }
        () if has(&["(non-fast-forward)", "(fetch first)", "(stale info)"]) => {
            RemoteRefusal::NewCommits
        }
        () if has(&[
            "Permission denied",
            "could not read Username",
            "could not read Password",
            "terminal prompts disabled",
            "Authentication failed",
            "Host key verification failed",
            "access rights",
        ]) && !has(&NO_CONNECTION) =>
        {
            RemoteRefusal::NoAccess
        }
        () if has(&NO_CONNECTION) => RemoteRefusal::NoConnection,
        () if log.contains("No such remote") || names_unknown_remote(log) => {
            RemoteRefusal::NoServer
        }
        () => RemoteRefusal::Other,
    }
}

/// Говорит ли git, что удалённого репозитория с таким именем нет. Теми же словами он говорит и о
/// ненайденном пути, но в пути есть косая черта.
fn names_unknown_remote(log: &str) -> bool {
    let name = (log.split_once("' does not appear to be a git repository"))
        .and_then(|(text, _)| text.rsplit_once('\''));

    name.is_some_and(|(_, name)| !name.contains('/'))
}

const NO_CONNECTION: [&str; 6] = [
    "Could not resolve host",
    "Connection timed out",
    "Connection refused",
    "Network is unreachable",
    "No route to host",
    "Failed to connect",
];

/// Адрес, по которому сервер предлагает создать запрос на слияние из отправленной ветки.
pub fn new_request_link(log: &str) -> Option<&str> {
    let words = (log.lines())
        .filter_map(|line| line.strip_prefix("remote:"))
        .flat_map(str::split_whitespace);

    words.into_iter().find(|word| {
        let is_link = word.starts_with("https://") || word.starts_with("http://");

        is_link && (word.contains("/merge_requests/new") || word.contains("/pull/new/"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_are_told_apart() {
        let rejected = " ! [rejected]        a -> a (fetch first)\nerror: failed to push some refs";
        let declined = "remote: GitLab: You are not allowed to push code to protected branches\n \
                        ! [remote rejected] main -> main (pre-receive hook declined)";
        let no_key = "git@h: Permission denied (publickey).\nfatal: Could not read from remote \
                      repository.\n\nPlease make sure you have the correct access rights";
        let offline = "ssh: Could not resolve hostname h\nssh: connect to host h port 22: \
                       Connection timed out\nmake sure you have the correct access rights";
        let no_password =
            "fatal: could not read Username for 'https://h': terminal prompts disabled";
        for (log, expected) in [
            (rejected, RemoteRefusal::NewCommits),
            (
                "! [rejected] a -> a (stale info)",
                RemoteRefusal::NewCommits,
            ),
            (declined, RemoteRefusal::Declined),
            (no_key, RemoteRefusal::NoAccess),
            (no_password, RemoteRefusal::NoAccess),
            (offline, RemoteRefusal::NoConnection),
            (
                "fatal: 'origin' does not appear to be a git repository",
                RemoteRefusal::NoServer,
            ),
            (
                "fatal: 'upstream' does not appear to be a git repository",
                RemoteRefusal::NoServer,
            ),
            (
                "fatal: '/srv/a.git' does not appear to be a git repository",
                RemoteRefusal::Other,
            ),
            ("fatal: странное", RemoteRefusal::Other),
        ] {
            assert_eq!(refusal(log), expected, "{log}");
        }
    }

    #[test]
    fn link_to_a_new_request_comes_only_from_the_server() {
        let link = "https://git.x.ru/a/b/-/merge_requests/new?merge_request%5Bsource_branch%5D=c";
        let log = format!(
            "remote: \nremote: To create a merge request for c, visit:\nremote:   {link}\n"
        );
        assert_eq!(new_request_link(&log), Some(link));
        let github = "remote:      https://github.com/a/b/pull/new/c        ";
        assert_eq!(
            new_request_link(github),
            Some("https://github.com/a/b/pull/new/c")
        );
        assert_eq!(new_request_link(link), None);
        assert_eq!(new_request_link("remote: https://git.x.ru/a/b"), None);
    }
}
