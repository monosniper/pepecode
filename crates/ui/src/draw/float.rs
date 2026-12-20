//! Плашка-подсказка, подсказка параметров и граница между частями окна.

use std::ops::Range;

use super::{Area, Display, Elevation, Face, Fonts, Look, pen::Pen};
use crate::draw::base::{
    BorderDrag, Rect,
    kit::{CHIP, CHIP_GAP, CHIP_PAD, anchor_by},
};

/// Подсказка параметров: подпись кодом, текущий параметр в ней (символы подписи) и
/// приглушённая подпись справа (номер перегрузки).
#[derive(Clone, Debug)]
pub struct Signature<'a> {
    pub label: &'a str,
    pub active: Option<Range<usize>>,
    pub hint: &'a str,
}

impl Signature<'_> {
    fn space(&self, look: &Look) -> f32 {
        match self.hint {
            "" => 0.0,
            _ => CHIP_GAP * look.scale.ui,
        }
    }

    /// Место над строкой, низ которой - точка `at` (от угла области `area`), а не влезает - под
    /// ней: строку набора не закрывает.
    pub fn rect(&self, at: (f64, f64), area: Area, look: &Look, fonts: &Fonts) -> Rect {
        let scale = look.scale;
        let (pad, gap) = (CHIP_PAD * scale.ui, CHIP_GAP * scale.ui);
        let wide = fonts.width(Face::Mono, self.label, scale)
            + self.space(look)
            + fonts.width(Face::Caption, self.hint, scale);
        let (width, height) = ((wide + 2.0 * pad).round(), scale.size(CHIP));
        let line = look.line() as i32;
        let above = at.1 as i32 - line - gap as i32 - height as i32;
        let top = match above >= 0 {
            true => above,
            false => at.1 as i32 + gap as i32,
        };
        let room = area.width as f32 - width;

        Rect {
            left: (at.0 as f32)
                .min(room - pad)
                .max(pad.min(room).max(0.0))
                .round(),
            top,
            width,
            height,
        }
    }

    /// Рисует подсказку на месте `rect`: текущий параметр - цветом текста, остальное приглушённо.
    pub fn paint(&self, out: &mut Display, look: &Look, fonts: &Fonts, rect: Rect) {
        let (scale, theme) = (look.scale, &look.theme);
        let pad = CHIP_PAD * scale.ui;
        Pen { out, look, fonts }.float(rect, Elevation::Chip);
        let label = self.label;
        let byte = |at: usize| {
            label
                .char_indices()
                .nth(at)
                .map_or(label.len(), |(at, _)| at)
        };
        let (start, end) =
            (self.active.clone()).map_or((0, 0), |it| (byte(it.start), byte(it.end)));
        let parts = [
            (&label[..start], theme.dim),
            (&label[start..end], theme.text),
            (&label[end..], theme.dim),
        ];
        let mut x = rect.left + pad;
        let y = scale.centered(Face::Mono, rect.top, rect.height);
        for (part, color) in parts.into_iter().filter(|(part, _)| !part.is_empty()) {
            let line = fonts.lay(Face::Mono, part, scale);
            out.text(&line, (x, y), color);
            x += line.width();
        }
        let y = scale.centered(Face::Caption, rect.top, rect.height);
        let line = fonts.lay(Face::Caption, self.hint, scale);
        out.text(&line, (x + self.space(look), y), theme.dim);
    }
}

/// Плашка-подсказка: текст и приглушённая подпись за ним; пустой подписи нет.
#[derive(Clone, Copy, Debug)]
pub struct Chip<'a> {
    pub face: Face,
    pub text: &'a str,
    pub hint: &'a str,
}

impl Chip<'_> {
    fn gap(&self, look: &Look) -> f32 {
        match self.hint {
            "" => 0.0,
            _ => CHIP_GAP * look.scale.ui,
        }
    }

    /// Ширина до округления.
    fn wide(&self, look: &Look, fonts: &Fonts) -> f32 {
        let (text, hint) = (
            fonts.width(self.face, self.text, look.scale),
            fonts.width(Face::Caption, self.hint, look.scale),
        );

        text + self.gap(look) + hint + 2.0 * CHIP_PAD * look.scale.ui
    }

    /// Плашка с левым верхним углом `at`.
    pub fn paint(&self, out: &mut Display, look: &Look, fonts: &Fonts, at: (f32, i32)) {
        let (scale, theme) = (look.scale, &look.theme);
        let height = scale.size(CHIP);
        let rect = Rect {
            left: at.0.round(),
            top: at.1,
            width: self.wide(look, fonts).round(),
            height,
        };
        Pen { out, look, fonts }.float(rect, Elevation::Chip);
        let mut left = rect.left + CHIP_PAD * scale.ui;
        let parts = [
            (self.face, self.text, theme.text),
            (Face::Caption, self.hint, theme.dim),
        ];
        for (face, text, color) in parts {
            let line = fonts.lay(face, text, scale);
            let at = (left, scale.centered(face, rect.top, height));
            out.text(&line, at, color);
            left += line.width() + self.gap(look);
        }
    }

    /// Плашка под местом `spot` окна `window`, а не влезает - над строкой с его низом.
    pub fn below(&self, out: &mut Display, look: &Look, fonts: &Fonts, spot: Area, window: Area) {
        let size = (self.wide(look, fonts).round(), look.scale.size(CHIP));
        let at = (spot.left as f64, (spot.top + spot.height) as f64);
        let space = (CHIP_GAP as i32, CHIP_PAD * look.scale.ui);
        let rect = anchor_by(look.line(), at, size, window, space);
        self.paint(out, look, fonts, (rect.left, rect.top));
    }

    /// Плашка справа от места `spot`, посередине его высоты.
    pub fn beside(&self, out: &mut Display, look: &Look, fonts: &Fonts, spot: Area) {
        let tall = look.scale.size(CHIP) as i32;
        let left = (spot.left + spot.width) as f32 + CHIP_GAP * look.scale.ui;
        let top = spot.top as i32 + (spot.height as i32 - tall) / 2;
        self.paint(out, look, fonts, (left, top));
    }
}

/// Черта посередине зазора `gap` - границы между частями окна, под указателем или пока её
/// тянут; рядом справа - `tip`.
pub fn splitter(
    out: &mut Display,
    (look, fonts): (&Look, &Fonts),
    gap: Area,
    grip: BorderDrag,
    tip: Option<Chip>,
) {
    let scale = look.scale;
    let color = match grip {
        BorderDrag::Lit => look.theme.strong,
        BorderDrag::Drag => look.theme.dim,
    };
    let (thick, inset) = (scale.size(2.0), scale.size(12.0));
    let left = (gap.left + gap.width.saturating_sub(thick) / 2) as f32;
    let place = (
        (gap.top + inset) as i32,
        gap.height.saturating_sub(2 * inset),
    );
    let edges = (left, left + thick as f32);
    out.round(edges, place, thick as f32 / 2.0, color);
    if let Some(tip) = tip {
        let top = (gap.top + gap.height / 2) as i32 - scale.size(CHIP) as i32 / 2;
        let left = gap.left as f32 + 12.0 * scale.ui;
        tip.paint(out, look, fonts, (left, top));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        draw::base::{Canvas, Painter},
        draw::{Raster, Scale, USUAL},
        keys::Labels,
        theme::Theme,
    };

    const SIZE: (usize, usize) = (400, 200);

    /// Список рисует то же, что `Painter`.
    fn same(
        by: impl Fn(&mut Painter, &mut Canvas, f32),
        list: impl Fn(&mut Display, &Look, &Fonts),
    ) {
        let (width, height) = SIZE;
        let light = Theme::named("light").unwrap();
        for (ui, theme) in [(1.0, Theme::DARK), (1.5, light), (2.0, Theme::DARK)] {
            let look = Look {
                theme,
                scale: Scale { ui, code: 1.0 },
                keys: Labels::NONE,
            };
            let mut own = vec![theme.chrome; width * height];
            let (mut out, fonts) = (Display::default(), Fonts::new());
            list(&mut out, &look, &fonts);
            Raster::default().draw(&out, (&look, &fonts), &mut own, SIZE);
            let mut theirs = vec![theme.chrome; width * height];
            let mut painter = Painter::new();
            painter.set_theme(theme);
            by(
                &mut painter,
                &mut crate::draw::base::tests::whole(&mut theirs, width),
                ui,
            );
            let differ = own.iter().zip(&theirs).filter(|(a, b)| a != b).count();
            assert_eq!(differ, 0, "масштаб {ui}");
        }
    }

    #[test]
    fn border_and_its_width_are_drawn_as_by_the_painter() {
        let gap = Area {
            left: 40,
            top: 10,
            width: 12,
            height: 180,
        };
        let place = (gap.left, gap.width, gap.top, gap.height);
        for grip in [BorderDrag::Lit, BorderDrag::Drag] {
            for tip in [None, Some(("272 px", "· 272"))] {
                let chip = tip.map(|(text, hint)| Chip {
                    face: Face::Mono,
                    text,
                    hint,
                });
                same(
                    |painter, canvas, ui| painter.splitter(canvas, ui, place, grip, tip),
                    |out, look, fonts| splitter(out, (look, fonts), gap, grip, chip),
                );
            }
        }
    }

    #[test]
    fn tip_stands_below_its_spot_or_above_the_line() {
        let window = Area {
            left: 0,
            top: 0,
            width: SIZE.0,
            height: SIZE.1,
        };
        for (left, top) in [(50, 30), (50, 170), (390, 30), (0, 100)] {
            let spot = Area {
                left,
                top,
                width: 10,
                height: 20,
            };
            let (text, hint) = ("подсказка", "");
            let face = Face::Caption;
            same(
                |painter, canvas, ui| {
                    let at = (left as f64, (top + 20) as f64);
                    painter.point_tip(canvas, ui, at, text);
                },
                |out, look, fonts| Chip { face, text, hint }.below(out, look, fonts, spot, window),
            );
        }
        assert_eq!(USUAL.scale.size(CHIP), 24);
    }
}
