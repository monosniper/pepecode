//! Окошки поверх интерфейса: их тени и скругления, затемнение под ними и место у точки. Здесь же
//! всплывающая подсказка, подсказка параметров и граница между частями окна.

use std::ops::Range;

use super::{DrawList, Face, Fit, Fonts, PixelRect, UiStyle, parts::Painter};
use crate::draw::{
    Rect,
    canvas::{Canvas, ShadowMask},
    layout::DividerState,
};

/// Подсказка параметров: подпись функции кодом, текущий параметр в ней (номера символов подписи) и
/// приглушённая подпись справа (номер перегрузки).
#[derive(Clone, Debug)]
pub struct Signature<'a> {
    pub label: &'a str,
    pub active: Option<Range<usize>>,
    pub hint: &'a str,
}

impl Signature<'_> {
    fn hint_gap(&self, style: &UiStyle) -> f32 {
        match self.hint {
            "" => 0.0,
            _ => TOOLTIP_GAP * style.scale.ui,
        }
    }

    /// Место подсказки над строкой, низ которой - точка `at` (от угла области `rect`): так она не
    /// закрывает набираемое. Если сверху не помещается, встаёт под строкой.
    pub fn rect(&self, at: (f64, f64), rect: PixelRect, style: &UiStyle, fonts: &Fonts) -> Rect {
        let scale = style.scale;
        let (padding, gap) = (TOOLTIP_PAD * scale.ui, TOOLTIP_GAP * scale.ui);
        let content_width = fonts.width(Face::Mono, self.label, scale)
            + self.hint_gap(style)
            + fonts.width(Face::Caption, self.hint, scale);
        let (width, height) = (
            (content_width + 2.0 * padding).round(),
            scale.size(TOOLTIP_HEIGHT),
        );
        let line_height = style.line() as i32;
        let top_above = at.1 as i32 - line_height - gap as i32 - height as i32;
        let top = match top_above >= 0 {
            true => top_above,
            false => at.1 as i32 + gap as i32,
        };
        let max_left = rect.width as f32 - width;

        Rect {
            left: (at.0 as f32)
                .min(max_left - padding)
                .max(padding.min(max_left).max(0.0))
                .round(),
            top,
            width,
            height,
        }
    }

    /// Рисует подсказку на месте `rect`: текущий параметр - цветом текста, остальное - приглушённо.
    pub fn paint(&self, out: &mut DrawList, style: &UiStyle, fonts: &Fonts, rect: Rect) {
        let (scale, theme) = (style.scale, &style.theme);
        let padding = TOOLTIP_PAD * scale.ui;
        Painter { out, style, fonts }.float(rect, FloatingShape::Pill);
        let label = self.label;
        let byte_of = |column: usize| {
            label
                .char_indices()
                .nth(column)
                .map_or(label.len(), |(byte, _)| byte)
        };
        let (start, end) = (self.active.clone())
            .map_or((0, 0), |range| (byte_of(range.start), byte_of(range.end)));
        let parts = [
            (&label[..start], theme.dim),
            (&label[start..end], theme.text),
            (&label[end..], theme.dim),
        ];
        let mut x = rect.left + padding;
        let y = scale.centered(Face::Mono, rect.top, rect.height);
        for (part, color) in parts.into_iter().filter(|(part, _)| !part.is_empty()) {
            let line = fonts.lay(Face::Mono, part, scale);
            out.text(&line, (x, y), color);
            x += line.width();
        }
        let y = scale.centered(Face::Caption, rect.top, rect.height);
        let line = fonts.lay(Face::Caption, self.hint, scale);
        out.text(&line, (x + self.hint_gap(style), y), theme.dim);
    }
}

/// Всплывающая подсказка: текст и приглушённая подпись за ним. Пустая подпись не показывается.
#[derive(Clone, Copy, Debug)]
pub struct TooltipLabel<'a> {
    pub face: Face,
    pub text: &'a str,
    pub hint: &'a str,
}

impl TooltipLabel<'_> {
    fn hint_gap(&self, style: &UiStyle) -> f32 {
        match self.hint {
            "" => 0.0,
            _ => TOOLTIP_GAP * style.scale.ui,
        }
    }

    /// Ширина подсказки до округления.
    fn width(&self, style: &UiStyle, fonts: &Fonts) -> f32 {
        let (text, hint) = (
            fonts.width(self.face, self.text, style.scale),
            fonts.width(Face::Caption, self.hint, style.scale),
        );

        text + self.hint_gap(style) + hint + 2.0 * TOOLTIP_PAD * style.scale.ui
    }

    /// Рисует подсказку с левым верхним углом `at`.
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
            left += line.width() + self.hint_gap(style);
        }
    }

    /// Рисует подсказку под местом `target` окна `window`. Если снизу не помещается, она встаёт над
    /// строкой, низ которой совпадает с низом этого места.
    pub fn draw_below(
        &self,
        out: &mut DrawList,
        style: &UiStyle,
        fonts: &Fonts,
        target: PixelRect,
        window: PixelRect,
    ) {
        let size = (
            self.width(style, fonts).round(),
            style.scale.size(TOOLTIP_HEIGHT),
        );
        let at = (target.left as f64, (target.top + target.height) as f64);
        let offset_and_margin = (
            (TOOLTIP_GAP * style.scale.ui) as i32,
            TOOLTIP_PAD * style.scale.ui,
        );
        let rect = anchor_by(style.line(), at, size, window, offset_and_margin);
        self.paint(out, style, fonts, (rect.left, rect.top));
    }

    /// Рисует подсказку справа от места `target` окна `window`, посередине его высоты. Если справа
    /// не помещается, она встаёт слева.
    pub fn draw_beside(
        &self,
        out: &mut DrawList,
        style: &UiStyle,
        fonts: &Fonts,
        target: PixelRect,
        window: PixelRect,
    ) {
        let height = style.scale.size(TOOLTIP_HEIGHT) as i32;
        let (width, gap) = (
            self.width(style, fonts).round(),
            TOOLTIP_GAP * style.scale.ui,
        );
        let right_side = target.right() as f32 + gap;
        let left = match right_side + width <= window.right() as f32 {
            true => right_side,
            false => (target.left as f32 - gap - width).max(0.0),
        };
        let top = target.top as i32 + (target.height as i32 - height) / 2;
        self.paint(out, style, fonts, (left, top));
    }
}

/// Рисует подсказку-строку `text` под местом `target` окна `window`, а если снизу не помещается - над
/// строкой, низ которой совпадает с низом этого места. Длинный текст переносится, а не вошедший в
/// окно по высоте кончается многоточием.
pub fn text_tooltip(
    out: &mut DrawList,
    (style, fonts): (&UiStyle, &Fonts),
    text: &str,
    (target, window): (PixelRect, PixelRect),
) {
    let (scale, face) = (style.scale, Face::Caption);
    let padding = TOOLTIP_PAD * scale.ui;
    let vertical_padding = scale.size(TOOLTIP_HEIGHT).saturating_sub(scale.line(face));
    let frame = Rect {
        left: 0.0,
        top: 0,
        width: (window.width as f32 - 4.0 * padding).min(TOOLTIP_WIDTH * scale.ui),
        height: (window.height).saturating_sub(vertical_padding + 2 * padding as usize),
    };
    let label = fonts.label(face, text, frame, Fit::Wrap, scale);
    let size = (
        (label.width() + 2.0 * padding).round(),
        label.height() + vertical_padding,
    );
    let at = (target.left as f64, target.bottom() as f64);
    let offset_and_margin = ((TOOLTIP_GAP * scale.ui) as i32, padding);
    let rect = anchor_by(style.line(), at, size, window, offset_and_margin);
    let rect = Rect {
        left: rect.left.round(),
        ..rect
    };
    Painter { out, style, fonts }.float(rect, FloatingShape::Pill);
    let label = label.moved_to((rect.left + padding, rect.top + vertical_padding as i32 / 2));
    out.label(&label, style.theme.text);
}

/// Рисует черту посередине зазора `gap` между частями окна, когда он под указателем или его тянут.
/// Черта идёт вдоль длинной стороны зазора; за ней - подсказка `tooltip`, а у правого края окна
/// шириной `window_width` - перед его краем.
pub fn divider(
    out: &mut DrawList,
    (style, fonts): (&UiStyle, &Fonts),
    (gap, window_width): (PixelRect, usize),
    state: DividerState,
    tooltip: Option<TooltipLabel>,
) {
    let scale = style.scale;
    let color = match state {
        DividerState::Hovered => style.theme.strong,
        DividerState::Drag => style.theme.dim,
    };
    let (thickness, margin) = (scale.size(2.0), scale.size(12.0));
    let is_horizontal = gap.width > gap.height;
    let (edges, rows) = if is_horizontal {
        let edges = (gap.left + margin, gap.right().saturating_sub(margin));
        let top = gap.top + gap.height.saturating_sub(thickness) / 2;

        (
            (edges.0 as f32, edges.1.max(edges.0) as f32),
            (top as i32, thickness),
        )
    } else {
        let left = (gap.left + gap.width.saturating_sub(thickness) / 2) as f32;
        let height = gap.height.saturating_sub(2 * margin);

        (
            (left, left + thickness as f32),
            ((gap.top + margin) as i32, height),
        )
    };
    out.round(edges, rows, thickness as f32 / 2.0, color);
    if let Some(tooltip) = tooltip {
        let offset = 12.0 * scale.ui;
        let corner = if is_horizontal {
            let center = gap.left as f32 + gap.width as f32 / 2.0;

            (center, gap.top as i32 + offset as i32)
        } else {
            let top = (gap.top + gap.height / 2) as i32 - scale.size(TOOLTIP_HEIGHT) as i32 / 2;

            (gap.left as f32 + offset, top)
        };
        let margin = TOOLTIP_PAD * scale.ui;
        let max_left = window_width as f32 - margin - tooltip.width(style, fonts).round();
        let left = corner.0.min(max_left).max(0.0);
        tooltip.paint(out, style, fonts, (left, corner.1));
    }
}

/// Размеры всплывающей подсказки: высота, поля, промежуток между текстом и подписью.
pub(crate) const TOOLTIP_HEIGHT: f32 = 24.0;
pub(crate) const TOOLTIP_PAD: f32 = 8.0;
pub(crate) const TOOLTIP_GAP: f32 = 6.0;
/// Наибольшая ширина текста подсказки: длиннее он переносится.
const TOOLTIP_WIDTH: f32 = 560.0;

/// Вид окошка или картинки, приподнятых над фоном: от него зависят тень и скругление.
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
    /// Плашка в углу окна (`radius-lg`): одна широкая тень.
    Card,
}

impl FloatingShape {
    /// Скругление при масштабе 1.
    pub(crate) fn radius(self) -> f32 {
        match self {
            FloatingShape::Popup | FloatingShape::Card => 10.0,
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

    /// Насколько тени при масштабе `scale` сдвинуты вниз и размыты за край, с запасом.
    pub(crate) fn shadow_reach(self, scale: f32) -> (f32, f32) {
        let farthest = |values: [f32; 2]| values[0].max(values[1]) * scale;
        let shadows = self.shadows();

        (
            farthest(shadows.map(|shadow| shadow.0)),
            farthest(shadows.map(|shadow| shadow.1)) + 1.0,
        )
    }

    /// Тени этого вида: сдвиг вниз, размытие, непрозрачность в тёмной и в светлой теме.
    fn shadows(self) -> [(f32, f32, u32, u32); 2] {
        match self {
            FloatingShape::Popup | FloatingShape::Pill | FloatingShape::Page => {
                [(4.0, 16.0, 0x66, 0x1c), (1.0, 2.0, 0x59, 0x14)]
            }
            FloatingShape::Dialog | FloatingShape::Circle => {
                [(16.0, 40.0, 0x8c, 0x2e), (2.0, 6.0, 0x66, 0x1a)]
            }
            FloatingShape::Card => [(8.0, 28.0, 0x59, 0x59), (0.0, 1.0, 0, 0)],
        }
    }
}

/// Доля света поверх `raised` у верхнего края (`shadow-toplight`).
pub(crate) const TOPLIGHT: u32 = 0x21;

/// Цвет тени в светлой теме.
const LIGHT_SHADOW: u32 = 0x2a2014;
/// Непрозрачность затемнения (`bg-scrim`) в тёмной и в светлой теме.
const SCRIM_ALPHA: (u32, u32) = (0x8c, 0x47);
/// Сколько масок тени хранится: окошек на экране одновременно немного.
const MAX_SHADOW_MASKS: usize = 4;

/// Место окошка размером `width` на `height` под точкой `at` области `rect` с отступом `offset`.
/// Если снизу не помещается, оно встаёт над строкой высотой `line`, низ которой - эта точка. От
/// боковых краёв области остаётся `margin`.
pub fn anchor_by(
    line: usize,
    at: (f64, f64),
    (width, height): (f32, usize),
    rect: PixelRect,
    (offset, margin): (i32, f32),
) -> Rect {
    let max_left = rect.width as f32 - width;
    let left = (at.0 as f32)
        .min(max_left - margin)
        .max(margin.min(max_left).max(0.0));
    let top_below = at.1 as i32 + offset;
    let line = line as i32;
    let top = match top_below + height as i32 <= rect.height as i32 {
        // Место бывает и выше края: его строка уехала при прокрутке.
        true => top_below,
        false => at.1 as i32 - line - height as i32 - offset,
    };
    let max_top = rect.height.saturating_sub(height) as i32;

    Rect {
        left,
        top: top.clamp(0, max_top),
        width,
        height,
    }
}

/// Яркость цвета 0x00RRGGBB, от 0 до 255.
fn luma(color: u32) -> u32 {
    let channel = |shift: u32| (color >> shift) & 0xff;

    (channel(16) * 54 + channel(8) * 183 + channel(0) * 19) >> 8
}

/// От чего зависит маска тени: ширина и высота прямоугольника, для которого она посчитана, дробная
/// часть левого края окошка, его вид, масштаб и тёмная ли тема.
type ShadowKey = ((u32, usize, u32), FloatingShape, f32, bool);

/// Кэш масок теней.
#[derive(Default)]
pub(crate) struct Shadows(Vec<(ShadowKey, ShadowMask)>);

impl Shadows {
    /// Рисует тень вида `floating_shape` под окошком `rect`.
    pub(crate) fn draw(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (rect, floating_shape): (Rect, FloatingShape),
        is_dark: bool,
    ) {
        let radius = floating_shape.radius_of(rect, scale);
        let (left, fraction) = (rect.left.floor(), rect.left - rect.left.floor());
        let shadows = floating_shape
            .shadows()
            .map(|(offset, blur, dark_alpha, light_alpha)| {
                (
                    offset * scale,
                    blur * scale,
                    if is_dark { dark_alpha } else { light_alpha },
                )
            });
        let size = (rect.width, rect.height);
        let (width, height) = ShadowMask::compact_size(size, radius, &shadows);
        let key = (
            (width.to_bits(), height, fraction.to_bits()),
            floating_shape,
            scale,
            is_dark,
        );
        let index = match self.0.iter().position(|(cached_key, _)| *cached_key == key) {
            Some(index) => index,
            None => {
                let shape = ((fraction, fraction + width), 0, height, radius);
                let mask = ShadowMask::new(shape, &shadows);
                if self.0.len() >= MAX_SHADOW_MASKS {
                    self.0.remove(0);
                }
                self.0.push((key, mask));
                self.0.len() - 1
            }
        };
        let color = if is_dark { 0 } else { LIGHT_SHADOW };
        let at = (left as i32, rect.top);
        self.0[index].1.apply(canvas, color, at, size);
    }
}

/// Тёмная ли тема с фоном `background`: решает яркость этого фона.
pub(crate) fn is_dark(background: u32) -> bool {
    luma(background) < 128
}

/// Непрозрачность затемнения в теме с фоном `background`.
pub(crate) fn scrim(background: u32) -> u32 {
    if is_dark(background) {
        SCRIM_ALPHA.0
    } else {
        SCRIM_ALPHA.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, Item, PixelRect};

    /// Левый и правый край и верх подсказки, нарисованной `draw` при масштабе `scale`.
    fn tooltip_place(
        scale: f32,
        draw: impl FnOnce(&TooltipLabel, &mut DrawList, &UiStyle, &Fonts),
    ) -> (f32, f32, i32) {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        let mut style = DEFAULT_STYLE.clone();
        style.scale.ui = scale;
        let label = TooltipLabel {
            face: Face::Caption,
            text: "Закрыть поиск",
            hint: "",
        };
        draw(&label, &mut out, &style, &fonts);
        let mut places = out.items().iter().filter_map(|item| match item {
            Item::Shadow { edges, top, .. } => Some((edges.0, edges.1, *top)),
            _ => None,
        });

        places.next().unwrap()
    }

    #[test]
    fn tooltip_beside_a_button_at_the_window_edge_goes_to_its_left() {
        let window = PixelRect {
            left: 0,
            top: 0,
            width: 800,
            height: 400,
        };
        let tooltip_edges = |left| {
            let target = PixelRect {
                left,
                top: 100,
                width: 24,
                height: 24,
            };

            tooltip_place(1.0, |label, out, style, fonts| {
                label.draw_beside(out, style, fonts, target, window)
            })
        };
        assert_eq!(tooltip_edges(100).0, 124.0 + TOOLTIP_GAP);
        let (left, right, _) = tooltip_edges(760);
        assert!(left > 0.0);
        assert_eq!(right, 760.0 - TOOLTIP_GAP);
    }

    #[test]
    fn gap_below_the_target_grows_with_the_scale() {
        let target = PixelRect {
            left: 10,
            top: 10,
            width: 40,
            height: 20,
        };
        let window = PixelRect {
            left: 0,
            top: 0,
            width: 800,
            height: 400,
        };
        for scale in [1.0, 2.0] {
            let (_, _, top) = tooltip_place(scale, |label, out, style, fonts| {
                label.draw_below(out, style, fonts, target, window)
            });
            assert_eq!(top, 30 + (TOOLTIP_GAP * scale) as i32);
        }
    }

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
            (20.0, 20),
        );
        let pixel_at = |pixels: &[u32], x: usize, y: usize| pixels[y * width + x];
        // Под самим прямоугольником пиксели нетронуты, ниже его края темнее, а вдали прежние.
        assert_eq!(pixel_at(&pixels, 30, 30), 0xffffff);
        assert!(pixel_at(&pixels, 30, 42) & 0xff < 0x80);
        assert!(pixel_at(&pixels, 30, 46) & 0xff > pixel_at(&pixels, 30, 42) & 0xff);
        assert_eq!(pixel_at(&pixels, 2, 2), 0xffffff);
        let mut pixels = vec![0xffffff_u32; width * height];
        let mut canvas = Canvas::new(&mut pixels, width, rect);
        canvas.scrim((0, 0x80), Some(((20.0, 40.0), 20, 20, 4.0)));
        assert_eq!(pixel_at(&pixels, 30, 30), 0xffffff);
        assert!((0x7c..=0x80).contains(&(pixel_at(&pixels, 2, 2) & 0xff)));
        // Угол выреза скруглён, поэтому самый край угла затемнён.
        assert!(pixel_at(&pixels, 20, 20) & 0xff < 0xff);
    }
}
