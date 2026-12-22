//! Хлебные крошки внизу страницы панели под текстом: части - кнопки без рамки через шеврон.

use super::{GhostButton, Painter};
use crate::draw::{Face, Fonts, Icon, Rect, Size, UiStyle};

/// Места кнопок частей `parts` в полосе шириной `width` и высотой `height` под видом `style`; не
/// влезающие справа не стоят.
pub fn crumb_rects(
    (style, fonts): (&UiStyle, &Fonts),
    (width, height): (f32, usize),
    parts: &[String],
) -> Vec<Rect> {
    let scale = style.scale;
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

impl Painter<'_> {
    /// Полоса `(width, height)` с частями `parts` от внешней к внутренней: черта сверху, части
    /// кнопками через шеврон; последняя - цветом текста, остальные приглушённо; `hovered` - часть
    /// под указателем.
    pub fn crumbs(
        &mut self,
        (width, height): (f32, usize),
        parts: &[String],
        hovered: Option<usize>,
    ) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let (background, hair, dim) = (theme.background, theme.hair, theme.dim);
        self.out.fill((0.0, width), 0, height, background);
        self.out.fill((0.0, width), 0, scale.size(1.0), hair);
        let pad = PAD * scale.ui;
        let spots = crumb_rects((self.style, self.fonts), (width, height), parts);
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
            let ghost = GhostButton {
                rect: *rect,
                radius: 4.0,
                surface: background,
                hovered: hovered == Some(index),
                is_on: false,
                disabled: false,
            };
            let rest = match index + 1 == parts.len() {
                true => self.style.theme.text,
                false => self.style.theme.muted,
            };
            let color = self.ghost(ghost, rest);
            let y = scale.centered(Face::Caption, rect.top, rect.height);
            self.write(Face::Caption, part, (rect.left + pad, y), color);
        }
    }
}

/// Высота полосы крошек.
pub const BREADCRUMBS_HEIGHT: f32 = 26.0;
/// Поле слева, поля надписи на кнопке части, высота кнопки.
pub(crate) const LEFT: f32 = 8.0;
pub(crate) const PAD: f32 = 4.0;
pub(crate) const BUTTON: f32 = 20.0;
