//! Вопросы к git: команда вместе с разбором её вывода. Любой вопрос, в ответе на который есть пути,
//! задаётся с ключом `-z` и описан здесь. Команду исполняет тот, кто спрашивает.

use std::{
    collections::BTreeMap,
    ops::Range,
    path::{Path, PathBuf},
};

use pepe_core::shown_name;

use super::{
    args::GitArgs,
    history::{self, FileCommit},
    output::GitOutput,
    path::RepoPath,
    points::{self, SavedPoint},
    remotes::{RemoteBranch, Remotes},
    repository::{self, Commit, CurrentBranch, LocalBranch},
    status::{self, FileChange, LineTotals, StatusEntry},
    submodules::{self, SubmoduleSettings},
    unfinished_update::{self, TreeChanges},
};
use crate::{
    infra::failure::Failure,
    platform,
    text::{Phrase, shown},
};

type ParseFn<T> = Box<dyn Fn(&GitOutput) -> Option<T> + Send + Sync>;

/// Вопрос к git, ответ на который - `T`.
pub struct Query<T> {
    args: GitArgs,
    parse: ParseFn<T>,
}

impl<T> Query<T> {
    /// Вопрос командой `args`; `parse` разбирает её вывод, `None` - вывод не такой, какого ждали.
    pub(in crate::vcs) fn new(
        args: GitArgs,
        parse: impl Fn(&GitOutput) -> Option<T> + Send + Sync + 'static,
    ) -> Self {
        Query {
            args,
            parse: Box::new(parse),
        }
    }

    pub fn args(&self) -> &GitArgs {
        &self.args
    }

    /// Ответ из вывода команды.
    pub fn parse(&self, output: &GitOutput) -> Result<T, Failure> {
        (self.parse)(output).ok_or_else(|| {
            let command = format!("git {}", self.args.subcommand());

            Failure::new(Phrase::ProgramAnswerUnclear(shown(command)), output.text())
        })
    }
}

/// Вопрос, ответ на который - одно слово: хеш, адрес, имя ветки.
fn word(args: GitArgs) -> Query<String> {
    Query::new(args, |output| output.line().map(str::to_owned))
}

/// Ветка, на которой стоит HEAD, без `refs/heads/`. Если он стоит на коммите, git отказывает молча.
pub fn current_branch() -> Query<CurrentBranch> {
    let args = GitArgs::new("symbolic-ref").options(&["--short", "-q", "HEAD"]);

    Query::new(args, |output| {
        let name = output.bytes().trim_ascii_end();

        Some(match std::str::from_utf8(name) {
            Ok(name) => CurrentBranch::Named(name.to_owned()),
            Err(_) => CurrentBranch::NotUtf8(shown_name(name).into_owned()),
        })
    })
}

/// Локальные ветки, от свежих к старым.
pub fn local_branches() -> Query<Vec<LocalBranch>> {
    let options = ["--sort=-committerdate", repository::LOCAL_BRANCH_FORMAT];
    let args = GitArgs::new("for-each-ref").options(&options);

    Query::new(args.option("refs/heads"), |output| {
        Some(repository::local_branches(output))
    })
}

/// Ветка, на которую сервер `remote` указывает сам. Если он не указывает ни на какую, git
/// отказывает молча.
pub fn pointed_branch(remote: &str) -> Query<Option<RemoteBranch>> {
    let head = RemoteBranch::new(remote, "HEAD").reference();
    let args = GitArgs::new("symbolic-ref")
        .option("-q")
        .revisions(&[&head]);

    remote_branch(args, remote)
}

/// Ветка `main` сервера `remote`, а без неё - `master`.
pub fn usual_main_branch(remote: &str) -> Query<Option<RemoteBranch>> {
    let args = GitArgs::new("for-each-ref").options(&["--count=1", "--format=%(refname)"]);
    let reference = |name| RemoteBranch::new(remote, name).reference();

    remote_branch(
        args.word(reference("main")).word(reference("master")),
        remote,
    )
}

/// Ветка сервера `remote`, чью ссылку называет команда `args`.
fn remote_branch(args: GitArgs, remote: &str) -> Query<Option<RemoteBranch>> {
    let remote = remote.to_owned();

    Query::new(args, move |output| {
        let reference = output.references().next();

        Some(reference.and_then(|it| RemoteBranch::of_reference(&remote, it)))
    })
}

/// Хеш, на который указывает `revision`. Когда его нет, git отказывает молча
/// (`git::is_silent_refusal`).
pub fn commit(revision: &str) -> Query<String> {
    let args = GitArgs::new("rev-parse").options(&["-q", "--verify"]);

    word(args.revisions(&[revision]))
}

/// Короткий хеш, на который указывает `revision`.
pub fn short_commit(revision: &str) -> Query<String> {
    let args = GitArgs::new("rev-parse").options(&["-q", "--verify", "--short"]);

    word(args.revisions(&[revision]))
}

/// Стоял ли коммит `old` среди предков `new`: если нет, git отказывает.
pub fn is_ancestor(old: &str, new: &str) -> Query<()> {
    let args = GitArgs::new("merge-base").option("--is-ancestor");

    Query::new(args.revisions(&[old, new]), |_| Some(()))
}

/// Совпадает ли индекс с последним коммитом: если нет, git отказывает.
pub fn is_index_committed() -> Query<()> {
    let args = GitArgs::new("diff").options(&["--cached", "--quiet", "-z", "HEAD"]);

    Query::new(args.without_paths(), |_| Some(()))
}

/// Есть ли в рабочей копии правки или новые файлы.
pub fn is_changed() -> Query<bool> {
    let args = GitArgs::new("status").options(&["--porcelain", "--no-renames", "-z"]);

    Query::new(args, |output| Some(!output.is_empty()))
}

/// Общий предок двух ревизий; без него git отказывает молча.
pub fn merge_base(one: &str, other: &str) -> Query<String> {
    word(GitArgs::new("merge-base").revisions(&[one, other]))
}

/// Адрес удалённого `remote`.
pub fn remote_url(remote: &str) -> Query<String> {
    word(GitArgs::new("remote").option("get-url").word(remote))
}

/// Удалённые репозитории и чьи они у веток. Когда не настроено ничего, git отказывает.
pub fn remotes() -> Query<Remotes> {
    let args = GitArgs::new("config").options(&[
        "-z",
        "--get-regexp",
        r"^(remote\..*\.url|branch\..*\.remote)$",
    ]);

    Query::new(args, |output| Some(Remotes::of_settings(output)))
}

/// Коммит, на который ссылка `reference` указывает на сервере `remote`; `None` - её там нет.
pub(super) fn remote_commit(remote: &str, reference: &str) -> Query<Option<String>> {
    let args = GitArgs::new("ls-remote").word(remote).word(reference);

    Query::new(args, |output| {
        let line = output.references().next();
        let commit = line.and_then(|line| line.split('\t').next());

        Some(commit.map(str::to_owned))
    })
}

/// Ссылка, на которую сервер `remote` указывает сам: его основная ветка.
pub(super) fn remote_head(remote: &str) -> Query<Option<String>> {
    let args = GitArgs::new("ls-remote").option("--symref").word(remote);

    Query::new(args.option("HEAD"), |output| {
        let head = |line: &str| Some(line.strip_prefix("ref: ")?.split('\t').next()?.to_owned());

        Some(output.references().find_map(head))
    })
}

/// Коммит, на котором стоит рабочая копия, если до него не дойти ни от одной ссылки; иначе пусто.
pub(super) fn unreachable_head() -> Query<String> {
    let args = GitArgs::new("rev-list").options(&["-n", "1", "HEAD", "--not", "--glob=refs/*"]);

    word(args)
}

/// Ветки удалённого `remote`, какими они были при последней загрузке.
pub fn fetched_branches(remote: &str) -> Query<Vec<RemoteBranch>> {
    let args = GitArgs::new("for-each-ref").option("--format=%(refname)");
    let remote = remote.to_owned();

    Query::new(args.word(format!("refs/remotes/{remote}")), move |output| {
        let branch = |reference| RemoteBranch::of_reference(&remote, reference);

        Some(output.references().filter_map(branch).collect())
    })
}

/// Время коммита `commit` в секундах от начала эпохи.
pub(super) fn commit_time(commit: &str) -> Query<u64> {
    let args = GitArgs::new("show").options(&["-s", "--format=%ct"]);

    Query::new(args.revisions(&[commit]), |output| {
        output.line()?.parse().ok()
    })
}

/// Чей коммит и когда он сделан.
#[derive(Clone, Debug, PartialEq)]
pub struct CommitAuthor {
    pub short_hash: String,
    pub author: String,
    /// День и время, какими их показывают.
    pub date: String,
}

pub fn commit_author(revision: &str) -> Query<CommitAuthor> {
    let args = GitArgs::new("log").options(&[
        "-1",
        "-z",
        "--date=format:%d.%m.%Y %H:%M",
        "--format=%h%x00%an%x00%ad",
    ]);

    Query::new(args.revisions(&[revision]).without_paths(), |output| {
        let mut fields = output.records().map(String::from_utf8_lossy);
        let mut next = || Some(fields.next()?.into_owned());

        Some(CommitAuthor {
            short_hash: next()?,
            author: next()?,
            date: next()?,
        })
    })
}

/// Ветка, которая стоит на коммите `revision`; `None` - прямо на нём ветки нет.
pub fn branch_of_commit(revision: &str) -> Query<Option<String>> {
    let options = ["--name-only", "--no-undefined", "--exclude=HEAD"];
    let args = GitArgs::new("name-rev").options(&options);

    Query::new(args.revisions(&[revision]), |output| {
        let name = (output.line()).map(|name| name.trim_start_matches("remotes/"));

        // Имя вида "ветка~2" указывает не на саму ветку.
        Some(
            name.filter(|name| !name.contains(['~', '^']))
                .map(str::to_owned),
        )
    })
}

/// Сообщение последнего коммита.
pub fn last_message() -> Query<String> {
    let args = GitArgs::new("log").options(&["-1", "-z", "--format=%B"]);

    Query::new(args, |output| {
        let message = output.records().next().map(String::from_utf8_lossy);

        Some(message.unwrap_or_default().trim_end().to_owned())
    })
}

/// Есть ли последний коммит на каком-нибудь сервере.
pub fn is_head_pushed() -> Query<bool> {
    let args = GitArgs::new("for-each-ref").options(&["--count=1", "--contains=HEAD"]);

    Query::new(args.option("refs/remotes"), |output| {
        Some(!output.is_empty())
    })
}

/// Сообщения `count` последних коммитов, кроме слияний, новые первыми.
pub fn past_messages(count: usize) -> Query<Vec<String>> {
    let args = GitArgs::new("log").options(&["--no-merges", "-z", "--format=%B"]);

    Query::new(args.word(format!("-n{count}")), |output| {
        let messages = output.records().map(String::from_utf8_lossy);

        Some(messages.map(|message| message.trim().to_owned()).collect())
    })
}

/// Знак, с которого в сообщениях начинаются служебные строки; `None` - выбирает сам git.
pub fn comment_mark() -> Query<Option<String>> {
    // Две настройки об одном: действует последняя названная.
    let pattern = "^core\\.comment(char|string)$";
    let args = GitArgs::new("config").options(&["-z", "--get-regexp", pattern]);

    Query::new(args, |output| {
        let last = output.records().last().map(String::from_utf8_lossy);
        let mark = last.and_then(|last| Some(last.split_once('\n')?.1.to_owned()));

        Some(mark.filter(|mark| !mark.is_empty() && mark != "auto"))
    })
}

/// Точки, новые первыми.
pub fn saved_points() -> Query<Vec<SavedPoint>> {
    let options = ["--sort=-refname", points::FORMAT, points::POINT_REFERENCES];
    let args = GitArgs::new("for-each-ref").options(&options);

    Query::new(args, |output| Some(points::points(output)))
}

/// Каталог git рабочей копии.
pub fn git_dir() -> Query<PathBuf> {
    path_of("--git-dir")
}

/// Общий каталог git: у всех рабочих копий репозитория он один.
pub fn common_dir() -> Query<PathBuf> {
    path_of("--git-common-dir")
}

fn path_of(option: &'static str) -> Query<PathBuf> {
    let args = GitArgs::new("rev-parse").options(&["--path-format=absolute", option]);

    Query::new(args, GitOutput::path)
}

/// Файл `name` каталога git.
pub(super) fn git_file(name: &'static str) -> Query<PathBuf> {
    let options = ["--path-format=absolute", "--git-path", name];

    Query::new(GitArgs::new("rev-parse").options(&options), GitOutput::path)
}

/// Имена ссылок, подходящих под `pattern`; какой частью имени, говорит `format`.
pub(super) fn references(format: &'static str, pattern: &str) -> Query<Vec<String>> {
    let args = GitArgs::new("for-each-ref").option(format).word(pattern);

    Query::new(args, |output| {
        Some(output.references().map(str::to_owned).collect())
    })
}

/// Корень рабочей копии, в которой лежит каталог вопроса.
pub fn toplevel() -> Query<PathBuf> {
    let args = GitArgs::new("rev-parse").option("--show-toplevel");

    Query::new(args, GitOutput::path)
}

/// Путь от корня рабочей копии к каталогу вопроса; у самого корня он пуст.
pub fn prefix() -> Query<PathBuf> {
    let args = GitArgs::new("rev-parse").option("--show-prefix");

    Query::new(args, |output| Some(output.path().unwrap_or_default()))
}

/// Состояния файлов рабочей копии. Индекс вопрос не блокирует: иначе git писал бы в `.git` и будил
/// слежку за ним.
fn status_args() -> GitArgs {
    let options = ["--porcelain=v2", "-z", "--ignored=matching"];

    GitArgs::new("status")
        .common_option("--no-optional-locks")
        .options(&options)
}

pub fn status() -> Query<Vec<StatusEntry>> {
    Query::new(status_args(), |output| Some(status::entries(output)))
}

/// Коммит, на котором стоит рабочая копия, и состояния её файлов.
pub fn status_with_commit() -> Query<(Option<String>, Vec<StatusEntry>)> {
    Query::new(status_args().option("--branch"), |output| {
        Some((submodules::current_commit(output), status::entries(output)))
    })
}

/// Подмодули, записанные в индексе, и их коммиты. Путь из `.gitmodules` бывает прежним или ведёт за
/// корень, а в индексе он настоящий.
pub fn recorded_submodules() -> Query<Vec<(RepoPath, String)>> {
    let args = GitArgs::new("ls-files").options(&["-s", "-z"]);

    Query::new(args, |output| Some(submodules::recorded_commits(output)))
}

/// Что записано о подмодулях в `.gitmodules`.
pub fn submodule_settings() -> Query<SubmoduleSettings> {
    let args = GitArgs::new("config").options(&[
        "-z",
        "--file",
        submodules::FILE_NAME,
        "--get-regexp",
        r"^submodule\..*\.(path|url)$",
    ]);

    Query::new(args, |output| Some(SubmoduleSettings::parse(output)))
}

/// Сколько строк изменено в файлах: в индексе против последнего коммита (`is_staged`) или в рабочей
/// копии против индекса.
pub fn index_totals(is_staged: bool) -> Query<BTreeMap<RepoPath, LineTotals>> {
    let args = GitArgs::new("diff").options(&["--numstat", "-z"]);
    let args = match is_staged {
        true => args.option("--cached"),
        false => args,
    };

    Query::new(args, |output| Some(status::line_totals(output)))
}

/// Файлы с конфликтами.
pub fn conflicts() -> Query<Vec<RepoPath>> {
    let args = GitArgs::new("diff").options(&["--name-only", "--diff-filter=U", "-z"]);

    Query::new(args, |output| {
        Some(output.records().filter_map(RepoPath::from_git).collect())
    })
}

/// Новые файлы, которых git не игнорирует, по одному.
pub fn untracked() -> Query<Vec<RepoPath>> {
    let args = GitArgs::new("ls-files").options(&["--others", "--exclude-standard", "-z"]);

    Query::new(args, |output| {
        Some(output.records().filter_map(RepoPath::from_git).collect())
    })
}

/// Какие файлы каталога перечислить. Пути в ответах - от каталога вопроса, а не от корня: их сразу
/// ищут на диске.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListedFiles {
    /// Отслеживаемые и новые; с конфликтом - по разу на каждую сторону.
    Own,
    /// То же, но файл с конфликтом назван один раз.
    OwnOnce,
    /// Новые.
    New,
    /// Новые вместе с игнорируемыми.
    Untracked,
    /// Игнорируемые. Вложенный репозиторий назван одной строкой со слэшем в конце.
    Ignored,
    /// Изменённые с последнего коммита.
    Changed,
}

/// Файлы `listed` каталога вопроса по порядку git; к пути каждого приставлен каталог `base`.
pub fn files(listed: ListedFiles, base: &Path) -> Query<Vec<PathBuf>> {
    let options: &[&str] = match listed {
        ListedFiles::Own => &["-c", "-o", "--exclude-standard", "-z"],
        ListedFiles::OwnOnce => &["-c", "-o", "--deduplicate", "--exclude-standard", "-z"],
        ListedFiles::New => &["-o", "--exclude-standard", "-z"],
        ListedFiles::Untracked => &["-o", "-z"],
        ListedFiles::Ignored => &["-o", "-i", "--exclude-standard", "-z"],
        ListedFiles::Changed => &["--relative", "--name-only", "-z", "HEAD"],
    };
    let args = match listed {
        ListedFiles::Changed => GitArgs::new("diff").options(options).without_paths(),
        _ => GitArgs::new("ls-files").options(options),
    };
    let base = base.to_owned();

    Query::new(args, move |output| {
        let paths = output.records().filter_map(platform::os_str);

        Some(paths.map(|path| base.join(path)).collect())
    })
}

/// Содержимое файла `path` каталога вопроса в последнем коммите.
pub fn committed_text(path: &RepoPath) -> Query<Vec<u8>> {
    // `./` - путь от каталога вопроса, а не от корня репозитория.
    let args = GitArgs::new("show").word_with_path("HEAD:./", path);

    Query::new(args, |output| Some(output.bytes().to_vec()))
}

/// Игнорирует ли git файл `path` каталога вопроса: если нет, он отказывает.
pub fn is_ignored(path: &RepoPath) -> Query<()> {
    let args = GitArgs::new("check-ignore").option("-q").file(path);

    Query::new(args, |_| Some(()))
}

/// Слова отслеживаемых файлов, которые начинаются с `start`: в строке путь файла, нулевой байт и
/// слово. Вывод велик, и читают его по мере поступления.
pub fn words_args(start: &str) -> GitArgs {
    // Настройки `grep.*` пользователя добавили бы в строку номер, столбец или цвета и
    // назвали бы файл от корня репозитория, а не от каталога вопроса.
    let options = [
        "--no-line-number",
        "--no-column",
        "--no-color",
        "--no-full-name",
        "-H",
        "-z",
        "-o",
        "-I",
        "-i",
        "-E",
        "-e",
    ];
    let args = GitArgs::new("grep").options(&options);

    args.word(format!("\\b{start}[[:alnum:]_]*"))
}

/// Пустое дерево репозитория, в котором лежит коммит `commit`: с ним сравнивается первый коммит.
/// Вид хеша у репозитория один, и узнаётся он по длине.
pub fn empty_tree(commit: &str) -> &'static str {
    const SHA256_LEN: usize = 64;
    match commit.len() {
        SHA256_LEN => "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321",
        _ => "4b825dc642cb6eb9a060e54bf8d69288fbee4904",
    }
}

/// Чем отличаются файлы двух ревизий: у переименованного файла прежний путь удалён, а новый добавлен.
pub fn changes_between(old: &str, new: &str) -> Query<Vec<FileChange>> {
    let args = between("--name-status", (old, new));

    Query::new(args, |output| Some(status::file_changes(output.records())))
}

/// Сколько строк изменено в файлах, которые отличаются в двух ревизиях.
pub fn totals_between(old: &str, new: &str) -> Query<BTreeMap<RepoPath, LineTotals>> {
    let args = between("--numstat", (old, new));

    Query::new(args, |output| Some(status::line_totals(output)))
}

fn between(format: &'static str, (old, new): (&str, &str)) -> GitArgs {
    let args = GitArgs::new("diff").options(&["--no-renames", "-z", format]);

    args.revisions(&[old, new]).without_paths()
}

/// Коммиты, менявшие файл `path`, новые первыми. Переименования история проходит насквозь.
pub fn file_history(path: &RepoPath) -> Query<Vec<FileCommit>> {
    let asked_path = path.clone();

    Query::new(history::file_args(path), move |output| {
        Some(history::file_commits(output, &asked_path))
    })
}

/// Коммиты, менявшие строки `lines` (с нуля) файла `path` в коммите `commit`.
pub fn line_history(commit: &str, path: &RepoPath, lines: &Range<usize>) -> Query<Vec<FileCommit>> {
    Query::new(history::lines_args(commit, path, lines), |output| {
        Some(history::line_commits(output))
    })
}

/// Коммиты после `base`, старые первыми, и сколько строк добавил и удалил каждый.
pub fn commits_after(base: &str) -> Query<Vec<(FileCommit, LineTotals)>> {
    Query::new(history::commits_after_args(base), |output| {
        Some(history::commits_with_totals(output))
    })
}

/// Коммиты запроса на слияние с головой `head` и предком `base`, которых не было при прежней голове
/// `old_head`: новые первыми.
pub fn new_commits(head: &str, base: &str, old_head: &str) -> Query<Vec<FileCommit>> {
    Query::new(history::new_commits_args(head, base, old_head), |output| {
        Some(history::commits(output))
    })
}

/// Сколько коммитов есть только в HEAD и только в `revision`.
pub fn distance(revision: &str) -> Query<(usize, usize)> {
    let args = GitArgs::new("rev-list").options(&["--left-right", "--count"]);
    let args = args.revisions(&[&format!("HEAD...{revision}")]);

    Query::new(args.without_paths(), |output| {
        let (own, other) = output.line()?.split_once('\t')?;

        Some((own.parse().ok()?, other.parse().ok()?))
    })
}

/// Сколько коммитов в `range`.
pub fn commit_count(range: &str) -> Query<usize> {
    let args = count_args().revisions(&[range]).without_paths();

    Query::new(args, count)
}

/// Сколько коммитов HEAD нет ни в одной ветке удалённого `remote`.
pub fn unsent_count(remote: &str) -> Query<usize> {
    Query::new(history::unsent(count_args(), remote), count)
}

/// Сколько коммитов своей ветки `name` нет ни в одной другой, своей или с сервера.
pub fn unique_count(name: &str) -> Query<usize> {
    let args = count_args().word(format!("refs/heads/{name}"));
    let args = args.option("--not").word(format!("--exclude={name}"));

    Query::new(args.options(&["--branches", "--remotes"]), count)
}

fn count_args() -> GitArgs {
    GitArgs::new("rev-list").option("--count")
}

fn count(output: &GitOutput) -> Option<usize> {
    output.line()?.parse().ok()
}

/// Последние коммиты из `range`, не больше `count`: новые первыми.
pub fn last_commits(range: &str, count: usize) -> Query<Vec<Commit>> {
    listed_commits(history::last_commits_args(range, count))
}

/// Последние коммиты HEAD, которых нет ни в одной ветке удалённого `remote`, не больше `count`.
pub fn unsent_commits(remote: &str, count: usize) -> Query<Vec<Commit>> {
    listed_commits(history::unsent_commits_args(remote, count))
}

fn listed_commits(args: GitArgs) -> Query<Vec<Commit>> {
    Query::new(args, |output| {
        let commits = history::commits(output).into_iter();

        Some(commits.map(|commit| commit.commit).collect())
    })
}

/// Коммиты, на которых ссылка `reference` стояла последние `count` раз. Без журнала ссылки git их не
/// знает.
pub fn former_commits(reference: &str, count: usize) -> Query<Vec<String>> {
    let args = GitArgs::new("log").options(&["-g", "-z", "--format=%H"]);
    let args = args.word(format!("-n{count}")).revisions(&[reference]);

    Query::new(args.without_paths(), |output| {
        let commits = output.records().map(String::from_utf8_lossy);

        Some(commits.map(|commit| commit.into_owned()).collect())
    })
}

/// Чем отличается дерево `new` от `old`.
pub fn tree_changes(old: &str, new: &str) -> Query<TreeChanges> {
    let options = ["-r", "-z", "--raw", "--no-renames", "--no-abbrev"];
    let args = GitArgs::new("diff-tree").options(&options);

    Query::new(args.revisions(&[old, new]), |output| {
        Some(unfinished_update::tree_changes(output))
    })
}

/// Записи `git stash`, новые первыми: имя и заголовок.
pub fn stashes() -> Query<Vec<(String, String)>> {
    let args = GitArgs::new("stash").options(&["list", "-z", "--format=%gd%x00%gs"]);

    Query::new(args, |output| {
        let fields: Vec<&[u8]> = output.records().collect();
        let word = |field: &[u8]| String::from_utf8_lossy(field).into_owned();
        let stashes = fields.as_chunks().0.iter();

        Some(
            stashes
                .map(|[name, title]| (word(name), word(title)))
                .collect(),
        )
    })
}

/// Родители коммита `revision` по порядку.
pub fn parents(revision: &str) -> Query<Vec<String>> {
    let args = GitArgs::new("rev-list").options(&["--no-walk", "--parents"]);

    Query::new(args.revisions(&[revision]), |output| {
        // Первым git печатает сам коммит.
        let hashes = output.line()?.split(' ').skip(1);

        Some(hashes.map(str::to_owned).collect())
    })
}

/// Новые файлы рабочей копии, которых git не игнорирует; `None` - в ней есть и другие правки.
pub(super) fn untracked_only() -> Query<Option<Vec<RepoPath>>> {
    let args = GitArgs::new("status").options(&["--porcelain", "-z", "--untracked-files=all"]);

    Query::new(args, |output| {
        let untracked = |record: &[u8]| RepoPath::from_git(record.strip_prefix(b"?? ")?);

        Some(output.records().map(untracked).collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        infra::process::LOCAL_TIMEOUT,
        vcs::{
            git,
            test_repository::{self, OddRepository, odd_paths},
        },
    };

    #[test]
    fn every_name_comes_from_git_as_it_is() {
        let repository = OddRepository::new("odd-names");
        let args = GitArgs::new("ls-files").option("-z");
        let query = Query::new(args, |output| {
            output.records().map(RepoPath::from_git).collect()
        });
        let paths: Vec<RepoPath> = git::answer(&repository.root, &query, LOCAL_TIMEOUT).unwrap();
        assert_eq!(paths, odd_paths());
    }

    /// Корень репозитория сам бывает с переводом строки в конце имени.
    #[test]
    fn paths_of_the_repository_are_whole() {
        let root = crate::infra::util::TempDir::new("odd-root");
        let toplevel = root.join("a\nb\n");
        std::fs::create_dir(&toplevel).unwrap();
        crate::vcs::test_repository::git(&toplevel, &["init", "-q"]);
        let answer = |query| git::answer(&toplevel, &query, LOCAL_TIMEOUT);
        let toplevel = std::fs::canonicalize(&toplevel).unwrap();
        assert_eq!(answer(super::toplevel()).as_ref(), Ok(&toplevel));
        assert_eq!(answer(git_dir()), Ok(toplevel.join(".git")));
        assert_eq!(answer(common_dir()), Ok(toplevel.join(".git")));
        assert_eq!(answer(prefix()), Ok(PathBuf::new()));
    }

    #[test]
    fn first_commit_is_compared_with_the_empty_tree_of_its_repository() {
        for format in ["sha1", "sha256"] {
            let root = crate::infra::util::TempDir::new("empty-tree");
            let git = |arguments: &[&str]| test_repository::git_line(&root, arguments);
            git(&["init", "-q", &format!("--object-format={format}")]);
            std::fs::write(root.join("a"), "a").unwrap();
            git(&["add", "-A"]);
            git(&["commit", "-qm", "a"]);
            let commit = git(&["rev-parse", "HEAD"]);
            let query = changes_between(empty_tree(&commit), &commit);
            let changes = git::answer(&root, &query, LOCAL_TIMEOUT).unwrap();
            assert_eq!(changes.len(), 1, "{format}");
        }
    }

    #[test]
    fn answer_that_is_not_understood_is_a_failure() {
        let query = remote_url("origin");
        let failure = query.parse(&b"\xff\n".to_vec().into()).unwrap_err();
        assert!(failure.to_string().contains("git remote"));
        assert_eq!(query.parse(&b"/s\n".to_vec().into()), Ok("/s".into()));
    }

    #[test]
    fn branch_not_in_utf8_is_known_but_not_named() {
        let branch = |output: &[u8]| current_branch().parse(&output.to_vec().into()).unwrap();
        assert_eq!(branch(b"main\n").name(), Some("main".into()));
        let odd_branch = branch(b"x\xff\n");
        assert_eq!(odd_branch, CurrentBranch::NotUtf8(shown_name(b"x\xff")));
        assert_eq!(odd_branch.name(), None);
    }
}
