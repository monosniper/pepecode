//! Список коммитов файла слева от сравнения: заголовок, выбор между файлом и строками, поиск,
//! коммиты и подвал.

use super::{
    FieldState, Painter, RowBackground, RowState, Surface,
    field::FieldBorder,
    segments::{SEGMENT_INSET, SegmentState},
};
use crate::{
    draw::{
        Face, FieldLayout, HAIRLINE_ALPHA, Icon, InputView, PixelRect, Rect, Size, canvas::blend,
    },
    text::{UiText, t},
};

/// Размеры при масштабе 1: ширина, заголовок, выбор и поле с отступом после каждого, поля слева и
/// справа, строка коммита с промежутком, поля строк, подвал.
const WIDTH: f32 = 320.0;
const TITLE: f32 = 36.0;
const CONTROL: f32 = 28.0;
const MARGIN: f32 = 8.0;
const PAD: f32 = 12.0;
const ROW: f32 = 52.0;
const ROW_GAP: f32 = 1.0;
const ROW_SPACE: f32 = 6.0;
const ROW_PAD: f32 = 8.0;
const FOOTER: f32 = 36.0;
const FIELD_TEXT: f32 = 28.0;

/// Место списка коммитов.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistorySpot {
    /// Показать историю всего файла или выделенных строк.
    File,
    Lines,
    Field,
    /// Строка с этим номером.
    Commit(usize),
}

pub struct CommitRow<'a> {
    pub hash: &'a str,
    pub subject: &'a str,
    /// Автор и дата.
    pub detail: &'a str,
}

pub struct HistoryView<'a> {
    pub title: &'a str,
    pub counter: &'a str,
    pub input: InputView<'a>,
    /// Показана история строк, а не файла.
    pub is_of_lines: bool,
    /// Известно, историю каких строк показать.
    pub has_lines: bool,
    /// Что сказать вместо коммитов.
    pub note: &'a str,
    pub footer: &'a str,
}

/// Высота строки списка вместе с промежутком после неё.
pub fn commit_row_height(painter: &Painter) -> usize {
    painter.style.scale.size(ROW) + painter.style.scale.size(ROW_GAP)
}

/// Раскладка списка в области; места отсчитываются от её угла. В низкой области пропадает подвал, а
/// если мало и этого - поле и выбор, которые ниже её края.
pub struct HistoryLayout {
    pub width: usize,
    height: usize,
    segments: [Rect; 2],
    field: Rect,
    pub list: PixelRect,
    has_footer: bool,
}

impl HistoryLayout {
    pub fn new(painter: &Painter, (area_width, height): (usize, usize)) -> Self {
        let px = |size: f32| painter.style.scale.size(size);
        let width = px(WIDTH).min(area_width / 2);
        let content_width = (width as f32 - 2.0 * painter.scaled(PAD)).max(0.0);
        let row = |top: usize| Rect {
            left: painter.scaled(PAD),
            top: top as i32,
            width: content_width,
            height: px(CONTROL),
        };
        let choice = row(px(TITLE));
        let field_top = px(TITLE) + px(CONTROL) + px(MARGIN);
        let list_top = field_top + px(CONTROL) + px(MARGIN);
        let has_footer = list_top + px(FOOTER) <= height;
        let footer_height = if has_footer { px(FOOTER) } else { 0 };
        let inset = painter.scaled(SEGMENT_INSET);
        let half = |index: f32| Rect {
            left: choice.left + inset + index * (choice.width - inset) / 2.0,
            top: choice.top + inset as i32,
            width: ((choice.width - inset) / 2.0 - inset).max(0.0),
            height: choice.height - 2 * inset as usize,
        };

        HistoryLayout {
            width,
            height,
            segments: [half(0.0), half(1.0)],
            field: row(field_top),
            list: PixelRect {
                left: 0,
                top: list_top,
                width,
                height: height.saturating_sub(list_top + footer_height),
            },
            has_footer,
        }
    }

    /// Поле поиска.
    pub fn field(&self, painter: &Painter) -> FieldLayout {
        let left = self.field.left + painter.scaled(FIELD_TEXT);

        FieldLayout {
            rect: self.field,
            text: (
                left,
                (self.field.right() - painter.scaled(ROW_PAD) - left).max(0.0),
            ),
            face: Face::Body,
            frame: Some(FieldBorder {
                radius: 6.0,
                surface_color: painter.style.theme.chrome,
            }),
        }
    }

    /// Что под точкой; `row` - строка списка на её высоте.
    pub fn under(
        &self,
        at: (f64, f64),
        row: Option<usize>,
        has_lines: bool,
    ) -> Option<HistorySpot> {
        let [file, lines] = self.segments;
        let list = self.list;
        let is_in_list = (list.top as f64..(list.top + list.height) as f64).contains(&at.1);

        match () {
            () if at.1 >= self.height as f64 => None,
            () if file.contains(at) => Some(HistorySpot::File),
            () if lines.contains(at) && has_lines => Some(HistorySpot::Lines),
            () if self.field.contains(at) => Some(HistorySpot::Field),
            () if is_in_list && at.0 < self.width as f64 => row.map(HistorySpot::Commit),
            () => None,
        }
    }

    /// Рисует список; у строк `rows` - номер, коммит и верх от верха списка.
    pub fn paint<'a>(
        &self,
        painter: &mut Painter,
        view: &HistoryView,
        rows: impl Iterator<Item = (usize, CommitRow<'a>, i32)>,
        (selected, hovered): (usize, Option<HistorySpot>),
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let edges = (0.0, self.width as f32);
        painter.out.fill(edges, 0, self.height, theme.chrome);
        let title_height = scale.size(TITLE);
        let left = painter.scaled(PAD);
        let right = edges.1 - left;
        let counter_left = painter.row_aside(
            (Face::Small, view.counter),
            (right, 0, title_height),
            theme.dim,
        );
        let title_top = scale.centered(Face::Strong, 0, title_height);
        let room = counter_left - painter.scaled(MARGIN) - left;
        let title = painter.fonts.fit(Face::Strong, view.title, room, scale);
        painter.out.text(&title, (left, title_top), theme.text);
        let is_visible = |rect: Rect| rect.top + rect.height as i32 <= self.height as i32;
        if is_visible(self.segments[0]) {
            self.paint_choice(painter, view, hovered);
        }
        if is_visible(self.field) {
            self.paint_field(painter, view.input);
        }
        let row_height = scale.size(ROW);
        painter.viewport(self.list, |painter| {
            for (index, row, top) in rows {
                let marks = (
                    index == selected,
                    hovered == Some(HistorySpot::Commit(index)),
                );
                painter.commit_row(&row, (edges.1, top, row_height, 0.0), marks);
            }
            let at = (left, scale.centered(Face::Body, 0, row_height));
            painter.write(Face::Body, view.note, at, theme.dim);
        });
        if !self.has_footer {
            return;
        }
        let footer_height = scale.size(FOOTER);
        let footer_top = self.height.saturating_sub(footer_height) as i32;
        let hair = blend(theme.chrome, theme.text, HAIRLINE_ALPHA);
        painter.out.fill(edges, footer_top, scale.size(1.0), hair);
        let footer = (painter.fonts).fit(Face::Caption, view.footer, right - left, scale);
        let top = scale.centered(Face::Caption, footer_top, footer_height);
        painter.out.text(&footer, (left, top), theme.dim);
    }

    fn paint_choice(
        &self,
        painter: &mut Painter,
        view: &HistoryView,
        hovered: Option<HistorySpot>,
    ) {
        let [file, lines] = self.segments;
        let inset = painter.scaled(SEGMENT_INSET);
        let frame = Rect {
            left: file.left - inset,
            top: file.top - inset as i32,
            width: lines.right() - file.left + 2.0 * inset,
            height: file.height + 2 * inset as usize,
        };
        painter.segments_frame(frame, painter.style.theme.chrome);
        let state = |spot, is_chosen: bool, is_enabled: bool| match () {
            () if is_chosen => SegmentState::Chosen,
            () if !is_enabled => SegmentState::Disabled,
            () if hovered == Some(spot) => SegmentState::Hovered,
            () => SegmentState::Plain,
        };
        let file_state = state(HistorySpot::File, !view.is_of_lines, true);
        painter.segment(file, t(UiText::WholeFile), file_state);
        let lines_state = state(HistorySpot::Lines, view.is_of_lines, view.has_lines);
        painter.segment(lines, t(UiText::SelectedLines), lines_state);
    }

    fn paint_field(&self, painter: &mut Painter, input: InputView) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let layout = self.field(painter);
        let rect = layout.rect;
        let state = FieldState {
            focus: input.caret.is_some(),
            ..FieldState::default()
        };
        let is_empty = input.text.is_empty();
        painter.field(layout, input, state);
        let icon_row = (rect.left + painter.scaled(ROW_PAD), rect.top, rect.height);
        painter.icon(Icon::Search, Size::S16, icon_row, theme.dim);
        if is_empty {
            let top = scale.centered(Face::Body, rect.top, rect.height);
            let inset = painter.scaled(2.0);
            let (hint, max_width) = (t(UiText::FindCommit), layout.text.1 - inset);
            let hint = painter.fonts.fit(Face::Body, hint, max_width, scale);
            (painter.out).text(&hint, (layout.text.0 + inset, top), theme.dim);
        }
    }
}

impl Painter<'_> {
    /// Рисует коммит; правее надписей остаётся `reserved` свободного места.
    pub(super) fn commit_row(
        &mut self,
        row: &CommitRow,
        (width, top, height, reserved): (f32, i32, usize, f32),
        (is_selected, hovered): (bool, bool),
    ) {
        let (theme, scale) = (self.style.theme, self.style.scale);
        let space = self.scaled(ROW_SPACE);
        let rect = Rect {
            left: space,
            top,
            width: width - 2.0 * space,
            height,
        };
        self.row(RowBackground {
            rect,
            mark: match is_selected {
                true => RowState::Selected,
                false => RowState::Plain,
            },
            hovered,
            surface: Surface::Chrome,
        });
        let left = rect.left + self.scaled(ROW_PAD);
        let hash_top = scale.centered(Face::Small, top, height);
        let hash_width = self.write(Face::Small, row.hash, (left, hash_top), theme.dim);
        let text_left = left + hash_width + self.scaled(ROW_PAD);
        let room = rect.right() - self.scaled(ROW_PAD) - reserved - text_left;
        let half = height / 2;
        let title_padding = scale.size(ROW_PAD) as i32;
        let lines = [
            (Face::Body, row.subject, top + title_padding, theme.text),
            (Face::Caption, row.detail, top + half as i32, theme.dim),
        ];
        for (face, text, line_top, color) in lines {
            let label = self.fonts.fit(face, text, room, scale);
            let at = (
                text_left,
                scale.centered(face, line_top, half - title_padding as usize),
            );
            self.out.text(&label, at, color);
        }
    }
}
