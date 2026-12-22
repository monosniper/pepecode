//! Окошки и меню с тенью, кольцом и верхним светом, затемнение под окном поиска по проекту,
//! место окошка у точки; всплывающая подсказка, подсказка параметров и граница
//! между частями окна.

use std::ops::Range;

use super::{DrawList, Face, Fonts, PixelRect, UiStyle, parts::Painter};
use crate::draw::{
    Rect,
    canvas::{Canvas, ShadowMask},
    layout::DividerState,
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
    fn space(&self, style: &UiStyle) -> f32 {
        match self.hint {
            "" => 0.0,
            _ => TOOLTIP_GAP * style.scale.ui,
        }
    }

    /// Место над строкой, низ которой - точка `at` (от угла области `rect`), а не влезает - под
    /// ней: строку набора не закрывает.
    pub fn rect(&self, at: (f64, f64), rect: PixelRect, style: &UiStyle, fonts: &Fonts) -> Rect {
        let scale = style.scale;
        let (pad, gap) = (TOOLTIP_PAD * scale.ui, TOOLTIP_GAP * scale.ui);
        let wide = fonts.width(Face::Mono, self.label, scale)
            + self.space(style)
            + fonts.width(Face::Caption, self.hint, scale);
        let (width, height) = ((wide + 2.0 * pad).round(), scale.size(TOOLTIP_HEIGHT));
        let line = style.line() as i32;
        let above = at.1 as i32 - line - gap as i32 - height as i32;
        let top = match above >= 0 {
            true => above,
            false => at.1 as i32 + gap as i32,
        };
        let room = rect.width as f32 - width;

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
    pub fn paint(&self, out: &mut DrawList, style: &UiStyle, fonts: &Fonts, rect: Rect) {
        let (scale, theme) = (style.scale, &style.theme);
        let pad = TOOLTIP_PAD * scale.ui;
        Painter { out, style, fonts }.float(rect, FloatingShape::Pill);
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
        out.text(&line, (x + self.space(style), y), theme.dim);
    }
}

/// Всплывающая подсказка: текст и приглушённая подпись за ним; пустой подписи нет.
#[derive(Clone, Copy, Debug)]
pub struct TooltipLabel<'a> {
    pub face: Face,
    pub text: &'a str,
    pub hint: &'a str,
}

impl TooltipLabel<'_> {
    fn gap(&self, style: &UiStyle) -> f32 {
        match self.hint {
            "" => 0.0,
            _ => TOOLTIP_GAP * style.scale.ui,
        }
    }

    /// Ширина до округления.
    fn width(&self, style: &UiStyle, fonts: &Fonts) -> f32 {
        let (text, hint) = (
            fonts.width(self.face, self.text, style.scale),
            fonts.width(Face::Caption, self.hint, style.scale),
        );

        text + self.gap(style) + hint + 2.0 * TOOLTIP_PAD * style.scale.ui
    }

    /// Подсказка с левым верхним углом `at`.
    pub fn paint(&self, out: &mut DrawList, style: &UiStyle, fonts: &Fonts, at: (f32, i32)) {
        let (scale, theme) = (style.scale, &style.theme);
        let height = scale.size(TOOLTIP_HEIGHT);
        let rect = Rect {
            left: at.0.round(),
            top: at.1,
            width: self.width(style, fonts).round(),
            height,
        };
        Painter { out, style, fonts }.float(rect, FloatingShape::Pill);
        let mut left = rect.left + TOOLTIP_PAD * scale.ui;
        let parts = [
            (self.face, self.text, theme.text),
            (Face::Caption, self.hint, theme.dim),
        ];
        for (face, text, color) in parts {
            let line = fonts.lay(face, text, scale);
            let at = (left, scale.centered(face, rect.top, height));
            out.text(&line, at, color);
            left += line.width() + self.gap(style);
        }
    }

    /// Подсказка под местом `spot` окна `window`, а не влезает - над строкой с его низом.
    pub fn draw_below(
        &self,
        out: &mut DrawList,
        style: &UiStyle,
        fonts: &Fonts,
        spot: PixelRect,
        window: PixelRect,
    ) {
        let size = (
            self.width(style, fonts).round(),
            style.scale.size(TOOLTIP_HEIGHT),
        );
        let at = (spot.left as f64, (spot.top + spot.height) as f64);
        let space = (TOOLTIP_GAP as i32, TOOLTIP_PAD * style.scale.ui);
        let rect = anchor_by(style.line(), at, size, window, space);
        self.paint(out, style, fonts, (rect.left, rect.top));
    }

    /// Подсказка справа от места `spot`, посередине его высоты.
    pub fn draw_beside(&self, out: &mut DrawList, style: &UiStyle, fonts: &Fonts, spot: PixelRect) {
        let tall = style.scale.size(TOOLTIP_HEIGHT) as i32;
        let left = (spot.left + spot.width) as f32 + TOOLTIP_GAP * style.scale.ui;
        let top = spot.top as i32 + (spot.height as i32 - tall) / 2;
        self.paint(out, style, fonts, (left, top));
    }
}

/// Черта посередине зазора `gap` - границы между частями окна, под указателем или пока её
/// тянут; рядом справа - `tip`.
pub fn divider(
    out: &mut DrawList,
    (style, fonts): (&UiStyle, &Fonts),
    gap: PixelRect,
    state: DividerState,
    tip: Option<TooltipLabel>,
) {
    let scale = style.scale;
    let color = match state {
        DividerState::Hovered => style.theme.strong,
        DividerState::Drag => style.theme.dim,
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
        let top = (gap.top + gap.height / 2) as i32 - scale.size(TOOLTIP_HEIGHT) as i32 / 2;
        let left = gap.left as f32 + 12.0 * scale.ui;
        tip.paint(out, style, fonts, (left, top));
    }
}

/// Всплывающая подсказка: высота, поля, промежуток между текстом и подписью.
pub(crate) const TOOLTIP_HEIGHT: f32 = 24.0;
pub(crate) const TOOLTIP_PAD: f32 = 8.0;
pub(crate) const TOOLTIP_GAP: f32 = 6.0;

/// Возвышение окошка или картинки над фоном: тень и скругление.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FloatingShape {
    /// Меню, списки у курсора, подсказка, поиск по файлу (`shadow-e1`, `radius-lg`).
    Popup,
    /// Окна поиска (`shadow-e2`, `radius-xl`).
    Dialog,
    /// Пилюля сведений просмотра (`shadow-e1`, `radius-md`).
    Pill,
    /// Круглая кнопка проигрывания видео (`shadow-e2`): скругление - половина высоты.
    Circle,
    /// Картинка и лист PDF (`shadow-e1`) без скругления.
    Page,
}

impl FloatingShape {
    /// Скругление при масштабе 1.
    pub(crate) fn radius(self) -> f32 {
        match self {
            FloatingShape::Popup => 10.0,
            FloatingShape::Dialog => 12.0,
            FloatingShape::Pill | FloatingShape::Circle => 6.0,
            FloatingShape::Page => 0.0,
        }
    }

    /// Скругление окошка `rect` при масштабе `scale`.
    pub(crate) fn radius_of(self, rect: Rect, scale: f32) -> f32 {
        match self {
            FloatingShape::Circle => rect.height as f32 / 2.0,
            _ => self.radius() * scale,
        }
    }

    /// Тени по токенам: сдвиг вниз, размытие, непрозрачность в тёмной и в светлой теме.
    fn shadows(self) -> [(f32, f32, u32, u32); 2] {
        match self {
            FloatingShape::Popup | FloatingShape::Pill | FloatingShape::Page => {
                [(4.0, 16.0, 0x66, 0x1c), (1.0, 2.0, 0x59, 0x14)]
            }
            FloatingShape::Dialog | FloatingShape::Circle => {
                [(16.0, 40.0, 0x8c, 0x2e), (2.0, 6.0, 0x66, 0x1a)]
            }
        }
    }
}

/// Доля поверх `raised`: верхний свет (`shadow-toplight`).
pub(crate) const TOPLIGHT: u32 = 0x21;

/// Цвет тени светлых тем и затемнение (`bg-scrim`) в тёмной и светлой теме.
const LIGHT_SHADOW: u32 = 0x2a2014;
const SCRIM: (u32, u32) = (0x8c, 0x47);
/// Сколько масок тени помнит отрисовщик: окошек на экране одновременно немного.
const SHADOWS: usize = 4;

/// То же при строке с точкой высотой `line`.
pub fn anchor_by(
    line: usize,
    at: (f64, f64),
    (width, height): (f32, usize),
    rect: PixelRect,
    (away, margin): (i32, f32),
) -> Rect {
    let room = rect.width as f32 - width;
    let left = (at.0 as f32)
        .min(room - margin)
        .max(margin.min(room).max(0.0));
    let below = at.1 as i32 + away;
    let line = line as i32;
    let top = match below + height as i32 <= rect.height as i32 {
        true => below,
        false => (at.1 as i32 - line - height as i32 - away).max(0),
    };

    Rect {
        left,
        top,
        width,
        height,
    }
}

/// Яркость цвета 0x00RRGGBB от 0 до 255.
fn luma(color: u32) -> u32 {
    let channel = |shift: u32| (color >> shift) & 0xff;

    (channel(16) * 54 + channel(8) * 183 + channel(0) * 19) >> 8
}

/// Маска тени: ширина, высота и дробная часть левого края окошка, вид, масштаб, тёмная
/// ли тема.
type ShadowKey = ((u32, usize, u32), FloatingShape, f32, bool);

/// Маски теней по их ключу.
#[derive(Default)]
pub(crate) struct Shadows(Vec<(ShadowKey, ShadowMask)>);

impl Shadows {
    /// Тень возвышения `floating_shape` под окошком `rect`.
    pub(crate) fn draw(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (rect, floating_shape): (Rect, FloatingShape),
        dark: bool,
    ) {
        let radius = floating_shape.radius_of(rect, scale);
        let (x, fraction) = (rect.left.floor(), rect.left - rect.left.floor());
        let key = (
            (rect.width.to_bits(), rect.height, fraction.to_bits()),
            floating_shape,
            scale,
            dark,
        );
        let at = match self.0.iter().position(|(known, _)| *known == key) {
            Some(at) => at,
            None => {
                let shadows = floating_shape.shadows().map(|(drop, blur, deep, light)| {
                    (drop * scale, blur * scale, if dark { deep } else { light })
                });
                let shape = ((fraction, fraction + rect.width), 0, rect.height, radius);
                let mask = ShadowMask::new(shape, &shadows);
                if self.0.len() >= SHADOWS {
                    self.0.remove(0);
                }
                self.0.push((key, mask));
                self.0.len() - 1
            }
        };
        let color = if dark { 0 } else { LIGHT_SHADOW };
        self.0[at].1.apply(canvas, color, (x as i32, rect.top));
    }
}

/// Тёмная ли тема с фоном `background`: по его яркости.
pub(crate) fn is_dark(background: u32) -> bool {
    luma(background) < 128
}

/// Доля затемнения в теме с фоном `background`.
pub(crate) fn scrim(background: u32) -> u32 {
    if is_dark(background) {
        SCRIM.0
    } else {
        SCRIM.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::PixelRect;

    #[test]
    fn shadow_darkens_around_the_shape_and_scrim_spares_the_hole() {
        let (width, height) = (60, 60);
        let mut pixels = vec![0xffffff_u32; width * height];
        let rect = PixelRect {
            left: 0,
            top: 0,
            width,
            height,
        };
        let mut canvas = Canvas::new(&mut pixels, width, rect);
        ShadowMask::new(((20.0, 40.0), 20, 20, 4.0), &[(4.0, 8.0, 0xff)]).apply(
            &mut canvas,
            0,
            (0, 0),
        );
        let at = |pixels: &[u32], x: usize, y: usize| pixels[y * width + x];
        // Под самим прямоугольником пиксели нетронуты, ниже его края - темнее, вдали - нет.
        assert_eq!(at(&pixels, 30, 30), 0xffffff);
        assert!(at(&pixels, 30, 42) & 0xff < 0x80);
        assert!(at(&pixels, 30, 46) & 0xff > at(&pixels, 30, 42) & 0xff);
        assert_eq!(at(&pixels, 2, 2), 0xffffff);
        let mut pixels = vec![0xffffff_u32; width * height];
        let mut canvas = Canvas::new(&mut pixels, width, rect);
        canvas.scrim((0, 0x80), Some(((20.0, 40.0), 20, 20, 4.0)));
        assert_eq!(at(&pixels, 30, 30), 0xffffff);
        assert!((0x7c..=0x80).contains(&(at(&pixels, 2, 2) & 0xff)));
        // Угол дыры скруглён: его самый край затемнён.
        assert!(at(&pixels, 20, 20) & 0xff < 0xff);
    }
}
