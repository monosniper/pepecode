//! Дочерние процессы: запуск со сроком и завершение вместе с группой.

use std::{
    ffi::OsStr,
    io::{Read, Write},
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// Убивает процесс вместе с его группой: с обёрткой запуска и потомками. Сигналы уходят сразу,
/// а конца процессов ждёт фоновый поток.
pub fn end(mut process: Child) {
    let group = format!("-{}", process.id());
    // Группа, которая уже завершилась сама, - не повод писать в терминал редактора.
    let killer = Command::new("kill")
        .args(["-KILL", "--", &group])
        .stderr(Stdio::null())
        .spawn();
    // Ошибка означает, что процесс уже завершился сам.
    let _ = process.kill();
    thread::spawn(move || {
        let _ = killer.map(|mut killer| killer.wait());
        let _ = process.wait();
    });
}

/// Что сказала завершившаяся программа: успешно ли, её stdout и stderr.
pub struct Ran {
    pub success: bool,
    pub said: String,
    pub failed: String,
}

/// Запускает программу в своей группе процессов и ждёт её не дольше `limit`: дольше - группа
/// убивается целиком, с потомками (`ssh`, `git-remote-https`), державшими каналы вывода.
/// Ввода с экрана она не ждёт: пароль не спрашивается ни в терминале, ни окном. `input` уходит
/// в её stdin. `Err` - не запустилась или не уложилась в срок.
pub fn run(
    program: impl AsRef<OsStr>,
    arguments: &[impl AsRef<OsStr>],
    directory: Option<&Path>,
    input: Option<&str>,
    limit: Duration,
) -> Result<Ran, String> {
    let program = program.as_ref();
    let mut command = Command::new(program);
    command
        .process_group(0)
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
    let mut child = command
        .spawn()
        .map_err(|error| format!("не удалось запустить {}: {error}", program.display()))?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // Программа, закрывшая ввод раньше, сообщит об ошибке сама.
        let _ = stdin.write_all(input.as_bytes());
    }
    // Вывод читают отдельные потоки: заполненный канал остановил бы программу.
    let read = |mut pipe: Box<dyn Read + Send>| {
        thread::spawn(move || {
            let mut said = Vec::new();
            let _ = pipe.read_to_end(&mut said);

            String::from_utf8_lossy(&said).into_owned()
        })
    };
    let said = child.stdout.take().map(|pipe| read(Box::new(pipe)));
    let failed = child.stderr.take().map(|pipe| read(Box::new(pipe)));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < limit => thread::sleep(Duration::from_millis(20)),
            _ => {
                end(child);
                break None;
            }
        }
    };
    let join = |reader: Option<thread::JoinHandle<String>>| {
        reader
            .and_then(|reader| reader.join().ok())
            .unwrap_or_default()
    };
    let (said, failed) = (join(said), join(failed));
    let status = status.ok_or_else(|| format!("нет ответа за {} с", limit.as_secs()))?;

    Ok(Ran {
        success: status.success(),
        said,
        failed,
    })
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
        return Ok(ran.said);
    }
    let failed = if ran.failed.trim().is_empty() {
        ran.said
    } else {
        ran.failed
    };

    Err(failed.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROBE: Duration = Duration::from_secs(10);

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
        assert_eq!(
            call("sh", &["-c", "echo плохо >&2; exit 3"], None, None, PROBE),
            Err("плохо".into())
        );
        assert!(call("нет-такой-программы", &[] as &[&str], None, None, PROBE).is_err());
        let started = Instant::now();
        let slow = call("sleep", &["30"], None, None, Duration::from_millis(200));
        assert_eq!(slow, Err("нет ответа за 0 с".into()));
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
    }
}
