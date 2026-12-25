//! Список коммитов файла слева от сравнения: заголовок, выбор между файлом и строками, поиск,
//! коммиты и подвал.

use super::{FieldState, Painter, RowBackground, RowState, Surface, field::FieldBorder};
use crate::{
    draw::{
        FILL_HOVER, Face, FieldLayout, HAIRLINE_ALPHA, Icon, InputView, PixelRect, Rect, Size,
        canvas::blend,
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
const SEGMENT_INSET: f32 = 2.0;
/// Непрозрачность рамки выбранной половины переключателя.
const CHOSEN_BORDER_ALPHA: u32 = 0x26;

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

/// Раскладка списка в области; места отсчитываются от её угла.
pub struct HistoryLayout {
    pub width: usize,
    height: usize,
    segments: [Rect; 2],
    field: Rect,
    pub list: PixelRect,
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
                height: height.saturating_sub(list_top + px(FOOTER)),
            },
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
        self.paint_choice(painter, view, hovered);
        self.paint_field(painter, view.input);
        let row_height = scale.size(ROW);
        painter.part(self.list, |painter| {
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
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let border = scale.size(1.0) as f32;
        let hair = blend(theme.chrome, theme.text, HAIRLINE_ALPHA);
        let [file, lines] = self.segments;
        let inset = painter.scaled(SEGMENT_INSET);
        painter.bordered_rect(
            (file.left - inset, lines.right() + inset),
            (file.top - inset as i32, file.height + 2 * inset as usize),
            (painter.scaled(6.0), border),
            (hair, theme.inset),
        );
        let items = [
            (
                file,
                UiText::WholeFile,
                HistorySpot::File,
                !view.is_of_lines,
            ),
            (
                lines,
                UiText::SelectedLines,
                HistorySpot::Lines,
                view.is_of_lines,
            ),
        ];
        for (rect, label, spot, is_chosen) in items {
            let (columns, rows) = ((rect.left, rect.right()), (rect.top, rect.height));
            let color = match () {
                () if is_chosen => {
                    let border_color = blend(theme.raised, theme.text, CHOSEN_BORDER_ALPHA);
                    let shape = (painter.scaled(4.0), border);
                    painter.bordered_rect(columns, rows, shape, (border_color, theme.raised));
                    theme.text
                }
                () if spot == HistorySpot::Lines && !view.has_lines => theme.disabled,
                () if hovered == Some(spot) => {
                    let fill = blend(theme.inset, theme.text, FILL_HOVER);
                    (painter.out).round(columns, rows, painter.scaled(4.0), fill);
                    theme.text
                }
                () => theme.muted,
            };
            let top = scale.centered(Face::Label, rect.top, rect.height);
            let at = (rect.left + painter.scaled(PAD), top);
            painter.write(Face::Label, t(label), at, color);
        }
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
            let at = (layout.text.0 + painter.scaled(2.0), top);
            painter.write(Face::Body, t(UiText::FindCommit), at, theme.dim);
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
