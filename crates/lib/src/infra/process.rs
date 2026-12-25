//! Дочерние процессы: запуск с ограничением по времени, завершение вместе с группой, поиск
//! программ.

use crate::infra::dirs::expand_home;
use crate::text::{Phrase, UiText, t};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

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

/// Складывает в `start` первые 64 КБ вывода программы. Остальное читается до конца и отбрасывается:
/// если закрыть канал раньше, программа упадёт на записи.
pub fn read_start(mut output: impl Read, start: &Mutex<Vec<u8>>) {
    const LIMIT: usize = 64 << 10;
    let mut chunk = [0; 8192];
    loop {
        match output.read(&mut chunk) {
            Ok(0) => return,
            Ok(size) => {
                let mut bytes = lock(start);
                let free = LIMIT.saturating_sub(bytes.len());
                bytes.extend_from_slice(&chunk[..size.min(free)]);
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

/// Итог завершившейся программы: успешно ли она вышла, её stdout и stderr.
pub struct ProcessOutput {
    pub success: bool,
    /// Код выхода; `None` - программу прервал сигнал.
    pub code: Option<i32>,
    pub output: String,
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
) -> Result<ProcessOutput, String> {
    let result = launch(
        program.as_ref(),
        arguments,
        directory,
        input,
        timeout,
        OUTPUT,
    );
    let (status, output, error_output) = result?;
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
    /// Программа сама завершилась с ошибкой: внутри её сообщение.
    Refused(String),
    /// Программа не запустилась, не уложилась в срок, вывела слишком много или прервана сигналом.
    Failed(String),
}

impl From<String> for OutputError {
    fn from(error: String) -> Self {
        Self::Failed(error)
    }
}

impl From<OutputError> for String {
    fn from(error: OutputError) -> Self {
        match error {
            OutputError::Refused(error) | OutputError::Failed(error) => error,
        }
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
    let (status, output, error_output) =
        launch(program, arguments, directory, None, timeout, OUTPUT)?;
    if status.success() {
        return Ok(output);
    }
    let error_text = String::from_utf8_lossy(&error_output);
    let error = format!("{}: {}", program.display(), error_text.trim());

    Err(match status.code() {
        Some(_) => OutputError::Refused(error),
        None => OutputError::Failed(error),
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
    input: Option<&str>,
    timeout: Duration,
    watch: &Watch,
) -> Result<Option<ProcessOutput>, String> {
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
    if command.get_program() == "git" {
        command.env("LANGUAGE", "en");
    }
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .env("SSH_ASKPASS_REQUIRE", "never");
}

/// Общая часть `run` и `output`: возвращает код выхода, stdout и stderr байтами. Если канал даст
/// больше `max_output` байт, возвращает ошибку.
fn launch(
    program: &OsStr,
    arguments: &[impl AsRef<OsStr>],
    directory: Option<&Path>,
    input: Option<&str>,
    timeout: Duration,
    max_output: usize,
) -> Result<(ExitStatus, Vec<u8>, Vec<u8>), String> {
    let mut command = Command::new(program);
    command.args(arguments);
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    let result = launch_command(command, input, (timeout, max_output), None)?;

    result.ok_or_else(|| Phrase::NoAnswerIn(&timeout.as_secs_f64()).to_string())
}

type RawOutput = (ExitStatus, Vec<u8>, Vec<u8>);

/// Запускает готовую команду. `None` бывает только под наблюдением: программа стала не нужна.
fn launch_command(
    mut command: Command,
    input: Option<&str>,
    (timeout, max_output): (Duration, usize),
    watch: Option<&Watch>,
) -> Result<Option<RawOutput>, String> {
    let program = command.get_program().to_owned();
    crate::platform::own_group(&mut command)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    never_ask(&mut command);
    let mut child = command.spawn().map_err(|error| {
        Phrase::NotStarted {
            program: &program.display(),
            error: &error,
        }
        .to_string()
    })?;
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
        crate::infra::panics::spawn("ввод процесса", move || {
            stdin.write_all(input.as_bytes())
        });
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
            program: &program.display(),
            megabytes: max_output >> 20,
        }
        .to_string());
    }
    if is_stopped && !status.is_some_and(|status| status.success()) {
        return Ok(None);
    }
    if let Some(error) = wait_error {
        return Err(Phrase::ExitUnknown {
            program: &program.display(),
            error: &error,
        }
        .to_string());
    }
    // Срок бывает остатком от целого числа секунд: доли при нём - шум.
    let shown_timeout = match timeout.as_secs_f64() {
        seconds if seconds > 1.0 => seconds.ceil(),
        seconds => seconds,
    };
    let status = status.ok_or_else(|| Phrase::NoAnswerIn(&shown_timeout).to_string())?;

    Ok(Some((status, output, error_output)))
}

fn lock(bytes: &Mutex<Vec<u8>>) -> std::sync::MutexGuard<'_, Vec<u8>> {
    bytes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// То же, что `run`, но при успехе возвращает вывод программы, а при неудаче - её сообщение об
/// ошибке.
pub fn call(
    program: impl AsRef<OsStr>,
    arguments: &[impl AsRef<OsStr>],
    directory: Option<&Path>,
    input: Option<&str>,
    timeout: Duration,
) -> Result<String, String> {
    let result = run(program, arguments, directory, input, timeout)?;
    if result.success {
        return Ok(result.output);
    }
    let message = if result.error_output.trim().is_empty() {
        result.output
    } else {
        result.error_output
    };

    Err(message.trim().to_owned())
}

/// Записывает слово для команды `sh`: слово с пробелами или знаками оболочки берётся в одинарные
/// кавычки.
pub fn quoted(word: &str) -> String {
    let is_plain = |char: char| char.is_ascii_alphanumeric() || "-._/:@%+=,".contains(char);
    match !word.is_empty() && word.chars().all(is_plain) {
        true => word.to_owned(),
        false => format!("'{}'", word.replace('\'', "'\\''")),
    }
}

/// То же, что `quoted`, для пути: байты, которые не складываются в UTF-8, остаются прежними.
pub fn quoted_path(path: &Path) -> OsString {
    if let Some(path) = path.to_str() {
        return quoted(path).into();
    }
    let mut quoted_bytes = vec![b'\''];
    for &byte in crate::platform::bytes(path.as_os_str()) {
        match byte {
            b'\'' => quoted_bytes.extend(b"'\\''"),
            _ => quoted_bytes.push(byte),
        }
    }
    quoted_bytes.push(b'\'');

    crate::platform::os_string(quoted_bytes)
}

/// Ищет программу `name` в PATH, в `~/.cargo/bin` и в каталогах node под nvm, начиная с самой новой
/// версии. Редактор, запущенный из меню приложений, не получает каталоги nvm и cargo в PATH.
pub fn tool(name: &str, home: &Path) -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    // Пустой элемент PATH и `.` - текущий каталог, а он бывает и каталогом чужого проекта.
    let dirs = env::split_paths(&path)
        .chain([home.join(".cargo/bin")])
        .filter(|directory| directory.is_absolute());
    let version = |bin_dir: &PathBuf| {
        let version_name = bin_dir
            .parent()?
            .file_name()?
            .to_str()?
            .trim_start_matches('v')
            .to_owned();

        Some(
            version_name
                .split('.')
                .map(|part| part.parse().unwrap_or(0))
                .collect::<Vec<u32>>(),
        )
    };
    let mut nvm_dirs: Vec<PathBuf> = fs::read_dir(home.join(".nvm/versions/node"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path().join("bin"))
        .collect();
    nvm_dirs.sort_by_key(|bin_dir| std::cmp::Reverse(version(bin_dir)));

    dirs.chain(nvm_dirs)
        .map(|directory| directory.join(name))
        .find(|file| crate::platform::is_executable(file))
}

/// Разбирает команду из настроек: слова разделены пробелами, `~/` в начале слова означает домашний
/// каталог `home`. Программу ищет, как `tool`, и подставляет её полный путь; если её нет или путь к
/// ней относительный, возвращает ошибку: каталог проекта не должен подставлять свои программы.
pub fn command(text: &str, home: &Path) -> Result<Vec<OsString>, String> {
    let mut words = text.split_whitespace();
    let program = words.next().ok_or(t(UiText::EmptyCommand))?;
    let program_path = match program.contains('/') {
        true => Some(PathBuf::from(expand_home(program, home)))
            .filter(|path| path.is_absolute() && crate::platform::is_executable(path)),
        false => tool(program, home),
    };
    let program_path = program_path.ok_or_else(|| Phrase::NoProgram(&program).to_string())?;

    Ok([program_path.into()]
        .into_iter()
        .chain(words.map(|word| expand_home(word, home)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn command_finds_its_program_and_expands_home() {
        let home = crate::infra::util::TempDir::new("command с пробелом");
        fs::create_dir_all(home.join(".cargo/bin")).unwrap();
        let server_path = home.join(".cargo/bin/own-server");
        fs::write(&server_path, "").unwrap();
        let words = |text| command(text, &home);
        crate::platform::set_mode(&server_path, 0o644).unwrap();
        assert!(words("own-server").is_err(), "файл не исполняемый");
        crate::platform::set_mode(&server_path, 0o755).unwrap();
        assert_eq!(
            words("own-server --stdio ~/conf").unwrap(),
            [
                server_path.as_os_str(),
                "--stdio".as_ref(),
                home.join("conf").as_os_str()
            ]
        );
        assert_eq!(
            words("~/.cargo/bin/own-server").unwrap(),
            [server_path.as_os_str()]
        );
        assert_eq!(
            words("no-such-program-x").unwrap_err(),
            "нет программы no-such-program-x"
        );
        assert!(words("~/.cargo/bin/missing").is_err());
        crate::platform::set_mode(&server_path, 0o644).unwrap();
        assert!(words("~/.cargo/bin/own-server").is_err(), "не исполняемый");
    }

    /// Запускает сценарий оболочки под наблюдением: итог и куски stderr.
    fn watch_script(
        script: &str,
        is_needed: &dyn Fn() -> bool,
    ) -> (Result<Option<ProcessOutput>, String>, String) {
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
        let script = format!("(sleep 2; touch {marker_name}) & exit 0");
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
        let run_script = |script: &str| {
            let arguments = ["-c", script];

            run(
                "sh",
                &arguments,
                Some(&directory),
                None,
                Duration::from_millis(300),
            )
            .map(|_| ())
        };
        let waiting = "while :; do sleep 0.05; done";
        assert!(run_script(&format!("trap 'touch убрано; exit' TERM; {waiting}")).is_err());
        assert!(directory.join("убрано").exists());
        // Кто просьбы не слышит, того убивают.
        let started_at = Instant::now();
        assert!(run_script(&format!("trap '' TERM; {waiting}")).is_err());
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
        assert!(command("rust-analyzer", Path::new("/nonexistent")).is_err());
    }

    #[test]
    fn relative_program_path_is_refused() {
        let home = crate::infra::util::TempDir::new("command-relative");
        fs::create_dir(home.join("bin")).unwrap();
        let program = home.join("bin/claude");
        fs::write(&program, "").unwrap();
        crate::platform::set_mode(&program, 0o755).unwrap();
        assert!(command("~/bin/claude", &home).is_ok());
        let path_to_root = "../".repeat(env::current_dir().unwrap().components().count());
        let relative = format!(
            "{path_to_root}{}",
            program.strip_prefix("/").unwrap().display()
        );
        assert!(crate::platform::is_executable(Path::new(&relative)));
        for text in ["./bin/claude", "bin/claude", &relative] {
            let error = Phrase::NoProgram(&text).to_string();
            assert_eq!(command(text, &home), Err(error));
        }
    }

    /// Потомок, который пережил срок, пишет дальше: его вывод читается, но не копится. Иначе он дошёл
    /// бы до предела вывода, канал закрылся бы и остановил потомка.
    #[test]
    fn output_after_the_time_limit_is_read_but_not_kept() {
        let directory = crate::infra::util::TempDir::new("process-late-output");
        let script = "setsid sh -c 'sleep 1.5; head -c 500000 /dev/zero && touch done' &";
        let limit = 1000;
        // Сама программа уже вышла: ждут только канала, который держит потомок.
        let result = launch(
            "sh".as_ref(),
            &["-c", script],
            Some(&directory),
            None,
            Duration::from_millis(700),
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
            Err("плохо".into())
        );
        assert!(call("нет-такой-программы", &[] as &[&str], None, None, PROBE).is_err());
        let started_at = Instant::now();
        let timed_out = call("sleep", &["30"], None, None, Duration::from_millis(200));
        assert_eq!(timed_out, Err("нет ответа за 0.2 с".into()));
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
            Duration::from_millis(200),
        );
        assert_eq!(output, Ok("готово\n".into()));
        assert!(started_at.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn quoted_words_reach_the_shell_intact() {
        assert_eq!(quoted("/a/b-1.0@x"), "/a/b-1.0@x");
        for word in [
            "",
            "мой проект",
            "https://x/a?b=1&c=$d",
            "it's",
            "~",
            "a\nb",
        ] {
            let command = format!("printf %s {}", quoted(word));
            let output = call("sh", &["-c", &command], None, None, PROBE);
            assert_eq!(output.as_deref(), Ok(word));
        }
    }

    /// Если программа запущена с отключённым `SIGCHLD`, это наследуют её потомки, и ядро не хранит
    /// их кодов выхода. Тест запускает себя в таком процессе.
    #[test]
    fn unknown_exit_is_not_taken_for_a_timeout() {
        let name = "infra::process::tests::unknown_exit_is_not_taken_for_a_timeout";
        if !crate::infra::util::is_rerun("exec env --ignore-signal=CHLD", name) {
            return;
        }
        let error = call("true", &[] as &[&str], None, None, PROBE).unwrap_err();
        assert!(error.contains("true"), "{error}");
        assert!(!error.contains("нет ответа"), "{error}");
    }

    #[test]
    fn endless_output_is_cut_at_the_cap_and_the_program_killed() {
        let started_at = Instant::now();
        let result = launch("yes".as_ref(), &[] as &[&str], None, None, PROBE, 1 << 20);
        assert_eq!(result.err(), Some("yes: вывод больше 1 МБ".into()));
        assert!(started_at.elapsed() < Duration::from_secs(5));
    }
}
