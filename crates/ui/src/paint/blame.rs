//! Колонка авторов строк слева от редактора.

use pepe_core::Editor;

use super::{
    Face, Painter,
    kit::{Area, Canvas, blend},
    line_height,
};
use crate::blame::{Blames, date};

/// Отступы подписей от краёв колонки и между автором и датой.
const PAD: f32 = 6.0;

/// Время самой старой и самой новой правки среди записанных строк файла.
fn span(blames: &Blames) -> (u64, u64) {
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

impl Painter {
    /// Рисует колонку авторов строк слева от редактора `editor`: у каждой строки - автор и дата
    /// правки. `blames` - по записи на строку файла.
    pub fn authors(&mut self, canvas: &mut Canvas, scale: f32, blames: &Blames, editor: &Editor) {
        let top = editor.top();
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.background);
        let line_height = line_height(scale);
        let (first, hidden) = super::rows_from(top, line_height);
        let rows = (height + hidden).div_ceil(line_height);
        let pad = PAD * scale;
        let shown = (first..(first + rows).min(editor.rows())).map(|row| editor.line_at(row));
        let span = span(blames);
        let mut above = None;
        for (place, line) in shown.enumerate() {
            let y = (place * line_height) as i32 - hidden as i32;
            // Высокая строка (оформленный докблок) подписана в первом своём ряду.
            let written = (blames.get(line).and_then(Option::as_ref))
                .filter(|_| above.replace(line) != Some(line));
            // Подложка по давности правки только у строки со сведениями blame.
            if let Some(written) = written {
                let fresh = freshness(written.time, span);
                let tint = blend(theme.blame_old, theme.blame_new, (fresh * 255.0) as u32);
                canvas.fill(0.0, width as f32, y, line_height, tint);
            }
            if line == editor.cursor().line {
                canvas.fill(0.0, width as f32, y, line_height, theme.current);
            }
            let Some(written) = written else {
                continue;
            };
            let day = date(written.time);
            let day_width = self.measure(Face::Small, &day, scale);
            let day_left = width as f32 - pad - day_width;
            let day_top = Face::Small.centered(y, line_height, scale);
            self.write(
                canvas,
                scale,
                Face::Small,
                &day,
                (day_left, day_top),
                theme.dim,
            );
            let room = day_left - 2.0 * pad;
            let label = self.fit(Face::Caption, &written.label, room, scale);
            let at = (pad, Face::Caption.centered(y, line_height, scale));
            self.write(canvas, scale, Face::Caption, &*label, at, theme.dim);
        }
    }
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

    #[test]
    fn every_line_of_one_commit_is_signed() {
        let mut painter = Painter::new();
        let editor = super::super::tests::editor("signed", "a\nb\nc\n");
        let written = std::sync::Arc::new(crate::blame::Blame {
            author: "Мария Котова".into(),
            time: 0,
            summary: String::new(),
            label: "М. Котова".into(),
        });
        let blames = vec![Some(written.clone()), Some(written.clone()), Some(written)];
        let (width, height) = (160, 3 * line_height(1.0));
        let mut pixels = vec![0; width * height];
        let area = Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        painter.authors(
            &mut Canvas::new(&mut pixels, width, area),
            1.0,
            &blames,
            &editor,
        );
        // Строка курсора - первая; у второй и третьей на подложке тоже есть подпись.
        let line = line_height(1.0);
        for row in 1..3 {
            let rows = &pixels[row * line * width..(row + 1) * line * width];
            let ground = rows[0];
            assert!(
                rows.iter().filter(|&&pixel| pixel != ground).count() > 20,
                "строка {row}"
            );
        }
    }

    #[test]
    fn line_without_blame_has_no_tint() {
        let mut painter = Painter::new();
        let editor = super::super::tests::editor("untinted", "a\nb\nc");
        let at = |time| {
            Some(std::sync::Arc::new(crate::blame::Blame {
                author: "Мария Котова".into(),
                time,
                summary: String::new(),
                label: "М. Котова".into(),
            }))
        };
        let blames = vec![at(0), at(1000 * 86_400), None];
        let line = line_height(1.0);
        let (width, height) = (160, 4 * line);
        let mut pixels = vec![0; width * height];
        let area = Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        painter.authors(
            &mut Canvas::new(&mut pixels, width, area),
            1.0,
            &blames,
            &editor,
        );
        let ground = painter.theme.background;
        let pixel = |row: usize| pixels[row * line * width + 1];
        // Свежая правка на подложке; строка без сведений и строка после конца - на фоне.
        assert_ne!(pixel(1), ground);
        assert_eq!(pixel(2), ground);
        assert_eq!(pixel(3), ground);
    }
}
