//! Хлебные крошки внизу листа под текстом: части - кнопки без рамки через шеврон.

use super::{Ghost, Pen};
use crate::{
    draw::base::{
        Rect,
        editor::crumbs::{BUTTON, LEFT, PAD},
    },
    draw::{Face, Fonts, Icon, Look, Size},
};

pub use crate::draw::base::editor::crumbs::CRUMBS;

/// Места кнопок частей `parts` в полосе шириной `width` и высотой `height` под видом `look`; не
/// влезающие справа не стоят.
pub fn crumb_spots(
    (look, fonts): (&Look, &Fonts),
    (width, height): (f32, usize),
    parts: &[String],
) -> Vec<Rect> {
    let scale = look.scale;
    let (pad, tall) = (PAD * scale.ui, scale.size(BUTTON));
    let top = (height as i32 - tall as i32) / 2;
    let chevron = scale.icon(Size::S12).round();
    let mut left = (LEFT * scale.ui).round();
    let mut spots = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            left += chevron;
        }
        let wide = (fonts.width(Face::Caption, part, scale) + 2.0 * pad).round();
        if left + wide > width {
            break;
        }
        spots.push(Rect {
            left,
            top,
            width: wide,
            height: tall,
        });
        left += wide;
    }

    spots
}

impl Pen<'_> {
    /// Полоса `(width, height)` с частями `parts` от внешней к внутренней: черта сверху, части
    /// кнопками через шеврон; последняя - цветом текста, остальные приглушённо; `lit` - часть
    /// под указателем.
    pub fn crumbs(&mut self, (width, height): (f32, usize), parts: &[String], lit: Option<usize>) {
        let (theme, scale) = (&self.look.theme, self.look.scale);
        let (background, hair, dim) = (theme.background, theme.hair, theme.dim);
        self.out.fill((0.0, width), 0, height, background);
        self.out.fill((0.0, width), 0, scale.size(1.0), hair);
        let pad = PAD * scale.ui;
        let spots = crumb_spots((self.look, self.fonts), (width, height), parts);
        let chevron = scale.icon(Size::S12).round();
        let mut chevrons: Vec<f32> = spots.iter().skip(1).map(|it| it.left - chevron).collect();
        // Шеврон перед первой не влезшей частью стоит.
        if let Some(last) = spots.last().filter(|_| spots.len() < parts.len()) {
            chevrons.push(last.right());
        }
        for x in chevrons {
            let at = (x, scale.icon_top(Size::S12, 0, height));
            self.out.icon(Icon::ChevronRight, Size::S12, at, dim);
        }
        for (index, (part, rect)) in parts.iter().zip(&spots).enumerate() {
            let ghost = Ghost {
                rect: *rect,
                radius: 4.0,
                surface: background,
                lit: lit == Some(index),
                on: false,
                disabled: false,
            };
            let rest = match index + 1 == parts.len() {
                true => self.look.theme.text,
                false => self.look.theme.muted,
            };
            let color = self.ghost(ghost, rest);
            let y = scale.centered(Face::Caption, rect.top, rect.height);
            self.write(Face::Caption, part, (rect.left + pad, y), color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::same;
    use crate::draw::base::Target;

    fn parts() -> Vec<String> {
        [
            "Модуль",
            "Класс",
            "метод_с_длинным_именем",
            "внутри",
            "ещё глубже",
            "не влезет",
        ]
        .map(String::from)
        .to_vec()
    }

    #[test]
    fn crumbs_are_drawn_as_by_the_painter() {
        for (width, lit) in [(400, None), (400, Some(1)), (250, Some(2)), (60, None)] {
            same(
                |painter, canvas, ui| {
                    painter.hover(lit.map_or(Target::Nothing, Target::Crumb));
                    let height = crate::draw::base::size(super::CRUMBS, ui);
                    let mut part = canvas.part(10, 30, width, height);
                    painter.crumbs(&mut part, ui, &parts());
                },
                |pen| {
                    let height = pen.look.scale.size(super::CRUMBS);
                    let area = crate::draw::Area {
                        left: 10,
                        top: 30,
                        width,
                        height,
                    };
                    pen.part(area, |pen| {
                        pen.crumbs((width as f32, height), &parts(), lit)
                    });
                },
            );
        }
    }
}
