//! История файла и его строк: команды git и разбор их вывода. Переименования история проходит
//! насквозь.

use std::ops::Range;

use pepe_core::diff::LineChange;

use super::{git::statuses, repository::Commit};

/// Больше стольких коммитов история не показывает.
pub const MAX_COMMITS: usize = 1000;

/// Поля коммита, которые разбирает `record`.
const FORMAT: &str = "--format=%x1e%H%x00%h%x00%s%x00%an%x00%ct%x00%ad%x00%P%x00";

/// Коммит в истории файла.
#[derive(Clone, Debug, PartialEq)]
pub struct FileCommit {
    pub commit: Commit,
    /// День коммита для человека.
    pub date: String,
    /// Первый из прежних коммитов; у самого первого коммита его нет.
    pub parent: Option<String>,
    /// Имя файла в этом коммите и до него; `None` - файла ещё не было.
    pub path: String,
    pub old_path: Option<String>,
    /// Строки, чью историю спрашивали: прежние и новые, с нуля.
    pub lines: Option<(Range<usize>, Range<usize>)>,
}

/// Команда, которая перечисляет коммиты, менявшие файл `path`: новые первыми.
pub fn file_command(path: &str) -> Vec<String> {
    let count = format!("--max-count={MAX_COMMITS}");
    // Имя бывает похоже на шаблон: `[id].tsx`.
    let options = [
        "--literal-pathspecs",
        "log",
        "--follow",
        "--name-status",
        "-z",
        &count,
    ];

    with_format(&options, &["--", path])
}

/// Команда, которая перечисляет коммиты, менявшие строки `lines` (с нуля) файла `path` в коммите
/// `commit`.
pub fn lines_command(commit: &str, path: &str, lines: &Range<usize>) -> Vec<String> {
    let count = format!("--max-count={MAX_COMMITS}");
    let range = format!(
        "-L{},{}:{path}",
        lines.start + 1,
        lines.end.max(lines.start + 1)
    );
    let options = ["-c", "core.quotePath=false", "log", &range, &count];

    with_format(&options, &[commit, "--"])
}

fn with_format(options: &[&str], paths: &[&str]) -> Vec<String> {
    let format = [
        FORMAT,
        "--date=format:%d.%m.%Y",
        "--no-color",
        "--no-ext-diff",
    ];
    let arguments = options.iter().chain(&format).chain(paths);

    arguments.map(|argument| (*argument).to_owned()).collect()
}

/// Коммит и то, что git написал после его полей.
fn records(output: &str) -> impl Iterator<Item = (FileCommit, &str)> {
    output.split('\x1e').filter_map(|record| {
        let mut fields = record.splitn(8, '\0');
        let mut next = || fields.next();
        let commit = Commit {
            hash: next().filter(|hash| !hash.is_empty())?.to_owned(),
            short_hash: next()?.to_owned(),
            subject: next()?.to_owned(),
            author: next()?.to_owned(),
            time: next()?.parse().unwrap_or(0),
        };
        let date = next()?.to_owned();
        let parent = next()?.split(' ').next().filter(|it| !it.is_empty());
        let commit = FileCommit {
            commit,
            date,
            parent: parent.map(str::to_owned),
            path: String::new(),
            old_path: None,
            lines: None,
        };

        Some((commit, next()?))
    })
}

/// Коммиты из вывода `file_command` для файла `path`.
pub fn file_commits(output: &str, path: &str) -> Vec<FileCommit> {
    // Имя файла в коммите, если git его не назвал: каким оно стало к следующему.
    let mut known_path = path.to_owned();
    let commits = records(output).map(|(mut commit, names)| {
        let names = names.trim_start_matches(['\0', '\n']);
        let (letter, rest) = names.split_once('\0').unwrap_or_default();
        let is_renamed = letter.starts_with(['R', 'C']);
        let (old_path, path) = match is_renamed {
            true => {
                let mut names = rest.split('\0');

                (names.next(), names.next())
            }
            false => {
                let path = statuses(names).first().map(|(_, path)| *path);

                (path.filter(|_| letter != "A"), path)
            }
        };
        commit.path = path.map_or_else(|| known_path.clone(), str::to_owned);
        commit.old_path = old_path.map(str::to_owned);
        known_path = commit
            .old_path
            .clone()
            .unwrap_or_else(|| commit.path.clone());

        commit
    });

    commits.collect()
}

/// Коммиты из вывода `lines_command`.
pub fn line_commits(output: &str) -> Vec<FileCommit> {
    let commits = records(output).filter_map(|(mut commit, patch)| {
        let header = |prefix: &str| {
            let line = patch.lines().find_map(|line| line.strip_prefix(prefix))?;

            // После имени с пробелом git ставит табуляцию.
            Some(line.strip_suffix('\t').unwrap_or(line))
        };
        let name = |line: &str, side: &str| line.strip_prefix(side).map(str::to_owned);
        commit.old_path = header("--- ").and_then(|line| name(line, "a/"));
        commit.path = header("+++ ")
            .and_then(|line| name(line, "b/"))
            .or_else(|| commit.old_path.clone())?;
        commit.lines = header("@@ -").and_then(|line| {
            let (old, rest) = line.split_once(" +")?;
            let (new, _) = rest.split_once(" @@")?;

            Some((hunk_range(old)?, hunk_range(new)?))
        });

        Some(commit)
    });

    commits.collect()
}

/// Команда, которая перечисляет коммиты после `base`, старые первыми, и сколько строк в каждом
/// файле они добавили и удалили.
pub fn commits_after_command(base: &str) -> Vec<String> {
    let range = format!("{base}..HEAD");

    with_format(&["log", "--reverse", "--numstat", &range], &[])
}

/// Коммиты из вывода `commits_after_command` и сколько строк добавил и удалил каждый.
pub fn commits_with_totals(output: &str) -> Vec<(FileCommit, (usize, usize))> {
    let commits = records(output).map(|(commit, stats)| {
        let counts = stats.lines().filter_map(|line| {
            let mut fields = line.split('\t');
            let mut count = || Some(fields.next()?.parse::<usize>().unwrap_or(0));

            Some((count()?, count()?))
        });
        let totals = counts.fold((0, 0), |sum, (added, deleted)| {
            (sum.0 + added, sum.1 + deleted)
        });

        (commit, totals)
    });

    commits.collect()
}

/// Команда, которая перечисляет коммиты запроса на слияние с головой `head` и предком `base`,
/// которых не было при прежней голове `old_head`: новые первыми. День назван вместе со временем.
pub fn new_commits_command(head: &str, base: &str, old_head: &str) -> Vec<String> {
    let (old_head, base) = (format!("^{old_head}"), format!("^{base}"));
    let date = "--date=format-local:%d.%m.%Y %H:%M";

    with_format(&["log"], &[date, head, &old_head, &base, "--"])
}

/// Коммиты из вывода `new_commits_command`.
pub fn new_commits(output: &str) -> Vec<FileCommit> {
    records(output).map(|(commit, _)| commit).collect()
}

/// Строки из шапки изменения: "12,3" или "12".
fn hunk_range(text: &str) -> Option<Range<usize>> {
    let (start, count) = text.split_once(',').unwrap_or((text, "1"));
    let start = start.parse::<usize>().ok()?.saturating_sub(1);

    Some(start..start + count.parse::<usize>().ok()?)
}

/// Какие строки прежнего текста стоят на месте строк `lines` нового; `None` - все они новые.
pub fn old_lines(changes: &[LineChange], lines: &Range<usize>) -> Option<Range<usize>> {
    let old_line = |line: usize| {
        let mut shifted_line = line as isize;
        for change in changes {
            if line < change.new.start {
                break;
            }
            if change.new.contains(&line) {
                let last = change.old.len().checked_sub(1)?;

                return Some(change.old.start + (line - change.new.start).min(last));
            }
            shifted_line = line as isize + change.old.end as isize - change.new.end as isize;
        }

        usize::try_from(shifted_line).ok()
    };
    let first = lines.clone().find_map(old_line)?;
    let last = lines.clone().rev().find_map(old_line)?;

    Some(first..last + 1)
}

#[cfg(test)]
mod tests {
    use std::{fs, time::Duration};

    use pepe_core::{Buffer, diff::line_changes};

    use super::*;
    use crate::{infra::util::TempDir, vcs::user_command::call_for_user};

    fn text_of(lines: &str) -> pepe_core::Snapshot {
        Buffer::decoded(std::path::Path::new("a"), lines.as_bytes(), None).snapshot()
    }

    /// Имя файла в квадратных скобках не подходит другим файлам.
    #[test]
    fn name_that_looks_like_a_mask_is_only_a_name() {
        let root = TempDir::new("history-mask");
        let run = |arguments: &[&str]| {
            let author = ["-c", "user.name=Т", "-c", "user.email=t@t"];

            call_for_user(
                &root,
                &[&author[..], arguments].concat(),
                Duration::from_secs(20),
            )
            .unwrap()
        };
        run(&["init", "-q"]);
        for name in ["[id].tsx", "i.tsx"] {
            fs::write(root.join(name), name).unwrap();
            run(&["add", "-A"]);
            run(&["commit", "-qm", name]);
        }
        let command = file_command("[id].tsx");
        let output = run(&command.iter().map(String::as_str).collect::<Vec<_>>());
        let commits = file_commits(&output, "[id].tsx");
        let subjects: Vec<&str> = commits.iter().map(|it| &*it.commit.subject).collect();
        assert_eq!(subjects, ["[id].tsx"]);
    }

    /// Файл с пробелом в имени меняют, переименовывают и меняют ещё раз.
    #[test]
    fn history_goes_through_renames() {
        let root = TempDir::new("history");
        let run = |arguments: &[&str]| {
            let author = ["-c", "user.name=Автор", "-c", "user.email=t@t"];
            let all = [&author[..], arguments].concat();
            call_for_user(&root, &all, Duration::from_secs(20)).unwrap()
        };
        let commit = |name: &str, text: &str, subject: &str| {
            fs::write(root.join(name), text).unwrap();
            run(&["add", "-A"]);
            run(&["commit", "-q", "-m", subject]);
        };
        run(&["init", "-q"]);
        commit("мой файл", "а\nб\nв\nг\n", "начало");
        commit("мой файл", "а\nБ\nв\nг\n", "вторая строка");
        run(&["mv", "мой файл", "новый"]);
        run(&["commit", "-q", "-m", "имя"]);
        commit("новый", "а\nБ\nв\nГ\n", "четвёртая");
        let call =
            |arguments: Vec<String>| run(&arguments.iter().map(String::as_str).collect::<Vec<_>>());
        let commits = file_commits(&call(file_command("новый")), "новый");
        let commit_fields: Vec<_> = (commits.iter())
            .map(|it| (&*it.commit.subject, &*it.path, it.old_path.as_deref()))
            .collect();
        assert_eq!(
            commit_fields,
            [
                ("четвёртая", "новый", Some("новый")),
                ("имя", "новый", Some("мой файл")),
                ("вторая строка", "мой файл", Some("мой файл")),
                ("начало", "мой файл", None),
            ]
        );
        assert_eq!(commits[0].parent.as_ref(), Some(&commits[1].commit.hash));
        assert_eq!(
            (&commits[3].parent, &*commits[3].commit.author),
            (&None, "Автор")
        );
        assert_eq!(commits[0].date.len(), "24.12.2026".len());

        let lines = line_commits(&call(lines_command("HEAD", "новый", &(1..2))));
        let commit_fields: Vec<_> = (lines.iter())
            .map(|it| (&*it.commit.subject, &*it.path, it.lines.clone().unwrap()))
            .collect();
        assert_eq!(
            commit_fields,
            [
                ("вторая строка", "мой файл", (1..2, 1..2)),
                ("начало", "мой файл", (0..0, 1..2)),
            ]
        );
        assert_eq!(lines[1].old_path, None);
        let first_commit = &commits[3].commit.hash;
        let lines = line_commits(&call(lines_command(first_commit, "мой файл", &(1..2))));
        let subjects: Vec<_> = lines.iter().map(|it| &*it.commit.subject).collect();
        assert_eq!(subjects, ["начало"], "строка в прежнем коммите");

        let base = &commits[3].commit.hash;
        let later_commits = commits_with_totals(&call(commits_after_command(base)));
        let commit_fields: Vec<_> = (later_commits.iter())
            .map(|(it, totals)| (&*it.commit.subject, *totals))
            .collect();
        assert_eq!(
            commit_fields,
            [
                ("вторая строка", (1, 1)),
                ("имя", (0, 0)),
                ("четвёртая", (1, 1))
            ]
        );
    }

    #[test]
    fn lines_of_the_edited_text_are_found_in_the_old_one() {
        let old = text_of("а\nб\nв\nг\n");
        let new = text_of("новая\nа\nБ\nв\nг\nещё\n");
        let changes = line_changes(&old, &new);
        assert_eq!(old_lines(&changes, &(1..2)), Some(0..1));
        assert_eq!(old_lines(&changes, &(2..3)), Some(1..2), "изменённая");
        assert_eq!(old_lines(&changes, &(0..1)), None, "новая");
        assert_eq!(old_lines(&changes, &(0..5)), Some(0..4));
    }

    /// Новые коммиты запроса - те, которых не было при прежней голове, без коммитов ветки, в
    /// которую он идёт.
    #[test]
    fn new_commits_of_a_request_leave_out_the_target_branch() {
        let root = TempDir::new("new-commits");
        let run = |arguments: &[&str]| {
            let author = ["-c", "user.name=Автор", "-c", "user.email=t@t"];

            crate::vcs::git::run(
                &root,
                &[&author[..], arguments].concat(),
                Duration::from_secs(20),
            )
            .unwrap()
        };
        let commit = |name: &str| {
            run(&["commit", "-q", "--allow-empty", "-m", name]);
            run(&["rev-parse", "HEAD"]).trim().to_owned()
        };
        run(&["init", "-q", "-b", "main"]);
        commit("начало");
        run(&["checkout", "-q", "-b", "x"]);
        let old_head = commit("показан");
        run(&["checkout", "-q", "main"]);
        let base = commit("чужой");
        run(&["checkout", "-q", "x"]);
        run(&["merge", "-q", "-m", "слияние", "main"]);
        let head = commit("последний");
        let subjects = |head: &str, base: &str, old_head: &str| -> Vec<String> {
            let command = new_commits_command(head, base, old_head);
            let command: Vec<&str> = command.iter().map(String::as_str).collect();
            let commits = new_commits(&run(&command)).into_iter();

            commits.map(|it| it.commit.subject).collect()
        };
        assert_eq!(subjects(&head, &base, &old_head), ["последний", "слияние"]);
        assert!(subjects(&old_head, &base, &head).is_empty());
    }
}
