//! Автор и дата строк файла для колонки авторов.

use std::sync::Arc;

use crate::text::Phrase;

/// Кто и когда последним менял строку.
#[derive(Clone, Debug, PartialEq)]
pub struct Blame {
    pub author: String,
    /// Время правки: секунды с начала 1970 года.
    pub time: u64,
    /// Часовой пояс автора: на сколько секунд его время впереди UTC.
    pub utc_offset: i64,
    pub summary: String,
    /// Подпись в колонке авторов: автор, имя сокращено до первой буквы.
    pub label: String,
}

/// Записи о строках файла: по записи на строку, `None` - строка ещё не записана в историю.
/// Строки одного коммита делят одну запись.
pub type Blames = Vec<Option<Arc<Blame>>>;

impl Blame {
    /// Дата правки в часовом поясе автора.
    pub fn date(&self) -> String {
        date(self.time.saturating_add_signed(self.utc_offset))
    }
}

/// Дата (UTC) по числу секунд с начала 1970 года.
fn date(time: u64) -> String {
    let (year, month, day) = crate::util::date(time);

    Phrase::Date { year, month, day }.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_is_day_month_year() {
        assert_eq!(date(0), "01.01.1970");
        assert_eq!(date(1_709_210_000), "29.02.2024");
    }

    #[test]
    fn date_is_the_one_the_author_saw() {
        let blame = |utc_offset| Blame {
            author: String::new(),
            time: 1_709_250_000,
            utc_offset,
            summary: String::new(),
            label: String::new(),
        };
        // 23:40 29 февраля по UTC.
        assert_eq!(blame(0).date(), "29.02.2024");
        assert_eq!(blame(3 * 3600).date(), "01.03.2024");
        assert_eq!(blame(-8 * 3600).date(), "29.02.2024");
    }
}
