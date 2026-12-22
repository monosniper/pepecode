//! Поле ввода: рамка по состоянию, текст с выделением и курсором; символ под указателем.

use super::Painter;
use crate::draw::{
    Face, Fonts, Icon, PixelRect, Rect, Scale, Size, UiStyle,
    parts::status::{STATUS_BAR_HEIGHT, Status},
};

/// Состояние поля.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FieldState {
    pub focus: bool,
    /// Под указателем.
    pub hovered: bool,
    pub is_error: bool,
}

/// Сдвиг текста поля влево: курсор виден всегда.
fn shift(stops: &[f32], (width, scale): (f32, Scale), input: InputView) -> f32 {
    let at = char_edge(stops, input.caret.unwrap_or(0));

    (at + CARET * scale.ui - width).max(0.0)
}

/// Символ поля `input` на месте `layout` у колонки `x`: ближайшая граница, и за краями поля.
pub fn char_at_x(
    (fonts, scale): (&Fonts, Scale),
    layout: FieldLayout,
    input: InputView,
    x: f64,
) -> usize {
    let line = fonts.lay(layout.face, input.text, scale);
    let stops = line.stops();
    let x = (x - f64::from(layout.text.0)) as f32 + shift(stops, (layout.text.1, scale), input);
    let away = |at: usize| (char_edge(stops, at) - x).abs();

    (0..=input.text.chars().count())
        .min_by(|&a, &b| away(a).total_cmp(&away(b)))
        .unwrap_or(0)
}

/// Поле строки ввода на месте строки статуса шириной `width` после подписи `label`: до правого
/// края, пунктов справа при строке ввода нет.
pub fn status_field((style, fonts): (&UiStyle, &Fonts), width: usize, label: &str) -> FieldLayout {
    let scale = style.scale;
    let (gap, pad, side) = (
        Status::GAP * scale.ui,
        FIELD_PAD * scale.ui,
        Status::LEFT * scale.ui,
    );
    let left = side + fonts.width(Face::Caption, label, scale) + 2.0 * pad;
    let right = width as f32 - side - gap - pad;
    let room = (right - left).max(1.0);
    let (height, inline) = (
        scale.size(STATUS_BAR_HEIGHT),
        scale.size(INLINE_FIELD_HEIGHT),
    );

    FieldLayout {
        rect: Rect {
            left: left - pad,
            top: (height as i32 - inline as i32) / 2,
            width: room + 2.0 * pad,
            height: inline,
        },
        text: (left, room),
        face: Face::Mono,
        frame: Some(FieldBorder {
            radius: 4.0,
            surface_color: style.theme.chrome,
        }),
    }
}

impl Painter<'_> {
    /// Строка набора окошка: значок, поле в фокусе, у пустого - надпись `empty`, черта снизу.
    pub fn query_bar(
        &mut self,
        layout: FieldLayout,
        (icon, empty): (Icon, &str),
        input: InputView,
    ) {
        let (rect, dim) = (layout.rect, self.style.theme.dim);
        let Rect {
            left, top, height, ..
        } = rect;
        self.icon(
            icon,
            Size::S16,
            (left + self.scaled(16.0), top, height),
            dim,
        );
        if input.text.is_empty() {
            let at = (
                layout.text.0,
                self.style.scale.centered(Face::Body, top, height),
            );
            self.write(Face::Body, empty, at, dim);
        }
        let focus = FieldState {
            focus: true,
            ..FieldState::default()
        };
        self.field(layout, input, focus);
        let ring = self.style.scale.size(1.0);
        let rule = top + (height - ring) as i32;
        let hair = self.raised_hair();
        self.out.fill((left, rect.right()), rule, ring, hair);
    }

    pub fn field(&mut self, layout: FieldLayout, input: InputView, style: FieldState) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let (rect, face) = (layout.rect, layout.face);
        if let Some(frame) = layout.frame {
            let radius = self.scaled(frame.radius);
            if style.focus {
                self.focus_ring(rect, radius, frame.surface_color);
            }
            let edge = match (style.is_error, style.hovered) {
                (true, _) => theme.error,
                (false, true) => theme.dim,
                _ => theme.control,
            };
            let ring = scale.size(1.0) as f32;
            let (edges, place) = ((rect.left, rect.right()), (rect.top, rect.height));
            self.bordered_rect(edges, place, (radius, ring), (edge, theme.inset));
        }
        let (x, width) = layout.text;
        let (left, y) = (x.max(0.0), scale.centered(face, rect.top, rect.height));
        let line = self.fonts.lay(face, input.text, scale);
        let stops = line.stops();
        let origin = x - left.floor() - shift(stops, (width, scale), input);
        let clip = PixelRect {
            left: left as usize,
            top: 0,
            width: width.ceil() as usize,
            height: (rect.top + rect.height as i32).max(0) as usize,
        };
        self.out.part(clip, |out| {
            let tall = scale.line(face);
            if let Some((from, to)) = input.selection {
                let edges = (
                    origin + char_edge(stops, from),
                    origin + char_edge(stops, to),
                );
                out.fill(edges, y, tall, theme.selection);
            }
            out.text(&line, (origin, y), theme.text);
            if let Some(caret) = input.caret.filter(|_| style.focus) {
                let caret = origin + char_edge(stops, caret);
                let thick = (CARET * scale.ui).round().max(1.0);
                out.fill((caret, caret + thick), y, tall, theme.cursor);
            }
        });
    }
}

/// Поле ввода в строку: высота (`size-inline-control`) и поле текста внутри.
pub(crate) const INLINE_FIELD_HEIGHT: f32 = 20.0;
pub(crate) const FIELD_PAD: f32 = 6.0;

/// Курсор поля - брусок шириной 2.
pub(crate) const CARET: f32 = 2.0;

/// Поле ввода для отрисовки: текст, курсор (`None` - поле не правится) и выделение, номера
/// символов.
#[derive(Clone, Copy)]
pub struct InputView<'a> {
    pub text: &'a str,
    pub caret: Option<usize>,
    pub selection: Option<(usize, usize)>,
}

/// Рамка поля: скругление при масштабе 1 и цвет поверхности под полем (по нему - кольцо фокуса).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldBorder {
    pub radius: f32,
    pub surface_color: u32,
}

/// Место поля на холсте.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldLayout {
    /// Где поле принимает указатель; у поля в рамке - сама рамка.
    pub rect: Rect,
    /// Левый край и ширина текста; текст стоит посередине `rect` по высоте.
    pub text: (f32, f32),
    pub face: Face,
    /// `None` - строка набора окошка без своей рамки.
    pub frame: Option<FieldBorder>,
}

/// Граница символа `index` по границам `stops` разложенной строки; за концом - её конец.
pub(crate) fn char_edge(stops: &[f32], index: usize) -> f32 {
    stops
        .get(index)
        .or(stops.last())
        .copied()
        .unwrap_or_default()
}
