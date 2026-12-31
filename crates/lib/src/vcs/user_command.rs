//! Команды git, о которых попросил пользователь: коммит, переключение ветки, отправка. Хуки,
//! фильтры и программы доступа репозитория работают в них, как в терминале, но спросить ничего не
//! могут: ни пароль, ни текст в редакторе. Идущую команду можно остановить (когда это безопасно,
//! решает тот, кто её запускает), а её ход виден в процентах.

use std::{
    cell::{Cell, RefCell},
    env,
    ffi::{OsStr, OsString},
    path::Path,
    process::Command,
    time::Duration,
};

use super::{args::GitArgs, git, lfs, path::RepoPath};
use crate::{
    infra::{
        failure::Failure,
        process::{self, LOCAL_TIMEOUT, ProcessOutput, Watch},
    },
    platform::ERROR_OUTPUT_FILE,
    text::{Phrase, UiText, shown},
};

/// Срок команды пользователя. Хуки и отправка большой ветки длятся минутами, а прерывать запись
/// рабочей копии раньше нельзя.
pub const USER_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// Чем кончилась команда пользователя.
#[derive(Clone, Debug, PartialEq)]
pub enum UserResult {
    Done {
        output: String,
        /// Сообщения git и хуков без строк хода.
        log: String,
    },
    Refused {
        output: String,
        log: String,
        /// Файлы с конфликтами, если на них остановилось слияние, повтор или отмена коммита.
        conflicts: Vec<RepoPath>,
    },
    /// Команду остановили.
    Stopped,
}

impl UserResult {
    /// Отказ, в котором конфликтов нет.
    pub fn refused(output: String, log: String) -> Self {
        UserResult::Refused {
            output,
            log,
            conflicts: Vec::new(),
        }
    }
}

/// Кто следит за идущей командой.
pub struct Observer<'a> {
    /// Получает ход команды в процентах; он только растёт.
    pub on_percent: &'a dyn Fn(usize),
    pub is_needed: &'a dyn Fn() -> bool,
}

impl Observer<'_> {
    /// Ход не нужен, остановить нельзя.
    pub const NONE: Observer<'static> = Observer {
        on_percent: &|_| {},
        is_needed: &|| true,
    };
}

/// Сколько ждать, прежде чем повторить команду, которой помешал чужой замок индекса.
const LOCK_RETRY_DELAY: Duration = Duration::from_millis(300);

/// Отказал ли git потому, что индекс или ссылку занимает другая его команда.
fn is_locked(result: &UserResult) -> bool {
    matches!(result, UserResult::Refused { log, .. }
        if log.contains(".lock': File exists") && log.contains("Unable to create"))
}

/// Запускает команду git `arguments` в каталоге `directory` и ждёт её не дольше `limit`; `input`
/// передаётся в stdin. Если индекс занят, повторяет её один раз. `Err` - git не запустился или не
/// уложился в срок.
pub fn run_for_user(
    directory: &Path,
    arguments: &[impl AsRef<OsStr>],
    input: Option<&str>,
    limit: Duration,
    observer: &Observer,
) -> Result<UserResult, Failure> {
    let input = input.map(str::as_bytes);
    let run = || run_once(directory, arguments, input, limit, observer);

    retry_locked(run, observer, || std::thread::sleep(LOCK_RETRY_DELAY))
}

/// То же, что `run_for_user`, для собранной команды `args`: ввод у неё свой.
pub fn execute_for_user(
    directory: &Path,
    args: &GitArgs,
    limit: Duration,
    observer: &Observer,
) -> Result<UserResult, Failure> {
    if let Some(refusal) = args.refusal() {
        return Err(refusal);
    }
    let arguments: Vec<&OsStr> = args.arguments().collect();
    let run = || run_once(directory, &arguments, args.input_bytes(), limit, observer);

    retry_locked(run, observer, || std::thread::sleep(LOCK_RETRY_DELAY))
}

/// Запускает команду, а если индекс занят, ждёт (`wait`) и повторяет её один раз.
fn retry_locked(
    run: impl Fn() -> Result<UserResult, Failure>,
    observer: &Observer,
    wait: impl FnOnce(),
) -> Result<UserResult, Failure> {
    let result = run()?;
    if !is_locked(&result) || !(observer.is_needed)() {
        return Ok(result);
    }
    wait();

    run()
}

fn run_once(
    directory: &Path,
    arguments: &[impl AsRef<OsStr>],
    input: Option<&[u8]>,
    limit: Duration,
    observer: &Observer,
) -> Result<UserResult, Failure> {
    git::require_version()?;
    let progress = Progress::new(observer.on_percent);
    let watch = Watch {
        on_error_output: &|bytes| progress.read(bytes),
        is_needed: observer.is_needed,
    };
    let result = process::run_watched(command(directory, arguments), input, limit, &watch)?;

    Ok(match result {
        None => UserResult::Stopped,
        Some(ProcessOutput {
            success,
            output,
            error_output,
            ..
        }) => {
            let log = without_progress(&error_output);
            match success {
                true => UserResult::Done { output, log },
                false => UserResult::refused(output, log),
            }
        }
    })
}

/// То же, что `execute_for_user`, без наблюдения: вывод команды или текст отказа.
pub(super) fn call(directory: &Path, args: &GitArgs, limit: Duration) -> Result<String, Failure> {
    output_of(execute_for_user(directory, args, limit, &Observer::NONE)?)
}

/// То же, что `run_for_user`, без наблюдения: вывод команды или текст отказа.
pub fn call_for_user(
    directory: &Path,
    arguments: &[impl AsRef<OsStr>],
    limit: Duration,
) -> Result<String, Failure> {
    output_of(run_for_user(
        directory,
        arguments,
        None,
        limit,
        &Observer::NONE,
    )?)
}

fn output_of(result: UserResult) -> Result<String, Failure> {
    match result {
        UserResult::Done { output, .. } => Ok(output),
        UserResult::Refused { output, log, .. } => {
            let refused = Phrase::ProgramFailed(shown("git"));

            Err(Failure::new(refused, refusal_text(&output, &log)))
        }
        UserResult::Stopped => Err(UiText::OperationStopped.into()),
    }
}

/// Текст отказа команды: её сообщения, а если их нет - вывод.
pub fn refusal_text<'a>(output: &'a str, log: &'a str) -> &'a str {
    match log.trim() {
        "" => output.trim(),
        log => log,
    }
}

/// Настройки машины (подпись коммитов, свои хуки, `core.autocrlf`) тестам мешают; вне их команда
/// остаётся как есть.
pub(super) fn ignore_machine_settings(command: &mut Command) {
    if cfg!(any(test, feature = "tests")) {
        command
            .env("GIT_CONFIG_GLOBAL", crate::platform::NULL_FILE)
            .env("GIT_CONFIG_NOSYSTEM", "1");
    }
}

fn command(directory: &Path, arguments: &[impl AsRef<OsStr>]) -> Command {
    let mut command = process::command("git");
    command
        .args(["-c", "core.fsmonitor=false"])
        .args(arguments)
        .current_dir(directory)
        // Сообщения git разбирает редактор; кодировку вывода эта настройка не меняет.
        .env("LANGUAGE", "en")
        .env("GIT_EDITOR", "true")
        .env("GIT_SEQUENCE_EDITOR", "true")
        .env("GIT_MERGE_AUTOEDIT", "no");
    ignore_machine_settings(&mut command);
    if let Some(ssh_command) = ssh_command(directory) {
        command.env("GIT_SSH_COMMAND", ssh_command);
    }
    // О ходе `git-lfs` говорит только терминалу и файлу; файлом служит тот же stderr.
    let is_lfs = (arguments.iter()).any(|argument| lfs::is_lfs(argument.as_ref()));
    if is_lfs && let Some(file) = ERROR_OUTPUT_FILE {
        command.env("GIT_LFS_PROGRESS", file);
    }

    command
}

/// Команда ssh из настроек пользователя с ключом, который запрещает ей спрашивать. `None` - своя
/// программа вместо ssh: её ключей редактор не знает.
fn ssh_command(directory: &Path) -> Option<OsString> {
    let from_config = || {
        let arguments = ["config", "--get", "core.sshCommand"];
        let output = process::call("git", &arguments, Some(directory), None, LOCAL_TIMEOUT).ok()?;

        Some(OsString::from(output.trim_end_matches('\n')))
    };
    let user_command = env::var_os("GIT_SSH_COMMAND").or_else(from_config);
    if user_command.is_none() && env::var_os("GIT_SSH").is_some() {
        return None;
    }

    silent_ssh(user_command.unwrap_or_else(|| "ssh".into()))
}

/// Добавляет команде `ssh` ключ `BatchMode`: с ним ssh отказывает там, где спросил бы.
fn silent_ssh(mut ssh_command: OsString) -> Option<OsString> {
    let command = ssh_command.as_encoded_bytes();
    let (word, end) = match command.first()? {
        quote @ (b'"' | b'\'') => (&command[1..], *quote),
        _ => (command, b' '),
    };
    let program = word.split(|&byte| byte == end).next()?;
    let is_ssh = program == b"ssh" || program.ends_with(b"/ssh");
    if is_ssh {
        ssh_command.push(" -o BatchMode=yes");
    }

    is_ssh.then_some(ssh_command)
}

/// Разбор хода по кускам stderr.
struct Progress<'a> {
    report: &'a dyn Fn(usize),
    /// Начало строки, конец которой ещё не пришёл.
    line_start: RefCell<Vec<u8>>,
    percent: Cell<Option<usize>>,
}

impl<'a> Progress<'a> {
    fn new(report: &'a dyn Fn(usize)) -> Self {
        Progress {
            report,
            line_start: RefCell::default(),
            percent: Cell::new(None),
        }
    }

    fn read(&self, bytes: &[u8]) {
        /// Строка длиннее ходом не бывает.
        const MAX_LINE: usize = 1024;
        let mut line = self.line_start.borrow_mut();
        for &byte in bytes {
            match byte {
                b'\r' | b'\n' => {
                    let percent = percent(&String::from_utf8_lossy(&line));
                    line.clear();
                    if percent.is_some() && percent > self.percent.get() {
                        self.percent.set(percent);
                        percent.into_iter().for_each(self.report);
                    }
                }
                _ if line.len() < MAX_LINE => line.push(byte),
                _ => {}
            }
        }
    }
}

/// Шаги git, которые занимают почти всё время, и какая доля хода приходится на каждый: с какого
/// процента и сколько.
const STAGES: [(&str, usize, usize); 4] = [
    ("Writing objects:", 0, 100),
    ("Receiving objects:", 0, 90),
    ("Resolving deltas:", 90, 10),
    ("Updating files:", 0, 100),
];

/// Строка, которой git заканчивает отправку объектов: `Total 3 (delta 0), reused 0 (delta 0)`.
fn is_sent_total(line: &str) -> bool {
    line.starts_with("Total ") && line.contains("(delta ")
}

/// Ход всей команды по строке git `Writing objects:  45% (9/20)`; `None` - строка не о ходе.
fn percent(line: &str) -> Option<usize> {
    if let Some(percent) = lfs::percent(line) {
        return Some(percent);
    }
    // Итог отправки: всё, что было отправить, ушло, даже если объектов не было и хода нет.
    if is_sent_total(line) {
        return Some(100);
    }
    let (rest, start, share) = STAGES
        .iter()
        .find_map(|&(title, start, share)| Some((line.strip_prefix(title)?, start, share)))?;
    let done: usize = rest.trim_start().split_once('%')?.0.parse().ok()?;

    Some(start + done.min(100) * share / 100)
}

/// Сообщения из stderr: из строк, которые git переписывал возвратом каретки, остаётся последняя, а
/// законченный ход пропадает.
fn without_progress(error_output: &str) -> String {
    let lines = error_output.lines().filter_map(|line| {
        let visible_line = line.trim_end_matches('\r').rsplit('\r').next()?;
        let message = visible_line
            .strip_prefix("remote: ")
            .unwrap_or(visible_line);
        let is_progress = message.contains("% (") && message.contains(": ")
            || message.starts_with("Enumerating objects:")
            || is_sent_total(message)
            || message.starts_with("Delta compression using")
            || lfs::is_progress(message);

        (!is_progress).then_some(visible_line)
    });
    let mut log: String = lines.flat_map(|line| [line, "\n"]).collect();
    log.truncate(log.trim_end().len());

    log
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::infra::util::{TempDir, write_program};

    const AUTHOR: [&str; 4] = ["-c", "user.name=t", "-c", "user.email=t@t"];

    fn run(directory: &Path, arguments: &[&str]) -> UserResult {
        let arguments = [&AUTHOR[..], arguments].concat();

        run_for_user(directory, &arguments, None, LOCAL_TIMEOUT, &Observer::NONE).unwrap()
    }

    fn repository(name: &str) -> TempDir {
        let root = TempDir::new(name);
        run(&root, &["init", "-q", "-b", "main"]);
        fs::write(root.join("a"), "раз\n").unwrap();
        run(&root, &["add", "-A"]);

        root
    }

    fn set_hook(root: &Path, name: &str, script: &str) {
        write_program(&root.join(".git/hooks").join(name), script);
    }

    #[test]
    fn refusal_of_a_hook_brings_its_whole_output() {
        let root = repository("user-hook");
        set_hook(&root, "pre-commit", "echo проверка; echo плохо >&2; exit 1");
        let refused = run(&root, &["commit", "-m", "a"]);
        let UserResult::Refused { log, .. } = &refused else {
            panic!("{refused:?}");
        };
        assert_eq!(log, "проверка\nплохо");
        let done = run(&root, &["commit", "--no-verify", "-q", "-m", "a"]);
        assert!(matches!(done, UserResult::Done { .. }), "{done:?}");
    }

    /// Команда, которой нужен текст, не открывает редактор и не зависает.
    #[test]
    fn commands_never_open_an_editor() {
        let root = repository("user-editor");
        run(&root, &["config", "core.editor", "sleep 60 #"]);
        run(&root, &["commit", "-q", "-m", "a"]);
        let amend_result = run(&root, &["commit", "-q", "--amend"]);
        assert!(
            matches!(amend_result, UserResult::Done { .. }),
            "{amend_result:?}"
        );
    }

    /// Ход `git-lfs` пишет в файл, которым служит stderr: до сообщений он не доходит.
    #[test]
    fn progress_of_lfs_is_told_apart_from_its_messages() {
        let root = repository("user-lfs");
        let program = root.join("свой 'git-lfs'");
        let script = "#!/bin/sh\nfor size in 10 55; do\n\
            echo \"download 1/1 $size/100 $3\" >> \"$GIT_LFS_PROGRESS\"\ndone\necho готово >&2\n";
        fs::write(&program, script).unwrap();
        crate::platform::set_mode(&program, 0o755).unwrap();
        let arguments = lfs::fetch_arguments("a b.png", &program.to_string_lossy());
        let percents = RefCell::new(Vec::new());
        let observer = Observer {
            on_percent: &|percent| percents.borrow_mut().push(percent),
            is_needed: &|| true,
        };
        let result = run_for_user(&root, &arguments, None, LOCAL_TIMEOUT, &observer);
        let done = UserResult::Done {
            output: String::new(),
            log: "готово".into(),
        };
        assert_eq!(result, Ok(done));
        assert_eq!(*percents.borrow(), [10, 55]);
    }

    #[test]
    fn stopped_command_releases_the_index() {
        let root = repository("user-stop");
        set_hook(&root, "pre-commit", "touch started; sleep 60");
        let observer = Observer {
            on_percent: &|_| {},
            is_needed: &|| !root.join("started").exists(),
        };
        let arguments = [&AUTHOR[..], &["commit", "-m", "a"]].concat();
        let result = run_for_user(&root, &arguments, None, LOCAL_TIMEOUT, &observer);
        assert_eq!(result, Ok(UserResult::Stopped));
        assert!(!root.join(".git/index.lock").exists());
    }

    /// Чужая команда git освобождает индекс, пока идёт ожидание; а если не освободила - отказ.
    #[test]
    fn busy_index_is_tried_once_more() {
        let root = repository("user-lock");
        let lock = root.join(".git/index.lock");
        fs::write(&lock, "").unwrap();
        let refused = run(&root, &["add", "a"]);
        assert!(is_locked(&refused), "{refused:?}");
        let add = || run_once(&root, &["add", "a"], None, LOCAL_TIMEOUT, &Observer::NONE);
        let release = || fs::remove_file(&lock).unwrap();
        let done = retry_locked(add, &Observer::NONE, release);
        assert!(matches!(done, Ok(UserResult::Done { .. })), "{done:?}");
    }

    #[test]
    fn message_is_read_from_the_input() {
        let root = repository("user-input");
        let arguments = [&AUTHOR[..], &["commit", "-q", "-F", "-"]].concat();
        let message = Some("Тема\n\nПодробности");
        run_for_user(&root, &arguments, message, LOCAL_TIMEOUT, &Observer::NONE).unwrap();
        let log = call_for_user(&root, &["log", "-1", "--format=%B"], LOCAL_TIMEOUT).unwrap();
        assert_eq!(log.trim(), "Тема\n\nПодробности");
    }

    #[test]
    fn push_reports_its_progress_up_to_the_end() {
        let root = repository("user-push");
        run(&root, &["commit", "-q", "-m", "a"]);
        run(&root, &["init", "-q", "--bare", "server"]);
        let server = root.join("server").display().to_string();
        run(&root, &["remote", "add", "origin", &server]);
        let percents = RefCell::new(Vec::new());
        let observer = Observer {
            on_percent: &|percent| percents.borrow_mut().push(percent),
            is_needed: &|| true,
        };
        let push = ["push", "--progress", "origin", "main"];
        let result = run_for_user(&root, &push, None, LOCAL_TIMEOUT, &observer).unwrap();
        let UserResult::Done { log, .. } = result else {
            panic!("{result:?}");
        };
        let percents = percents.into_inner();
        assert_eq!(percents.last(), Some(&100));
        assert!(
            percents.is_sorted_by(|one, next| one < next),
            "{percents:?}"
        );
        assert!(!log.contains('%') && log.contains("main -> main"), "{log}");
        // Все коммиты новой ветки на сервере уже есть: объектов нет, а отправка кончилась.
        percents_of_empty_push(&root);
    }

    fn percents_of_empty_push(root: &Path) {
        let percents = RefCell::new(Vec::new());
        let observer = Observer {
            on_percent: &|percent| percents.borrow_mut().push(percent),
            is_needed: &|| true,
        };
        let push = ["push", "--progress", "origin", "main:copy"];
        run_for_user(root, &push, None, LOCAL_TIMEOUT, &observer).unwrap();
        assert_eq!(percents.into_inner(), [100]);
    }

    #[test]
    fn progress_is_read_across_the_chunks() {
        let percents = RefCell::new(Vec::new());
        let report = |percent| percents.borrow_mut().push(percent);
        let progress = Progress::new(&report);
        let chunks = [
            "remote: Counting objects: 50% (1/2)\rReceiving obj",
            "ects:  50% (1/2)\rReceiving objects: 40% (1/2)\r",
            "Resolving deltas: 50% (1/2)\r\nУзел: 99% (x)\n",
        ];
        chunks
            .iter()
            .for_each(|chunk| progress.read(chunk.as_bytes()));
        assert_eq!(*percents.borrow(), [45, 95]);
    }

    #[test]
    fn refusal_without_messages_is_told_by_the_output() {
        assert_eq!(refusal_text("вывод\n", " \n"), "вывод");
        assert_eq!(refusal_text("вывод", "причина\n"), "причина");
    }

    #[test]
    fn own_ssh_options_stay_and_other_programs_are_not_touched() {
        let silent = |command: &str| silent_ssh(command.into());
        assert_eq!(silent("ssh"), Some("ssh -o BatchMode=yes".into()));
        let with_key = "/usr/bin/ssh -i key";
        let expected = "/usr/bin/ssh -i key -o BatchMode=yes";
        assert_eq!(silent(with_key), Some(expected.into()));
        for command in ["'/opt/my ssh/ssh' -i key", "\"ssh\""] {
            let expected = format!("{command} -o BatchMode=yes");
            assert_eq!(silent(command), Some(expected.into()));
        }
        assert_eq!(silent("plink -batch"), None);
        assert_eq!(silent("'/opt/ssh/plink' -batch"), None);
    }
}
