//! Лог в файл через фоновый поток и каталог состояния редактора.

use std::{
    env,
    fmt::Arguments,
    fs::{self, File, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::{
        OnceLock,
        mpsc::{self, Sender},
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

/// Размер файла лога, после которого он начинается заново; прежний остаётся рядом как `.old`.
const LIMIT: u64 = 1 << 20;

enum Message {
    Line(String),
    /// Дописать всё полученное и сообщить об этом.
    Flush(Sender<()>),
}

static WRITER: OnceLock<Sender<Message>> = OnceLock::new();

/// Каталог состояния редактора: `$XDG_STATE_HOME/pepe`, по умолчанию `~/.local/state/pepe`.
pub fn state() -> Option<PathBuf> {
    let state = env::var_os("XDG_STATE_HOME").map(PathBuf::from);
    let state = state.or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".local/state")))?;

    Some(state.join("pepe"))
}

/// Запускает поток, пишущий лог в файл `pepe.log` каталога состояния: UI-поток диска не ждёт.
/// Паника попадает в лог до завершения процесса.
pub fn start() {
    let (writer, lines) = mpsc::channel();
    if WRITER.set(writer).is_err() {
        return;
    }
    thread::spawn(move || {
        let mut file = open();
        for message in lines {
            match (message, &mut file) {
                (Message::Line(line), Some((log, size))) => {
                    // Лог, который не удалось дописать, работе редактора не мешает.
                    let _ = writeln!(log, "{line}");
                    *size += line.len() as u64 + 1;
                    if *size > LIMIT {
                        file = open();
                    }
                }
                (Message::Flush(done), _) => {
                    let _ = done.send(());
                }
                (Message::Line(_), None) => {}
            }
        }
    });
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        write(format_args!("паника: {panic}"));
        flush();
        default(panic);
    }));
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
        let line = format!("{} {message}", stamp(now.as_secs(), now.subsec_millis()));
        // Ошибка отправки означает, что поток лога уже завершён.
        let _ = writer.send(Message::Line(line));
    }
}

/// Пишет строку в лог: `log!("открыт {}", path.display())`.
macro_rules! log {
    ($($part:tt)*) => {
        $crate::log::write(format_args!($($part)*))
    };
}

/// Открывает лог на дописывание, отложив переполненный; второе - размер файла.
fn open() -> Option<(File, u64)> {
    let path = state()?.join("pepe.log");
    fs::create_dir_all(path.parent()?).ok()?;
    if fs::metadata(&path).is_ok_and(|file| file.len() > LIMIT) {
        // Не удалось отложить старый лог - новый допишется в его конец.
        let _ = fs::rename(&path, path.with_extension("log.old"));
    }

    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()?;
    // Не отложенный переполненный лог считается заново: без попытки на каждую строку.
    let size = (file.metadata()).map_or(0, |metadata| metadata.len());
    let size = if size > LIMIT { 0 } else { size };

    Some((file, size))
}

/// Время `seconds` от начала 1970 года по UTC в виде "2026-12-03 00:41:07.123".
fn stamp(seconds: u64, millis: u32) -> String {
    let (year, month, day) = date(seconds);
    let time = seconds % 86400;

    format!(
        "{year}-{month:02}-{day:02} {:02}:{:02}:{:02}.{millis:03}",
        time / 3600,
        time / 60 % 60,
        time % 60
    )
}

/// Год, месяц и день (UTC) по числу секунд с начала 1970 года.
pub fn date(seconds: u64) -> (u64, u64, u64) {
    // Дата по числу дней: счёт от 1 марта 0000 года, в эрах по 400 лет.
    let shifted = seconds / 86400 + 719_468;
    let (era, day_of_era) = (shifted / 146_097, shifted % 146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month + 2) / 5 + 1;
    let (month, carry) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };

    (year_of_era + era * 400 + carry, month, day)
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
}
