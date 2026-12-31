//! История файла и его строк: команды git и разбор их вывода. Переименования история проходит
//! насквозь.

use std::{borrow::Cow, iter::Peekable, ops::Range, slice::Split};

use pepe_core::diff::LineChange;
use pepe_ui::git_status::GitStatus;

use super::{
    args::GitArgs,
    output::GitOutput,
    path::RepoPath,
    repository::Commit,
    status::{LineTotals, file_changes, line_count},
};

/// Больше стольких коммитов история не показывает.
pub const MAX_COMMITS: usize = 1000;

/// Поля коммита по порядку. Каждое кончается нулевым байтом, последнее - от ключа `-z`: в самих
/// полях и в путях его не бывает.
const FORMAT: &str = "--format=%H%x00%h%x00%s%x00%an%x00%ct%x00%ad%x00%P";

/// Коммит в истории файла.
#[derive(Clone, Debug, PartialEq)]
pub struct FileCommit {
    pub commit: Commit,
    /// День коммита для человека.
    pub date: String,
    /// Первый из прежних коммитов; у самого первого коммита его нет.
    pub parent: Option<String>,
    /// Имя файла в этом коммите; `None` - спрашивали не об одном файле.
    pub path: Option<RepoPath>,
    /// Имя файла до этого коммита; `None` - файла ещё не было.
    pub old_path: Option<RepoPath>,
    /// Строки, чью историю спрашивали: прежние и новые, с нуля.
    pub lines: Option<(Range<usize>, Range<usize>)>,
}

/// Команда `git log` с полями, которые разбирает `Commits`.
fn log_args() -> GitArgs {
    let options = [
        "-z",
        FORMAT,
        "--date=format:%d.%m.%Y",
        "--no-color",
        "--no-ext-diff",
    ];

    GitArgs::new("log").options(&options)
}

/// Команда, которая перечисляет коммиты, менявшие файл `path`: новые первыми.
pub(super) fn file_args(path: &RepoPath) -> GitArgs {
    let args = log_args().options(&["--follow", "--name-status"]);

    args.word(format!("--max-count={MAX_COMMITS}"))
        .paths([path])
}

/// Команда, которая перечисляет коммиты, менявшие строки `lines` (с нуля) файла `path` в коммите
/// `commit`. С git 2.54 настройки пользователя меняют приставки имён, а вместо строк файла, который
/// git счёл двоичным, стоит одна фраза: ключи возвращают прежний вид.
pub(super) fn lines_args(commit: &str, path: &RepoPath, lines: &Range<usize>) -> GitArgs {
    let range = format!("-L{},{}:", lines.start + 1, lines.end.max(lines.start + 1));
    let args = log_args().options(&["--text", "--src-prefix=a/", "--dst-prefix=b/"]);
    let args = args.word_with_path(&range, path);
    let args = args.word(format!("--max-count={MAX_COMMITS}"));

    args.revisions(&[commit]).without_paths()
}

/// Команда, которая перечисляет коммиты после `base`, старые первыми, и сколько строк в каждом
/// файле они добавили и удалили.
pub(super) fn commits_after_args(base: &str) -> GitArgs {
    let args = log_args().options(&["--reverse", "--numstat"]);

    args.revisions(&[&format!("{base}..HEAD")]).without_paths()
}

/// Команда, которая перечисляет коммиты запроса на слияние с головой `head` и предком `base`,
/// которых не было при прежней голове `old_head`: новые первыми. День назван вместе со временем.
pub(super) fn new_commits_args(head: &str, base: &str, old_head: &str) -> GitArgs {
    let args = log_args().option("--date=format-local:%d.%m.%Y %H:%M");
    let revisions = [head, &format!("^{old_head}"), &format!("^{base}")];

    args.revisions(&revisions).without_paths()
}

/// Команда, которая перечисляет не больше `count` последних коммитов из `range`.
pub(super) fn last_commits_args(range: &str, count: usize) -> GitArgs {
    let args = log_args().word(format!("-n{count}"));

    args.revisions(&[range]).without_paths()
}

/// Команда, которая перечисляет не больше `count` последних коммитов ветки, которых нет ни в одной
/// ветке удалённого `remote`.
pub(super) fn unsent_commits_args(remote: &str, count: usize) -> GitArgs {
    let args = log_args().word(format!("-n{count}"));

    unsent(args, remote)
}

/// Называет команде `args` коммиты HEAD, которых нет ни в одной ветке удалённого `remote`.
pub(super) fn unsent(args: GitArgs, remote: &str) -> GitArgs {
    let args = args.options(&["HEAD", "--not"]);

    args.word(format!("--remotes={remote}")).without_paths()
}

/// Вывод `git log` по частям между нулевыми байтами. Где кончается коммит, видно по числу полей, а
/// что идёт за ним - по виду первой части: искать в выводе знак конца нельзя, любой бывает и в
/// имени файла, и в теме.
struct Commits<'a>(Peekable<Parts<'a>>);

type Parts<'a> = Split<'a, u8, fn(&u8) -> bool>;

impl<'a> Commits<'a> {
    fn new(output: &'a GitOutput) -> Self {
        let is_end: fn(&u8) -> bool = |byte| *byte == 0;

        Commits(output.bytes().split(is_end).peekable())
    }

    /// Следующая часть, если она подходит; первая часть за полями коммита начинается с перевода
    /// строки.
    fn next_if(&mut self, is_wanted: impl FnOnce(&[u8]) -> bool) -> Option<&'a [u8]> {
        let part = |part: &&'a [u8]| part.strip_prefix(b"\n").unwrap_or(part);

        self.0.next_if(|it| is_wanted(part(it))).as_ref().map(part)
    }

    /// Поля следующего коммита; `None` - вывод кончился.
    fn commit(&mut self) -> Option<FileCommit> {
        let hash = self.next_if(|part| !part.is_empty())?;

        self.commit_of(hash)
    }

    /// Коммит `hash`, остальные поля которого ещё не прочитаны.
    fn commit_of(&mut self, hash: &[u8]) -> Option<FileCommit> {
        let mut next = || Some(String::from_utf8_lossy(self.0.next()?).into_owned());
        let commit = Commit {
            hash: String::from_utf8_lossy(hash).into_owned(),
            short_hash: next()?,
            subject: next()?,
            author: next()?,
            time: next()?.parse().unwrap_or(0),
        };
        let date = next()?;
        let parent = next()?.split(' ').next().map(str::to_owned);

        Some(FileCommit {
            commit,
            date,
            parent: parent.filter(|parent| !parent.is_empty()),
            path: None,
            old_path: None,
            lines: None,
        })
    }
}

/// Коммиты из вывода `file_args` для файла `path`.
pub(super) fn file_commits(output: &GitOutput, path: &RepoPath) -> Vec<FileCommit> {
    let mut parts = Commits::new(output);
    // Имя файла в коммите, если git его не назвал: каким оно стало к следующему.
    let mut known_path = path.clone();
    let mut commits = Vec::new();
    while let Some(mut commit) = parts.commit() {
        let mut names = Vec::new();
        while let Some(letter) = parts.next_if(is_status_letter) {
            let has_original = letter.starts_with(b"R") || letter.starts_with(b"C");
            names.push(letter);
            names.extend(parts.0.by_ref().take(1 + usize::from(has_original)));
        }
        if let Some(change) = file_changes(names.into_iter()).into_iter().next() {
            commit.old_path = match change.status {
                GitStatus::Added => None,
                _ => Some(change.original.unwrap_or_else(|| change.path.clone())),
            };
            known_path = change.path;
        }
        commit.path = Some(known_path.clone());
        known_path = commit.old_path.clone().unwrap_or(known_path);
        commits.push(commit);
    }

    commits
}

/// Буква состояния из `--name-status`: `M`, `R100`.
fn is_status_letter(part: &[u8]) -> bool {
    part.split_first().is_some_and(|(letter, rest)| {
        letter.is_ascii_uppercase() && rest.len() <= 3 && rest.iter().all(u8::is_ascii_digit)
    })
}

/// Коммиты из вывода `lines_args`. За полями коммита стоит правка без нулевого байта в конце,
/// поэтому хеш следующего коммита - её последняя строка.
pub(super) fn line_commits(output: &GitOutput) -> Vec<FileCommit> {
    let mut parts = Commits::new(output);
    let mut commits = Vec::new();
    let mut next = parts.commit();
    while let Some(mut commit) = next.take() {
        let mut patch = Vec::new();
        while let Some(part) = parts.0.next() {
            let last_line = part.rsplit(|&byte| byte == b'\n').next().unwrap_or(part);
            // В строках файла нулевой байт тоже бывает, но короткий хеш за ним не стоит.
            let is_hash = matches!(last_line.len(), 40 | 64)
                && (parts.0.peek()).is_some_and(|it| !it.is_empty() && last_line.starts_with(it));
            if is_hash {
                patch.extend_from_slice(&part[..part.len() - last_line.len()]);
                next = parts.commit_of(last_line);
                break;
            }
            patch.extend_from_slice(part);
            patch.push(0);
        }
        if let Some((old_path, path, lines)) = changed_lines(&patch) {
            commit.path = path.or_else(|| old_path.clone());
            (commit.old_path, commit.lines) = (old_path, lines);
            commits.push(commit);
        }
    }

    commits
}

type LineRanges = (Range<usize>, Range<usize>);

/// Прежний и новый путь и строки из правки, которую напечатал `git log -L`. Новое имя кончается там,
/// где начинается шапка изменения. Имя с `\n@@ -` внутри старый git пишет как есть, и его не
/// разобрать.
fn changed_lines(patch: &[u8]) -> Option<(Option<RepoPath>, Option<RepoPath>, Option<LineRanges>)> {
    let (start, header) = split_at(patch, b"\n--- ")?;
    let (old, header) = split_at(header, b"\n+++ ")?;
    let (new, hunk) = split_at(header, b"\n@@ -")?;
    // Строку с хешами содержимого пишет только новый git.
    let last_line = start.rsplit(|&byte| byte == b'\n').next();
    let is_plain = !last_line.is_some_and(|line| line.starts_with(b"index "));
    let path = |name: &[u8], side: &[u8]| {
        let name = header_name(name, is_plain)?;

        RepoPath::from_git(name.strip_prefix(side)?)
    };
    let (ranges, _) = split_at(hunk, b" @@")?;
    let ranges = std::str::from_utf8(ranges).ok()?.split_once(" +");
    let ranges = ranges.and_then(|(old, new)| Some((hunk_range(old)?, hunk_range(new)?)));

    Some((path(old, b"a/"), path(new, b"b/"), ranges))
}

/// Имя файла вместе с приставкой из шапки правки. Старый git пишет его как есть (`is_plain`), а
/// новый - как в любой правке: имя с особыми знаками берёт в кавычки, а после имени с пробелом
/// ставит табуляцию.
fn header_name(name: &[u8], is_plain: bool) -> Option<Cow<'_, [u8]>> {
    if is_plain {
        return Some(name.into());
    }
    let name = name.strip_suffix(b"\t").unwrap_or(name);
    match name.strip_prefix(b"\"") {
        Some(quoted) => unquoted(quoted.strip_suffix(b"\"")?).map(Cow::Owned),
        None => Some(name.into()),
    }
}

/// Байты имени, которое git взял в кавычки: `\"`, `\n`, `\321`. `None` - git так не пишет.
fn unquoted(quoted: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = quoted.iter().copied();
    let mut name = Vec::with_capacity(quoted.len());
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            name.push(byte);
            continue;
        }
        name.push(match bytes.next()? {
            b'a' => 0x07,
            b'b' => 0x08,
            b't' => b'\t',
            b'n' => b'\n',
            b'v' => 0x0b,
            b'f' => 0x0c,
            b'r' => b'\r',
            sign @ (b'"' | b'\\') => sign,
            first @ b'0'..=b'3' => {
                let mut digit = || bytes.next().filter(|it| matches!(it, b'0'..=b'7'));
                let (second, third) = (digit()?, digit()?);

                (first - b'0') << 6 | (second - b'0') << 3 | (third - b'0')
            }
            _ => return None,
        });
    }

    Some(name)
}

/// Части `bytes` до первого `separator` и после него.
fn split_at<'a>(bytes: &'a [u8], separator: &[u8]) -> Option<(&'a [u8], &'a [u8])> {
    let mut windows = bytes.windows(separator.len());
    let start = windows.position(|window| window == separator)?;

    Some((&bytes[..start], &bytes[start + separator.len()..]))
}

/// Коммиты из вывода `commits_after_args` и сколько строк добавил и удалил каждый.
pub(super) fn commits_with_totals(output: &GitOutput) -> Vec<(FileCommit, LineTotals)> {
    let mut parts = Commits::new(output);
    let mut commits = Vec::new();
    while let Some(commit) = parts.commit() {
        let mut totals = (0, 0);
        while let Some(counts) = parts.next_if(|part| part.contains(&b'\t')) {
            let mut fields = counts.splitn(3, |&byte| byte == b'\t');
            let mut count = || fields.next().map_or(0, line_count);
            totals = (totals.0 + count(), totals.1 + count());
            // У переименования путь пуст, а за ним идут прежний и новый.
            if fields.next() == Some(b"") {
                parts.0.nth(1);
            }
        }
        commits.push((commit, totals));
    }

    commits
}

/// Коммиты из вывода `new_commits_args`.
pub(super) fn commits(output: &GitOutput) -> Vec<FileCommit> {
    let mut parts = Commits::new(output);

    std::iter::from_fn(|| parts.commit()).collect()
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
    use std::{ffi::OsString, fs};

    use pepe_core::{Buffer, diff::line_changes};

    use super::*;
    use crate::{
        infra::{process::LOCAL_TIMEOUT, util::TempDir},
        platform::os_str,
        vcs::{
            git::answer,
            queries::{self, Query},
            test_repository::{OddRepository, git, git_line, odd_path},
        },
    };

    fn text_of(lines: &str) -> pepe_core::Snapshot {
        Buffer::decoded(std::path::Path::new("a"), lines.as_bytes(), None).snapshot()
    }

    fn ask<T>(root: &std::path::Path, query: Query<T>) -> T {
        answer(root, &query, LOCAL_TIMEOUT).unwrap()
    }

    fn subjects(commits: &[FileCommit]) -> Vec<&str> {
        commits.iter().map(|it| &*it.commit.subject).collect()
    }

    /// Имя файла в квадратных скобках не подходит другим файлам.
    #[test]
    fn name_that_looks_like_a_mask_is_only_a_name() {
        let root = TempDir::new("history-mask");
        git(&root, &["init", "-q"]);
        for name in ["[id].tsx", "i.tsx"] {
            fs::write(root.join(name), name).unwrap();
            git(&root, &["add", "-A"]);
            git(&root, &["commit", "-qm", name]);
        }
        let commits = ask(&root, queries::file_history(&"[id].tsx".into()));
        assert_eq!(subjects(&commits), ["[id].tsx"]);
    }

    /// Файл с пробелом в имени меняют, переименовывают и меняют ещё раз.
    #[test]
    fn history_goes_through_renames() {
        let root = TempDir::new("history");
        let commit = |name: &str, text: &str, subject: &str| {
            fs::write(root.join(name), text).unwrap();
            git(&root, &["add", "-A"]);
            git(&root, &["commit", "-q", "-m", subject]);
        };
        git(&root, &["init", "-q"]);
        commit("мой файл", "а\nб\nв\nг\n", "начало");
        commit("мой файл", "а\nБ\nв\nг\n", "вторая строка");
        git(&root, &["mv", "мой файл", "новый"]);
        git(&root, &["commit", "-q", "-m", "имя"]);
        commit("новый", "а\nБ\nв\nГ\n", "четвёртая");
        let (old, new) = (RepoPath::from("мой файл"), RepoPath::from("новый"));
        let commits = ask(&root, queries::file_history(&new));
        let commit_fields: Vec<_> = (commits.iter())
            .map(|it| (&*it.commit.subject, it.path.as_ref(), it.old_path.as_ref()))
            .collect();
        assert_eq!(
            commit_fields,
            [
                ("четвёртая", Some(&new), Some(&new)),
                ("имя", Some(&new), Some(&old)),
                ("вторая строка", Some(&old), Some(&old)),
                ("начало", Some(&old), None),
            ]
        );
        assert_eq!(commits[0].parent.as_ref(), Some(&commits[1].commit.hash));
        assert_eq!(
            (&commits[3].parent, &*commits[3].commit.author),
            (&None, "Автор")
        );
        assert_eq!(commits[0].date.len(), "24.12.2026".len());

        let lines = ask(&root, queries::line_history("HEAD", &new, &(1..2)));
        let commit_fields: Vec<_> = (lines.iter())
            .map(|it| {
                (
                    &*it.commit.subject,
                    it.path.as_ref(),
                    it.lines.clone().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            commit_fields,
            [
                ("вторая строка", Some(&old), (1..2, 1..2)),
                ("начало", Some(&old), (0..0, 1..2)),
            ]
        );
        assert_eq!(lines[1].old_path, None);
        let first_commit = &commits[3].commit.hash;
        let lines = ask(&root, queries::line_history(first_commit, &old, &(1..2)));
        assert_eq!(subjects(&lines), ["начало"], "строка в прежнем коммите");

        let later_commits = ask(&root, queries::commits_after(first_commit));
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

    /// Знаки, похожие на разделители вывода, стоят и в именах файлов, и в темах коммитов.
    #[test]
    fn signs_in_names_and_subjects_do_not_cut_the_history() {
        let names: [&[u8]; 6] = [
            b"nl\ny",
            b"rs\x1ex",
            b"tab\t",
            "\"кавычки\".txt".as_bytes(),
            b"back\\slash.txt",
            b"\xff\xfe/\xd1\x84.txt",
        ];
        let repository = OddRepository::new("history-odd");
        let root = &repository.root;
        let subject = "тема\u{1e}с разделителем";
        repository.edit_all("правка");
        repository.commit(subject);
        let empty = ["commit", "-q", "--allow-empty", "-m", "пустой"];
        git(root, &empty);
        for name in names {
            let path = odd_path(name);
            let commits = ask(root, queries::file_history(&path));
            assert_eq!(subjects(&commits), [subject, "начало"], "{path:?}");
            assert!(commits.iter().all(|it| it.path.as_ref() == Some(&path)));
            assert_eq!(commits[0].old_path, Some(path.clone()));
            assert_eq!(commits[1].old_path, None);
            // Последняя строка каждого файла дописана вторым коммитом, а первая - из первого.
            let line_count = name.iter().filter(|&&byte| byte == b'\n').count() + 3;
            let last = line_count - 1..line_count;
            let commits = ask(root, queries::line_history("HEAD", &path, &last));
            assert_eq!(subjects(&commits), [subject], "{path:?}");
            assert_eq!(commits[0].path, Some(path.clone()));
            assert_eq!(commits[0].old_path, Some(path.clone()));
            let commits = ask(root, queries::line_history("HEAD", &path, &(0..1)));
            assert_eq!(subjects(&commits), ["начало"], "{path:?}");
            assert_eq!(commits[0].path, Some(path));
        }
        let base = git_line(root, &["rev-parse", "HEAD~2"]);
        let commits = ask(root, queries::commits_after(&base));
        let totals: Vec<LineTotals> = commits.iter().map(|(_, totals)| *totals).collect();
        let count = crate::vcs::test_repository::ODD_NAMES.len();
        assert_eq!(totals, [(count, 0), (0, 0)]);
    }

    /// Шапку `log -L` git до 2.54 и после него пишет по-разному. Обе разбираются, какой бы git ни
    /// стоял на машине.
    #[test]
    fn names_of_line_history_are_read_from_any_git() {
        let names_of = |header: &str| {
            let patch = format!("\ndiff --git {header}\n@@ -2,1 +3,2 @@\n-а\n+б\n+в\n");
            let (old, new, lines) = changed_lines(patch.as_bytes()).unwrap();
            assert_eq!(lines, Some((1..2, 2..4)), "{header}");

            (old, new)
        };
        let both = |name: &[u8]| (Some(odd_path(name)), Some(odd_path(name)));
        let plain = |name: &str| format!("a/{name} b/{name}\n--- a/{name}\n+++ b/{name}");
        let with_hashes = |old: &str, new: &str| {
            format!("{old} {new}\nindex d1a2a68..5f8739c 100644\n--- {old}\n+++ {new}")
        };
        for name in ["x", "с пробелом", "tab t\t", "\"q\"", "\\321", "a\nb"] {
            assert_eq!(names_of(&plain(name)), both(name.as_bytes()), "{name:?}");
        }
        for (written, name) in [("x", &b"x"[..]), ("с пробелом\t", "с пробелом".as_bytes())]
        {
            let header = with_hashes(&format!("a/{written}"), &format!("b/{written}"));
            assert_eq!(names_of(&header), both(name), "{written:?}");
        }
        for (written, name) in [
            (r"\321\204.txt", "ф.txt".as_bytes()),
            (r"\377\001", b"\xff\x01"),
            (r#"\"q\\ \""#, b"\"q\\ \""),
            (r"\a\b\t\n\v\f\r", b"\x07\x08\t\n\x0b\x0c\r"),
        ] {
            for end in ["", "\t"] {
                let header = with_hashes(
                    &format!("\"a/{written}\"{end}"),
                    &format!("\"b/{written}\"{end}"),
                );
                assert_eq!(names_of(&header), both(name), "{written:?}");
            }
        }
        let added = with_hashes("/dev/null", r#""b/\321\204""#);
        assert_eq!(names_of(&added), (None, Some(odd_path("ф".as_bytes()))));
        for broken in [r"\", r"\x", r"\32", r"\389", r"\777"] {
            assert_eq!(unquoted(broken.as_bytes()), None, "{broken}");
        }
    }

    /// Ни настройки пользователя, ни содержимое, которое git счёл двоичным, историю строк не прячут.
    #[test]
    fn line_history_does_not_depend_on_the_settings_of_diff() {
        let repository = OddRepository::new("history-settings");
        let root = &repository.root;
        fs::write(root.join(".gitattributes"), "a.txt -diff\n").unwrap();
        fs::write(root.join("f"), b"a\0\nb\n").unwrap();
        repository.commit("нулевой байт");
        fs::write(root.join("f"), b"a\0\nB\n").unwrap();
        fs::write(root.join("a.txt"), "a.txt\nправка\n").unwrap();
        repository.commit("правка");
        for (key, value) in [
            ("diff.noprefix", "true"),
            ("diff.noprefix", "false"),
            ("diff.mnemonicPrefix", "true"),
            ("diff.srcPrefix", "x/"),
            ("diff.dstPrefix", "y/"),
            ("core.quotePath", "false"),
        ] {
            git(root, &["config", key, value]);
            for name in [&b"f"[..], b"a.txt"] {
                let path = odd_path(name);
                let commits = ask(root, queries::line_history("HEAD", &path, &(1..2)));
                assert_eq!(commits[0].commit.subject, "правка", "{key} {path:?}");
                assert_eq!(commits[0].path, Some(path.clone()), "{key}");
                assert_eq!(commits[0].old_path, Some(path), "{key}");
                assert_eq!(commits[0].lines, Some((1..2, 1..2)), "{key}");
            }
        }
    }

    #[test]
    fn history_of_a_rename_between_odd_names_has_both() {
        let repository = OddRepository::new("history-rename");
        let root = &repository.root;
        let rename: Vec<OsString> = [&b"mv"[..], b"--", b"-n", b"a\nb2"]
            .map(|word| os_str(word).unwrap().to_owned())
            .into();
        git(root, &rename);
        repository.commit("имя");
        let commits = ask(root, queries::file_history(&odd_path(b"a\nb2")));
        assert_eq!(subjects(&commits), ["имя", "начало"]);
        assert_eq!(commits[0].old_path, Some(odd_path(b"-n")));
        assert_eq!(commits[1].path, Some(odd_path(b"-n")));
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
        let commit = |name: &str| {
            git(&root, &["commit", "-q", "--allow-empty", "-m", name]);
            git_line(&root, &["rev-parse", "HEAD"])
        };
        git(&root, &["init", "-q", "-b", "main"]);
        commit("начало");
        git(&root, &["checkout", "-q", "-b", "x"]);
        let old_head = commit("показан");
        git(&root, &["checkout", "-q", "main"]);
        let base = commit("чужой");
        git(&root, &["checkout", "-q", "x"]);
        git(&root, &["merge", "-q", "-m", "слияние", "main"]);
        let head = commit("последний");
        let new_commits =
            |head: &str, old_head: &str| ask(&root, queries::new_commits(head, &base, old_head));
        let commits = new_commits(&head, &old_head);
        assert_eq!(subjects(&commits), ["последний", "слияние"]);
        assert_eq!(commits[0].date.len(), "24.12.2026 10:00".len());
        assert!(new_commits(&old_head, &head).is_empty());
    }
}
