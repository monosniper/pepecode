//! Журнал редактора: строки пишет в файл фоновый поток.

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

/// Предел строки лога в байтах: от более длинной остаются начало и пометка с полной длиной.
const MAX_LOG_LINE: usize = 16 << 10;

enum Message {
    Line(String),
    /// Дописать все полученные строки и ответить.
    Flush(Sender<()>),
}

static WRITER: OnceLock<Sender<Message>> = OnceLock::new();

/// Запускает поток, который пишет лог в файл `pepe.log` каталога состояния `state`, чтобы UI-поток
/// не ждал диска.
pub fn start(state: Option<PathBuf>) {
    let (writer, messages) = mpsc::channel();
    if WRITER.set(writer).is_err() {
        return;
    }
    crate::infra::panics::spawn(crate::infra::panics::LOG_THREAD, move || {
        let path = state.map(|state| state.join("pepe.log"));
        let reopen = || path.as_deref().and_then(open);
        let mut file = reopen();
        for message in messages {
            match (message, &mut file) {
                (Message::Line(line), Some((log, size))) => {
                    // Если строка не записалась, редактор работает дальше.
                    let _ = writeln!(log, "{line}");
                    *size += line.len() as u64 + 1;
                    if *size > MAX_LOG_SIZE {
                        file = reopen();
                    }
                }
                (Message::Flush(reply), _) => {
                    let _ = reply.send(());
                }
                (Message::Line(_), None) => {}
            }
        }
    });
}

/// Дожидается записи всех строк; вызывается перед выходом из процесса.
pub fn flush() {
    let (reply, answer) = mpsc::channel();
    if let Some(writer) = WRITER.get()
        && writer.send(Message::Flush(reply)).is_ok()
    {
        let _ = answer.recv();
    }
}

/// Добавляет в лог строку с временем UTC и текстом. До вызова `start` ничего не делает.
pub fn write(message: Arguments) {
    if let Some(writer) = WRITER.get() {
        let since_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let line = cut(format!(
            "{} {message}",
            stamp(since_epoch.as_secs(), since_epoch.subsec_millis())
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

/// Укорачивает строку до `MAX_LOG_LINE` байт и дописывает её полную длину; короткую не меняет.
fn cut(mut line: String) -> String {
    if line.len() <= MAX_LOG_LINE {
        return line;
    }
    let full_length = line.len();
    line.truncate(line.floor_char_boundary(MAX_LOG_LINE));

    format!("{line}… ({full_length} B)")
}

/// Открывает лог `path` на дописывание и возвращает файл и его размер. Переполненный лог сначала
/// переименовывает.
fn open(path: &std::path::Path) -> Option<(File, u64)> {
    fs::create_dir_all(path.parent()?).ok()?;
    if fs::metadata(path).is_ok_and(|metadata| metadata.len() > MAX_LOG_SIZE) {
        // Если переименовать старый лог не удалось, новые строки допишутся в его конец.
        let _ = fs::rename(path, path.with_extension("log.old"));
    }

    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()?;
    // У лога, который не удалось переименовать, размер считается с нуля, иначе переименование
    // повторялось бы на каждой строке.
    let size = (file.metadata()).map_or(0, |metadata| metadata.len());
    let size = if size > MAX_LOG_SIZE { 0 } else { size };

    Some((file, size))
}

/// Время `seconds` от начала 1970 года по UTC в виде "2026-12-03 00:41:07.123".
fn stamp(seconds: u64, millis: u32) -> String {
    let (year, month, day) = crate::infra::util::date(seconds);
    let day_seconds = seconds % 86400;

    format!(
        "{year}-{month:02}-{day:02} {:02}:{:02}:{:02}.{millis:03}",
        day_seconds / 3600,
        day_seconds / 60 % 60,
        day_seconds % 60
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
        let line = cut("я".repeat(MAX_LOG_LINE));
        assert!(line.len() < MAX_LOG_LINE + 32);
        assert!(
            line.ends_with(&format!("… ({} B)", MAX_LOG_LINE * 2)),
            "{line}"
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
        let old_size = fs::metadata(path.with_extension("log.old")).unwrap().len();
        assert_eq!(old_size, MAX_LOG_SIZE + 1);
    }
}
