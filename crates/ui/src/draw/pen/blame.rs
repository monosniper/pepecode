//! Колонка авторов строк слева от текста.

use super::Pen;
use crate::{
    blame::{Blames, date},
    draw::base::{
        blend,
        vcs::blame::{PAD, freshness, span},
    },
    draw::{Area, Face},
};

impl Pen<'_> {
    /// Колонка в `area` высотой ряда `row`: у каждого ряда - верх и строка; подписан первый ряд
    /// строки (`first`) и первый видимый.
    pub fn authors(
        &mut self,
        area: Area,
        row: usize,
        blames: &Blames,
        rows: impl Iterator<Item = (i32, usize, bool)>,
    ) {
        let (theme, scale) = (&self.look.theme, self.look.scale);
        let Area { width, height, .. } = area;
        self.out
            .fill((0.0, width as f32), 0, height, theme.background);
        let pad = PAD * scale.ui;
        let span = span(blames);
        for (place, (y, line, first)) in rows.enumerate() {
            let written =
                (blames.get(line).and_then(Option::as_ref)).filter(|_| first || place == 0);
            let Some(written) = written else {
                continue;
            };
            let fresh = freshness(written.time, span);
            let tint = blend(theme.blame_old, theme.blame_new, (fresh * 255.0) as u32);
            self.out.fill((0.0, width as f32), y, row, tint);
            let day = date(written.time);
            let day_left = width as f32 - pad - self.fonts.width(Face::Small, &day, scale);
            self.write(
                Face::Small,
                &day,
                (day_left, scale.centered(Face::Small, y, row)),
                theme.dim,
            );
            let room = day_left - 2.0 * pad;
            let label = self.fonts.fit(Face::Caption, &written.label, room, scale);
            let at = (pad, scale.centered(Face::Caption, y, row));
            self.out.text(&label, at, theme.dim);
        }
    }
}
