//! Лог в файл через фоновый поток.

use std::{
    fmt::Arguments,
    fs::{self, File, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::{
        OnceLock,
        mpsc::{self, Sender},
    },
    time::{SystemTime, UNIX_EPOCH},
};

/// Размер файла лога, после которого он начинается заново; прежний остаётся рядом как `.old`.
const MAX_LOG_SIZE: u64 = 1 << 20;

/// Предел строки лога, байт: от длинной остаётся начало и пометка с полной длиной.
const MAX_LOG_LINE: usize = 16 << 10;

enum Message {
    Line(String),
    /// Дописать всё полученное и сообщить об этом.
    Flush(Sender<()>),
}

static WRITER: OnceLock<Sender<Message>> = OnceLock::new();

/// Запускает поток, пишущий лог в файл `pepe.log` каталога состояния `state`: UI-поток диска не
/// ждёт.
pub fn start(state: Option<PathBuf>) {
    let (writer, lines) = mpsc::channel();
    if WRITER.set(writer).is_err() {
        return;
    }
    crate::infra::panics::spawn(crate::infra::panics::LOG_THREAD, move || {
        let path = state.map(|state| state.join("pepe.log"));
        let reopen = || path.as_deref().and_then(open);
        let mut file = reopen();
        for message in lines {
            match (message, &mut file) {
                (Message::Line(line), Some((log, size))) => {
                    // Лог, который не удалось дописать, работе редактора не мешает.
                    let _ = writeln!(log, "{line}");
                    *size += line.len() as u64 + 1;
                    if *size > MAX_LOG_SIZE {
                        file = reopen();
                    }
                }
                (Message::Flush(done), _) => {
                    let _ = done.send(());
                }
                (Message::Line(_), None) => {}
            }
        }
    });
}

/// Дожидается записи всех строк: перед выходом из процесса.
pub fn flush() {
    let (done, wait) = mpsc::channel();
    if let Some(writer) = WRITER.get()
        && writer.send(Message::Flush(done)).is_ok()
    {
        let _ = wait.recv();
    }
}

/// Добавляет строку в лог: время UTC и текст. До `start` ничего не делает.
pub fn write(message: Arguments) {
    if let Some(writer) = WRITER.get() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let line = cut(format!(
            "{} {message}",
            stamp(now.as_secs(), now.subsec_millis())
        ));
        // Ошибка отправки означает, что поток лога уже завершён.
        let _ = writer.send(Message::Line(line));
    }
}

/// Пишет строку в лог: `log!("открыт {}", path.display())`.
#[macro_export]
macro_rules! log {
    ($($part:tt)*) => {
        $crate::infra::log::write(format_args!($($part)*))
    };
}

/// Строка не длиннее `MAX_LOG_LINE` байт: длинная - начало и полная длина.
fn cut(mut line: String) -> String {
    if line.len() <= MAX_LOG_LINE {
        return line;
    }
    let full = line.len();
    line.truncate(line.floor_char_boundary(MAX_LOG_LINE));

    format!("{line}… ({full} B)")
}

/// Открывает лог `path` на дописывание, отложив переполненный; второе - размер файла.
fn open(path: &std::path::Path) -> Option<(File, u64)> {
    fs::create_dir_all(path.parent()?).ok()?;
    if fs::metadata(path).is_ok_and(|file| file.len() > MAX_LOG_SIZE) {
        // Не удалось отложить старый лог - новый допишется в его конец.
        let _ = fs::rename(path, path.with_extension("log.old"));
    }

    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()?;
    // Не отложенный переполненный лог считается заново: без попытки на каждую строку.
    let size = (file.metadata()).map_or(0, |metadata| metadata.len());
    let size = if size > MAX_LOG_SIZE { 0 } else { size };

    Some((file, size))
}

/// Время `seconds` от начала 1970 года по UTC в виде "2026-12-03 00:41:07.123".
fn stamp(seconds: u64, millis: u32) -> String {
    let (year, month, day) = crate::infra::util::date(seconds);
    let time = seconds % 86400;

    format!(
        "{year}-{month:02}-{day:02} {:02}:{:02}:{:02}.{millis:03}",
        time / 3600,
        time / 60 % 60,
        time % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_is_the_utc_date_and_time() {
        assert_eq!(stamp(0, 0), "1970-01-01 00:00:00.000");
        assert_eq!(stamp(951_782_399, 7), "2000-02-28 23:59:59.007");
        assert_eq!(stamp(951_782_400, 0), "2000-02-29 00:00:00.000");
        assert_eq!(stamp(1_796_258_467, 123), "2026-12-03 00:41:07.123");
    }

    #[test]
    fn long_line_keeps_its_start_and_length() {
        assert_eq!(cut("короткая".into()), "короткая");
        let long = cut("я".repeat(MAX_LOG_LINE));
        assert!(long.len() < MAX_LOG_LINE + 32);
        assert!(
            long.ends_with(&format!("… ({} B)", MAX_LOG_LINE * 2)),
            "{long}"
        );
    }

    #[test]
    fn full_log_is_set_aside_on_open() {
        let dir = crate::infra::util::TempDir::new("log");
        let path = dir.join("pepe.log");
        fs::write(&path, vec![b'x'; MAX_LOG_SIZE as usize + 1]).unwrap();
        let (_, size) = open(&path).unwrap();

        assert_eq!(size, 0);
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
        let old = fs::metadata(path.with_extension("log.old")).unwrap().len();
        assert_eq!(old, MAX_LOG_SIZE + 1);
    }
}
