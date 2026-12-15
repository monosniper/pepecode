//! Рисование текста.

use std::time::Instant;

use pepe_ui::draw::{Display, Face, Look};

use super::open::Open;
use crate::exec::{Seen, view::Rect};

impl Open {
    /// Строки, нарисованные в `now`.
    pub(super) fn paint(
        &self,
        place: Rect,
        now: Instant,
        look: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        let ((_, top), height) = (self.corner(now), look.line());
        let hidden = (top.fract() * height as f64).round() as i32;
        let area = place.area();
        out.part(area, |out| {
            let background = look.theme.background;
            out.fill((0.0, area.width as f32), 0, area.height, background);
            for (at, row) in self.rows(top, place.height, height).enumerate() {
                let text = self.editor().buffer().line(row.line, row.start..row.end);
                let line = seen.fonts().lay(Face::Code, &text, look.scale);
                let top = (at * height) as i32 - hidden;
                out.text(&line, (0.0, top), look.theme.text);
            }
        });
    }
}
