//! Окошко с выводом программы: шапка с итогом, вывод моноширинным текстом и подвал с действиями.

use super::{GhostButton, Painter, button::narrowed};
use crate::draw::{
    Face, Fit, FloatingShape, HAIRLINE_ALPHA, Icon, PixelRect, Rect, Size, canvas::blend,
};

/// Размеры при масштабе 1: ширина, высота шапки и подвала, строка вывода, поля и видимые строки.
const WIDTH: f32 = 560.0;
const HEAD: f32 = 36.0;
const FOOT: f32 = 36.0;
const LINE: f32 = 18.0;
const PAD: f32 = 12.0;
const PAD_LINES: f32 = 8.0;
const GAP: f32 = 8.0;
const BUTTON: f32 = 24.0;
const BUTTON_GAP: f32 = 4.0;
const FOOT_PAD: f32 = 6.0;
const MAX_LINES: usize = 16;
/// Место окошка: поля до левого края окна и до строки статуса.
const MARGIN: (f32, f32) = (12.0, 10.0);

#[derive(Clone, Debug, PartialEq)]
pub struct OutputWindow<'a> {
    pub title: &'a str,
    /// Сведения у правого края шапки.
    pub detail: &'a str,
    pub lines: &'a [String],
    /// Первая видимая строка.
    pub first_line: usize,
    pub note: &'a str,
    /// Действия справа налево не переставляются; первое - с рамкой.
    pub buttons: &'a [String],
    /// Номер кнопки, выбранной клавишами.
    pub focus: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputSpot {
    Close,
    Lines,
    Button(usize),
}

/// Раскладка окошка от его угла.
pub struct OutputLayout {
    size: (f32, usize),
    /// Сколько строк вывода видно.
    pub page: usize,
    close: Rect,
    buttons: Vec<Rect>,
}

impl OutputLayout {
    /// Раскладывает окошко, которому доступны `available` точек ширины и высоты.
    pub fn new(painter: &Painter, window: &OutputWindow, available: (f32, f32)) -> Self {
        let scale = painter.style.scale;
        let px = |size: f32| scale.size(size);
        let fixed_height = px(HEAD) + px(FOOT) + 2 * px(PAD_LINES);
        let room = (available.1 - painter.scaled(MARGIN.1)) as usize;
        let max_page = (room.saturating_sub(fixed_height) / px(LINE)).clamp(1, MAX_LINES);
        let page = window.lines.len().clamp(1, max_page);
        let height = fixed_height + page * px(LINE);
        let width = painter
            .scaled(WIDTH)
            .min(available.0 - 2.0 * painter.scaled(MARGIN.0));
        let foot_top = (height - px(FOOT)) as i32;
        let mut right = width - painter.scaled(FOOT_PAD);
        let widths = (window.buttons.iter())
            .map(|label| painter.solid_width(BUTTON, (None, label, None)))
            .collect();
        let gaps = window.buttons.len().saturating_sub(1) as f32 * painter.scaled(BUTTON_GAP);
        let widths = narrowed(widths, right - painter.scaled(PAD) - gaps);
        let mut buttons: Vec<Rect> = (widths.into_iter().rev())
            .map(|button_width| {
                let rect = Rect {
                    left: right - button_width,
                    top: foot_top + (px(FOOT) - px(BUTTON)) as i32 / 2,
                    width: button_width,
                    height: px(BUTTON),
                };
                right = rect.left - painter.scaled(BUTTON_GAP);

                rect
            })
            .collect();
        buttons.reverse();

        OutputLayout {
            size: (width, height),
            page,
            close: Rect {
                left: width - painter.scaled(FOOT_PAD + BUTTON),
                top: (px(HEAD) - px(BUTTON)) as i32 / 2,
                width: painter.scaled(BUTTON),
                height: px(BUTTON),
            },
            buttons,
        }
    }

    /// Место окошка над тем, что начинается на высоте `bottom`.
    pub fn place(&self, painter: &Painter, bottom: f32) -> PixelRect {
        let top = bottom - painter.scaled(MARGIN.1) - self.size.1 as f32;

        PixelRect {
            left: painter.scaled(MARGIN.0) as usize,
            top: top.max(0.0) as usize,
            width: self.size.0 as usize,
            height: self.size.1,
        }
    }

    pub fn under(&self, painter: &Painter, at: (f64, f64)) -> Option<OutputSpot> {
        if self.close.contains(at) {
            return Some(OutputSpot::Close);
        }
        if let Some(button) = self.buttons.iter().position(|rect| rect.contains(at)) {
            return Some(OutputSpot::Button(button));
        }
        let scale = painter.style.scale;
        let rows = scale.size(HEAD) as f64..(self.size.1 - scale.size(FOOT)) as f64;

        rows.contains(&at.1).then_some(OutputSpot::Lines)
    }

    /// Рисует окошко на месте `area` окна.
    pub fn paint(
        &self,
        painter: &mut Painter,
        window: &OutputWindow,
        area: PixelRect,
        hovered: Option<OutputSpot>,
    ) {
        let theme = painter.style.theme;
        let border = painter.style.scale.size(1.0);
        let (edges, top) = ((area.left as f32, area.right() as f32), area.top as i32);
        painter.float(
            Rect {
                left: edges.0,
                top,
                width: self.size.0,
                height: self.size.1,
            },
            FloatingShape::Popup,
        );
        painter.bordered_rect(
            edges,
            (top, area.height),
            (painter.scaled(FloatingShape::Popup.radius()), border as f32),
            (theme.error, theme.raised),
        );
        painter.part(area, |painter| self.paint_content(painter, window, hovered));
    }

    fn paint_content(
        &self,
        painter: &mut Painter,
        window: &OutputWindow,
        hovered: Option<OutputSpot>,
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let (width, height) = self.size;
        let (header_height, footer_height) = (scale.size(HEAD), scale.size(FOOT));
        let border = scale.size(1.0);
        let (left, right) = (painter.scaled(PAD), width - painter.scaled(PAD));
        let icon_row = (left, 0, header_height);
        painter.icon(Icon::Error, Size::S16, icon_row, theme.error);
        let detail_right = self.close.left - painter.scaled(GAP);
        let title_left = left + scale.icon(Size::S16) + painter.scaled(GAP);
        let detail_row = ((title_left, detail_right), 0, header_height);
        let detail_left = painter.row_aside((Face::Small, window.detail), detail_row, theme.dim);
        let title_edges = (title_left, detail_left - painter.scaled(GAP));
        let row = (title_edges, 0, header_height);
        painter.write_row((Face::Strong, window.title), row, Fit::CutEnd, theme.text);
        let ghost = GhostButton {
            rect: self.close,
            radius: 4.0,
            surface: theme.raised,
            hovered: hovered == Some(OutputSpot::Close),
            is_on: false,
            disabled: false,
        };
        painter.icon_button((Icon::X, theme.dim), ghost);
        let inner = (border as f32, width - border as f32);
        let lines_height = height - header_height - footer_height;
        (painter.out).fill(inner, header_height as i32, lines_height, theme.inset);
        let hair = blend(theme.raised, theme.text, HAIRLINE_ALPHA);
        for line_top in [header_height as i32, (height - footer_height) as i32] {
            painter.out.fill(inner, line_top, border, hair);
        }
        let line_height = scale.size(LINE);
        let first_top = (header_height + scale.size(PAD_LINES)) as i32;
        let lines = window.lines.iter().skip(window.first_line).take(self.page);
        for (row, line) in lines.enumerate() {
            let top = first_top + (row * line_height) as i32;
            let row = ((left, right), top, line_height);
            painter.write_row((Face::Mono, line), row, Fit::CutEnd, theme.text);
        }
        let foot_top = (height - footer_height) as i32;
        let note_right = (self.buttons.first()).map_or(right, |rect| rect.left);
        let note_edges = (left, note_right - painter.scaled(GAP));
        let row = (note_edges, foot_top, footer_height);
        painter.write_row((Face::Caption, window.note), row, Fit::CutEnd, theme.dim);
        for (index, (label, &rect)) in window.buttons.iter().zip(&self.buttons).enumerate() {
            if window.focus == Some(index) {
                painter.focus_ring(rect, painter.scaled(4.0), theme.raised);
            }
            let is_hovered = hovered == Some(OutputSpot::Button(index));
            painter.text_button((label, rect), index == 0, (theme.raised, is_hovered));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts};

    #[test]
    fn long_output_is_cut_to_the_page_and_parts_are_found() {
        let fonts = Fonts::new();
        let painter = Painter {
            out: &mut DrawList::default(),
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let lines: Vec<String> = (0..100).map(|line| line.to_string()).collect();
        let buttons = ["Повторить".to_owned(), "Закрыть".to_owned()];
        let window = OutputWindow {
            title: "Отказ",
            detail: "",
            lines: &lines,
            first_line: 0,
            note: "",
            buttons: &buttons,
            focus: None,
        };
        let layout = OutputLayout::new(&painter, &window, (1000.0, 700.0));
        assert_eq!(layout.page, MAX_LINES);
        let low = OutputLayout::new(&painter, &window, (1000.0, 200.0));
        assert!(low.page < MAX_LINES && low.size.1 <= 200);
        let short = OutputWindow {
            lines: &lines[..2],
            ..window
        };
        assert_eq!(OutputLayout::new(&painter, &short, (1000.0, 700.0)).page, 2);
        assert_eq!(
            layout.under(&painter, (30.0, 60.0)),
            Some(OutputSpot::Lines)
        );
        for (index, rect) in layout.buttons.iter().enumerate() {
            let at = (f64::from(rect.left + 1.0), f64::from(rect.top + 1));
            assert_eq!(layout.under(&painter, at), Some(OutputSpot::Button(index)));
        }
        assert_eq!(layout.under(&painter, (30.0, 10.0)), None, "шапка");
    }
}
