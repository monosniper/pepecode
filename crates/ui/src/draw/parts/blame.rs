//! Колонка авторов строк слева от текста: автор, дата и цвет по давности правки.

use super::Painter;
use crate::{
    blame::Blames,
    draw::{Face, PixelRect, canvas::blend},
};

impl Painter<'_> {
    /// Рисует колонку в `rect` с рядами высотой `row_height`. У каждого ряда - верх, строка файла и первый
    /// ли это ряд строки. `time_range` - время самой старой и самой новой правки файла. Автор строки
    /// `hovered_line` под указателем. Подписаны первые ряды строк и самый верхний видимый.
    pub fn authors(
        &mut self,
        rect: PixelRect,
        row_height: usize,
        (blames, time_range, hovered_line): (&Blames, (u64, u64), Option<usize>),
        rows: impl Iterator<Item = (i32, usize, bool)>,
    ) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let PixelRect { width, height, .. } = rect;
        self.out
            .fill((0.0, width as f32), 0, height, theme.background);
        let padding = PAD * scale.ui;
        for (row_index, (row_top, line, is_first_row)) in rows.enumerate() {
            let blame = (blames.get(line).and_then(Option::as_ref))
                .filter(|_| is_first_row || row_index == 0);
            let Some(blame) = blame else {
                continue;
            };
            let freshness = freshness(blame.time, time_range);
            let background = blend(theme.blame_old, theme.blame_new, (freshness * 255.0) as u32);
            self.out
                .fill((0.0, width as f32), row_top, row_height, background);
            let day = blame.date();
            let day_left = width as f32 - padding - self.fonts.width(Face::Small, &day, scale);
            self.write(
                Face::Small,
                &day,
                (day_left, scale.centered(Face::Small, row_top, row_height)),
                theme.dim,
            );
            let max_width = day_left - 2.0 * padding;
            let label = self
                .fonts
                .fit(Face::Caption, &blame.label, max_width, scale);
            let at = (padding, scale.centered(Face::Caption, row_top, row_height));
            let is_hovered = hovered_line == Some(line);
            self.out
                .text(&label, at, if is_hovered { theme.text } else { theme.dim });
            if is_hovered {
                let end = at.0 + self.width(Face::Caption, label.text());
                let top = row_top + (row_height - scale.size(3.0)) as i32;
                self.out.fill((at.0, end), top, scale.size(1.0), theme.text);
            }
        }
    }
}

/// Отступы подписей от краёв колонки и между автором и датой.
pub(crate) const PAD: f32 = 6.0;

/// Время самой старой и самой новой правки среди строк файла, у которых есть автор.
pub fn time_range(blames: &Blames) -> (u64, u64) {
    let times = blames.iter().flatten().map(|blame| blame.time);

    times.fold((u64::MAX, 0), |(oldest, newest), time| {
        (oldest.min(time), newest.max(time))
    })
}

/// Насколько свежа правка, сделанная в `time`, среди правок файла между `oldest` и `newest`: 1 -
/// самая новая, 0 - самая старая. Шкала - логарифм возраста в днях от самой новой правки, поэтому
/// день и неделя различаются так же заметно, как год и пять лет.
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
        let time_range = (0, 1000 * DAY);
        assert_eq!(freshness(1000 * DAY, time_range), 1.0);
        assert_eq!(freshness(0, time_range), 0.0);
        let week = freshness(993 * DAY, time_range);
        let year = freshness(635 * DAY, time_range);
        assert!(1.0 > week && week > year && year > 0.0);
        // Неделя от свежей правки отнимает больше трети: шкала не линейная.
        assert!(week < 0.75);
        // Если все правки сделаны в одно время, все они свежие.
        assert_eq!(freshness(5, (5, 5)), 1.0);
    }
}
