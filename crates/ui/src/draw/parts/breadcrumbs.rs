//! Хлебные крошки внизу страницы панели под текстом: каждая часть пути - кнопка без рамки, между
//! ними шевроны.

use super::{GhostButton, Painter};
use crate::draw::{Face, Fit, Fonts, Icon, Rect, Size, UiStyle};

/// Места кнопок частей `parts` в полосе шириной `width` и высотой `height`. Части, которые справа
/// не помещаются, места не получают.
pub fn crumb_rects(
    (style, fonts): (&UiStyle, &Fonts),
    (width, height): (f32, usize),
    parts: &[String],
) -> Vec<Rect> {
    let scale = style.scale;
    let (padding, button_height) = (PAD * scale.ui, scale.size(BUTTON));
    let top = (height as i32 - button_height as i32) / 2;
    let chevron_width = scale.icon(Size::S12).round();
    let mut left = (LEFT * scale.ui).round();
    let mut rects = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            left += chevron_width;
        }
        let button_width = (fonts.width(Face::Caption, part, scale) + 2.0 * padding).ceil();
        if left + button_width > width {
            break;
        }
        rects.push(Rect {
            left,
            top,
            width: button_width,
            height: button_height,
        });
        left += button_width;
    }

    rects
}

impl Painter<'_> {
    /// Рисует полосу размера `(width, height)` с частями `parts` от внешней к внутренней: сверху
    /// черта, между частями шевроны. Последняя часть - цветом текста, остальные приглушённо;
    /// `hovered` - часть под указателем.
    pub fn crumbs(
        &mut self,
        (width, height): (f32, usize),
        parts: &[String],
        hovered: Option<usize>,
    ) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let (background, border_color, dim) = (theme.background, theme.hair, theme.dim);
        self.out.fill((0.0, width), 0, height, background);
        self.out
            .fill((0.0, width), 0, scale.size(1.0), border_color);
        let padding = PAD * scale.ui;
        let rects = crumb_rects((self.style, self.fonts), (width, height), parts);
        let chevron_width = scale.icon(Size::S12).round();
        let mut chevron_lefts: Vec<f32> = rects
            .iter()
            .skip(1)
            .map(|rect| rect.left - chevron_width)
            .collect();
        // Если поместились не все части, шеврон стоит и перед первой непоместившейся.
        if let Some(last) = rects.last().filter(|_| rects.len() < parts.len()) {
            chevron_lefts.push(last.right());
        }
        for x in chevron_lefts {
            let at = (x, scale.icon_top(Size::S12, 0, height));
            self.out.icon(Icon::ChevronRight, Size::S12, at, dim);
        }
        for (index, (part, rect)) in parts.iter().zip(&rects).enumerate() {
            let ghost = GhostButton {
                rect: *rect,
                radius: 4.0,
                surface: background,
                hovered: hovered == Some(index),
                is_on: false,
                disabled: false,
            };
            let idle_color = match index + 1 == parts.len() {
                true => self.style.theme.text,
                false => self.style.theme.muted,
            };
            let color = self.ghost(ghost, idle_color);
            let edges = (rect.left + padding, rect.right() - padding);
            let row = (edges, rect.top, rect.height);
            self.write_row((Face::Caption, part), row, Fit::CutEnd, color);
        }
    }
}

/// Высота полосы крошек.
pub const BREADCRUMBS_HEIGHT: f32 = 26.0;
/// Поле слева, поля надписи на кнопке и высота кнопки.
pub(crate) const LEFT: f32 = 8.0;
pub(crate) const PAD: f32 = 4.0;
pub(crate) const BUTTON: f32 = 20.0;
