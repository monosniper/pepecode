//! Окошко изменения между строками текста: чем были строки до правки и что с ними сделать.

use std::{ops::Range, sync::Arc};

use super::{GhostButton, Painter};
use crate::draw::{Face, FloatingShape, Icon, Line, LineColors, PixelRect, Rect, UiStyle};

/// Размеры при масштабе 1: шапка, её кнопки, поля и черта между ними, поля прежнего текста, колонки
/// номера и знака, скругление слова.
const HEADER: f32 = 32.0;
const BUTTON: f32 = 24.0;
const PAD_LEFT: f32 = 12.0;
const PAD_RIGHT: f32 = 4.0;
const GAP: f32 = 4.0;
const LINE_PAD: f32 = 6.0;
const BODY_PAD: f32 = 4.0;
const NUMBER: f32 = 44.0;
const NUMBER_PAD: f32 = 8.0;
const SIGN: f32 = 20.0;
const WORD_RADIUS: f32 = 2.0;
/// Поля вокруг окошка: сверху и снизу, слева от колонок текста и до правого края.
const MARGIN_TOP: f32 = 2.0;
const MARGIN_BOTTOM: f32 = 4.0;
const INSET_LEFT: f32 = 14.0;
const MARGIN_RIGHT: f32 = 12.0;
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
    /// Пояснение после заголовка; в узком окошке укорачивается.
    pub note: &'a str,
    /// Все прежние строки изменения; у добавленного их нет.
    pub lines: &'a [OldLine],
    /// Номер первой из них, с единицы.
    pub first_line: usize,
    pub tab_width: usize,
    pub revert_label: &'a str,
    pub compare_label: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeCardSpot {
    Previous,
    Next,
    Revert,
    Compare,
    Close,
}

/// Раскладка окошка; места отсчитываются от его угла.
pub struct ChangeCardLayout {
    pub rect: Rect,
    /// Сколько строк видно.
    pub page: usize,
    header: usize,
    previous: Rect,
    next: Rect,
    separator: f32,
    revert: Rect,
    compare: Rect,
    close: Rect,
}

/// Сколько из прежних строк видно сразу.
fn visible_lines(line_count: usize) -> usize {
    line_count.min(VISIBLE_LINES)
}

fn card_height(style: &UiStyle, line_count: usize) -> usize {
    let scale = style.scale;
    let body = match visible_lines(line_count) {
        0 => 0,
        page => page * style.line() + 2 * scale.size(BODY_PAD),
    };

    scale.size(HEADER) + body
}

impl ChangeCardLayout {
    /// Сколько рядов текста нужно раздвинуть под окошко с `line_count` прежними строками.
    pub fn rows(style: &UiStyle, line_count: usize) -> usize {
        let margins = style.scale.size(MARGIN_TOP) + style.scale.size(MARGIN_BOTTOM);

        (card_height(style, line_count) + margins).div_ceil(style.line())
    }

    /// Раскладка в промежутке с верхом `top` области текста шириной `width`, у которой слева от строк
    /// колонки шириной `gutter`.
    pub fn new(
        painter: &Painter,
        card: &ChangeCard,
        (width, gutter): (f32, f32),
        top: i32,
    ) -> Self {
        let scale = painter.style.scale;
        let header = scale.size(HEADER);
        let left = gutter - painter.scaled(INSET_LEFT);
        let rect = Rect {
            left,
            top: top + scale.size(MARGIN_TOP) as i32,
            width: (width - painter.scaled(MARGIN_RIGHT) - left).max(1.0),
            height: card_height(painter.style, card.lines.len()),
        };
        let button_top = ((header - scale.size(BUTTON)) / 2) as i32;
        let button = |right: f32, width: f32| Rect {
            left: right - width,
            top: button_top,
            width,
            height: scale.size(BUTTON),
        };
        let (gap, side) = (painter.scaled(GAP), painter.scaled(BUTTON));
        let close = button(rect.width - painter.scaled(PAD_RIGHT), side);
        let revert_width = painter.labeled_width(Face::Label, card.revert_label);
        let compare_width = painter.labeled_width(Face::Label, card.compare_label);
        let compare = button(close.left - gap, compare_width);
        let revert = button(compare.left - gap, revert_width);
        let separator = revert.left - gap - painter.scaled(LINE_PAD / 2.0);
        let next = button(separator - painter.scaled(LINE_PAD), side);
        let previous = button(next.left - gap, side);

        ChangeCardLayout {
            rect,
            page: visible_lines(card.lines.len()),
            header,
            previous,
            next,
            separator,
            revert,
            compare,
            close,
        }
    }

    pub fn under(&self, at: (f64, f64)) -> Option<ChangeCardSpot> {
        let spots = [
            ChangeCardSpot::Previous,
            ChangeCardSpot::Next,
            ChangeCardSpot::Revert,
            ChangeCardSpot::Compare,
            ChangeCardSpot::Close,
        ];

        (spots.into_iter()).find(|spot| self.button_rect(*spot).contains(at))
    }

    pub fn button_rect(&self, spot: ChangeCardSpot) -> Rect {
        match spot {
            ChangeCardSpot::Previous => self.previous,
            ChangeCardSpot::Next => self.next,
            ChangeCardSpot::Revert => self.revert,
            ChangeCardSpot::Compare => self.compare,
            ChangeCardSpot::Close => self.close,
        }
    }
}

impl ChangeCard<'_> {
    fn lay(&self, painter: &Painter, old: &OldLine) -> Arc<Line> {
        let layout = (self.tab_width, 0, None);

        (painter.fonts).lay_code(&old.text, layout, painter.style.scale)
    }

    /// Рисует окошко; `top` - на сколько строк прокручен прежний текст.
    pub fn paint(
        &self,
        painter: &mut Painter,
        layout: &ChangeCardLayout,
        top: f64,
        hovered: Option<ChangeCardSpot>,
    ) {
        painter.float(layout.rect, FloatingShape::Popup);
        self.paint_header(painter, layout, hovered);
        if layout.page > 0 {
            self.paint_lines(painter, layout, top);
        }
    }

    fn paint_header(
        &self,
        painter: &mut Painter,
        layout: &ChangeCardLayout,
        hovered: Option<ChangeCardSpot>,
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let (corner, height) = ((layout.rect.left, layout.rect.top), layout.header);
        let left = corner.0 + painter.scaled(PAD_LEFT);
        let title_top = scale.centered(Face::Label, corner.1, height);
        let right = corner.0 + layout.previous.left - painter.scaled(GAP);
        let title = (painter.fonts).fit(Face::Label, self.title, right - left, scale);
        painter.out.text(&title, (left, title_top), theme.text);
        let note_left = left + title.width() + painter.scaled(GAP);
        let note_room = right - note_left;
        if note_room > 0.0 {
            let note = (painter.fonts).fit(Face::Caption, self.note, note_room, scale);
            let note_top = scale.centered(Face::Caption, corner.1, height);
            painter.out.text(&note, (note_left, note_top), theme.dim);
        }
        let ghost = |spot| {
            let rect = layout.button_rect(spot);

            GhostButton {
                rect: Rect {
                    left: corner.0 + rect.left,
                    top: corner.1 + rect.top,
                    ..rect
                },
                radius: 4.0,
                surface: theme.raised,
                hovered: hovered == Some(spot),
                is_on: false,
                disabled: false,
            }
        };
        for (spot, icon) in [
            (ChangeCardSpot::Previous, Icon::ArrowUp),
            (ChangeCardSpot::Next, Icon::ArrowDown),
            (ChangeCardSpot::Close, Icon::X),
        ] {
            painter.icon_button((icon, theme.muted), ghost(spot));
        }
        for (spot, icon, label) in [
            (ChangeCardSpot::Revert, Icon::Undo, self.revert_label),
            (ChangeCardSpot::Compare, Icon::Split, self.compare_label),
        ] {
            painter.labeled_button((icon, label, Face::Label), ghost(spot), theme.text);
        }
        let (border, inset) = (scale.size(1.0), scale.size(LINE_PAD));
        let separator_left = corner.0 + layout.separator;
        let hair = painter.raised_hair();
        painter.out.fill(
            (separator_left, separator_left + border as f32),
            corner.1 + inset as i32,
            height - 2 * inset,
            hair,
        );
        if layout.page > 0 {
            let edges = (corner.0, layout.rect.right());
            let line_top = corner.1 + (height - border) as i32;
            painter.out.fill(edges, line_top, border, hair);
        }
    }

    fn paint_lines(&self, painter: &mut Painter, layout: &ChangeCardLayout, top: f64) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let line_height = painter.style.line();
        let (left, width) = (layout.rect.left, layout.rect.width);
        let body_top = layout.rect.top + (layout.header + scale.size(BODY_PAD)) as i32;
        let body_bottom = body_top + (layout.page * line_height) as i32;
        // Часть окошка бывает выше области текста: рисуется только то, что ниже её края.
        let (visible_top, visible_bottom) = (body_top.max(0), body_bottom.max(0));
        let body = PixelRect {
            left: left.round() as usize,
            top: visible_top as usize,
            width: width as usize,
            height: (visible_bottom - visible_top) as usize,
        };
        let first = top.max(0.0) as usize;
        painter.viewport(body, |painter| {
            for (index, old) in self.lines.iter().enumerate().skip(first) {
                let offset = ((index as f64 - top) * line_height as f64).round() as i32;
                let row_top = body_top - visible_top + offset;
                if row_top >= body.height as i32 {
                    break;
                }
                painter
                    .out
                    .fill((0.0, width), row_top, line_height, theme.removed);
                let number = (self.first_line + index).to_string();
                let number_left =
                    painter.scaled(NUMBER - NUMBER_PAD) - painter.width(Face::Small, &number);
                let number_top = scale.centered(Face::Small, row_top, line_height);
                painter.write(Face::Small, &number, (number_left, number_top), theme.dim);
                let sign_left = painter.scaled(NUMBER)
                    + (painter.scaled(SIGN) - painter.width(Face::Code, "−")) / 2.0;
                painter.write(Face::Code, "−", (sign_left, row_top), theme.deleted);
                self.paint_line(painter, old, row_top);
            }
        });
    }

    fn paint_line(&self, painter: &mut Painter, old: &OldLine, row_top: i32) {
        let theme = painter.style.theme;
        let line = self.lay(painter, old);
        let left = painter.scaled(NUMBER + SIGN);
        let (_, fill) = theme.changed_words();
        for (from, to) in (old.words.iter())
            .flat_map(|word| line.char_ranges(word.start, word.end))
            .collect::<Vec<_>>()
        {
            let edges = (left + from, left + to);
            let radius = painter.scaled(WORD_RADIUS);
            let rows = (row_top, painter.style.line());
            painter.out.round(edges, rows, radius, fill);
        }
        (painter.out).code(&line, (left, row_top), theme.text, old.colors.clone());
    }
}
