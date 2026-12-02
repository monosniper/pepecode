//! Чтение git: чья строка (blame), ссылки на merge request и pull request, изменённые строки.
//! Только разбор текста; команды `git` запускают фоновые потоки окна.

use std::{
    collections::HashMap,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Кто и когда последним менял строку.
#[derive(Clone, Debug, PartialEq)]
pub struct Blame {
    pub author: String,
    /// Время правки: секунды с начала 1970 года.
    pub time: u64,
    pub summary: String,
}

/// Разбирает вывод `git blame --porcelain`: по записи на каждую строку файла, `None` - строка
/// ещё не записана в историю.
pub fn blame(porcelain: &str) -> Vec<Option<Blame>> {
    let mut commits: HashMap<&str, Blame> = HashMap::new();
    let mut lines = Vec::new();
    let mut current = "";
    for line in porcelain.lines() {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        match (key, commits.get_mut(current)) {
            // Строка с текстом файла завершает запись о строке.
            (_, known) if line.starts_with('\t') => {
                let committed = !current.bytes().all(|byte| byte == b'0');
                lines.push(known.filter(|_| committed).map(|blame| blame.clone()));
            }
            ("author", Some(blame)) => blame.author = value.to_owned(),
            ("author-time", Some(blame)) => blame.time = value.parse().unwrap_or(0),
            ("summary", Some(blame)) => blame.summary = value.to_owned(),
            // Заголовок записи: хеш из 40 знаков и номера строк.
            (hash, _) if hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) => {
                current = hash;
                commits.entry(hash).or_insert(Blame {
                    author: String::new(),
                    time: 0,
                    summary: String::new(),
                });
            }
            _ => {}
        }
    }

    lines
}

/// Сколько времени прошло с `time` до `now` словами: "5 минут назад", "3 дня назад".
pub fn ago(time: u64, now: SystemTime) -> String {
    let now = now
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs();
    let passed = now.saturating_sub(time);
    let (count, forms) = match passed {
        0..60 => return "только что".into(),
        60..3600 => (passed / 60, ["минуту", "минуты", "минут"]),
        3600..86_400 => (passed / 3600, ["час", "часа", "часов"]),
        86_400..2_592_000 => (passed / 86_400, ["день", "дня", "дней"]),
        // Месяц считается за 30 дней: последние дни года остаются одиннадцатым месяцем.
        2_592_000..31_536_000 => ((passed / 2_592_000).min(11), ["месяц", "месяца", "месяцев"]),
        _ => (passed / 31_536_000, ["год", "года", "лет"]),
    };
    // Форма слова по числу: 1 час, 2 часа, 5 часов, 11 часов, 21 час.
    let form = match (count % 10, count % 100) {
        (_, 11..=14) => forms[2],
        (1, _) => forms[0],
        (2..=4, _) => forms[1],
        _ => forms[2],
    };

    format!("{count} {form} назад")
}

/// Запрос на слияние по ссылке: где лежит репозиторий и какую ссылку git в нём забирать.
#[derive(Debug, PartialEq)]
pub struct Review {
    /// Узел, например `github.com`.
    pub host: String,
    /// Путь репозитория на узле, например `owner/repo`.
    pub repository: String,
    pub number: u64,
    /// Ссылка git с головой запроса на сервере.
    pub reference: String,
}

/// Разбирает ссылку на pull request GitHub (`https://github.com/owner/repo/pull/45`) или
/// merge request GitLab (`https://узел/группа/проект/-/merge_requests/123`).
pub fn review(link: &str) -> Option<Review> {
    let link = link.trim().split(['?', '#']).next()?;
    let address = link
        .strip_prefix("https://")
        .or_else(|| link.strip_prefix("http://"))?;
    let (host, path) = address.split_once('/')?;
    let (repository, number, kind) = match path.split_once("/-/merge_requests/") {
        Some((repository, number)) => (repository, number, "merge-requests"),
        None => {
            let (repository, number) = path.split_once("/pull/")?;

            (repository, number, "pull")
        }
    };
    // За номером в ссылке может идти вкладка: `/diffs`, `/files`.
    let number = number.split('/').next()?.parse().ok()?;
    // Узел и части пути становятся каталогами кэша и аргументами git: в них нет ни выхода
    // из каталога, ни начала опции, ни пробелов.
    let plain = |part: &str| {
        let signs = part
            .chars()
            .all(|sign| sign.is_alphanumeric() || "._-".contains(sign));

        signs && !part.is_empty() && part != "." && part != ".." && !part.starts_with('-')
    };
    // После двоеточия в узле - только порт: `узел:имя@другой` увёл бы запрос на другой узел.
    let (name, port) = host.split_once(':').unwrap_or((host, "0"));
    let port = !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit());
    let named = plain(name) && port && repository.split('/').all(plain);

    named.then(|| Review {
        host: host.to_owned(),
        repository: repository.to_owned(),
        number,
        reference: format!("refs/{kind}/{number}/head"),
    })
}

/// Годится ли строка как имя ветки для `git fetch origin refs/heads/<имя>`: без двоеточия
/// (оно превратило бы имя в указание, куда писать ссылку), без начала опции, шаблонов
/// и пробелов.
pub fn is_branch(name: &str) -> bool {
    let banned = |sign: char| sign.is_control() || " :*?[\\^~".contains(sign);

    !name.is_empty()
        && !name.starts_with(['-', '/'])
        && !name.ends_with(['/', '.'])
        && !name.contains("..")
        && !name.contains("//")
        && !name.contains(banned)
}

/// Узел и путь репозитория из адреса origin: `git@узел:путь.git`, `ssh://git@узел:порт/путь`,
/// `https://имя:пароль@узел/путь`.
pub fn origin(address: &str) -> Option<(&str, &str)> {
    let address = address
        .trim()
        .trim_end_matches('/')
        .trim_end_matches(".git");
    let (host, path) = match address.split_once("://") {
        Some((_, rest)) => {
            let (host, path) = rest.split_once('/')?;
            // Перед узлом - имя и пароль, после - порт.
            let host = host.rsplit_once('@').map_or(host, |(_, host)| host);

            (host.split(':').next()?, path)
        }
        None => {
            let (host, path) = address.split_once(':')?;

            (host.rsplit_once('@').map_or(host, |(_, host)| host), path)
        }
    };

    (!host.is_empty() && !path.is_empty()).then_some((host, path))
}

/// Изменённые файлы по выводу `git diff --name-status -z`: статус и путь от корня репозитория.
pub fn statuses(listed: &str) -> Vec<(&str, &str)> {
    let mut parts = listed.split('\0').filter(|part| !part.is_empty());
    let mut files = Vec::new();
    while let (Some(status), Some(file)) = (parts.next(), parts.next()) {
        files.push((status, file));
    }

    files
}

/// Строки, добавленные или изменённые в новой версии файла, по выводу `git diff -U0`: номера
/// с нуля, по порядку.
pub fn changed(diff: &str) -> Vec<usize> {
    let hunks = diff.lines().filter_map(|line| {
        // Заголовок участка: `@@ -старое +начало,число @@`; число 1, если его нет.
        let new = line
            .strip_prefix("@@ ")?
            .split(' ')
            .nth(1)?
            .strip_prefix('+')?;
        let (start, count) = new.split_once(',').unwrap_or((new, "1"));
        let (start, count) = (start.parse::<usize>().ok()?, count.parse::<usize>().ok()?);

        Some(start.saturating_sub(1)..start.saturating_sub(1) + count)
    });

    hunks.flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blame_follows_repeated_commits_and_skips_uncommitted_lines() {
        let first = "a".repeat(40);
        let porcelain = format!(
            "{first} 1 1 2\nauthor Равиль\nauthor-mail <r@x>\nauthor-time 1700000000\nsummary Первый коммит\nfilename a.rs\n\tfn main() {{\n\
             {first} 2 2\n\t}}\n\
             {zero} 3 3 1\nauthor Not Committed Yet\nauthor-time 1700000500\nsummary Version of a.rs\n\tновая строка\n",
            zero = "0".repeat(40)
        );
        let lines = blame(&porcelain);

        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], lines[1]);
        let line = lines[0].as_ref().unwrap();
        assert_eq!(
            (line.author.as_str(), line.time, line.summary.as_str()),
            ("Равиль", 1_700_000_000, "Первый коммит")
        );
        assert_eq!(lines[2], None);
        assert_eq!(blame(""), []);
    }

    #[test]
    fn elapsed_time_is_worded_in_russian() {
        let now = UNIX_EPOCH + Duration::from_secs(100_000_000);
        let ago = |passed: u64| ago(100_000_000 - passed, now);

        assert_eq!(ago(5), "только что");
        assert_eq!(ago(60), "1 минуту назад");
        assert_eq!(ago(3 * 60), "3 минуты назад");
        assert_eq!(ago(11 * 3600), "11 часов назад");
        assert_eq!(ago(21 * 3600), "21 час назад");
        assert_eq!(ago(2 * 86_400), "2 дня назад");
        assert_eq!(ago(40 * 86_400), "1 месяц назад");
        assert_eq!(ago(364 * 86_400), "11 месяцев назад");
        assert_eq!(ago(366 * 86_400), "1 год назад");
        assert_eq!(ago(5 * 31_536_000 / 10), "6 месяцев назад");
        // Время из будущего (часы сбились) не даёт отрицательного срока.
        assert_eq!(super::ago(200_000_000, now), "только что");
    }

    #[test]
    fn review_links_of_github_and_gitlab_are_parsed() {
        let github = review("https://github.com/monosniper/pepecode/pull/45/files?w=1").unwrap();
        assert_eq!(github.host, "github.com");
        assert_eq!(github.repository, "monosniper/pepecode");
        assert_eq!(
            (github.number, github.reference.as_str()),
            (45, "refs/pull/45/head")
        );

        let gitlab =
            review(" https://git.example.ru/core/sub/backend/-/merge_requests/123/diffs#note_1\n")
                .unwrap();
        assert_eq!(gitlab.host, "git.example.ru");
        assert_eq!(gitlab.repository, "core/sub/backend");
        assert_eq!(gitlab.reference, "refs/merge-requests/123/head");

        assert_eq!(review("https://github.com/owner/repo"), None);
        assert_eq!(review("https://github.com/owner/repo/pull/abc"), None);
        assert_eq!(review("github.com/owner/repo/pull/1"), None);
        assert_eq!(review("https:///pull/1"), None);
        // Путь из ссылки не выводит из каталога кэша и не становится опцией git.
        assert_eq!(review("https://github.com/a/../../../x/pull/1"), None);
        assert_eq!(review("https://github.com/-o/repo/pull/1"), None);
        assert_eq!(review("https://github.com/a b/repo/pull/1"), None);
        assert_eq!(review("https://-host/a/b/pull/1"), None);
        assert!(review("https://git.x.ru:8443/a/b/-/merge_requests/7").is_some());
    }

    #[test]
    fn changed_lines_come_from_the_hunk_headers() {
        let diff = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -3 +3,2 @@ fn f() {\n-a\n+b\n+c\n@@ -10,2 +11,0 @@\n-d\n-e\n@@ -20,0 +20 @@\n+f\n";

        assert_eq!(changed(diff), [2, 3, 19]);
        assert!(changed("").is_empty());
    }

    #[test]
    fn branch_names_cannot_smuggle_a_refspec_or_an_option() {
        for name in ["main", "feature/DP-12", "релиз-1.2", "a.b"] {
            assert!(is_branch(name), "{name}");
        }
        for name in [
            "",
            "feat:other",
            "x:refs/tags/y",
            "-f",
            "a b",
            "a..b",
            "a*",
            "/a",
            "a/",
            "a//b",
            "a^",
            "a~1",
        ] {
            assert!(!is_branch(name), "{name}");
        }
    }

    #[test]
    fn origin_address_gives_the_host_and_the_path() {
        assert_eq!(
            origin("git@github.com:owner/repo.git\n"),
            Some(("github.com", "owner/repo"))
        );
        assert_eq!(
            origin("https://github.com/owner/repo"),
            Some(("github.com", "owner/repo"))
        );
        assert_eq!(
            origin("https://oauth2:glpat-секрет@git.x.ru/a/b/c.git"),
            Some(("git.x.ru", "a/b/c"))
        );
        assert_eq!(
            origin("ssh://git@git.x.ru:2222/a/b.git"),
            Some(("git.x.ru", "a/b"))
        );
        assert_eq!(origin("/srv/git/repo"), None);
        // Чужой репозиторий с похожим именем не совпадает с путём из ссылки.
        assert_ne!(origin("git@github.com:xfoo/bar.git").unwrap().1, "foo/bar");
    }

    #[test]
    fn changed_files_are_read_from_the_nul_separated_listing() {
        assert_eq!(
            statuses("M\0src/a.rs\0A\0доки/файл с пробелом.md\0"),
            [("M", "src/a.rs"), ("A", "доки/файл с пробелом.md")]
        );
        assert_eq!(statuses(""), []);
    }
}
