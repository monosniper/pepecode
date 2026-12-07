//! Общие помощники: календарь, защита от паники разборщика чужих данных, путь после переезда.

use std::path::{Path, PathBuf};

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

/// Выполняет разбор чужого файла: паника разборщика становится ошибкой `failure`, а поток,
/// открывающий файл, доходит до конца.
pub fn guarded<T>(failure: &str, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));

    done.unwrap_or_else(|_| Err(failure.to_owned()))
}

/// Путь `path` после переезда `old` в `new`; `None` - путь не внутри `old`.
pub fn moved(path: &Path, old: &Path, new: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(old).ok()?;

    // Путь самого файла совпадает с прежним целиком: остатка нет.
    Some(match rest.as_os_str().is_empty() {
        true => new.to_owned(),
        false => new.join(rest),
    })
}

/// Форма слова для числа `count`: `forms` - для 1, для 2-4 и для 5 ("метод", "метода",
/// "методов").
pub fn plural(count: usize, forms: [&'static str; 3]) -> &'static str {
    match (count % 10, count % 100) {
        (1, hundred) if hundred != 11 => forms[0],
        (2..=4, hundred) if !(12..=14).contains(&hundred) => forms[1],
        _ => forms[2],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_counts_leap_years() {
        assert_eq!(date(0), (1970, 1, 1));
        assert_eq!(date(951_782_400), (2000, 2, 29));
    }

    #[test]
    fn panic_becomes_failure() {
        let failed: Result<(), String> = guarded("упал", || panic!("x"));
        assert_eq!(failed, Err("упал".into()));
    }
}
