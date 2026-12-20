//! Хлебные крошки внизу листа под редактором: путь к месту курсора по структуре файла, части -
//! кнопки без рамки (`Target::Crumb`) через шеврон.

use crate::draw::base::{
    Face, Painter, Rect,
    kit::{Canvas, Ghost, Icon, Role, Size, Target},
    size,
};

/// Высота полосы крошек.
pub const CRUMBS: f32 = 26.0;
/// Поле слева, поля надписи на кнопке части, высота кнопки.
pub(crate) const LEFT: f32 = 8.0;
pub(crate) const PAD: f32 = 4.0;
pub(crate) const BUTTON: f32 = 20.0;

impl Painter {
    /// Рисует крошки `parts` (от внешней части к внутренней) во всю область `canvas`: черта
    /// сверху, части кнопками через шеврон; последняя - цветом текста, остальные приглушённо.
    /// Не влезающие справа не рисуются.
    pub fn crumbs(&mut self, canvas: &mut Canvas, scale: f32, parts: &[String]) {
        let theme = self.theme;
        let (width, height) = (canvas.area.width as f32, canvas.area.height);
        canvas.fill(0.0, width, 0, height, theme.background);
        let hair = size(1.0, scale);
        canvas.fill(0.0, width, 0, hair, theme.hair);
        let (pad, tall) = (PAD * scale, size(BUTTON, scale));
        let top = (height as i32 - tall as i32) / 2;
        let chevron = Size::S12.width(scale).round();
        let mut left = (LEFT * scale).round();
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                let y = Size::S12.top(0, height, scale);
                let at = (left, y);
                (self.icons).draw(canvas, scale, Icon::ChevronRight, Size::S12, at, theme.dim);
                left += chevron;
            }
            let wide = (self.measure(Face::Caption, part, scale) + 2.0 * pad).round();
            if left + wide > width {
                break;
            }
            let ghost = Ghost {
                rect: Rect {
                    left,
                    top,
                    width: wide,
                    height: tall,
                },
                radius: 4.0,
                surface: theme.background,
                target: Target::Crumb(index),
                role: Role::Button,
                disabled: false,
            };
            let rest = match index + 1 == parts.len() {
                true => theme.text,
                false => theme.muted,
            };
            let color = self.ghost(canvas, scale, ghost, false, rest);
            let y = Face::Caption.centered(top, tall, scale);
            self.write(canvas, scale, Face::Caption, part, (left + pad, y), color);
            left += wide;
        }
    }
}
