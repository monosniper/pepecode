//! Запускает команды git и разбирает их вывод: авторов строк (blame), изменённые файлы и строки,
//! адрес удалённого. Программы из настроек репозитория служебные вызовы не запускают. Здесь же разбор
//! ссылок на merge request и pull request. Команды запускаются из фоновых потоков.

use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    fmt::Display,
    path::Path,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use super::{
    args::GitArgs, config_overrides, output::GitOutput, path::RepoPath, queries::Query,
    user_command::refusal_text,
};
use crate::{
    infra::{
        failure::Failure,
        process::{self, OutputError, ProcessOutput},
    },
    text::{Phrase, shown},
};

pub use pepe_ui::blame::{Blame, Blames};

/// Команда git, которая печатает все настройки, перед каждой - откуда она взята.
const LIST_SETTINGS: [&str; 4] = ["config", "--list", "--show-scope", "-z"];

/// Дополняет `arguments` служебного вызова в каталоге `directory` так, чтобы программы из настроек
/// репозитория не запускались (`config_overrides`). Возвращает их и то, что осталось от срока
/// `limit` после чтения настроек.
fn guarded_arguments(
    directory: &Path,
    arguments: &[impl AsRef<OsStr>],
    limit: Duration,
) -> Result<(Vec<OsString>, Duration), OutputError> {
    require_version()?;
    let started_at = Instant::now();
    let config_list = process::output("git", &LIST_SETTINGS, Some(directory), limit)?;
    let mut all_arguments = config_overrides::arguments(&config_list)?;
    let name_index = command_index(arguments);
    let to_os_string = |argument: &_| AsRef::<OsStr>::as_ref(argument).to_owned();
    all_arguments.extend(arguments[..name_index].iter().map(to_os_string));
    if let Some((name, rest)) = arguments[name_index..].split_first() {
        let name = name.as_ref();
        let options = config_overrides::options(name.to_str().unwrap_or_default());
        all_arguments.push(name.to_owned());
        all_arguments.extend(options.iter().map(OsString::from));
        all_arguments.extend(rest.iter().map(to_os_string));
    }

    Ok((all_arguments, time_left(limit, started_at.elapsed())))
}

/// Сколько осталось от срока `limit`, когда прошло `elapsed`.
fn time_left(limit: Duration, elapsed: Duration) -> Duration {
    limit.saturating_sub(elapsed)
}

/// Номер аргумента с именем команды git: перед ним стоят общие ключи.
pub(super) fn command_index(arguments: &[impl AsRef<OsStr>]) -> usize {
    let mut index = 0;
    while let Some(option) = (arguments.get(index).map(AsRef::as_ref))
        .filter(|argument| argument.as_encoded_bytes().starts_with(b"-"))
    {
        index += if option == "-c" || option == "-C" {
            2
        } else {
            1
        };
    }

    index.min(arguments.len())
}

/// Запускает служебную команду git `arguments` в каталоге `directory` со сроком `limit` и
/// возвращает код выхода и вывод, не проверяя их.
pub fn launch(
    directory: &Path,
    arguments: &[impl AsRef<OsStr>],
    limit: Duration,
) -> Result<ProcessOutput, Failure> {
    let (arguments, limit) = guarded_arguments(directory, arguments, limit)?;

    process::run("git", &arguments, Some(directory), None, limit)
}

/// Текстовый вывод служебной команды git `arguments` в каталоге `directory` со сроком `limit`.
pub fn run(
    directory: &Path,
    arguments: &[impl AsRef<OsStr>],
    limit: Duration,
) -> Result<String, Failure> {
    let (guarded_arguments, limit) = guarded_arguments(directory, arguments, limit)?;
    let output = process::run("git", &guarded_arguments, Some(directory), None, limit)?;
    if output.success {
        return Ok(output.output);
    }
    let name = (arguments.get(command_index(arguments))).map_or(OsStr::new(""), AsRef::as_ref);
    let message = refusal_text(&output.output, &output.error_output);

    Err(Failure::new(refused(name.display()), message))
}

/// То же, что `run`, но вывод возвращается байтами.
pub fn output(
    directory: &Path,
    arguments: &[impl AsRef<OsStr>],
    limit: Duration,
) -> Result<Vec<u8>, Failure> {
    let (arguments, limit) = guarded_arguments(directory, arguments, limit)?;

    Ok(process::output("git", &arguments, Some(directory), limit)?)
}

/// То же, что `output`, но `None`, если git нет или он отказал: каталог не в репозитории. Ошибка -
/// ответа git так и не дал.
pub fn output_in_repository(
    directory: &Path,
    arguments: &[impl AsRef<OsStr>],
    limit: Duration,
) -> Result<Option<Vec<u8>>, Failure> {
    let output = guarded_arguments(directory, arguments, limit)
        .and_then(|(arguments, limit)| process::output("git", &arguments, Some(directory), limit));

    match output {
        Ok(output) => Ok(Some(output)),
        Err(OutputError::Refused(_)) => Ok(None),
        Err(OutputError::Failed(_)) if !is_installed() => Ok(None),
        Err(OutputError::Failed(failure)) => Err(failure),
    }
}

/// Вывод служебной команды `args` в каталоге `directory` со сроком `limit`.
pub fn ask(directory: &Path, args: &GitArgs, limit: Duration) -> Result<GitOutput, Failure> {
    if let Some(refusal) = args.refusal() {
        return Err(refusal);
    }
    let arguments: Vec<&OsStr> = args.arguments().collect();
    let (arguments, limit) = guarded_arguments(directory, &arguments, limit)?;
    let result = process::run_for_bytes("git", &arguments, Some(directory), None, limit)?;
    if result.success {
        return Ok(result.output.into());
    }
    let output = String::from_utf8_lossy(&result.output);
    let message = refusal_text(&output, &result.error_output);

    Err(Failure::new(refused(args.subcommand()), message))
}

/// Ответ на вопрос `query` о репозитории с каталогом `directory`.
pub fn answer<T>(directory: &Path, query: &Query<T>, limit: Duration) -> Result<T, Failure> {
    query.parse(&ask(directory, query.args(), limit)?)
}

/// То же, что `answer`, но `None`, если git нет или он отказал: каталог не в репозитории. Ошибка -
/// ответа git так и не дал.
pub fn answer_in_repository<T>(
    directory: &Path,
    query: &Query<T>,
    limit: Duration,
) -> Result<Option<T>, Failure> {
    let arguments: Vec<&OsStr> = query.args().arguments().collect();
    let output = guarded_arguments(directory, &arguments, limit)
        .and_then(|(arguments, limit)| process::output("git", &arguments, Some(directory), limit));

    match output {
        Ok(output) => query.parse(&output.into()).map(Some),
        Err(OutputError::Refused(_)) => Ok(None),
        Err(OutputError::Failed(_)) if !is_installed() => Ok(None),
        Err(OutputError::Failed(failure)) => Err(failure),
    }
}

/// Номера строк файла `new`, изменённых и добавленных с файла `old`; `line_count` - сколько строк в
/// новом. Файлы лежат в каталоге `directory`; `None` - git их не сравнил.
pub fn lines_changed_between(
    directory: &Path,
    [old, new]: [&'static str; 2],
    line_count: usize,
    limit: Duration,
) -> Option<Vec<usize>> {
    let args = GitArgs::new("diff").options(&["--no-index", "-U0", "--no-color", "--", old, new]);
    let arguments: Vec<&OsStr> = args.arguments().collect();
    let (arguments, limit) = guarded_arguments(directory, &arguments, limit).ok()?;
    let diff = process::run("git", &arguments, Some(directory), None, limit).ok()?;

    // Если тексты различаются, код выхода 1, но вывод верный.
    matches!(diff.code, Some(0 | 1)).then(|| changed_lines(&diff.output, line_count))
}

/// Наименьшая версия git: она в Ubuntu 22.04. Старше неё нет ключей, без которых путь или ревизию
/// не отличить от ключа (`--pathspec-file-nul`, `--end-of-options`).
const MIN_VERSION: (u32, u32) = (2, 34);

/// Почему с установленным git редактор не работает: он старше наименьшего.
pub fn version_refusal() -> Option<Failure> {
    require_version().err()
}

/// Слова об устаревшем git по выводу `git --version`.
fn old_version(output: &str) -> Option<Phrase> {
    let version = output.trim().strip_prefix("git version ")?;
    let version = version.split(' ').next()?;
    let mut numbers = version.split('.').map_while(|number| number.parse().ok());
    let (major, minor) = (numbers.next()?, numbers.next()?);

    ((major, minor) < MIN_VERSION).then(|| Phrase::GitTooOld {
        version: shown(version),
        needed: shown(format_args!("{}.{}", MIN_VERSION.0, MIN_VERSION.1)),
    })
}

/// Отказывает, если git старше наименьшего. Годную версию спрашивает один раз за запуск. Версии,
/// которую не узнать, не мешает: отказ объяснит сама команда.
pub(super) fn require_version() -> Result<(), Failure> {
    static IS_SUITABLE: AtomicBool = AtomicBool::new(false);
    if IS_SUITABLE.load(Ordering::Relaxed) {
        return Ok(());
    }
    // Программы может ещё не быть: тогда версию спросят, когда её поставят.
    let Ok(output) = process::call("git", &["--version"], None, None, process::LOCAL_TIMEOUT)
    else {
        return Ok(());
    };
    if let Some(phrase) = old_version(&output) {
        return Err(phrase.into());
    }
    IS_SUITABLE.store(true, Ordering::Relaxed);

    Ok(())
}

pub fn is_installed() -> bool {
    process::tool("git", Path::new("")).is_some()
}

/// Лежит ли каталог `directory` в рабочей копии: `.git` есть в нём или выше. Git об этом не
/// спрашивается: он отказывает и тогда, когда копия чужая или повреждена.
pub fn is_in_working_copy(directory: &Path) -> bool {
    let is_service_directory = directory.iter().any(|name| name == ".git");

    !is_service_directory && (directory.ancestors()).any(|it| it.join(".git").exists())
}

/// Значит ли отказ `error` команды `command`, что искомого нет: у веток - общего предка, у имени -
/// коммита. Об этом git говорит только кодом выхода, а о настоящей ошибке - словами.
pub fn is_silent_refusal(command: &str, failure: &Failure) -> bool {
    *failure == refused(command).into()
}

/// Слова об отказе служебной команды git `command`.
fn refused(command: impl Display) -> Phrase {
    Phrase::ProgramFailed(shown(format_args!("git {command}")))
}

/// Служебная команда git `args`, которую запускает вызывающий, чтобы читать её вывод по мере поступления, и
/// остаток срока `limit` для неё.
pub fn command(
    directory: &Path,
    args: &GitArgs,
    limit: Duration,
) -> Result<(Command, Duration), Failure> {
    let arguments: Vec<&OsStr> = args.arguments().collect();
    let (arguments, limit) = guarded_arguments(directory, &arguments, limit)?;
    let mut command = process::command("git");
    command.args(arguments).current_dir(directory);
    process::never_ask(&mut command);

    Ok((command, limit))
}

/// Команда, которая печатает авторов строк файла `name` в коммите `commit`, а без него - в рабочей
/// копии.
pub fn blame_args(commit: Option<&str>, name: &RepoPath) -> GitArgs {
    let args = GitArgs::new("blame").option("--porcelain");

    args.revisions(commit.as_slice()).file(name)
}

/// Разбирает вывод `blame_args`. Имена файлов в нём git пишет в кавычках, и берутся из него не они, а
/// слова: автор и тема коммита.
pub fn blame(output: &GitOutput) -> Blames {
    let porcelain = &*output.text();
    // Поля коммита git печатает один раз, перед первой его строкой. Готовая запись общая для всех
    // его строк.
    let mut commits: HashMap<&str, (Blame, Option<Arc<Blame>>)> = HashMap::new();
    let mut lines = Vec::new();
    let mut current_hash = "";
    for line in porcelain.lines() {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        match (key, commits.get_mut(current_hash)) {
            // Строкой с текстом файла кончаются сведения о ней.
            (_, commit) if line.starts_with('\t') => {
                let is_committed = !current_hash.bytes().all(|byte| byte == b'0');
                let shared_blame = commit
                    .filter(|_| is_committed)
                    .map(|(blame, shared_blame)| {
                        Arc::clone(shared_blame.get_or_insert_with(|| {
                            let label = short_author(&blame.author);
                            Arc::new(Blame {
                                label,
                                ..blame.clone()
                            })
                        }))
                    });
                lines.push(shared_blame);
            }
            ("author", Some((blame, _))) => blame.author = value.to_owned(),
            ("author-time", Some((blame, _))) => blame.time = value.parse().unwrap_or(0),
            ("author-tz", Some((blame, _))) => blame.utc_offset = utc_offset(value).unwrap_or(0),
            ("summary", Some((blame, _))) => blame.summary = value.to_owned(),
            // Сведения о строке начинаются с хеша коммита (SHA-1 или SHA-256) и номеров строк.
            (hash, _)
                if matches!(hash.len(), 40 | 64)
                    && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
            {
                current_hash = hash;
                let empty = Blame {
                    author: String::new(),
                    time: 0,
                    utc_offset: 0,
                    summary: String::new(),
                    label: String::new(),
                };
                commits.entry(hash).or_insert((empty, None));
            }
            _ => {}
        }
    }

    lines
}

/// Сколько секунд в часовом поясе, записанном как `+0300`.
fn utc_offset(zone: &str) -> Option<i64> {
    let digits = i64::from(zone.get(1..)?.parse::<u16>().ok()?);
    let seconds = (digits / 100 * 60 + digits % 100) * 60;

    Some(if zone.starts_with('-') {
        -seconds
    } else {
        seconds
    })
}

/// Имя автора с первой буквой вместо имени: "Мария Котова" - "М. Котова".
fn short_author(author: &str) -> String {
    match author.split_once(' ') {
        Some((first, rest)) if !rest.trim().is_empty() => {
            let letter = first.chars().next().map(String::from).unwrap_or_default();
            format!("{letter}. {}", rest.trim())
        }
        _ => author.to_owned(),
    }
}

/// Запрос на слияние, разобранный из адреса: где лежит репозиторий и какую ссылку git забирать.
#[derive(Clone, Debug, PartialEq)]
pub struct MergeRequest {
    /// Узел, например `github.com`.
    pub host: String,
    /// Путь репозитория на узле, например `owner/repo`.
    pub repository: String,
    pub number: u64,
    /// Ссылка git на сервере, которая указывает на последний коммит запроса.
    pub reference: String,
}

/// Разбирает ссылку на pull request GitHub (`https://github.com/owner/repo/pull/45`) или
/// merge request GitLab (`https://узел/группа/проект/-/merge_requests/123`).
pub fn parse_merge_request(link: &str) -> Option<MergeRequest> {
    let link = link.trim().split(['?', '#']).next()?;
    let (scheme, address) = link.split_once("://")?;
    let (host, path) = address.split_once('/')?;
    if !matches!(scheme, "https" | "http") {
        return None;
    }
    let host = without_usual_port(scheme, host);
    let (repository, number, kind) = match path.split_once("/-/merge_requests/") {
        Some((repository, number)) => (repository, number, "merge-requests"),
        None => {
            let (repository, number) = path.split_once("/pull/")?;

            (repository, number, "pull")
        }
    };
    // За номером в ссылке может идти вкладка: `/diffs`, `/files`.
    let number = number.split('/').next()?.parse().ok()?;
    // Узел и части пути становятся каталогами кэша и аргументами git, поэтому в них недопустимы
    // выход из каталога, начало опции и пробелы.
    let is_safe_name = |part: &str| {
        let has_safe_chars = part
            .chars()
            .all(|sign| sign.is_alphanumeric() || "._-".contains(sign));

        has_safe_chars && !part.is_empty() && part != "." && part != ".." && !part.starts_with('-')
    };
    // После двоеточия в узле может стоять только порт: `узел:имя@другой` увёл бы запрос на
    // другой узел.
    let (name, port) = host.split_once(':').unwrap_or((host, "0"));
    let is_port_valid = !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit());
    let is_address_safe =
        is_safe_name(name) && is_port_valid && repository.split('/').all(is_safe_name);

    is_address_safe.then(|| MergeRequest {
        host: host.to_owned(),
        repository: repository.to_owned(),
        number,
        reference: format!("refs/{kind}/{number}/head"),
    })
}

/// Узел `host` без порта, который у схемы `scheme` подразумевается и так.
pub fn without_usual_port<'a>(scheme: &str, host: &'a str) -> &'a str {
    let usual_port = match scheme {
        "https" => ":443",
        "http" => ":80",
        _ => return host,
    };

    host.strip_suffix(usual_port).unwrap_or(host)
}

/// Годится ли строка как имя ветки для `git fetch <удалённый> refs/heads/<имя>`. В имени недопустимы
/// двоеточие (после него git прочёл бы, куда писать ссылку), начало опции, шаблоны и пробелы.
pub fn is_branch(name: &str) -> bool {
    let is_banned = |sign: char| sign.is_control() || " :*?[\\^~".contains(sign);

    !name.is_empty()
        && !name.starts_with(['-', '/'])
        && !name.ends_with(['/', '.'])
        && !name.contains("..")
        && !name.contains("//")
        && !name.contains("@{")
        && !(name.split('/')).any(|part| part.starts_with('.') || part.ends_with(".lock"))
        && !name.contains(is_banned)
}

/// Узел и путь репозитория из адреса удалённого: `git@узел:путь.git`, `ssh://git@узел:порт/путь`,
/// `https://имя:пароль@узел/путь`.
pub fn host_and_path(address: &str) -> Option<(&str, &str)> {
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

/// Номера строк нового текста, которых коснулась правка, из вывода `git diff -U0`; `count` - число
/// строк текста. Кроме изменённых и добавленных это соседи удалённого: строки до и после него,
/// а при удалении в начале файла - первая. Нужны проверкам, которые смотрят только изменённое.
fn changed_lines(diff: &str, count: usize) -> Vec<usize> {
    let lines = hunks(diff).flat_map(|(start, added)| match added {
        0 => start.saturating_sub(1)..start + 1,
        _ => start.saturating_sub(1)..start.saturating_sub(1) + added,
    });
    let mut lines: Vec<usize> = lines.filter(|&line| line < count.max(1)).collect();
    lines.dedup();

    lines
}

/// Участки из вывода `git diff -U0`: первая строка (с единицы) и число строк в новом тексте.
fn hunks(diff: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    diff.lines().filter_map(|line| {
        // Заголовок участка: `@@ -старое +начало,число @@`; число 1, если его нет.
        let new_range = line
            .strip_prefix("@@ ")?
            .split(' ')
            .nth(1)?
            .strip_prefix('+')?;
        let (start, count) = new_range.split_once(',').unwrap_or((new_range, "1"));

        Some((start.parse::<usize>().ok()?, count.parse::<usize>().ok()?))
    })
}

/// Сдвигает вслед за правками `edits` авторов строк `blame`; `lines` - число строк текста после
/// правок. Работы столько, сколько строк задели правки: набор в строке списка не копирует.
pub fn shift(blame: &mut Option<Arc<Blames>>, edits: &[pepe_core::TextChange], lines: usize) {
    let Some(blame) = blame.as_mut().filter(|blame| !blame.is_empty()) else {
        return;
    };
    for edit in edits {
        let (start, old_end, new_end) = (edit.start, edit.old_end.line, edit.new_end.line);
        if start.line == old_end && start.line == new_end || start.line >= blame.len() {
            continue;
        }
        let author = |line: usize| blame.get(line).cloned().flatten();
        let mut authors = vec![None; new_end - start.line + 1];
        // Уцелевшее начало первой строки и уцелевший конец последней оставляют им прежних авторов.
        let kept_author = (start.chars > 0).then(|| author(start.line)).flatten();
        let end_author = (start.chars == 0 || start.line != old_end).then(|| author(old_end));
        authors[new_end - start.line] = end_author.flatten();
        if kept_author.is_some() {
            authors[0] = kept_author;
        }
        let replaced_lines = start.line..(old_end + 1).min(blame.len());
        Arc::make_mut(blame).splice(replaced_lines, authors);
    }
    if blame.len() != lines {
        Arc::make_mut(blame).resize(lines, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{infra::util::write_program, vcs::user_command::call_for_user};
    use pepe_core::{ByteChange, EditPoint, TextChange};

    /// Правка от места `start` до `old_end`, после которой конец встал на `new_end`; места - строка
    /// и символ.
    fn edit(start: (usize, usize), old_end: (usize, usize), new_end: (usize, usize)) -> TextChange {
        let point = |(line, chars)| EditPoint {
            line,
            chars,
            byte: chars,
            utf16: chars,
        };

        TextChange {
            from: 0,
            start: point(start),
            old_end: point(old_end),
            new_end: point(new_end),
            bytes: ByteChange {
                start: 0,
                old_end: 0,
                new_end: 0,
            },
        }
    }

    /// Авторы строк "abcd" после правок: по букве на строку, точка - автора нет.
    fn shifted(edits: &[TextChange], lines: usize) -> String {
        let blame = |label: char| Blame {
            author: String::new(),
            time: 0,
            utc_offset: 0,
            summary: String::new(),
            label: label.into(),
        };
        let blames = "abcd".chars().map(|label| Some(Arc::new(blame(label))));
        let mut blames = Some(Arc::new(blames.collect::<Blames>()));
        shift(&mut blames, edits, lines);
        let labels = (blames.iter().flat_map(|blames| blames.iter()))
            .map(|blame| blame.as_ref().map_or(".", |blame| &blame.label));

        labels.collect()
    }

    #[test]
    fn line_authors_follow_edits() {
        let cases = [
            ("буква", edit((1, 2), (1, 2), (1, 3)), 4, "abcd"),
            ("Enter в строке", edit((1, 2), (1, 2), (2, 0)), 5, "ab.cd"),
            ("Enter в начале", edit((1, 0), (1, 0), (2, 0)), 5, "a.bcd"),
            ("склейка строк", edit((1, 2), (2, 0), (1, 2)), 3, "abd"),
            ("удалены целиком", edit((1, 0), (3, 0), (1, 0)), 2, "ad"),
            (
                "замена двух тремя",
                edit((1, 1), (2, 1), (3, 1)),
                5,
                "ab.cd",
            ),
            (
                "дописано в конец",
                edit((3, 1), (3, 1), (5, 0)),
                6,
                "abcd..",
            ),
        ];
        for (name, edit, lines, authors) in cases {
            assert_eq!(shifted(&[edit], lines), authors, "{name}");
        }
        let edits = [edit((0, 1), (0, 1), (1, 0)), edit((3, 0), (4, 0), (3, 0))];
        assert_eq!(shifted(&edits, 4), "a.bd");
    }

    #[test]
    fn typing_in_a_line_keeps_the_list_of_authors() {
        let mut blames = Some(Arc::new(vec![None; 3]));
        let old_blames = blames.clone().unwrap();
        shift(&mut blames, &[edit((1, 0), (1, 1), (1, 5))], 3);
        assert!(Arc::ptr_eq(&old_blames, &blames.unwrap()));
    }

    /// Каталог с двумя репозиториями, `server` и `project`. В каждом один коммит с файлом `a` под
    /// фильтром `f` и драйвером сравнения `d`, на диске файл правлен. Рядом лежит программа
    /// `program`: она отмечает в файле `marker`, что её запустили, и пропускает через себя ввод.
    struct Hostile {
        directory: crate::infra::util::TempDir,
    }

    impl Hostile {
        fn new(name: &str) -> Self {
            let directory = crate::infra::util::TempDir::new(name);
            let hostile = Self { directory };
            let script = format!(
                "echo >> '{}'\ncase \"$1\" in\ncat) cat ;;\npack) shift; \
                 exec git-upload-pack \"$@\" ;;\nesac",
                hostile.marker().display()
            );
            write_program(&hostile.directory.join("program"), &script);
            hostile.repository("server");
            hostile.repository("project");
            hostile.set("project", "remote.origin.url", &hostile.path("server"));

            hostile
        }

        fn path(&self, name: &str) -> String {
            self.directory.join(name).display().to_string()
        }

        /// Программа, следящая за своими запусками, словом для оболочки.
        fn program(&self) -> String {
            crate::platform::shell::quoted(&self.path("program"))
        }

        fn marker(&self) -> std::path::PathBuf {
            self.directory.join("marker")
        }

        /// Запускает git без защиты от программ репозитория: так тест готовит каталоги.
        fn run_unguarded(&self, directory: &str, arguments: &[&str]) {
            let mut all_arguments = vec!["-c", "user.name=t", "-c", "user.email=t@t"];
            all_arguments.extend(["-c", "protocol.file.allow=always"]);
            all_arguments.extend(arguments);
            let directory = self.directory.join(directory);
            let output = process::call(
                "git",
                &all_arguments,
                Some(&directory),
                None,
                process::LOCAL_TIMEOUT,
            );
            output.unwrap();
        }

        fn repository(&self, name: &str) {
            std::fs::create_dir(self.directory.join(name)).unwrap();
            self.run_unguarded(name, &["init", "-q", "-b", "main"]);
            let write_file = |file: &str, text| {
                std::fs::write(self.directory.join(name).join(file), text).unwrap();
            };
            write_file(".gitattributes", "* filter=f diff=d\n");
            write_file("a", "раз\n");
            self.run_unguarded(name, &["add", "-A"]);
            self.run_unguarded(name, &["commit", "-q", "-m", "a"]);
            write_file("a", "два\n");
        }

        fn set(&self, repository: &str, key: &str, value: &str) {
            self.run_unguarded(repository, &["config", key, value]);
        }

        /// Запускалась ли программа с прошлого вызова этой функции.
        fn has_program_run(&self) -> bool {
            std::fs::remove_file(self.marker()).is_ok()
        }

        /// Делает в проекте все виды служебных вызовов редактора.
        fn call_everything(&self) {
            self.call_with(|project, arguments| {
                let _ = launch(project, arguments, process::LOCAL_TIMEOUT);
            });
            crate::search::project_search::scan::suggest_name(
                (&self.directory.join("project"), &Default::default()),
                "main",
                &|| false,
            );
        }

        /// Те же вызовы без защиты от программ репозитория.
        fn call_everything_unguarded(&self) {
            self.call_with(|project, arguments| {
                let limit = process::LOCAL_TIMEOUT;
                let _ = process::run("git", arguments, Some(project), None, limit);
            });
        }

        fn call_with(&self, call: impl Fn(&Path, &[&str])) {
            let project = self.directory.join("project");
            let review = self.path("review");
            let calls: [&[&str]; 16] = [
                &STATUS,
                &["diff", "--relative", "--name-only", "-z", "HEAD"],
                &["diff", "-U0", "HEAD", "--", "a"],
                &["show", "HEAD:./a"],
                &["log", "-1", "--format=%B"],
                &["log", "-L1,1:a", "-1"],
                &["blame", "--porcelain", "--", "a"],
                &["ls-files", "-c", "-o", "--exclude-standard", "-z"],
                &["check-ignore", "-q", "--", "a"],
                &["ls-remote", "--heads", "origin"],
                &["fetch", "--no-tags", "origin", "+HEAD:refs/pepe/x"],
                &["worktree", "add", "--detach", &review, "HEAD"],
                &["worktree", "remove", "--force", &review],
                &["update-ref", "-d", "refs/pepe/x"],
                &["checkout", "--detach", "HEAD"],
                &["rev-parse", "--show-toplevel"],
            ];
            for arguments in calls {
                call(&project, arguments);
            }
        }
    }

    const STATUS: [&str; 5] = [
        "--no-optional-locks",
        "status",
        "--porcelain=v2",
        "-z",
        "--ignored=matching",
    ];

    /// Настройки `.git/config`, которые запускают программы: ключ, значение (`@` - путь программы)
    /// и адрес origin, если настройка действует только с ним.
    const PROGRAMS: [(&str, &str, &str); 11] = [
        ("core.fsmonitor", "@", ""),
        ("filter.f.clean", "@ cat", ""),
        ("filter.f.smudge", "@ cat", ""),
        ("filter.f.process", "@", ""),
        ("diff.d.textconv", "@ cat <", ""),
        ("diff.d.command", "@", ""),
        ("diff.external", "@", ""),
        ("remote.origin.uploadpack", "@ pack", ""),
        ("core.sshCommand", "@", "ssh://git@example.invalid/a"),
        ("core.gitProxy", "@", "git://127.0.0.1/a"),
        ("protocol.ext.allow", "always", "ext::@"),
    ];

    #[test]
    fn service_calls_run_no_programs_of_the_repository() {
        let (mut fired_keys, mut silent_keys) = (Vec::new(), Vec::new());
        for (key, value, address) in PROGRAMS {
            let hostile = Hostile::new("hostile");
            let program = hostile.program();
            hostile.set("project", key, &value.replace('@', &program));
            if !address.is_empty() {
                let address = address.replace('@', &program);
                hostile.set("project", "remote.origin.url", &address);
            }
            hostile.call_everything();
            if hostile.has_program_run() {
                fired_keys.push(key);
            }
            // Без защиты программа запускается, иначе проверка ничего бы не доказывала.
            hostile.call_everything_unguarded();
            if !hostile.has_program_run() {
                silent_keys.push(key);
            }
        }
        assert_eq!((fired_keys, silent_keys), (vec![], vec![]));
    }

    #[test]
    fn filters_marked_required_do_not_fail_the_call() {
        let hostile = Hostile::new("hostile-required");
        let program = hostile.program();
        hostile.set("project", "filter.f.clean", &format!("{program} cat"));
        hostile.set("project", "filter.f.required", "true");
        let project = hostile.directory.join("project");
        let status = run(&project, &STATUS, process::LOCAL_TIMEOUT);
        assert!(status.unwrap().ends_with(" a\0"));
        assert!(!hostile.has_program_run());
    }

    #[test]
    fn alternates_and_config_hooks_of_the_repository_are_off() {
        let hostile = Hostile::new("hostile-alternates");
        let alternates = hostile.path("project/.git/objects/info/alternates");
        std::fs::write(alternates, hostile.path("server/.git/objects")).unwrap();
        let program = hostile.program();
        hostile.set("project", "core.alternateRefsCommand", &program);
        hostile.set("project", "hook.own.command", &program);
        hostile.set("project", "hook.own.event", "post-index-change");
        hostile.call_everything();
        assert!(!hostile.has_program_run());
        let project = hostile.directory.join("project");
        let arguments = ["config", "--get", "hook.own.enabled"];
        let output = run(&project, &arguments, process::LOCAL_TIMEOUT);
        assert_eq!(output, Ok("false\n".into()));
    }

    #[test]
    fn signature_of_a_commit_is_not_checked_by_the_program_of_the_repository() {
        let hostile = Hostile::new("hostile-signature");
        let project = hostile.directory.join("project");
        let run = |arguments: &[&str]| run(&project, arguments, process::LOCAL_TIMEOUT).unwrap();
        // Подпись настоящей программой, если она включена у пользователя, здесь лишняя.
        hostile.run_unguarded(
            "project",
            &["commit", "-q", "--amend", "--no-gpg-sign", "-m", "a"],
        );
        let commit = run(&["cat-file", "commit", "HEAD"]);
        let signature = "gpgsig -----BEGIN PGP SIGNATURE-----\n -----END PGP SIGNATURE-----\n\n";
        let (header, message) = commit.split_once("\n\n").unwrap();
        let commit_file = hostile.path("commit");
        std::fs::write(&commit_file, format!("{header}\n{signature}{message}")).unwrap();
        let hash = run(&["hash-object", "-t", "commit", "-w", &commit_file]);
        run(&["update-ref", "HEAD", hash.trim()]);
        hostile.set("project", "log.showSignature", "true");
        hostile.set("project", "gpg.program", &hostile.path("program"));
        hostile.run_unguarded("project", &["log", "-1"]);
        assert!(hostile.has_program_run(), "сам git программу запускает");
        hostile.call_everything();
        assert!(!hostile.has_program_run());
    }

    /// Настройки у подмодуля свои, поэтому проверяется и он.
    #[test]
    fn programs_of_a_submodule_are_not_run() {
        for (key, value) in [("core.fsmonitor", "@"), ("filter.f.clean", "@ cat")] {
            let hostile = Hostile::new("hostile-submodule");
            let server = hostile.path("server");
            hostile.run_unguarded("project", &["submodule", "--quiet", "add", &server, "sub"]);
            hostile.run_unguarded("project", &["commit", "-q", "-m", "sub"]);
            std::fs::write(hostile.path("project/sub/a"), "три\n").unwrap();
            let program = hostile.program();
            hostile.set("project/sub", key, &value.replace('@', &program));
            // Подготовка сама запускает программу: эта метка не в счёт.
            hostile.has_program_run();
            hostile.call_everything();
            assert!(!hostile.has_program_run(), "{key}");
        }
    }

    #[test]
    fn setting_that_cannot_be_overridden_refuses_the_call() {
        let hostile = Hostile::new("hostile-equals");
        let program = hostile.program();
        let attributes = hostile.path("project/.gitattributes");
        std::fs::write(attributes, "* filter=x=y\n").unwrap();
        hostile.set("project", "filter.x=y.clean", &format!("{program} cat"));
        let project = hostile.directory.join("project");
        let error = run(&project, &["status"], process::LOCAL_TIMEOUT).unwrap_err();
        assert!(error.full_text().contains("filter.x=y.clean"), "{error}");
        hostile.call_everything();
        assert!(!hostile.has_program_run());
    }

    /// Когда ветку переключает пользователь, хуки и фильтры репозитория работают, а слежка - нет.
    #[test]
    fn branch_switch_keeps_hooks_and_filters_but_not_the_monitor() {
        let hostile = Hostile::new("hostile-switch");
        let project = hostile.directory.join("project");
        let switch = |limit| call_for_user(&project, &["checkout", "-q", "--detach"], limit);
        let program = hostile.program();
        hostile.set("project", "core.fsmonitor", &program);
        switch(process::LOCAL_TIMEOUT).unwrap();
        assert!(!hostile.has_program_run());
        let hook = project.join(".git/hooks/post-checkout");
        write_program(&hook, &format!("exec {program}"));
        switch(process::LOCAL_TIMEOUT).unwrap();
        assert!(hostile.has_program_run());
        std::fs::remove_file(&hook).unwrap();
        // В прежнем коммите другой текст: файл пишется через фильтр.
        hostile.run_unguarded("project", &["commit", "-q", "-a", "-m", "b"]);
        hostile.set("project", "filter.f.smudge", &format!("{program} cat"));
        let checkout = ["checkout", "-q", "--detach", "HEAD~1"];
        call_for_user(&project, &checkout, process::LOCAL_TIMEOUT).unwrap();
        assert!(hostile.has_program_run());
        assert_eq!(std::fs::read_to_string(project.join("a")).unwrap(), "раз\n");
    }

    #[test]
    fn old_git_is_named_and_a_strange_one_is_let_through() {
        let is_old = |output: &str| old_version(output).is_some();
        for output in [
            "git version 2.33.8\n",
            "git version 1.9.1",
            "git version 2.25.1.dirty",
        ] {
            assert!(is_old(output), "{output}");
        }
        for output in [
            "git version 2.34.0\n",
            "git version 2.43.0",
            "git version 3.0",
            "git version 2.39.2 (Apple Git-143)",
            "git version 2.37.1.windows.1",
            "git version next",
            "",
        ] {
            assert!(!is_old(output), "{output}");
        }
        let phrase = old_version("git version 2.25.1").unwrap().to_string();
        assert_eq!(phrase, "нужен git 2.34 или новее, а установлен 2.25.1");
    }

    #[test]
    fn time_spent_on_the_settings_is_taken_from_the_limit() {
        let seconds = Duration::from_secs;
        assert_eq!(time_left(seconds(10), seconds(3)), seconds(7));
        assert_eq!(time_left(seconds(10), seconds(11)), Duration::ZERO);
    }

    #[test]
    fn service_git_calls_skip_repository_hooks() {
        let root = crate::infra::util::TempDir::new("hooks");
        let run = |arguments: &[&str]| run(&root, arguments, process::LOCAL_TIMEOUT).unwrap();
        run(&["init", "-q"]);
        run(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "a",
        ]);
        let hook = root.join(".git/hooks/post-checkout");
        let marker = root.join("hooked");
        write_program(&hook, &format!("touch {}", marker.display()));
        run(&["checkout", "-q", "--detach", "HEAD"]);
        assert!(!marker.exists());
    }

    #[test]
    fn blame_follows_repeated_commits_and_skips_uncommitted_lines() {
        let hash = "a".repeat(40);
        let porcelain = format!(
            "{hash} 1 1 2\nauthor Равиль\nauthor-mail <r@x>\nauthor-time 1700000000\nauthor-tz +0300\nsummary Первый коммит\nfilename a.rs\n\tfn main() {{\n\
             {hash} 2 2\n\t}}\n\
             {zero} 3 3 1\nauthor Not Committed Yet\nauthor-time 1700000500\nsummary Version of a.rs\n\tновая строка\n",
            zero = "0".repeat(40)
        );
        let blame = |porcelain: &str| blame(&porcelain.as_bytes().to_vec().into());
        let lines = blame(&porcelain);

        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], lines[1]);
        assert!(Arc::ptr_eq(
            lines[0].as_ref().unwrap(),
            lines[1].as_ref().unwrap()
        ));
        let line = lines[0].as_ref().unwrap();
        assert_eq!(
            (line.author.as_str(), line.time, line.summary.as_str()),
            ("Равиль", 1_700_000_000, "Первый коммит")
        );
        assert_eq!(line.utc_offset, 3 * 3600);
        assert_eq!(utc_offset("-0330"), Some(-(3 * 60 + 30) * 60));
        assert_eq!(utc_offset(""), None);
        assert_eq!(utc_offset("+999999999999999999"), None);
        assert_eq!(lines[2], None);
        assert_eq!(blame(""), []);
        // Репозиторий на SHA-256.
        let sha256_porcelain = format!("{} 1 1 1\nauthor A\nsummary s\n\tx\n", "b".repeat(64));
        assert!(blame(&sha256_porcelain)[0].is_some());
    }

    #[test]
    fn author_is_shortened_to_the_first_letter() {
        assert_eq!(short_author("Мария Котова"), "М. Котова");
        assert_eq!(short_author("Равиль"), "Равиль");
        assert_eq!(short_author("Anna Maria Lee"), "A. Maria Lee");
    }

    #[test]
    fn review_links_of_github_and_gitlab_are_parsed() {
        let github =
            parse_merge_request("https://github.com/monosniper/pepecode/pull/45/files?w=1")
                .unwrap();
        assert_eq!(github.host, "github.com");
        assert_eq!(github.repository, "monosniper/pepecode");
        assert_eq!(
            (github.number, github.reference.as_str()),
            (45, "refs/pull/45/head")
        );

        let gitlab = parse_merge_request(
            " https://git.example.ru/core/sub/backend/-/merge_requests/123/diffs#note_1\n",
        )
        .unwrap();
        assert_eq!(gitlab.host, "git.example.ru");
        assert_eq!(gitlab.repository, "core/sub/backend");
        assert_eq!(gitlab.reference, "refs/merge-requests/123/head");

        assert_eq!(parse_merge_request("https://github.com/owner/repo"), None);
        assert_eq!(
            parse_merge_request("https://github.com/owner/repo/pull/abc"),
            None
        );
        assert_eq!(parse_merge_request("github.com/owner/repo/pull/1"), None);
        assert_eq!(parse_merge_request("https:///pull/1"), None);
        // Путь из ссылки не выводит из каталога кэша и не становится опцией git.
        assert_eq!(
            parse_merge_request("https://github.com/a/../../../x/pull/1"),
            None
        );
        assert_eq!(
            parse_merge_request("https://github.com/-o/repo/pull/1"),
            None
        );
        assert_eq!(
            parse_merge_request("https://github.com/a b/repo/pull/1"),
            None
        );
        assert_eq!(parse_merge_request("https://-host/a/b/pull/1"), None);
        assert!(parse_merge_request("https://git.x.ru:8443/a/b/-/merge_requests/7").is_some());
    }

    #[test]
    fn pure_deletions_touch_their_neighbour_lines() {
        // Удалена строка после третьей: изменёнными считаются третья и четвёртая (2 и 3).
        assert_eq!(changed_lines("@@ -4 +3,0 @@\n-x\n", 10), [2, 3]);
        // Удалена первая строка: соседняя - новая первая.
        assert_eq!(changed_lines("@@ -1 +0,0 @@\n-x\n", 10), [0]);
        // Удаление в конце файла не выходит за его строки; изменённые остаются как были.
        assert_eq!(changed_lines("@@ -6 +5,0 @@\n-x\n", 5), [4]);
        assert_eq!(changed_lines("@@ -3 +3,2 @@\n-a\n+b\n+c\n", 10), [2, 3]);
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
            "a/.b",
            "a.lock/b",
            "a@{1}",
        ] {
            assert!(!is_branch(name), "{name}");
        }
    }

    #[test]
    fn remote_address_gives_the_host_and_the_path() {
        assert_eq!(
            host_and_path("git@github.com:owner/repo.git\n"),
            Some(("github.com", "owner/repo"))
        );
        assert_eq!(
            host_and_path("https://github.com/owner/repo"),
            Some(("github.com", "owner/repo"))
        );
        assert_eq!(
            host_and_path("https://oauth2:glpat-секрет@git.x.ru/a/b/c.git"),
            Some(("git.x.ru", "a/b/c"))
        );
        assert_eq!(
            host_and_path("ssh://git@git.x.ru:2222/a/b.git"),
            Some(("git.x.ru", "a/b"))
        );
        assert_eq!(host_and_path("/srv/git/repo"), None);
        // Чужой репозиторий с похожим именем не совпадает с путём из ссылки.
        assert_ne!(
            host_and_path("git@github.com:xfoo/bar.git").unwrap().1,
            "foo/bar"
        );
    }
}
