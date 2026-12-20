//! Колонка авторов строк слева от редактора.

use crate::blame::Blames;

/// Отступы подписей от краёв колонки и между автором и датой.
pub(crate) const PAD: f32 = 6.0;

/// Время самой старой и самой новой правки среди записанных строк файла.
pub(crate) fn span(blames: &Blames) -> (u64, u64) {
    let times = blames.iter().flatten().map(|written| written.time);

    times.fold((u64::MAX, 0), |(old, new), time| {
        (old.min(time), new.max(time))
    })
}

/// Свежесть правки во время `time` среди правок файла `(самая старая, самая новая)`: 1 -
/// самая новая, 0 - самая старая. Шкала - логарифм возраста в днях от самой новой правки: день
/// и неделя различаются так же заметно, как год и пять лет.
pub(crate) fn freshness(time: u64, (oldest, newest): (u64, u64)) -> f32 {
    if newest <= oldest {
        return 1.0;
    }
    let days = |seconds: u64| seconds as f32 / 86_400.0;
    let age = days(newest.saturating_sub(time));

    (1.0 - (1.0 + age).ln() / (1.0 + days(newest - oldest)).ln()).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freshness_falls_by_the_log_of_age() {
        const DAY: u64 = 86_400;
        let span = (0, 1000 * DAY);
        assert_eq!(freshness(1000 * DAY, span), 1.0);
        assert_eq!(freshness(0, span), 0.0);
        let week = freshness(993 * DAY, span);
        let year = freshness(635 * DAY, span);
        assert!(1.0 > week && week > year && year > 0.0);
        // Неделя от свежей правки отнимает больше трети: шкала не линейная.
        assert!(week < 0.75);
        // Все правки файла в одно время - все свежие.
        assert_eq!(freshness(5, (5, 5)), 1.0);
    }
}
