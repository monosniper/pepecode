//! Помощники для подписей: дата, байт символа строки.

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
        assert_eq!(date(978_220_800), (2000, 12, 31));
        assert_eq!(date(978_307_200), (2001, 1, 1));
        // Год, который делится на 100, но не на 400, високосным не бывает.
        assert_eq!(date(4_107_456_000), (2100, 2, 28));
        assert_eq!(date(4_107_542_400), (2100, 3, 1));
    }

    #[test]
    fn byte_of_a_char_ends_with_the_text() {
        assert_eq!([0, 1, 2, 9].map(|index| byte("аб", index)), [0, 2, 4, 4]);
    }
}
