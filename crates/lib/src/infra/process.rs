//! Дочерние процессы: запуск с ограничением по времени, завершение вместе с группой, поиск
//! программ.

use super::{
    failure::{Failure, not_started},
    process_log::ProcessLog,
};
use pepe_core::visible_path;
use std::{
    env,
    ffi::OsStr,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use crate::text::{Phrase, UiText, shown};

/// Срок для git и других локальных программ.
pub const LOCAL_TIMEOUT: Duration = Duration::from_secs(20);

/// Сколько программа, не уложившаяся в срок, завершается сама, прежде чем её убивают.
const TERMINATION_GRACE: Duration = Duration::from_secs(5);

/// Предел каждого канала вывода программы в байтах. Программа, которая вывела больше, убивается, а
/// вызов возвращает ошибку.
const OUTPUT: usize = 256 << 20;

/// Убивает процесс вместе с его группой, то есть с обёрткой запуска и потомками. Сигналы посылаются
/// сразу, а завершения процессов ждёт фоновый поток.
pub fn end(mut process: Child) {
    // Ошибка означает, что процесс уже завершился сам.
    let _ = crate::platform::kill_group(process.id());
    let _ = process.kill();
    crate::infra::panics::spawn("завершение процесса", move || {
        process.wait()
    });
}

/// Сколько последнего вывода программы оставляет `read_tail`, байт.
const TAIL_SIZE: usize = 64 << 10;

/// Читает вывод программы до конца и отдаёт его последние `TAIL_SIZE` байт: причину остановки
/// программа называет перед самым выходом.
pub fn read_tail(mut output: impl Read) -> Vec<u8> {
    let mut chunk = [0; 8192];
    let mut tail = Vec::new();
    loop {
        match output.read(&mut chunk) {
            Ok(size) if size > 0 => {
                tail.extend_from_slice(&chunk[..size]);
                let extra = tail.len().saturating_sub(TAIL_SIZE);
                tail.drain(..extra);
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Ok(_) | Err(_) => return tail,
        }
    }
}

/// Итог завершившейся программы: успешно ли она вышла, её stdout и stderr. Вывод (`Output`) - текст
/// или байты.
pub struct ProcessOutput<Output = String> {
    pub success: bool,
    /// Код выхода; `None` - программу прервал сигнал.
    pub code: Option<i32>,
    pub output: Output,
    pub error_output: String,
}

/// Запускает программу в своей группе процессов и ждёт её завершения и вывода не дольше `timeout`.
/// По истечении срока группу просят завершиться, а через `TERMINATION_GRACE` убивают целиком, вместе
/// с потомками, которые держат каналы вывода (`ssh`, `git-remote-https`, фоновый процесс). Если сама
/// программа вышла в срок, итог определяет её код выхода, а вывод - то, что успели прочитать. Пароль
/// программа спросить не может ни в терминале, ни окном. `input` передаётся ей в stdin. `Err` -
/// программа не запустилась или не уложилась в срок.
pub fn run(
    program: impl AsRef<OsStr>,
    arguments: &[impl AsRef<OsStr>],
    directory: Option<&Path>,
    input: Option<&str>,
    timeout: Duration,
) -> Result<ProcessOutput, Failure> {
    let command = command_in(program.as_ref(), arguments, directory);

    run_command(command, input, timeout)
}

/// То же, что `run`, но stdout возвращается байтами: по тексту не узнать, все ли они были текстом.
pub fn run_for_bytes(
    program: impl AsRef<OsStr>,
    arguments: &[impl AsRef<OsStr>],
    directory: Option<&Path>,
    input: Option<&str>,
    timeout: Duration,
) -> Result<ProcessOutput<Vec<u8>>, Failure> {
    let command = command_in(program.as_ref(), arguments, directory);
    let (status, output, error_output) =
        launch(command, input.map(str::as_bytes), timeout, OUTPUT)?;

    Ok(ProcessOutput {
        success: status.success(),
        code: status.code(),
        output,
        error_output: String::from_utf8_lossy(&error_output).into_owned(),
    })
}

/// То же, что `run`, для готовой команды.
fn run_command(
    command: Command,
    input: Option<&str>,
    timeout: Duration,
) -> Result<ProcessOutput, Failure> {
    let (status, output, error_output) =
        launch(command, input.map(str::as_bytes), timeout, OUTPUT)?;
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();

    Ok(ProcessOutput {
        success: status.success(),
        code: status.code(),
        output: text(output),
        error_output: text(error_output),
    })
}

/// Почему нет вывода программы.
pub enum OutputError {
    /// Программа сама завершилась с ошибкой: её сообщение - в подробностях.
    Refused(Failure),
    /// Программа не запустилась, не уложилась в срок, вывела слишком много или прервана сигналом.
    Failed(Failure),
}

impl From<Failure> for OutputError {
    fn from(failure: Failure) -> Self {
        Self::Failed(failure)
    }
}

impl From<OutputError> for Failure {
    fn from(error: OutputError) -> Self {
        match error {
            OutputError::Refused(failure) | OutputError::Failed(failure) => failure,
        }
    }
}

impl From<OutputError> for String {
    fn from(error: OutputError) -> Self {
        Failure::from(error).into()
    }
}

/// Возвращает вывод программы байтами; срок `timeout` действует, как в `run`.
pub fn output(
    program: impl AsRef<OsStr>,
    arguments: &[impl AsRef<OsStr>],
    directory: Option<&Path>,
    timeout: Duration,
) -> Result<Vec<u8>, OutputError> {
    let program = program.as_ref();
    let command = command_in(program, arguments, directory);
    let (status, output, error_output) = launch(command, None, timeout, OUTPUT)?;
    if status.success() {
        return Ok(output);
    }
    let error_text = String::from_utf8_lossy(&error_output);
    let failure = Failure::new(
        Phrase::ProgramFailed(shown(visible_path(program))),
        error_text.trim(),
    );

    Err(match status.code() {
        Some(_) => OutputError::Refused(failure),
        None => OutputError::Failed(failure),
    })
}

/// Наблюдение за идущей программой с потока, который её ждёт.
pub struct Watch<'a> {
    /// Получает каждый прочитанный кусок stderr.
    pub on_error_output: &'a dyn Fn(&[u8]),
    /// Нужна ли ещё программа: ненужную просят завершиться, как не уложившуюся в срок.
    pub is_needed: &'a dyn Fn() -> bool,
}

/// Сколько под наблюдением ждут конца вывода, когда сама программа уже вышла: его может держать
/// процесс, который она оставила работать.
const OUTPUT_GRACE: Duration = Duration::from_secs(1);

/// Как часто проверяется, нужна ли ещё программа.
const NEED_CHECK_INTERVAL: Duration = Duration::from_millis(50);

/// То же, что `run`, для готовой команды и под наблюдением `watch`. `None` - программу остановили:
/// она стала не нужна.
pub fn run_watched(
    command: Command,
    input: Option<&[u8]>,
    timeout: Duration,
    watch: &Watch,
) -> Result<Option<ProcessOutput>, Failure> {
    let result = launch_command(command, input, (timeout, OUTPUT), Some(watch))?;
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();

    Ok(result.map(|(status, output, error_output)| ProcessOutput {
        success: status.success(),
        code: status.code(),
        output: text(output),
        error_output: text(error_output),
    }))
}

/// Событие о завершении программы или конце одного из её каналов вывода.
enum ProcessEnd {
    Exited(std::io::Result<ExitStatus>),
    Closed,
    /// Канал дал больше предела, дальше его не читают.
    Overflow,
    /// Кусок stderr для наблюдателя.
    ErrorOutput(Vec<u8>),
}

/// Запрещает git и ssh спрашивать пароль: ответить на вопрос служебной команды некому.
pub fn never_ask(command: &mut Command) {
    // Сообщения git редактор узнаёт по английским словам.
    if name_of(command) == "git" {
        command.env("LANGUAGE", "en");
    }
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .env("SSH_ASKPASS_REQUIRE", "never");
}

/// Команда, которая запускает программу `program`. Программу по одному имени она ищет только в
/// полных путях PATH: пустой элемент и `.` значат текущий каталог, а он бывает и каталогом чужого
/// проекта со своим файлом `git`.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let program = program.as_ref();
    let is_name = Path::new(program).file_name() == Some(program);
    let command = match is_name {
        true => Command::new(in_path(program, &env::var_os("PATH").unwrap_or_default())),
        false => Command::new(program),
    };
    #[cfg(any(test, feature = "tests"))]
    let command = without_repository(command);

    command
}

/// Убирает переменные, которыми git, запустивший тесты из своего хука, называет им репозиторий:
/// команды тестов ушли бы в него.
#[cfg(any(test, feature = "tests"))]
pub fn without_repository(mut command: Command) -> Command {
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        command.env_remove(name);
    }

    command
}

/// Файл программы `name` в каталогах `path` (значение PATH). Если его нет ни в одном, возвращает путь,
/// по которому он был бы: запуск скажет, что программы нет.
fn in_path(name: &OsStr, path: &OsStr) -> PathBuf {
    let files = || {
        env::split_paths(path)
            .filter(|directory| directory.is_absolute())
            .map(|directory| directory.join(name))
    };
    let missing_file = || files().next().unwrap_or_else(|| Path::new("/").join(name));

    (files().find(|file| crate::platform::is_executable(file))).unwrap_or_else(missing_file)
}

/// Имя программы команды без каталога, как его видит пользователь.
fn name_of(command: &Command) -> &OsStr {
    let program = command.get_program();

    Path::new(program).file_name().unwrap_or(program)
}

fn command_in(
    program: &OsStr,
    arguments: &[impl AsRef<OsStr>],
    directory: Option<&Path>,
) -> Command {
    let mut command = command(program);
    command.args(arguments);
    if let Some(directory) = directory {
        command.current_dir(directory);
    }

    command
}

/// Общая часть `run` и `output`: возвращает код выхода, stdout и stderr байтами. Если канал даст
/// больше `max_output` байт, возвращает ошибку.
fn launch(
    command: Command,
    input: Option<&[u8]>,
    timeout: Duration,
    max_output: usize,
) -> Result<(ExitStatus, Vec<u8>, Vec<u8>), Failure> {
    let result = launch_command(command, input, (timeout, max_output), None)?;

    result.ok_or_else(|| Phrase::NoAnswerIn(shown(timeout.as_secs_f64())).into())
}

type RawOutput = (ExitStatus, Vec<u8>, Vec<u8>);

/// Запускает готовую команду. `None` бывает только под наблюдением: программа стала не нужна.
fn launch_command(
    command: Command,
    input: Option<&[u8]>,
    limits: (Duration, usize),
    watch: Option<&Watch>,
) -> Result<Option<RawOutput>, Failure> {
    let process_log = ProcessLog::start(&command);
    let result = launch_unlogged(command, input, limits, watch);
    if let Some(process_log) = process_log {
        match &result {
            Ok(Some((status, ..))) => process_log.exited(*status),
            Ok(None) => process_log.stopped(),
            Err(error) => process_log.failed(&error.full_text()),
        }
    }

    result
}

/// То же, что `launch_command`, без записи отладки.
fn launch_unlogged(
    mut command: Command,
    input: Option<&[u8]>,
    (timeout, max_output): (Duration, usize),
    watch: Option<&Watch>,
) -> Result<Option<RawOutput>, Failure> {
    let program = name_of(&command).to_owned();
    crate::platform::own_group(&mut command)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    never_ask(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| not_started(program.display(), error))?;
    // О завершении программы и о конце каждого канала вывода сообщают в один канал событий.
    let (end_sender, end_receiver) = mpsc::channel();
    // Вывод читают отдельные потоки, иначе заполненный канал остановил бы программу. Прочитанное
    // копится в общем буфере, чтобы забрать его, не дожидаясь конца канала.
    let spawn_reader = |mut pipe: Box<dyn Read + Send>, is_watched: bool| {
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let thread_buffer = Arc::clone(&buffer);
        let end_sender = end_sender.clone();
        crate::infra::panics::spawn("вывод процесса", move || {
            let mut chunk = [0; 8192];
            let end = loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => break ProcessEnd::Closed,
                    // Буфер уже забрали: канал читается до конца, чтобы не остановить потомка.
                    Ok(_) if Arc::strong_count(&thread_buffer) == 1 => {}
                    Ok(size) => {
                        let mut bytes = lock(&thread_buffer);
                        if bytes.len() + size > max_output {
                            break ProcessEnd::Overflow;
                        }
                        bytes.extend_from_slice(&chunk[..size]);
                        drop(bytes);
                        if is_watched {
                            let _ = end_sender.send(ProcessEnd::ErrorOutput(chunk[..size].into()));
                        }
                    }
                    Err(error) if error.kind() == ErrorKind::Interrupted => {}
                    Err(_) => break ProcessEnd::Closed,
                }
            };
            let _ = end_sender.send(end);
        });

        buffer
    };
    let output = (child.stdout.take()).map(|pipe| spawn_reader(Box::new(pipe), false));
    let error_output =
        (child.stderr.take()).map(|pipe| spawn_reader(Box::new(pipe), watch.is_some()));
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        let input = input.to_owned();
        // Программа может закрыть ввод раньше: тогда об ошибке скажет она сама.
        crate::infra::panics::spawn("ввод процесса", move || stdin.write_all(&input));
    }
    let group_id = child.id();
    crate::infra::panics::spawn("ожидание процесса", move || {
        let _ = end_sender.send(ProcessEnd::Exited(child.wait()));
    });
    let started_at = Instant::now();
    let mut open_pipes = usize::from(output.is_some()) + usize::from(error_output.is_some());
    let (mut status, mut is_overflow, mut wait_error) = (None, false, None);
    let mut is_stopped = false;
    let mut deadline = timeout;
    while status.is_none() || open_pipes > 0 {
        let time_left = deadline.saturating_sub(started_at.elapsed());
        let wait = watch.map_or(time_left, |_| time_left.min(NEED_CHECK_INTERVAL));
        let end = end_receiver.recv_timeout(wait);
        if let Some(watch) = watch
            && !(watch.is_needed)()
        {
            is_stopped = true;
            if let Ok(ProcessEnd::Exited(Ok(exit_status))) = end {
                status = Some(exit_status);
            }
            break;
        }
        match end {
            Ok(ProcessEnd::ErrorOutput(bytes)) => {
                if let Some(watch) = watch {
                    (watch.on_error_output)(&bytes);
                }
            }
            Ok(ProcessEnd::Exited(Ok(exit_status))) => {
                status = Some(exit_status);
                if watch.is_some() {
                    deadline = deadline.min(started_at.elapsed() + OUTPUT_GRACE);
                }
            }
            Ok(ProcessEnd::Closed) => open_pipes -= 1,
            Ok(ProcessEnd::Overflow) => {
                is_overflow = true;
                break;
            }
            Ok(ProcessEnd::Exited(Err(error))) => {
                wait_error = Some(error);
                break;
            }
            Err(_) if wait < time_left => {}
            Err(_) => break,
        }
    }
    // Программа не уложилась в срок, вывела слишком много или вышла, но канал вывода держит её
    // потомок.
    if status.is_none() && !is_overflow && crate::platform::terminate_group(group_id).is_ok() {
        // Программа успевает убрать за собой: git, например, снимает замок индекса.
        let asked_at = Instant::now();
        while let Ok(end) =
            end_receiver.recv_timeout(TERMINATION_GRACE.saturating_sub(asked_at.elapsed()))
        {
            if let ProcessEnd::Exited(exit) = end {
                // Программа могла успеть кончить дело, когда её попросили остановиться.
                status = exit.ok().filter(|_| is_stopped);
                break;
            }
        }
    }
    // Процесс, который оставила работать программа под наблюдением, живёт дальше.
    let is_left_running = watch.is_some() && status.is_some() && !is_stopped;
    if (status.is_none() || open_pipes > 0)
        && !is_left_running
        && let Err(error) = crate::platform::kill_group(group_id)
    {
        log!("{} не остановлена: {error}", program.display());
    }
    let take_bytes = |buffer: Option<Arc<Mutex<Vec<u8>>>>| {
        buffer.map_or_else(Vec::new, |buffer| std::mem::take(&mut *lock(&buffer)))
    };
    let (output, error_output) = (take_bytes(output), take_bytes(error_output));
    if is_overflow {
        return Err(Phrase::OutputOverMb {
            program: shown(visible_path(&program)),
            megabytes: max_output >> 20,
        }
        .into());
    }
    if is_stopped && !status.is_some_and(|status| status.success()) {
        return Ok(None);
    }
    if let Some(error) = wait_error {
        let program = shown(visible_path(&program));

        return Err(Failure::from(error).of(Phrase::ExitUnknown(program)));
    }
    // Срок бывает остатком от целого числа секунд: доли при нём - шум.
    let shown_timeout = match timeout.as_secs_f64() {
        seconds if seconds > 1.0 => seconds.ceil(),
        seconds => seconds,
    };
    let status = status.ok_or_else(|| Phrase::NoAnswerIn(shown(shown_timeout)))?;

    Ok(Some((status, output, error_output)))
}

fn lock(bytes: &Mutex<Vec<u8>>) -> std::sync::MutexGuard<'_, Vec<u8>> {
    bytes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// То же, что `run`, но при успехе возвращает вывод программы, а при отказе - неудачу: сообщение
/// программы лежит в подробностях.
pub fn call(
    program: impl AsRef<OsStr>,
    arguments: &[impl AsRef<OsStr>],
    directory: Option<&Path>,
    input: Option<&str>,
    timeout: Duration,
) -> Result<String, Failure> {
    let name = shown(visible_path(program.as_ref()));

    output_or_failure(name, run(program, arguments, directory, input, timeout)?)
}

/// То же, что `call`, для готовой команды.
pub fn output_of(
    command: Command,
    input: Option<&str>,
    timeout: Duration,
) -> Result<String, Failure> {
    let program = shown(name_of(&command).display());

    output_or_failure(program, run_command(command, input, timeout)?)
}

/// То же, что `output_of`, для программы, которую прерывают, когда она становится не нужна:
/// `is_needed` отвечает, нужна ли она ещё.
pub fn output_while_needed(
    command: Command,
    timeout: Duration,
    is_needed: &dyn Fn() -> bool,
) -> Result<String, Failure> {
    let program = shown(name_of(&command).display());
    let watch = Watch {
        on_error_output: &|_| {},
        is_needed,
    };
    let result = run_watched(command, None, timeout, &watch)?;

    output_or_failure(program, result.ok_or(UiText::ProcessKilled)?)
}

fn output_or_failure(program: Arc<str>, result: ProcessOutput) -> Result<String, Failure> {
    if result.success {
        return Ok(result.output);
    }
    let message = if result.error_output.trim().is_empty() {
        result.output
    } else {
        result.error_output
    };

    Err(Failure::new(Phrase::ProgramFailed(program), message.trim()))
}

/// Ищет программу `name` в PATH, а затем в каталогах `platform::program_directories`.
pub fn tool(name: &str, home: &Path) -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();

    // Пустой элемент PATH и `.` - текущий каталог, а он бывает и каталогом чужого проекта.
    env::split_paths(&path)
        .chain(crate::platform::program_directories(home))
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(name))
        .find(|file| crate::platform::is_executable(file))
}

#[cfg(test)]
mod tests {
    #[test]
    fn end_of_a_long_output_is_kept() {
        let output = [vec![b'a'; 2 * TAIL_SIZE], "причина".into()].concat();
        let tail = read_tail(&output[..]);
        assert_eq!(tail.len(), TAIL_SIZE);
        assert!(output.ends_with(&tail));
        assert_eq!(read_tail(&b"ab"[..]), b"ab");
    }

    use std::fs;

    use super::*;
    use crate::platform::shell::quoted;

    /// Пустой элемент PATH и `.` - каталог, в котором программу запускают.
    #[test]
    fn program_from_the_current_directory_is_not_started() {
        let name = "infra::process::tests::program_from_the_current_directory_is_not_started";
        let project = crate::infra::util::TempDir::new("foreign-git");
        crate::infra::util::write_program(&project.join("git"), "echo чужой");
        if !crate::infra::util::is_rerun("PATH=:.:$PATH", name) {
            return;
        }
        let version = call("git", &["--version"], Some(&project), None, LOCAL_TIMEOUT);
        assert!(version.unwrap().starts_with("git version"));
        let paths = env::join_paths(["", ".", "/nonexistent"]).unwrap();
        let missing_file = in_path(OsStr::new("git"), &paths);
        assert_eq!(missing_file, Path::new("/nonexistent/git"));
    }

    #[test]
    fn git_speaks_english_and_other_programs_as_the_user() {
        let has_language = |program: &str| {
            let mut command = Command::new(program);
            never_ask(&mut command);
            let mut variables = command.get_envs();

            variables.any(|(name, value)| name == "LANGUAGE" && value == Some("en".as_ref()))
        };
        assert!(has_language("git") && !has_language("sh"));
    }

    const PROBE: Duration = Duration::from_secs(10);

    #[test]
    fn only_an_executable_file_is_a_tool() {
        let home = crate::infra::util::TempDir::new("tool с пробелом");
        fs::create_dir_all(home.join(".cargo/bin")).unwrap();
        let server_path = home.join(".cargo/bin/own-server");
        fs::write(&server_path, "").unwrap();
        crate::platform::set_mode(&server_path, 0o644).unwrap();
        assert_eq!(tool("own-server", &home), None);
        crate::platform::set_mode(&server_path, 0o755).unwrap();
        assert_eq!(tool("own-server", &home), Some(server_path));
    }

    /// Запускает сценарий оболочки под наблюдением: итог и куски stderr.
    fn watch_script(
        script: &str,
        is_needed: &dyn Fn() -> bool,
    ) -> (Result<Option<ProcessOutput>, Failure>, String) {
        let error_output = std::cell::RefCell::new(Vec::new());
        let watch = Watch {
            on_error_output: &|bytes| error_output.borrow_mut().extend_from_slice(bytes),
            is_needed,
        };
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        let result = run_watched(command, None, PROBE, &watch);

        (
            result,
            String::from_utf8(error_output.into_inner()).unwrap(),
        )
    }

    #[test]
    fn watched_program_shows_its_errors_and_stops_when_not_needed() {
        let (result, error_output) =
            watch_script("printf a >&2; printf b >&2; echo c; exit 4", &|| true);
        let output = result.unwrap().unwrap();
        assert_eq!((output.success, output.code), (false, Some(4)));
        assert_eq!(
            (output.output.as_str(), error_output.as_str()),
            ("c\n", "ab")
        );
        assert_eq!(output.error_output, "ab");

        let started_at = Instant::now();
        let is_needed = || started_at.elapsed() < Duration::from_millis(200);
        let (result, _) = watch_script("sleep 30", &is_needed);
        assert!(result.unwrap().is_none());
        assert!(started_at.elapsed() < TERMINATION_GRACE);
    }

    /// Хук может оставить работать свой процесс: итога программы он не задерживает и сам жив.
    #[test]
    fn process_left_by_a_watched_program_does_not_hold_its_result() {
        let directory = crate::infra::util::TempDir::new("process-left");
        let marker = directory.join("done");
        let marker_name = quoted(&marker.to_string_lossy());
        let script = format!("(sleep 5; touch {marker_name}) & exit 0");
        let started_at = Instant::now();
        let (result, _) = watch_script(&script, &|| true);
        assert!(result.unwrap().unwrap().success);
        assert!(!marker.exists(), "итог ждал оставленного процесса");
        while !marker.exists() {
            assert!(started_at.elapsed() < PROBE, "оставленный процесс убит");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Программу, не уложившуюся в срок, сначала просят завершиться: она успевает убрать за собой.
    #[test]
    fn late_program_is_asked_to_end_before_it_is_killed() {
        let directory = crate::infra::util::TempDir::new("process-term");
        // Срок растёт, пока сценарий не успеет поставить `trap` до его конца.
        let run_script = |trap: &str| {
            let script = format!("trap {trap} TERM; touch готов; while :; do sleep 0.05; done");
            let ready = directory.join("готов");
            let mut limit = Duration::from_millis(300);
            while !ready.exists() {
                assert!(limit < PROBE, "сценарий не запустился");
                assert!(run("sh", &["-c", &script], Some(&directory), None, limit).is_err());
                limit *= 2;
            }
            fs::remove_file(ready).unwrap();
        };
        run_script("'touch убрано; exit'");
        assert!(directory.join("убрано").exists());
        // Кто просьбы не слышит, того убивают.
        let started_at = Instant::now();
        run_script("''");
        assert!(started_at.elapsed() < TERMINATION_GRACE + PROBE);
    }

    #[test]
    fn program_is_not_looked_for_in_the_current_folder() {
        let name = "infra::process::tests::program_is_not_looked_for_in_the_current_folder";
        if !crate::infra::util::is_rerun("PATH=:.:bin:", name) {
            return;
        }
        let project = crate::infra::util::TempDir::new("path-relative");
        fs::create_dir(project.join("bin")).unwrap();
        for file in ["rust-analyzer", "bin/rust-analyzer"] {
            fs::write(project.join(file), "#!/bin/sh\n").unwrap();
            crate::platform::set_mode(&project.join(file), 0o755).unwrap();
        }
        env::set_current_dir(&*project).unwrap();
        assert_eq!(tool("rust-analyzer", Path::new("")), None);
    }

    /// Потомок, который пережил срок, пишет дальше: его вывод читается, но не копится. Иначе он дошёл
    /// бы до предела вывода, канал закрылся бы и остановил потомка.
    #[test]
    fn output_after_the_time_limit_is_read_but_not_kept() {
        let directory = crate::infra::util::TempDir::new("process-late-output");
        let script = "setsid sh -c 'sleep 4; head -c 500000 /dev/zero && touch done' &";
        let limit = 1000;
        // Сама программа уже вышла: ждут только канала, который держит потомок.
        let result = launch(
            command_in("sh".as_ref(), &["-c", script], Some(&directory)),
            None,
            Duration::from_secs(2),
            limit,
        );
        assert!(result.is_ok(), "{result:?}");
        let started_at = Instant::now();
        while !directory.join("done").exists() {
            assert!(started_at.elapsed() < PROBE, "канал потомка закрыт");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn call_returns_the_output_the_error_or_gives_up_in_time() {
        assert_eq!(
            call("printf", &["привет"], None, None, PROBE),
            Ok("привет".into())
        );
        assert_eq!(
            call("cat", &[] as &[&str], None, Some("ввод"), PROBE),
            Ok("ввод".into())
        );
        // Ввод не помещается в канал, и программа пишет вывод, не дочитав его.
        let big = "x".repeat(1 << 20);
        assert_eq!(
            call("cat", &[] as &[&str], None, Some(&big), PROBE).map(|output| output.len()),
            Ok(big.len())
        );
        assert_eq!(
            call("sh", &["-c", "echo плохо >&2; exit 3"], None, None, PROBE),
            Err(Failure::new(Phrase::ProgramFailed("sh".into()), "плохо"))
        );
        assert!(call("нет-такой-программы", &[] as &[&str], None, None, PROBE).is_err());
        let started_at = Instant::now();
        let timed_out = call("sleep", &["30"], None, None, Duration::from_millis(200));
        assert_eq!(timed_out, Err(Phrase::NoAnswerIn("0.2".into()).into()));
        assert!(started_at.elapsed() < Duration::from_secs(5));
        // Потомок, который держит канал вывода, убивается вместе с группой, поэтому ответ приходит
        // вовремя.
        let started_at = Instant::now();
        let killed = call(
            "sh",
            &["-c", "sleep 30 & wait"],
            None,
            None,
            Duration::from_millis(200),
        );
        assert!(killed.is_err());
        assert!(started_at.elapsed() < Duration::from_secs(5));
        // Программа вышла, а фоновый потомок держит канал: срок не меняется, вывод - то, что успели
        // прочитать.
        let started_at = Instant::now();
        let output = call(
            "sh",
            &["-c", "echo готово; sleep 30 &"],
            None,
            None,
            Duration::from_secs(2),
        );
        assert_eq!(output, Ok("готово\n".into()));
        assert!(started_at.elapsed() < PROBE);
    }

    /// Если программа запущена с отключённым `SIGCHLD`, это наследуют её потомки, и ядро не хранит
    /// их кодов выхода. Тест запускает себя в таком процессе; ключ `--ignore-signal` есть у `env` из
    /// GNU coreutils 8.31 и новее.
    #[test]
    fn unknown_exit_is_not_taken_for_a_timeout() {
        let name = "infra::process::tests::unknown_exit_is_not_taken_for_a_timeout";
        if !crate::infra::util::is_rerun("exec env --ignore-signal=CHLD", name) {
            return;
        }
        let error = call("true", &[] as &[&str], None, None, PROBE).unwrap_err();
        let program = shown("true");
        assert!(
            error
                .to_string()
                .contains(&*Phrase::ExitUnknown(program).to_string()),
            "{error}"
        );
    }

    #[test]
    fn endless_output_is_cut_at_the_cap_and_the_program_killed() {
        let started_at = Instant::now();
        let result = launch(Command::new("yes"), None, PROBE, 1 << 20);
        assert_eq!(result.unwrap_err().to_string(), "yes: вывод больше 1 МБ");
        assert!(started_at.elapsed() < Duration::from_secs(5));
    }
}
