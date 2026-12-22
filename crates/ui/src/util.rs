//! Помощники для подписей: дата, форма слова для числа, байт символа строки.

/// Год, месяц и день (UTC) по числу секунд с начала 1970 года.
pub fn date(seconds: u64) -> (u64, u64, u64) {
    // Дни считаются от 1 марта 0000 года и делятся на эры по 400 лет: так високосный день
    // оказывается последним в году.
    let days = seconds / 86400 + 719_468;
    let (era, day_of_era) = (days / 146_097, days % 146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * march_month + 2) / 5 + 1;
    let (month, carry) = if march_month < 10 {
        (march_month + 3, 0)
    } else {
        (march_month - 9, 1)
    };

    (year_of_era + era * 400 + carry, month, day)
}

/// Форма слова для числа `count`. В `forms` стоят формы для 1, для 2-4 и для 5: "метод", "метода",
/// "методов".
pub fn plural(count: usize, forms: [&'static str; 3]) -> &'static str {
    match (count % 10, count % 100) {
        (1, last_two) if last_two != 11 => forms[0],
        (2..=4, last_two) if !(12..=14).contains(&last_two) => forms[1],
        _ => forms[2],
    }
}

/// Байт, с которого начинается символ номер `index` строки `text`. За концом строки - её длина.
pub fn byte(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(byte, _)| byte)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_counts_leap_years() {
        assert_eq!(date(0), (1970, 1, 1));
        assert_eq!(date(951_782_400), (2000, 2, 29));
    }
}
