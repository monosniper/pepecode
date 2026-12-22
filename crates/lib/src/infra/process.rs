//! Дочерние процессы: запуск со сроком и завершение вместе с группой.

use crate::text::{Phrase, UiText, t};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

/// Срок для git и других локальных программ.
pub const LOCAL_TIMEOUT: Duration = Duration::from_secs(20);

/// Предел каждого канала вывода программы в байтах: больше - программа убивается, вызов - отказ.
const OUTPUT: usize = 256 << 20;

/// Убивает процесс вместе с его группой: с обёрткой запуска и потомками. Сигналы уходят сразу,
/// а конца процессов ждёт фоновый поток.
pub fn end(mut process: Child) {
    let killer = crate::platform::kill_group(process.id());
    // Ошибка означает, что процесс уже завершился сам.
    let _ = process.kill();
    crate::infra::panics::spawn("завершение процесса", move || {
        let _ = killer.map(|mut killer| killer.wait());
        let _ = process.wait();
    });
}

/// Что сказала завершившаяся программа: успешно ли, её stdout и stderr.
pub struct ProcessOutput {
    pub success: bool,
    pub output: String,
    pub error_output: String,
}

/// Запускает программу в своей группе процессов и ждёт её и её вывода не дольше `limit`: дольше -
/// группа убивается целиком, с потомками (`ssh`, `git-remote-https`, фоновый процесс),
/// державшими каналы вывода. Программа, вышедшая в срок, - успех или отказ по её коду выхода,
/// с выводом, прочитанным к сроку.
/// Ввода с экрана она не ждёт: пароль не спрашивается ни в терминале, ни окном. `input` уходит
/// в её stdin. `Err` - не запустилась или не уложилась в срок.
pub fn run(
    program: impl AsRef<OsStr>,
    arguments: &[impl AsRef<OsStr>],
    directory: Option<&Path>,
    input: Option<&str>,
    limit: Duration,
) -> Result<ProcessOutput, String> {
    let launched = launch(program.as_ref(), arguments, directory, input, limit, OUTPUT);
    let (success, said, failed) = launched?;
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();

    Ok(ProcessOutput {
        success,
        output: text(said),
        error_output: text(failed),
    })
}

/// Вывод программы байтами, как `run` со сроком `limit`; `Err` - не запустилась, не
/// уложилась в срок или завершилась с ошибкой.
pub fn output(
    program: impl AsRef<OsStr>,
    arguments: &[impl AsRef<OsStr>],
    directory: Option<&Path>,
    limit: Duration,
) -> Result<Vec<u8>, String> {
    let program = program.as_ref();
    let (success, said, failed) = launch(program, arguments, directory, None, limit, OUTPUT)?;
    match success {
        true => Ok(said),
        false => Err(format!(
            "{}: {}",
            program.display(),
            String::from_utf8_lossy(&failed).trim()
        )),
    }
}

/// Конец программы или одного её канала вывода.
enum ProcessEnd {
    Exited(std::io::Result<std::process::ExitStatus>),
    Closed,
    /// Канал дал больше предела: читать его дальше незачем.
    Overflow,
}

/// Запуск для `run` и `output`: успех, stdout и stderr байтами; канал больше `cap` байт - отказ.
fn launch(
    program: &OsStr,
    arguments: &[impl AsRef<OsStr>],
    directory: Option<&Path>,
    input: Option<&str>,
    limit: Duration,
    cap: usize,
) -> Result<(bool, Vec<u8>, Vec<u8>), String> {
    let mut command = Command::new(program);
    crate::platform::own_group(&mut command)
        .args(arguments)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .env("SSH_ASKPASS_REQUIRE", "never");
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    let mut child = command.spawn().map_err(|error| {
        Phrase::NotStarted {
            program: &program.display(),
            error: &error,
        }
        .to_string()
    })?;
    // Конец программы и конец каждого канала вывода приходят в один канал событий.
    let (done, ends) = mpsc::channel();
    // Вывод читают отдельные потоки: заполненный канал остановил бы программу. Прочитанное
    // копится в общем буфере: его забирают, не дожидаясь конца канала.
    let read = |mut pipe: Box<dyn Read + Send>| {
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&got);
        let done = done.clone();
        crate::infra::panics::spawn("вывод процесса", move || {
            let mut chunk = [0; 8192];
            let end = loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => break ProcessEnd::Closed,
                    Ok(size) => {
                        let mut got = lock(&sink);
                        if got.len() + size > cap {
                            break ProcessEnd::Overflow;
                        }
                        got.extend_from_slice(&chunk[..size]);
                    }
                    Err(error) if error.kind() == ErrorKind::Interrupted => {}
                    Err(_) => break ProcessEnd::Closed,
                }
            };
            let _ = done.send(end);
        });

        got
    };
    let said = child.stdout.take().map(|pipe| read(Box::new(pipe)));
    let failed = child.stderr.take().map(|pipe| read(Box::new(pipe)));
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        let input = input.to_owned();
        // Программа, закрывшая ввод раньше, сообщит об ошибке сама.
        crate::infra::panics::spawn("ввод процесса", move || {
            stdin.write_all(input.as_bytes())
        });
    }
    let group = child.id();
    crate::infra::panics::spawn("ожидание процесса", move || {
        let _ = done.send(ProcessEnd::Exited(child.wait()));
    });
    let started = Instant::now();
    let mut reading = usize::from(said.is_some()) + usize::from(failed.is_some());
    let (mut status, mut overflow, mut unknown) = (None, false, None);
    while status.is_none() || reading > 0 {
        match ends.recv_timeout(limit.saturating_sub(started.elapsed())) {
            Ok(ProcessEnd::Exited(Ok(exited))) => status = Some(exited),
            Ok(ProcessEnd::Closed) => reading -= 1,
            Ok(ProcessEnd::Overflow) => {
                overflow = true;
                break;
            }
            Ok(ProcessEnd::Exited(Err(error))) => {
                unknown = Some(error);
                break;
            }
            Err(_) => break,
        }
    }
    // Не уложилась в срок, вывела слишком много или вышла, а канал вывода держит её потомок.
    if status.is_none() || reading > 0 {
        let _ = crate::platform::kill_group(group).map(|mut killer| killer.wait());
    }
    let take = |got: Option<Arc<Mutex<Vec<u8>>>>| {
        got.map_or_else(Vec::new, |got| std::mem::take(&mut *lock(&got)))
    };
    let (said, failed) = (take(said), take(failed));
    if overflow {
        return Err(Phrase::OutputOverMb {
            program: &program.display(),
            megabytes: cap >> 20,
        }
        .to_string());
    }
    if let Some(error) = unknown {
        return Err(Phrase::ExitUnknown {
            program: &program.display(),
            error: &error,
        }
        .to_string());
    }
    let status = status.ok_or_else(|| Phrase::NoAnswerIn(&limit.as_secs_f64()).to_string())?;

    Ok((status.success(), said, failed))
}

fn lock(bytes: &Mutex<Vec<u8>>) -> std::sync::MutexGuard<'_, Vec<u8>> {
    bytes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Как `run`, но успех - это вывод программы, а отказ - её сообщение об ошибке.
pub fn call(
    program: impl AsRef<OsStr>,
    arguments: &[impl AsRef<OsStr>],
    directory: Option<&Path>,
    input: Option<&str>,
    limit: Duration,
) -> Result<String, String> {
    let ran = run(program, arguments, directory, input, limit)?;
    if ran.success {
        return Ok(ran.output);
    }
    let failed = if ran.error_output.trim().is_empty() {
        ran.output
    } else {
        ran.error_output
    };

    Err(failed.trim().to_owned())
}

/// Слово команды для `sh`: с пробелами и знаками оболочки - в одинарных кавычках.
pub fn quoted(word: &str) -> String {
    let plain = |sign: char| sign.is_ascii_alphanumeric() || "-._/:@%+=,".contains(sign);
    match !word.is_empty() && word.chars().all(plain) {
        true => word.to_owned(),
        false => format!("'{}'", word.replace('\'', "'\\''")),
    }
}

/// Программа `name`: из PATH, из `~/.cargo/bin` либо из самой новой версии node под nvm.
/// Редактор, запущенный из меню приложений, каталогов nvm и cargo в PATH не получает.
pub fn tool(name: &str, home: &Path) -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    let listed = env::split_paths(&path).chain([home.join(".cargo/bin")]);
    let version = |bin: &PathBuf| {
        let name = bin
            .parent()?
            .file_name()?
            .to_str()?
            .trim_start_matches('v')
            .to_owned();

        Some(
            name.split('.')
                .map(|part| part.parse().unwrap_or(0))
                .collect::<Vec<u32>>(),
        )
    };
    let mut nvm: Vec<PathBuf> = fs::read_dir(home.join(".nvm/versions/node"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|version| version.path().join("bin"))
        .collect();
    nvm.sort_by_key(|bin| std::cmp::Reverse(version(bin)));

    listed
        .chain(nvm)
        .map(|directory| directory.join(name))
        .find(|file| file.is_file())
}

/// Команда из настроек: слова через пробел, `~/` в начале слова - домашний каталог `home`.
/// Программа по имени ищется как `tool` и встаёт полным путём; нет её - ошибка.
pub fn command(text: &str, home: &Path) -> Result<Vec<OsString>, String> {
    let expanded = crate::infra::dirs::expand_home(text, home);
    let mut words = expanded.split_whitespace();
    let program = words.next().ok_or(t(UiText::EmptyCommand))?;
    let found = match program.contains('/') {
        true => Some(PathBuf::from(program)).filter(|path| path.is_relative() || path.is_file()),
        false => tool(program, home),
    };
    let found = found.ok_or_else(|| Phrase::NoProgram(&program).to_string())?;

    Ok([found.into()]
        .into_iter()
        .chain(words.map(OsString::from))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROBE: Duration = Duration::from_secs(10);

    #[test]
    fn command_finds_its_program_and_expands_home() {
        let home = crate::infra::util::TempDir::new("command");
        fs::create_dir_all(home.join(".cargo/bin")).unwrap();
        fs::write(home.join(".cargo/bin/own-server"), "").unwrap();
        let words = |text| command(text, &home);
        let own = home.join(".cargo/bin/own-server");
        assert_eq!(
            words("own-server --stdio ~/conf").unwrap(),
            [
                own.as_os_str(),
                "--stdio".as_ref(),
                home.join("conf").as_os_str()
            ]
        );
        assert_eq!(words("~/.cargo/bin/own-server").unwrap(), [own.as_os_str()]);
        assert_eq!(
            words("no-such-program-x").unwrap_err(),
            "нет программы no-such-program-x"
        );
        assert!(words("~/.cargo/bin/missing").is_err());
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
        // Ввод больше канала: программа пишет вывод, не дочитав его.
        let big = "x".repeat(1 << 20);
        assert_eq!(
            call("cat", &[] as &[&str], None, Some(&big), PROBE).map(|said| said.len()),
            Ok(big.len())
        );
        assert_eq!(
            call("sh", &["-c", "echo плохо >&2; exit 3"], None, None, PROBE),
            Err("плохо".into())
        );
        assert!(call("нет-такой-программы", &[] as &[&str], None, None, PROBE).is_err());
        let started = Instant::now();
        let slow = call("sleep", &["30"], None, None, Duration::from_millis(200));
        assert_eq!(slow, Err("нет ответа за 0.2 с".into()));
        assert!(started.elapsed() < Duration::from_secs(5));
        // Потомок, державший канал вывода, убивается вместе с группой: ответ - вовремя.
        let started = Instant::now();
        let held = call(
            "sh",
            &["-c", "sleep 30 & wait"],
            None,
            None,
            Duration::from_millis(200),
        );
        assert!(held.is_err());
        assert!(started.elapsed() < Duration::from_secs(5));
        // Программа вышла, а фоновый потомок держит канал: срок тот же, вывод - прочитанный.
        let started = Instant::now();
        let left = call(
            "sh",
            &["-c", "echo готово; sleep 30 &"],
            None,
            None,
            Duration::from_millis(200),
        );
        assert_eq!(left, Ok("готово\n".into()));
        assert!(started.elapsed() < Duration::from_secs(2));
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
            let said = call("sh", &["-c", &command], None, None, PROBE);
            assert_eq!(said.as_deref(), Ok(word));
        }
    }

    /// Программа, запущенная с отключённым `SIGCHLD`, передаёт это потомкам: ядро не хранит для них
    /// кодов выхода. Тест повторяет себя в таком процессе.
    #[test]
    fn unknown_exit_is_not_taken_for_a_timeout() {
        let name = "infra::process::tests::unknown_exit_is_not_taken_for_a_timeout";
        if !crate::infra::util::rerun_after("exec env --ignore-signal=CHLD", name) {
            return;
        }
        let refused = call("true", &[] as &[&str], None, None, PROBE).unwrap_err();
        assert!(refused.contains("true"), "{refused}");
        assert!(!refused.contains("нет ответа"), "{refused}");
    }

    #[test]
    fn endless_output_is_cut_at_the_cap_and_the_program_killed() {
        let started = Instant::now();
        let flood = launch("yes".as_ref(), &[] as &[&str], None, None, PROBE, 1 << 20);
        assert_eq!(flood.err(), Some("yes: вывод больше 1 МБ".into()));
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
