//! Журнал редактора: строки пишет в файл фоновый поток. В режиме отладки сюда же идут подробности
//! (`debug_log!`), которых обычно нет.

use std::{
    fmt::Arguments,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use super::secrets::without_secrets;

/// Файл журнала в каталоге состояния.
pub const FILE_NAME: &str = "pepe.log";

/// Размер файла лога, после которого он начинается заново; прежний остаётся рядом как `.old`.
const MAX_LOG_SIZE: u64 = 1 << 20;

/// То же в режиме отладки: обмен с сервером языка заполнил бы обычный лог за секунды.
const MAX_DEBUG_LOG_SIZE: u64 = 64 << 20;

/// Предел строки лога в байтах: от более длинной остаются начало и пометка с полной длиной.
pub const MAX_LOG_LINE: usize = 16 << 10;

enum Message {
    Line(String),
    /// Дописать все полученные строки и ответить.
    Flush(Sender<()>),
}

static WRITER: OnceLock<Sender<Message>> = OnceLock::new();

/// Файл лога и прежний лог рядом с ним: путь, с которым лог открыт, и он же без ссылок.
static FILES: OnceLock<Vec<PathBuf>> = OnceLock::new();

static IS_DEBUG: AtomicBool = AtomicBool::new(false);

/// Переменная окружения, которая со значением `1` включает режим отладки.
const DEBUG_VARIABLE: &str = "PEPE_DEBUG";

/// Включает режим отладки, если о нём просит ключ (`is_asked`) или переменная окружения. Зовётся до
/// `start`.
pub fn set_debug(is_asked: bool) {
    let is_in_environment = || std::env::var_os(DEBUG_VARIABLE).is_some_and(|value| value == "1");
    IS_DEBUG.store(is_asked || is_in_environment(), Ordering::Relaxed);
}

pub fn is_debug() -> bool {
    IS_DEBUG.load(Ordering::Relaxed)
}

/// Передаёт режим отладки редактору, который запустит `command`.
pub fn pass_debug(command: &mut Command) {
    if is_debug() {
        command.env(DEBUG_VARIABLE, "1");
    }
}

/// Файл ли это самого лога.
pub fn is_own_file(path: &Path) -> bool {
    (FILES.get()).is_some_and(|files| files.iter().any(|file| file == path))
}

fn max_size() -> u64 {
    match is_debug() {
        true => MAX_DEBUG_LOG_SIZE,
        false => MAX_LOG_SIZE,
    }
}

/// Запускает поток, который пишет лог в файл `FILE_NAME` каталога состояния `state`, чтобы UI-поток
/// не ждал диска.
pub fn start(state: Option<PathBuf>) {
    let (writer, messages) = mpsc::channel();
    if WRITER.set(writer).is_err() {
        return;
    }
    if is_debug() {
        let real_state = state.as_deref().and_then(|state| state.canonicalize().ok());
        let directories = state.iter().chain(&real_state);
        let files = directories.flat_map(|it| [it.join(FILE_NAME), it.join("pepe.log.old")]);
        let _ = FILES.set(files.collect());
    }
    crate::infra::panics::spawn(crate::infra::panics::LOG_THREAD, move || {
        let path = state.map(|state| state.join(FILE_NAME));
        let reopen = || path.as_deref().and_then(|path| open(path, max_size()));
        let mut file = reopen();
        for message in messages {
            match (message, &mut file) {
                (Message::Line(line), Some((log, size))) => {
                    // Если строка не записалась, редактор работает дальше.
                    let _ = writeln!(log, "{line}");
                    *size += line.len() as u64 + 1;
                    if *size > max_size() {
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

/// Добавляет в лог строку с временем UTC и текстом, вырезав из него секреты. До вызова `start`
/// ничего не делает.
pub fn write(message: Arguments) {
    if WRITER.get().is_some() {
        write_clean(&without_secrets(&message.to_string()));
    }
}

/// Добавляет в лог строку с текстом `message`, в котором секретов уже нет.
fn write_clean(message: &str) {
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

/// Пишет строку отладки с меткой части `part`: `lsp >`, `work`, `git`. Секреты вырезает, переводы
/// строк записывает как `\n`. Зовётся через `debug_log!`.
pub fn write_debug(part: &str, message: Arguments) {
    let message = without_secrets(&message.to_string())
        .replace('\n', "\\n")
        .replace('\r', "\\r");
    write_clean(&format!("{part} {message}"));
}

/// Пишет строку в лог только в режиме отладки: `debug_log!("git", "код {code}")`. В обычном режиме
/// не вычисляет и аргументов.
#[macro_export]
macro_rules! debug_log {
    ($part:expr, $($message:tt)*) => {
        if $crate::infra::log::is_debug() {
            $crate::infra::log::write_debug($part, format_args!($($message)*))
        }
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

/// Открывает лог `path` на дописывание и возвращает файл и его размер. Лог больше `max_size` сначала
/// переименовывает.
fn open(path: &Path, max_size: u64) -> Option<(File, u64)> {
    fs::create_dir_all(path.parent()?).ok()?;
    if fs::metadata(path).is_ok_and(|metadata| metadata.len() > max_size) {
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
    let size = if size > max_size { 0 } else { size };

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

    /// Секрет вырезается из всякой строки: ошибка git называет адрес вместе с паролем.
    #[test]
    fn ordinary_line_has_no_secrets() {
        let name = "infra::log::tests::ordinary_line_has_no_secrets";
        if !crate::infra::util::is_rerun("", name) {
            return;
        }
        let state = crate::infra::util::TempDir::new("log-secrets");
        start(Some(state.to_path_buf()));
        log!("не скачано: https://oauth2:Zx81secret@gitlab.com/a/b.git");
        flush();
        let text = fs::read_to_string(state.join(FILE_NAME)).unwrap();
        assert!(text.contains("https://***gitlab.com/a/b.git"), "{text}");
        assert!(!text.contains("Zx81secret"), "{text}");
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
        let (_, size) = open(&path, MAX_LOG_SIZE).unwrap();

        assert_eq!(size, 0);
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
        let old_size = fs::metadata(path.with_extension("log.old")).unwrap().len();
        assert_eq!(old_size, MAX_LOG_SIZE + 1);
    }
}
