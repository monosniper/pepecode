//! Кнопка без рамки (`pc-btn-ghost`) - один элемент на все места: подложка по состоянию (под
//! указателем `fill-hover`, включённая `fill-active`) и цвет знака или надписи на ней. Кнопка
//! сама оставляет своё место в карте кадра с рукой; подсвечена, когда она под указателем.

use winit::window::CursorIcon;

use super::{Canvas, FILL_ACTIVE, FILL_HOVER, Face, Painter, Rect, Target, blend};

/// Место кнопки: прямоугольник, скругление при масштабе 1, цвет поверхности под кнопкой и что
/// это за кнопка в карте кадра.
#[derive(Clone, Copy)]
pub(super) struct Ghost {
    pub rect: Rect,
    pub radius: f32,
    pub surface: u32,
    pub target: Target,
}

impl Painter {
    /// Рисует подложку кнопки `ghost` под указателем или включённой (`on`) и оставляет её
    /// в карте кадра; возвращает цвет её знака или надписи: `text` у подсвеченной и включённой,
    /// `rest` у остальных.
    pub(super) fn ghost(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        ghost: Ghost,
        on: bool,
        rest: u32,
    ) -> u32 {
        // Кнопка без действия (`Target::Nothing`) в карту не попадает и не подсвечивается.
        let live = ghost.target != Target::Nothing;
        if live {
            self.hit(canvas, ghost.rect, ghost.target, CursorIcon::Pointer);
        }
        let lit = live && self.hover == ghost.target;
        let alpha = match (lit, on) {
            (_, true) => FILL_ACTIVE,
            (true, false) => FILL_HOVER,
            _ => return rest,
        };
        let rect = ghost.rect;
        let fill = blend(ghost.surface, self.theme.text, alpha);
        canvas.round(
            (rect.left, rect.right()),
            rect.top,
            rect.height,
            ghost.radius * scale,
            fill,
        );

        self.theme.text
    }

    /// Рисует кнопку-значок `sign` посередине кнопки `ghost`; знак без подсветки - `dim`.
    pub(super) fn icon_button(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        sign: char,
        ghost: Ghost,
        on: bool,
    ) {
        let color = self.ghost(canvas, scale, ghost, on, self.theme.dim);
        let rect = ghost.rect;
        let width = self.sign_width(scale, sign);
        let x = rect.left + (rect.width - width) / 2.0;
        let y = Face::Icon.centered(rect.top, rect.height, scale);
        self.sign(canvas, scale, sign, x, y, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::Area;

    #[test]
    fn ghost_fills_only_when_lit_or_on_and_leaves_its_place() {
        let mut painter = Painter::new();
        let theme = painter.theme;
        let (width, height) = (40, 30);
        let area = Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        let ghost = Ghost {
            rect: Rect {
                left: 5.0,
                top: 5,
                width: 30.0,
                height: 20,
            },
            radius: 4.0,
            surface: theme.raised,
            target: Target::Footer,
        };
        let mut paint = |(lit, on)| {
            let hover = if lit { Target::Footer } else { Target::Nothing };
            painter.hover(hover);
            painter.begin();
            let mut pixels = vec![theme.raised; width * height];
            let color = painter.ghost(
                &mut Canvas::new(&mut pixels, width, area),
                1.0,
                ghost,
                on,
                theme.dim,
            );
            let hit = painter.hits().at((20.0, 15.0)).cloned();
            assert_eq!(
                hit.map(|hit| (hit.target, hit.icon)),
                Some((Target::Footer, CursorIcon::Pointer))
            );
            (color, pixels[15 * width + 20])
        };
        assert_eq!(paint((false, false)), (theme.dim, theme.raised));
        let hover = paint((true, false));
        let on = paint((false, true));
        assert_eq!((hover.0, on.0), (theme.text, theme.text));
        assert_eq!(hover.1, blend(theme.raised, theme.text, FILL_HOVER));
        assert_eq!(on.1, blend(theme.raised, theme.text, FILL_ACTIVE));
    }
}
