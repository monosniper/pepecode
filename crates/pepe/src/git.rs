//! Чтение git: чья строка (blame).
//! Только разбор текста; команды `git` запускают фоновые потоки окна.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Кто и когда последним менял строку.
#[derive(Clone, Debug, PartialEq)]
pub struct Blame {
    pub author: String,
    /// Время правки: секунды с начала 1970 года.
    pub time: u64,
    pub summary: String,
}

/// Разбирает вывод `git blame --porcelain`: по записи на каждую строку файла, `None` - строка
/// ещё не записана в историю.
pub fn blame(porcelain: &str) -> Vec<Option<Blame>> {
    let mut commits: Vec<(&str, Blame)> = Vec::new();
    let mut lines = Vec::new();
    let mut current = "";
    for line in porcelain.lines() {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        let known = commits.iter_mut().rev().find(|(hash, _)| *hash == current);
        match (key, known) {
            // Строка с текстом файла завершает запись о строке.
            _ if line.starts_with('\t') => {
                let known = commits.iter().rev().find(|(hash, _)| *hash == current);
                let committed = !current.bytes().all(|byte| byte == b'0');
                lines.push(known.filter(|_| committed).map(|(_, blame)| blame.clone()));
            }
            ("author", Some((_, blame))) => blame.author = value.to_owned(),
            ("author-time", Some((_, blame))) => blame.time = value.parse().unwrap_or(0),
            ("summary", Some((_, blame))) => blame.summary = value.to_owned(),
            // Заголовок записи: хеш из 40 знаков и номера строк.
            (hash, _) if hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) => {
                current = hash;
                if !commits.iter().any(|(known, _)| *known == hash) {
                    let empty = Blame {
                        author: String::new(),
                        time: 0,
                        summary: String::new(),
                    };
                    commits.push((hash, empty));
                }
            }
            _ => {}
        }
    }

    lines
}

/// Сколько времени прошло с `time` до `now` словами: "5 минут назад", "3 дня назад".
pub fn ago(time: u64, now: SystemTime) -> String {
    let now = now
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs();
    let passed = now.saturating_sub(time);
    let (count, forms) = match passed {
        0..60 => return "только что".into(),
        60..3600 => (passed / 60, ["минуту", "минуты", "минут"]),
        3600..86_400 => (passed / 3600, ["час", "часа", "часов"]),
        86_400..2_592_000 => (passed / 86_400, ["день", "дня", "дней"]),
        2_592_000..31_536_000 => (passed / 2_592_000, ["месяц", "месяца", "месяцев"]),
        _ => (passed / 31_536_000, ["год", "года", "лет"]),
    };
    // Форма слова по числу: 1 час, 2 часа, 5 часов, 11 часов, 21 час.
    let form = match (count % 10, count % 100) {
        (_, 11..=14) => forms[2],
        (1, _) => forms[0],
        (2..=4, _) => forms[1],
        _ => forms[2],
    };

    format!("{count} {form} назад")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blame_follows_repeated_commits_and_skips_uncommitted_lines() {
        let first = "a".repeat(40);
        let porcelain = format!(
            "{first} 1 1 2\nauthor Равиль\nauthor-mail <r@x>\nauthor-time 1700000000\nsummary Первый коммит\nfilename a.rs\n\tfn main() {{\n\
             {first} 2 2\n\t}}\n\
             {zero} 3 3 1\nauthor Not Committed Yet\nauthor-time 1700000500\nsummary Version of a.rs\n\tновая строка\n",
            zero = "0".repeat(40)
        );
        let lines = blame(&porcelain);

        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], lines[1]);
        let line = lines[0].as_ref().unwrap();
        assert_eq!(
            (line.author.as_str(), line.time, line.summary.as_str()),
            ("Равиль", 1_700_000_000, "Первый коммит")
        );
        assert_eq!(lines[2], None);
        assert_eq!(blame(""), []);
    }

    #[test]
    fn elapsed_time_is_worded_in_russian() {
        let now = UNIX_EPOCH + Duration::from_secs(100_000_000);
        let ago = |passed: u64| ago(100_000_000 - passed, now);

        assert_eq!(ago(5), "только что");
        assert_eq!(ago(60), "1 минуту назад");
        assert_eq!(ago(3 * 60), "3 минуты назад");
        assert_eq!(ago(11 * 3600), "11 часов назад");
        assert_eq!(ago(21 * 3600), "21 час назад");
        assert_eq!(ago(2 * 86_400), "2 дня назад");
        assert_eq!(ago(40 * 86_400), "1 месяц назад");
        assert_eq!(ago(5 * 31_536_000 / 10), "6 месяцев назад");
        // Время из будущего (часы сбились) не даёт отрицательного срока.
        assert_eq!(super::ago(200_000_000, now), "только что");
    }
}
