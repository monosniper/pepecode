//! Окошко изменения у полосы git: чем были строки до правки и что с ними сделать.

use std::ops::Range;

use super::{GhostButton, Painter};
use crate::draw::{Face, FloatingShape, Icon, LineColors, PixelRect, Rect, UiStyle};

/// Размеры при масштабе 1: шапка, её кнопки и поля, поля прежнего текста, скругление слова.
const HEADER: f32 = 32.0;
const BUTTON: f32 = 24.0;
const PAD: f32 = 12.0;
const GAP: f32 = 4.0;
const TEXT_PAD: f32 = 8.0;
const BODY_PAD: f32 = 4.0;
const WORD_RADIUS: f32 = 2.0;
/// Сколько прежних строк видно без прокрутки.
const VISIBLE_LINES: usize = 12;

/// Прежняя строка.
#[derive(Clone, Debug)]
pub struct OldLine {
    pub text: String,
    pub colors: Option<LineColors>,
    /// Символы, которых нет в новой строке.
    pub words: Vec<Range<usize>>,
}

pub struct ChangeCard<'a> {
    pub title: &'a str,
    /// Все прежние строки изменения; у добавленного их нет.
    pub lines: &'a [OldLine],
    pub tab_width: usize,
    pub revert_label: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeCardSpot {
    Previous,
    Next,
    Revert,
}

/// Раскладка окошка; места отсчитываются от его угла.
pub struct ChangeCardLayout {
    pub width: f32,
    pub height: usize,
    /// Сколько строк видно.
    pub page: usize,
    header: usize,
    previous: Rect,
    next: Rect,
    revert: Rect,
}

impl ChangeCardLayout {
    /// Раскладка в окошке не шире `max_width` и не выше `max_height`.
    pub fn new(
        painter: &Painter,
        card: &ChangeCard,
        (max_width, max_height): (f32, usize),
    ) -> Self {
        let scale = painter.style.scale;
        let (header, line) = (scale.size(HEADER), painter.style.line());
        let fitting = max_height.saturating_sub(header + 2 * scale.size(BODY_PAD)) / line;
        let page = card.lines.len().min(VISIBLE_LINES).min(fitting.max(1));
        let revert_width = painter.solid_width(BUTTON, (None, card.revert_label, None));
        let buttons = 2.0 * painter.scaled(BUTTON) + revert_width + 3.0 * painter.scaled(GAP);
        let title = painter.scaled(PAD) + painter.width(Face::Small, card.title);
        let header_width = title + painter.scaled(PAD) + buttons;
        let text_width = (card.lines.iter())
            .map(|old| card.lay(painter, old).width())
            .fold(0.0, f32::max);
        let width = header_width.max(text_width + 2.0 * painter.scaled(TEXT_PAD));
        let width = width.min(max_width).max(1.0).round();
        let body = match page {
            0 => 0,
            page => page * line + 2 * scale.size(BODY_PAD),
        };
        let top = ((header - scale.size(BUTTON)) / 2) as i32;
        let button = |right: f32, width: f32| Rect {
            left: right - width,
            top,
            width,
            height: scale.size(BUTTON),
        };
        let revert = button(width - painter.scaled(GAP), revert_width);
        let next = button(revert.left - painter.scaled(GAP), painter.scaled(BUTTON));
        let previous = button(next.left, painter.scaled(BUTTON));

        ChangeCardLayout {
            width,
            height: header + body,
            page,
            header,
            previous,
            next,
            revert,
        }
    }

    /// Левый край прежнего текста: под ним стоит нынешний.
    pub fn text_left(style: &UiStyle) -> f32 {
        TEXT_PAD * style.scale.ui
    }

    pub fn under(&self, at: (f64, f64)) -> Option<ChangeCardSpot> {
        let spots = [
            ChangeCardSpot::Previous,
            ChangeCardSpot::Next,
            ChangeCardSpot::Revert,
        ];

        (spots.into_iter()).find(|spot| self.button_rect(*spot).contains(at))
    }

    pub fn button_rect(&self, spot: ChangeCardSpot) -> Rect {
        match spot {
            ChangeCardSpot::Previous => self.previous,
            ChangeCardSpot::Next => self.next,
            ChangeCardSpot::Revert => self.revert,
        }
    }
}

impl ChangeCard<'_> {
    fn lay(&self, painter: &Painter, old: &OldLine) -> std::sync::Arc<crate::draw::Line> {
        let layout = (self.tab_width, 0, None);

        (painter.fonts).lay_code(&old.text, layout, painter.style.scale)
    }

    /// Рисует окошко в `rect`; `top` - насколько прокручен прежний текст, в строках.
    pub fn paint(
        &self,
        painter: &mut Painter,
        layout: &ChangeCardLayout,
        (rect, top): (Rect, f64),
        hovered: Option<ChangeCardSpot>,
    ) {
        painter.float(rect, FloatingShape::Popup);
        let area = PixelRect {
            left: rect.left.max(0.0) as usize,
            top: rect.top.max(0) as usize,
            width: rect.width as usize,
            height: rect.height,
        };
        painter.part(area, |painter| {
            self.paint_header(painter, layout, hovered);
            if layout.page > 0 {
                self.paint_lines(painter, layout, top);
            }
        });
    }

    fn paint_header(
        &self,
        painter: &mut Painter,
        layout: &ChangeCardLayout,
        hovered: Option<ChangeCardSpot>,
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let at = (
            painter.scaled(PAD),
            scale.centered(Face::Small, 0, layout.header),
        );
        painter.write(Face::Small, self.title, at, theme.muted);
        let steps = [
            (ChangeCardSpot::Previous, Icon::ArrowUp),
            (ChangeCardSpot::Next, Icon::ArrowDown),
        ];
        for (spot, icon) in steps {
            let ghost = GhostButton {
                rect: layout.button_rect(spot),
                radius: 4.0,
                surface: theme.raised,
                hovered: hovered == Some(spot),
                is_on: false,
                disabled: false,
            };
            painter.icon_button((icon, theme.muted), ghost);
        }
        let is_hovered = hovered == Some(ChangeCardSpot::Revert);
        let button = (self.revert_label, layout.revert);
        painter.text_button(button, true, (theme.raised, is_hovered));
    }

    fn paint_lines(&self, painter: &mut Painter, layout: &ChangeCardLayout, top: f64) {
        let (theme, scale, line_height) = (
            painter.style.theme,
            painter.style.scale,
            painter.style.line(),
        );
        let border = scale.size(1.0);
        let hair = painter.raised_hair();
        let edges = (0.0, layout.width);
        (painter.out).fill(edges, layout.header as i32, border, hair);
        let body = PixelRect {
            left: 0,
            top: layout.header + scale.size(BODY_PAD),
            width: layout.width as usize,
            height: layout.page * line_height,
        };
        painter.part(body, |painter| {
            let first = top.max(0.0) as usize;
            for (index, old) in self.lines.iter().enumerate().skip(first) {
                let row_top = ((index as f64 - top) * line_height as f64).round() as i32;
                if row_top >= body.height as i32 {
                    break;
                }
                painter.out.fill(edges, row_top, line_height, theme.removed);
                let line = self.lay(painter, old);
                let left = painter.scaled(TEXT_PAD);
                for word in &old.words {
                    for (from, to) in line.char_ranges(word.start, word.end) {
                        let edges = (left + from, left + to);
                        let radius = painter.scaled(WORD_RADIUS);
                        let (_, fill) = painter.style.theme.changed_words();
                        (painter.out).round(edges, (row_top, line_height), radius, fill);
                    }
                }
                (painter.out).code(&line, (left, row_top), theme.text, old.colors.clone());
            }
        });
    }
}
