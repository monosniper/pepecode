//! Окно "Слияние": свой текст, результат и их текст рядом. Результат рисует сам редактор, здесь -
//! всё вокруг него и две крайние колонки.

use pepe_core::merge_result::MergeSide;

use super::{
    FilledButton, FilledButtonKind, GhostButton, Painter, RowState, button::narrowed,
    diff::MAX_LINE_LEN,
};
use crate::draw::{
    Face, Fit, FloatingShape, HAIRLINE_ALPHA, Icon, Label, LineColors, LineFill, PixelRect, Rect,
    Size,
};

/// Размеры при масштабе 1: поля вокруг окна, шапка, ряд файлов, ряд с переходом, пояснения цветов,
/// подвал и поля внутри.
const MARGIN_X: f32 = 48.0;
const MARGIN_TOP: f32 = 52.0;
const MARGIN_BOTTOM: f32 = 48.0;
const HEADER: f32 = 38.0;
const FILES: f32 = 24.0;
const BAR: f32 = 40.0;
const LEGEND: f32 = 24.0;
const FOOTER: f32 = 56.0;
const PAD: f32 = 12.0;
const GAP: f32 = 6.0;
const BUTTON: f32 = 24.0;
const DONE: f32 = 32.0;
const SWATCH: f32 = 12.0;
/// Колонка: высота заголовка, номера строк и место кнопок у края к результату.
const COLUMN_HEADER: f32 = 34.0;
const NUMBER: f32 = 36.0;
const NUMBER_PAD: f32 = 8.0;
const ACTIONS: f32 = 44.0;
const ACTION: f32 = 20.0;
const COLUMN_RADIUS: f32 = 10.0;
/// Доля ряда с переходом, больше которой не занимают кнопки "взять всё".
const TAKE_SHARE: f32 = 0.6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeSpot {
    Close,
    File(usize),
    Previous,
    Next,
    TakeAll(MergeSide),
    /// Взять в результат кусок с этим номером с этой стороны.
    Take(MergeSide, usize),
    /// Отказаться от него.
    Refuse(MergeSide, usize),
    /// Текст крайней колонки.
    Side(MergeSide),
    Abort,
    Done,
}

/// Файл в ряду наверху.
pub struct MergeTab<'a> {
    pub name: &'a str,
    pub note: &'a str,
    pub is_solved: bool,
}

pub struct MergeView<'a> {
    pub title: &'a str,
    /// Сколько конфликтов осталось во всех файлах.
    pub note: &'a str,
    pub files: &'a [MergeTab<'a>],
    pub shown_file: usize,
    /// Что во что сливают.
    pub direction: &'a str,
    /// "Конфликт 2 / 3".
    pub position: &'a str,
    pub take_all: [&'a str; 2],
    pub legend: [(LineFill, &'a str); 4],
    pub columns: [&'a str; 3],
    pub abort: &'a str,
    pub rest: &'a str,
    pub done: &'a str,
    pub can_finish: bool,
    /// Клавиши у результата.
    pub has_result_focus: bool,
    pub hovered: Option<MergeSpot>,
}

/// Строка крайней колонки.
pub struct MergeLine {
    /// Верх от верха колонки под её заголовком.
    pub top: i32,
    /// `None` - сторона эти строки удалила.
    pub number: Option<usize>,
    pub text: String,
    pub tab_width: usize,
    pub colors: Option<LineColors>,
    pub fill: Option<LineFill>,
    /// От этого изменения отказались.
    pub is_refused: bool,
    pub mark: Option<MergeMark>,
}

/// Что стоит у первой строки конфликта; число - номер куска.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeMark {
    /// Кнопки "взять" и "отказаться".
    Buttons(usize),
    /// Эта сторона взята.
    Taken,
}

/// Раскладка окна; все места - в координатах главного окна.
pub struct MergeLayout {
    pub rect: Rect,
    /// Колонки: своя, результат, их.
    pub columns: [Rect; 3],
    /// Место текста результата.
    pub result: PixelRect,
    header: usize,
    spots: Vec<(MergeSpot, Rect)>,
}

impl MergeLayout {
    pub fn new(painter: &Painter, view: &MergeView, window: (usize, usize)) -> Self {
        let px = |size: f32| painter.style.scale.size(size);
        let scaled = |size: f32| painter.scaled(size);
        // В тесном окне поля вокруг меньше.
        let margin = |size: f32, limit: usize| px(size).min(limit / 20);
        let (margin_x, margin_top) = (margin(MARGIN_X, window.0), margin(MARGIN_TOP, window.1));
        let rect = Rect {
            left: margin_x as f32,
            top: margin_top as i32,
            width: (window.0 - 2 * margin_x) as f32,
            height: window.1 - margin_top - margin(MARGIN_BOTTOM, window.1),
        };
        let mut spots = Vec::new();
        let square = |left: f32, top: i32, side: f32| Rect {
            left,
            top,
            width: scaled(side),
            height: px(side),
        };
        let centered = |top: i32, height: f32, side: f32| top + (px(height) - px(side)) as i32 / 2;
        let close = square(
            rect.right() - scaled(GAP + BUTTON),
            centered(rect.top, HEADER, BUTTON),
            BUTTON,
        );
        spots.push((MergeSpot::Close, close));
        let mut top = rect.top + px(HEADER) as i32;
        let mut left = rect.left + scaled(PAD);
        for (index, file) in view.files.iter().enumerate() {
            let icon = if file.is_solved {
                painter.style.scale.icon(Size::S12) + scaled(GAP)
            } else {
                0.0
            };
            let name = painter.width(Face::Label, file.name) + scaled(GAP);
            let width =
                scaled(2.0 * GAP + 4.0) + icon + name + painter.width(Face::Small, file.note);
            let tab = Rect {
                left,
                top,
                width,
                height: px(FILES),
            };
            if tab.right() < rect.right() {
                spots.push((MergeSpot::File(index), tab));
            }
            left += width + scaled(GAP / 3.0);
        }
        top += px(FILES) as i32;
        let button_top = centered(top, BAR, BUTTON);
        let mut right = rect.right() - scaled(PAD);
        let content_width = right - rect.left - scaled(PAD);
        let take_widths = view
            .take_all
            .map(|label| painter.solid_width(BUTTON, (None, label, None)));
        // Остаток ряда - переходу по конфликтам и месту среди них.
        let arrows = scaled(PAD + 2.0 * BUTTON + 2.0 * GAP);
        let take_widths = narrowed(take_widths.to_vec(), (content_width - arrows) * TAKE_SHARE);
        for (width, side) in [
            (take_widths[1], MergeSide::Theirs),
            (take_widths[0], MergeSide::Ours),
        ] {
            right -= width;
            let button = Rect {
                left: right,
                top: button_top,
                width,
                height: px(BUTTON),
            };
            spots.push((MergeSpot::TakeAll(side), button));
        }
        right -= scaled(PAD);
        for spot in [MergeSpot::Next, MergeSpot::Previous] {
            right -= scaled(BUTTON);
            spots.push((spot, square(right, button_top, BUTTON)));
            right -= scaled(GAP);
        }
        top += (px(BAR) + px(LEGEND)) as i32;
        let footer_top = rect.top + rect.height as i32 - px(FOOTER) as i32;
        let foot_widths =
            [view.abort, view.done].map(|label| painter.solid_width(DONE, (None, label, None)));
        let foot_widths = narrowed(foot_widths.to_vec(), content_width - scaled(GAP));
        let (abort_width, done_width) = (foot_widths[0], foot_widths[1]);
        let done_top = centered(footer_top, FOOTER, DONE);
        for (spot, left, width) in [
            (MergeSpot::Abort, rect.left + scaled(PAD), abort_width),
            (
                MergeSpot::Done,
                rect.right() - scaled(PAD) - done_width,
                done_width,
            ),
        ] {
            let button = Rect {
                left,
                top: done_top,
                width,
                height: px(DONE),
            };
            spots.push((spot, button));
        }
        let column_width = (rect.width - scaled(2.0 * PAD + 2.0 * GAP)) / 3.0;
        let column = |index: usize| Rect {
            left: rect.left + scaled(PAD) + index as f32 * (column_width + scaled(GAP)),
            top,
            width: column_width,
            height: (footer_top - top).max(0) as usize,
        };
        let columns = [column(0), column(1), column(2)];
        let border = px(1.0);
        let result = PixelRect {
            left: columns[1].left.round() as usize + border,
            top: columns[1].top as usize + px(COLUMN_HEADER),
            width: (columns[1].width as usize).saturating_sub(2 * border),
            height: columns[1]
                .height
                .saturating_sub(px(COLUMN_HEADER) + px(COLUMN_RADIUS)),
        };

        MergeLayout {
            rect,
            columns,
            result,
            header: px(COLUMN_HEADER),
            spots,
        }
    }

    pub fn button_rect(&self, spot: MergeSpot) -> Option<Rect> {
        let button = self.spots.iter().find(|(it, _)| *it == spot);

        button.map(|(_, rect)| *rect)
    }

    /// Место строк крайней колонки.
    pub fn side_body(&self, side: MergeSide) -> PixelRect {
        let column = match side {
            MergeSide::Ours => self.columns[0],
            MergeSide::Theirs => self.columns[2],
        };

        PixelRect {
            left: column.left.round() as usize,
            width: column.width as usize,
            ..self.result
        }
    }

    /// Кнопки "взять" и "отказаться" строки, верх которой в `top` колонки.
    fn mark_rects(&self, painter: &Painter, side: MergeSide, top: i32) -> [Rect; 2] {
        let body = self.side_body(side);
        let (width, height) = (painter.scaled(ACTION), painter.style.line());
        let left = match side {
            MergeSide::Ours => (body.left + body.width) as f32 - painter.scaled(ACTIONS),
            MergeSide::Theirs => body.left as f32,
        };
        let button = |index: f32| Rect {
            left: left + index * width + painter.scaled(2.0),
            top: body.top as i32 + top,
            width,
            height,
        };

        [button(0.0), button(1.0)]
    }

    /// Что под точкой `at` окна; `sides` - строки крайних колонок.
    pub fn under(
        &self,
        painter: &Painter,
        at: (f64, f64),
        sides: [&[MergeLine]; 2],
    ) -> Option<MergeSpot> {
        if let Some((spot, _)) = self.spots.iter().find(|(_, rect)| rect.contains(at)) {
            return Some(*spot);
        }
        let sides = [MergeSide::Ours, MergeSide::Theirs].into_iter().zip(sides);
        for (side, lines) in sides {
            let body = Rect::from(self.side_body(side));
            if !body.contains(at) {
                continue;
            }
            for line in lines {
                let Some(MergeMark::Buttons(block)) = line.mark else {
                    continue;
                };
                let [take, refuse] = self.mark_rects(painter, side, line.top);
                if take.contains(at) {
                    return Some(MergeSpot::Take(side, block));
                }
                if refuse.contains(at) {
                    return Some(MergeSpot::Refuse(side, block));
                }
            }

            return Some(MergeSpot::Side(side));
        }

        None
    }

    /// Место кнопки у строки куска `block`: у неё стоит подсказка.
    pub fn mark_rect(
        &self,
        painter: &Painter,
        spot: MergeSpot,
        lines: &[MergeLine],
    ) -> Option<Rect> {
        let (side, block, index) = match spot {
            MergeSpot::Take(side, block) => (side, block, 0),
            MergeSpot::Refuse(side, block) => (side, block, 1),
            _ => return None,
        };
        let mut lines = lines.iter();
        let line = lines.find(|line| line.mark == Some(MergeMark::Buttons(block)))?;

        Some(self.mark_rects(painter, side, line.top)[index])
    }
}

impl MergeView<'_> {
    pub fn paint(
        &self,
        painter: &mut Painter,
        layout: &MergeLayout,
        sides: [&[MergeLine]; 2],
        shift: f32,
    ) {
        painter.float(layout.rect, FloatingShape::Dialog);
        self.paint_header(painter, layout);
        self.paint_bar(painter, layout);
        let theme = painter.style.theme;
        for (index, column) in layout.columns.iter().enumerate() {
            // В низком окне колонке не хватает места и на её заголовок.
            if column.height < layout.header {
                continue;
            }
            let is_focused = index == 1 && self.has_result_focus;
            let border = painter.style.scale.size(1.0) as f32;
            let color = if is_focused {
                theme.accent
            } else {
                painter.raised_hair()
            };
            painter.bordered_rect(
                (column.left, column.right()),
                (column.top, column.height),
                (painter.scaled(COLUMN_RADIUS), border),
                (color, theme.background),
            );
            let padding = painter.scaled(PAD);
            let edges = (column.left + padding, column.right() - padding);
            let row = (edges, column.top, layout.header);
            painter.write_row(
                (Face::Label, self.columns[index]),
                row,
                Fit::CutEnd,
                theme.muted,
            );
            let hair = painter.style.on_text(HAIRLINE_ALPHA);
            let hair_top = column.top + layout.header as i32 - border as i32;
            painter.out.fill(
                (column.left + border, column.right() - border),
                hair_top,
                border as usize,
                hair,
            );
        }
        for (side, lines) in [MergeSide::Ours, MergeSide::Theirs].into_iter().zip(sides) {
            self.paint_side(painter, layout, (side, lines), shift);
        }
        self.paint_footer(painter, layout);
    }

    fn paint_header(&self, painter: &mut Painter, layout: &MergeLayout) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let (rect, height) = (layout.rect, scale.size(HEADER));
        let left = rect.left + painter.scaled(PAD + 4.0);
        let right = (layout.button_rect(MergeSpot::Close)).map_or(rect.right(), |it| it.left)
            - painter.scaled(8.0);
        let row_of = |left| ((left, right), rect.top, height);
        let title = (Face::Strong, self.title);
        let width = painter.write_row(title, row_of(left), Fit::CutEnd, theme.text);
        let note_row = row_of(left + width + painter.scaled(8.0));
        painter.write_row((Face::Caption, self.note), note_row, Fit::CutEnd, theme.dim);
        let hair = painter.raised_hair();
        let border = scale.size(1.0);
        let hair_top = rect.top + (height - border) as i32;
        (painter.out).fill((rect.left, rect.right()), hair_top, border, hair);
        self.icon_button(painter, layout, (MergeSpot::Close, Icon::X));
        for (index, file) in self.files.iter().enumerate() {
            let spot = MergeSpot::File(index);
            let Some(tab) = layout.button_rect(spot) else {
                continue;
            };
            let state = match index == self.shown_file {
                true => RowState::Selected,
                false => RowState::Plain,
            };
            let is_on = state == RowState::Selected;
            let ghost = GhostButton {
                rect: tab,
                radius: 6.0,
                surface: theme.raised,
                hovered: self.hovered == Some(spot),
                is_on,
                disabled: false,
            };
            let color = painter.ghost(ghost, theme.muted);
            let mut left = tab.left + painter.scaled(8.0);
            if file.is_solved {
                let row = (left, tab.top, tab.height);
                painter.icon(Icon::Check, Size::S12, row, theme.success);
                left += scale.icon(Size::S12) + painter.scaled(GAP);
            }
            let note_width = painter.width(Face::Small, file.note);
            let right = tab.right() - painter.scaled(8.0);
            let row_of = |edges| (edges, tab.top, tab.height);
            let name_row = row_of((left, right - note_width - painter.scaled(GAP)));
            let name = (Face::Label, file.name);
            left += painter.write_row(name, name_row, Fit::CutEnd, color) + painter.scaled(GAP);
            let note = (Face::Small, file.note);
            painter.write_row(note, row_of((left, right)), Fit::CutEnd, theme.dim);
        }
    }

    fn icon_button(
        &self,
        painter: &mut Painter,
        layout: &MergeLayout,
        (spot, icon): (MergeSpot, Icon),
    ) {
        let Some(rect) = layout.button_rect(spot) else {
            return;
        };
        let theme = painter.style.theme;
        let ghost = GhostButton {
            rect,
            radius: 4.0,
            surface: theme.raised,
            hovered: self.hovered == Some(spot),
            is_on: false,
            disabled: false,
        };
        painter.icon_button((icon, theme.muted), ghost);
    }

    /// Ряд с переходом по конфликтам и под ним - что значат цвета.
    fn paint_bar(&self, painter: &mut Painter, layout: &MergeLayout) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let left = layout.rect.left + painter.scaled(PAD);
        let top = layout.rect.top + (scale.size(HEADER) + scale.size(FILES)) as i32;
        let height = scale.size(BAR);
        self.icon_button(painter, layout, (MergeSpot::Previous, Icon::ArrowUp));
        self.icon_button(painter, layout, (MergeSpot::Next, Icon::ArrowDown));
        let mut right = layout.rect.right();
        if let Some(previous) = layout.button_rect(MergeSpot::Previous) {
            let row = ((left, previous.left - painter.scaled(GAP)), top, height);
            right = painter.row_aside((Face::Small, self.position), row, theme.dim);
        }
        let direction_row = ((left, right - painter.scaled(GAP)), top, height);
        let direction = (Face::Caption, self.direction);
        painter.write_row(direction, direction_row, Fit::CutEnd, theme.dim);
        for (label, side) in [
            (self.take_all[0], MergeSide::Ours),
            (self.take_all[1], MergeSide::Theirs),
        ] {
            let spot = MergeSpot::TakeAll(side);
            if let Some(rect) = layout.button_rect(spot) {
                let is_hovered = self.hovered == Some(spot);
                painter.text_button((label, rect), false, (theme.raised, is_hovered));
            }
        }
        let top = top + height as i32;
        let height = scale.size(LEGEND) - scale.size(PAD / 1.5);
        let mut left = left;
        for (fill, label) in self.legend {
            let width = painter.width(Face::Caption, label);
            if left + painter.scaled(SWATCH + GAP) + width > layout.rect.right() {
                break;
            }
            let swatch_top = top + (height - scale.size(SWATCH)) as i32 / 2;
            painter.out.round(
                (left, left + painter.scaled(SWATCH)),
                (swatch_top, scale.size(SWATCH)),
                painter.scaled(3.0),
                fill.color(&theme),
            );
            left += painter.scaled(SWATCH + GAP);
            let row = ((left, left + width), top, height);
            painter.write_row((Face::Caption, label), row, Fit::CutEnd, theme.dim);
            left += width + painter.scaled(16.0);
        }
    }

    /// Рисует крайнюю колонку; `shift` - прокрутка вбок, общая с результатом.
    fn paint_side(
        &self,
        painter: &mut Painter,
        layout: &MergeLayout,
        (side, lines): (MergeSide, &[MergeLine]),
        shift: f32,
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let line_height = painter.style.line();
        let body = layout.side_body(side);
        let border = scale.size(1.0) as f32;
        let edges = (border, body.width as f32 - border);
        let (number_width, actions) = (painter.scaled(NUMBER), painter.scaled(ACTIONS));
        // У своей колонки номера слева, а кнопки справа, у края к результату; у их - наоборот.
        let text = match side {
            MergeSide::Ours => (number_width, body.width as f32 - number_width - actions),
            MergeSide::Theirs => (actions, body.width as f32 - number_width - actions),
        };
        painter.viewport(body, |painter| {
            for line in lines {
                if let Some(fill) = line.fill {
                    let color = fill.color(&theme);
                    painter.out.fill(edges, line.top, line_height, color);
                }
                let number = line.number.map_or(String::new(), |it| it.to_string());
                let number = (Face::Small, &*number);
                let number_pad = painter.scaled(NUMBER_PAD);
                match side {
                    MergeSide::Ours => {
                        let edges = (0.0, number_width - number_pad);
                        painter.row_aside(number, (edges, line.top, line_height), theme.dim);
                    }
                    MergeSide::Theirs => {
                        let edges = (text.0 + text.1 + number_pad, body.width as f32);
                        let row = (edges, line.top, line_height);
                        painter.write_row(number, row, Fit::CutEnd, theme.dim);
                    }
                }
                let clip = PixelRect {
                    left: text.0 as usize,
                    top: line.top.max(0) as usize,
                    width: text.1.max(0.0) as usize,
                    height: (line_height as i32 + line.top.min(0)).max(0) as usize,
                };
                painter.viewport(clip, |painter| {
                    let text: String = line.text.chars().take(MAX_LINE_LEN).collect();
                    let direction = pepe_core::bidi::line_direction(&text);
                    let laid_line = (painter.fonts).lay_code(
                        &text,
                        (line.tab_width, 0, direction),
                        painter.style.scale,
                    );
                    let top = line.top.min(0);
                    let (color, colors) = match line.is_refused {
                        true => (theme.dim, None),
                        false => (theme.text, line.colors.clone()),
                    };
                    let size = (clip.width, clip.height);
                    let code = Label::scrolled(&laid_line, (-shift, top), size);
                    painter.out.code(&code, color, colors);
                    if line.is_refused && laid_line.width() > 0.0 {
                        let middle = top + line_height as i32 / 2;
                        let thickness = scale.size(1.0);
                        let edges = (-shift, laid_line.width() - shift);
                        painter.out.fill(edges, middle, thickness, theme.dim);
                    }
                });
            }
        });
        for line in lines {
            self.paint_mark(painter, layout, (side, line), body);
        }
    }

    fn paint_mark(
        &self,
        painter: &mut Painter,
        layout: &MergeLayout,
        (side, line): (MergeSide, &MergeLine),
        body: PixelRect,
    ) {
        let theme = painter.style.theme;
        let line_height = painter.style.line();
        let is_inside = line.top >= 0 && line.top + line_height as i32 <= body.height as i32;
        let Some(mark) = line.mark.filter(|_| is_inside) else {
            return;
        };
        let rects = layout.mark_rects(painter, side, line.top);
        match mark {
            MergeMark::Taken => {
                let left = rects[1].left - rects[1].width / 2.0;
                let row = (left, rects[1].top, rects[1].height);
                painter.icon(Icon::Check, Size::S12, row, theme.success);
            }
            MergeMark::Buttons(block) => {
                let take = match side {
                    MergeSide::Ours => Icon::ChevronRight,
                    MergeSide::Theirs => Icon::ChevronLeft,
                };
                let buttons = [
                    (MergeSpot::Take(side, block), take),
                    (MergeSpot::Refuse(side, block), Icon::X),
                ];
                for ((spot, icon), rect) in buttons.into_iter().zip(rects) {
                    let ghost = GhostButton {
                        rect,
                        radius: 4.0,
                        surface: line
                            .fill
                            .map_or(theme.background, |fill| fill.color(&theme)),
                        hovered: self.hovered == Some(spot),
                        is_on: false,
                        disabled: false,
                    };
                    let color = painter.ghost(ghost, theme.text);
                    let left = rect.left + (rect.width - painter.style.scale.icon(Size::S12)) / 2.0;
                    painter.icon(icon, Size::S12, (left, rect.top, rect.height), color);
                }
            }
        }
    }

    fn paint_footer(&self, painter: &mut Painter, layout: &MergeLayout) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let (rect, height) = (layout.rect, scale.size(FOOTER));
        let top = rect.top + (rect.height - height) as i32;
        let border = scale.size(1.0);
        let hair = painter.raised_hair();
        let line_top = top + scale.size(GAP) as i32;
        (painter.out).fill((rect.left, rect.right()), line_top, border, hair);
        if let Some(rect) = layout.button_rect(MergeSpot::Abort) {
            let is_hovered = self.hovered == Some(MergeSpot::Abort);
            painter.text_button((self.abort, rect), false, (theme.raised, is_hovered));
        }
        let Some(done) = layout.button_rect(MergeSpot::Done) else {
            return;
        };
        painter.solid(FilledButton {
            rect: done,
            kind: FilledButtonKind::Primary,
            surface: theme.raised,
            hovered: self.hovered == Some(MergeSpot::Done),
            disabled: !self.can_finish,
            focus: false,
            icon: None,
            label: self.done,
            key: None,
        });
        let gap = painter.scaled(8.0);
        let abort = layout.button_rect(MergeSpot::Abort);
        let min_left = abort.map_or(rect.left, |abort| abort.right()) + gap;
        let max_right = done.left - gap;
        let rest_row = ((min_left, max_right), top, height);
        painter.row_aside((Face::Caption, self.rest), rest_row, theme.dim);
    }
}
