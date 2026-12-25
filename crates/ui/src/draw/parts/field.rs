//! Поле ввода: рисует рамку по состоянию, текст с выделением и курсором, находит символ под
//! указателем.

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

/// На сколько сдвинуть текст поля влево, чтобы курсор всегда был виден, а скрытый методом ввода -
/// конец набираемого.
fn scroll_left(char_edges: &[f32], (width, scale): (f32, Scale), input: InputView) -> f32 {
    let caret = input.caret.or(input.preedit.map(|(_, end)| end));
    let caret_left = char_edge(char_edges, caret.unwrap_or(0));

    (caret_left + CARET * scale.ui - width).max(0.0)
}

/// Ближайшая к `x` граница символа поля `input`, нарисованного на месте `layout`. Подходит и `x` за
/// краями поля.
pub fn char_at_x(
    (fonts, scale): (&Fonts, Scale),
    layout: FieldLayout,
    input: InputView,
    x: f64,
) -> usize {
    let line = fonts.lay(layout.face, input.text, scale);
    let char_edges = line.stops();
    let x = (x - f64::from(layout.text.0)) as f32
        + scroll_left(char_edges, (layout.text.1, scale), input);
    let distance = |index: usize| (char_edge(char_edges, index) - x).abs();

    (0..=input.text.chars().count())
        .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
        .unwrap_or(0)
}

/// Место поля ввода, которое открывается вместо строки статуса шириной `width`. Поле начинается
/// после подписи `label` и тянется до правого края: пункты справа в это время не показываются.
pub fn status_field((style, fonts): (&UiStyle, &Fonts), width: usize, label: &str) -> FieldLayout {
    let scale = style.scale;
    let (gap, padding, margin) = (
        Status::GAP * scale.ui,
        FIELD_PAD * scale.ui,
        Status::LEFT * scale.ui,
    );
    let left = margin + fonts.width(Face::Caption, label, scale) + 2.0 * padding;
    let right = width as f32 - margin - gap - padding;
    let text_width = (right - left).max(1.0);
    let (bar_height, field_height) = (
        scale.size(STATUS_BAR_HEIGHT),
        scale.size(INLINE_FIELD_HEIGHT),
    );

    FieldLayout {
        rect: Rect {
            left: left - padding,
            top: (bar_height as i32 - field_height as i32) / 2,
            width: text_width + 2.0 * padding,
            height: field_height,
        },
        text: (left, text_width),
        face: Face::Mono,
        frame: Some(FieldBorder {
            radius: 4.0,
            surface_color: style.theme.chrome,
        }),
    }
}

impl Painter<'_> {
    /// Рисует рамку поля `rect`: с фокусом вокруг неё кольцо.
    pub(crate) fn field_frame(&mut self, rect: Rect, frame: FieldBorder, state: FieldState) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let radius = self.scaled(frame.radius);
        if state.focus {
            self.focus_ring(rect, radius, frame.surface_color);
        }
        let border_color = match (state.is_error, state.hovered) {
            (true, _) => theme.error,
            (false, true) => theme.dim,
            _ => theme.control,
        };
        let border = scale.size(1.0) as f32;
        let (edges, rows) = ((rect.left, rect.right()), (rect.top, rect.height));
        self.bordered_rect(edges, rows, (radius, border), (border_color, theme.inset));
    }

    /// Рисует строку запроса окошка: значок, поле в фокусе, черту снизу; в пустом поле - надпись
    /// `placeholder`.
    pub fn query_bar(
        &mut self,
        layout: FieldLayout,
        (icon, placeholder): (Icon, &str),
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
            self.write(Face::Body, placeholder, at, dim);
        }
        let focused = FieldState {
            focus: true,
            ..FieldState::default()
        };
        self.field(layout, input, focused);
        let border = self.style.scale.size(1.0);
        let border_top = top + (height - border) as i32;
        let border_color = self.raised_hair();
        self.out
            .fill((left, rect.right()), border_top, border, border_color);
    }

    pub fn field(&mut self, layout: FieldLayout, input: InputView, state: FieldState) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let (rect, face) = (layout.rect, layout.face);
        if let Some(frame) = layout.frame {
            self.field_frame(rect, frame, state);
        }
        let (x, width) = layout.text;
        let (left, text_top) = (x.max(0.0), scale.centered(face, rect.top, rect.height));
        let line = self.fonts.lay(face, input.text, scale);
        let char_edges = line.stops();
        let text_left = x - left.floor() - scroll_left(char_edges, (width, scale), input);
        let clip = PixelRect {
            left: left as usize,
            top: 0,
            width: width.ceil() as usize,
            height: (rect.top + rect.height as i32).max(0) as usize,
        };
        self.out.part(clip, |out| {
            let line_height = scale.line(face);
            if let Some((start, end)) = input.selection {
                for (left, right) in line.char_ranges(start, end) {
                    let edges = (text_left + left, text_left + right);
                    out.fill(edges, text_top, line_height, theme.selection);
                }
            }
            out.text(&line, (text_left, text_top), theme.text);
            if let Some((start, end)) = input.preedit {
                let thickness = scale.size(1.0);
                let top = text_top + (line_height - thickness) as i32;
                for (left, right) in line.char_ranges(start, end) {
                    let edges = (text_left + left, text_left + right);
                    out.fill(edges, top, thickness, theme.text);
                }
            }
            // Скрытый методом ввода курсор места не теряет: у него показаны окна IME.
            let caret = input.caret.or(input.preedit.map(|(start, _)| start));
            if let Some(caret) = caret.filter(|_| state.focus) {
                let caret_left = text_left + char_edge(char_edges, caret);
                let thickness = (CARET * scale.ui).round().max(1.0);
                let edges = (caret_left, caret_left + thickness);
                out.mark_text_caret(edges, text_top, line_height);
                if input.caret.is_some() {
                    out.fill(edges, text_top, line_height, theme.cursor);
                }
            }
        });
    }
}

/// Поле ввода в строку: высота (`size-inline-control`) и поле текста внутри.
pub const INLINE_FIELD_HEIGHT: f32 = 20.0;
pub const FIELD_PAD: f32 = 6.0;

/// Ширина курсора в поле.
pub(crate) const CARET: f32 = 2.0;

/// Что показывает поле ввода: текст, курсор и выделение номерами символов. Без курсора (`None`)
/// поле не правится.
#[derive(Clone, Copy)]
pub struct InputView<'a> {
    pub text: &'a str,
    pub caret: Option<usize>,
    pub selection: Option<(usize, usize)>,
    /// Неподтверждённый текст IME внутри `text`: он подчёркнут.
    pub preedit: Option<(usize, usize)>,
}

/// Рамка поля: скругление при масштабе 1 и цвет поверхности под полем, на котором рисуется кольцо
/// фокуса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldBorder {
    pub radius: f32,
    pub surface_color: u32,
}

/// Место поля на холсте.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldLayout {
    /// Где поле принимает указатель. У поля с рамкой это сама рамка.
    pub rect: Rect,
    /// Левый край и ширина текста; текст стоит посередине `rect` по высоте.
    pub text: (f32, f32),
    pub face: Face,
    /// `None` - строка запроса окошка: своей рамки у неё нет.
    pub frame: Option<FieldBorder>,
}

/// Левый край символа `index` по краям символов `char_edges`; за концом текста - его правый край.
pub(crate) fn char_edge(char_edges: &[f32], index: usize) -> f32 {
    char_edges
        .get(index)
        .or(char_edges.last())
        .copied()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Item};

    /// Заливки поля с текстом: левый и правый край в символах от начала текста, высота и цвет.
    fn fills(input: InputView, focus: bool) -> (Vec<(f32, f32, usize, u32)>, DrawList) {
        let (fonts, style) = (Fonts::new(), &DEFAULT_STYLE);
        let mut list = DrawList::default();
        let layout = FieldLayout {
            rect: Rect {
                left: 10.0,
                top: 0,
                width: 220.0,
                height: 28,
            },
            text: (20.0, 200.0),
            face: Face::Mono,
            frame: None,
        };
        let state = FieldState {
            focus,
            ..FieldState::default()
        };
        let out = &mut list;
        Painter {
            out,
            style,
            fonts: &fonts,
        }
        .field(layout, input, state);
        let cell = fonts.width(Face::Mono, "0", style.scale);
        let fills = (list.items().iter()).filter_map(|item| match item {
            Item::Fill {
                edges,
                height,
                color,
                ..
            } => Some((
                (edges.0 / cell).round(),
                (edges.1 / cell).round(),
                *height,
                *color,
            )),
            _ => None,
        });

        (fills.collect(), list)
    }

    #[test]
    fn unconfirmed_text_is_underlined_and_keeps_the_place_of_a_hidden_caret() {
        let theme = &DEFAULT_STYLE.theme;
        let line_height = DEFAULT_STYLE.scale.line(Face::Mono);
        let composing = |caret| InputView {
            text: "abниcd",
            caret,
            selection: None,
            preedit: Some((2, 4)),
        };
        let (drawn_fills, list) = fills(composing(Some(4)), true);
        assert_eq!(
            drawn_fills[0],
            (2.0, 4.0, 1, theme.text),
            "черта под набираемым"
        );
        assert_eq!((drawn_fills[1].0, drawn_fills[1].2), (4.0, line_height));
        assert_eq!((drawn_fills.len(), drawn_fills[1].3), (2, theme.cursor));
        let caret_left = list.text_caret().unwrap().0;
        let (drawn_fills, list) = fills(composing(None), true);
        assert_eq!(drawn_fills.len(), 1, "курсор скрыт");
        assert!(list.text_caret().unwrap().0 < caret_left);
        let (_, list) = fills(composing(Some(4)), false);
        assert_eq!(list.text_caret(), None, "без фокуса не набирают");
    }

    /// Метод ввода скрыл курсор: длинное поле остаётся у набираемого.
    #[test]
    fn long_field_stays_at_the_unconfirmed_text() {
        let text = "a".repeat(100);
        let composing = |caret| InputView {
            text: &text,
            caret,
            selection: None,
            preedit: Some((90, 95)),
        };
        let text_left = |caret| {
            let (_, list) = fills(composing(caret), true);

            list.texts().first().map_or(0.0, |text| text.left)
        };
        assert!(text_left(Some(95)) < 0.0);
        assert_eq!(text_left(None), text_left(Some(95)));
    }

    #[test]
    fn selection_of_right_to_left_text_covers_its_letters() {
        let input = InputView {
            text: "ab שלום",
            caret: Some(5),
            selection: Some((1, 5)),
            preedit: None,
        };
        let (drawn_fills, _) = fills(input, true);
        let selection = DEFAULT_STYLE.theme.selection;
        let selected = drawn_fills.iter().filter(|fill| fill.3 == selection);
        let edges: Vec<(f32, f32)> = selected.map(|fill| (fill.0, fill.1)).collect();
        assert_eq!(edges, [(1.0, 3.0), (5.0, 7.0)]);
    }
}
