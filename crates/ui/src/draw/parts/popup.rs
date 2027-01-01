//! Всплывающий список у точки: меню, список мест в файлах, дополнение. Строка под указателем
//! определяется по той же раскладке, по которой список нарисован.

pub(crate) mod view;

use super::{
    EMPTY_LIST_TEXT, GhostButton, Painter, ROW_BUTTON_ROOM, RowBackground, RowState, Surface,
    anchor_by, visible_rows,
};
use crate::{
    draw::{
        Face, Fit, FloatingShape, Fonts, Icon, PixelRect, Rect, UiStyle,
        parts::{
            list::{LIST_FOOTER_HEIGHT, ROW_ICON_ROOM},
            popup::view::{
                BADGE, COMPLETION_WIDTH, FILTER, GAP, HEADER_HEIGHT, INSET, KEY_GAP,
                LOCATIONS_WIDTH, MENU_MIN, PAD, POPUP_ROWS, PopupKind, PopupRow, PopupSpot,
                PopupView, ROW, RowIcon, TALL, USAGES_WIDTH,
            },
        },
    },
    keys::KeyAction,
    syntax::HighlightKind,
    text::{UiText, t},
};

/// Поля шапки и строки набранного, промежуток между заголовком и именем, поле справа от крестика
/// строки.
const HEADER_PAD: f32 = 12.0;
const NAME_GAP: f32 = 6.0;
/// Уже этого место имени - на одно многоточие.
const MIN_NAME: f32 = 16.0;
const FORGET_GAP: f32 = 4.0;

/// Раскладка списка.
#[derive(Clone, Debug, PartialEq)]
pub struct PopupLayout {
    pub rect: Rect,
    /// Верх строк от верха списка, высота строки и сколько строк видно.
    list_top: i32,
    row_height: usize,
    visible_count: usize,
    /// Насколько пункт со второй строкой выше прочих и сколько места таким пунктам отведено.
    tall_extra: usize,
    tall_room: usize,
    /// Отступ строк от боковых краёв.
    inset: f32,
    /// Кнопки, отбирающие места по виду, от угла списка.
    filters: Vec<Rect>,
}

/// Высота строки списка вида `kind` и места над строками и под ними.
fn popup_heights(style: &UiStyle, kind: PopupKind) -> (usize, f32, f32) {
    let (scale, ui) = (style.scale, style.scale.ui);
    let inset = INSET * ui;
    let (row_height, height_above, height_below) = match kind {
        PopupKind::Menu { is_tall, .. } => (if is_tall { TALL } else { ROW }, inset, inset),
        PopupKind::Locations { .. } => (ROW, HEADER_HEIGHT * ui, HEADER_HEIGHT * ui + inset),
        PopupKind::Completion { .. } => (ROW, inset, inset + LIST_FOOTER_HEIGHT * ui),
    };

    (scale.size(row_height), height_above, height_below)
}

/// Насколько пункт меню со второй строкой выше прочих и сколько места нужно всем таким пунктам
/// списка вида `kind`.
fn tall_heights(style: &UiStyle, kind: PopupKind) -> (usize, usize) {
    let extra_height = style.scale.size(TALL) - style.scale.size(ROW);
    match kind {
        PopupKind::Menu {
            is_tall: false,
            tall_rows,
        } => (extra_height, extra_height * tall_rows),
        _ => (0, 0),
    }
}

/// Сколько строк списка вида `kind` видно сразу в области высотой `area_height`.
pub fn popup_page(style: &UiStyle, kind: PopupKind, area_height: usize) -> usize {
    let (row_height, height_above, height_below) = popup_heights(style, kind);
    let (_, tall_room) = tall_heights(style, kind);
    let rows_height =
        area_height.saturating_sub((height_above + height_below) as usize + tall_room);

    (rows_height / row_height).clamp(1, POPUP_ROWS)
}

impl PopupLayout {
    /// Раскладывает список `view` в области `area`; `view.at` отсчитывается от её угла.
    pub fn new((style, fonts): (&UiStyle, &Fonts), view: &PopupView, area: PixelRect) -> Self {
        let scale = style.scale;
        let ui = scale.ui;
        let text_width = |face, text: &str| fonts.width(face, text, scale);
        let visible_count = view
            .rows
            .len()
            .clamp(1, popup_page(style, view.kind, area.height));
        let inset = INSET * ui;
        let (row_height, height_above, height_below) = popup_heights(style, view.kind);
        let list_width = match view.kind {
            PopupKind::Menu { .. } => {
                let row_width = |row: &PopupRow| {
                    let key_width = match row.key {
                        "" => 0.0,
                        key => KEY_GAP * ui + text_width(Face::Small, key),
                    };
                    let forget_width = if row.forget {
                        ROW_BUTTON_ROOM * ui
                    } else {
                        0.0
                    };
                    let sub_width = match view.kind {
                        PopupKind::Menu { is_tall: false, .. } if !row.is_tall => 0.0,
                        _ => text_width(Face::Caption, row.sub),
                    };
                    let label_width = text_width(Face::Body, row.text).max(sub_width);

                    let icon_width = match row.icon {
                        RowIcon::None => 0.0,
                        _ => ROW_ICON_ROOM * ui,
                    };

                    icon_width + label_width + key_width + forget_width
                };
                let max_row_width = view.rows.iter().map(row_width).fold(0.0, f32::max);

                (max_row_width + 2.0 * (PAD * ui + inset)).max(MENU_MIN * ui)
            }
            PopupKind::Locations {
                is_wide, filters, ..
            } => {
                let width = match is_wide || !filters.is_empty() {
                    true => USAGES_WIDTH,
                    false => LOCATIONS_WIDTH,
                };

                width * ui
            }
            PopupKind::Completion { .. } => COMPLETION_WIDTH * ui,
        };
        let list_width = list_width.min(area.width as f32);
        let (tall_extra, tall_room) = tall_heights(style, view.kind);
        let height =
            (height_above + height_below) as usize + visible_count * row_height + tall_room;
        let rect = anchor_by(style.line(), view.at, (list_width, height), area, (0, 0.0));
        let count = match view.kind {
            PopupKind::Locations { filters, .. } => filters.len(),
            _ => 0,
        };
        let button_side = scale.size(FILTER);
        let button_rect = |index: usize| Rect {
            left: list_width
                - inset
                - (count - index) as f32 * button_side as f32
                - (count - index - 1) as f32 * 2.0 * ui,
            top: (scale.size(HEADER_HEIGHT) as i32 - button_side as i32) / 2,
            width: button_side as f32,
            height: button_side,
        };

        PopupLayout {
            rect,
            list_top: height_above as i32,
            row_height,
            visible_count,
            tall_extra,
            tall_room,
            inset,
            filters: (0..count).map(button_rect).collect(),
        }
    }

    /// Переводит место `rect`, заданное от угла списка, в место от угла области.
    fn rect_in_area(&self, rect: Rect) -> Rect {
        Rect {
            left: self.rect.left + rect.left,
            top: self.rect.top + rect.top,
            ..rect
        }
    }

    /// Высота одной строки и всей полосы строк.
    pub fn rows(&self) -> (usize, usize) {
        (
            self.row_height,
            self.visible_count * self.row_height + self.tall_room,
        )
    }

    /// Видимые строки: номер, верх от верха полосы строк и высота. Пункты со второй строкой
    /// сдвигают те, что под ними. Полоса выше `visible_count` строк ровно на вторые строки всех
    /// пунктов, поэтому прокрутка на `scroll_offset` строк доходит до самого конца списка.
    fn visible_row_spans(&self, view: &PopupView) -> Vec<(usize, i32, usize)> {
        let (row_height, height) = self.rows();
        if self.tall_room == 0 {
            let rows = visible_rows(view.scroll_offset, row_height, height, view.rows.len());

            return rows
                .map(|(index, row_top)| (index, row_top, row_height))
                .collect();
        }
        let mut row_top = -(view.scroll_offset * row_height as f64).round() as i32;
        let mut spans = Vec::new();
        for (index, row) in view.rows.iter().enumerate() {
            let own_height = row_height + if row.is_tall { self.tall_extra } else { 0 };
            if row_top + own_height as i32 > 0 && row_top < height as i32 {
                spans.push((index, row_top, own_height));
            }
            row_top += own_height as i32;
        }

        spans
    }

    /// Подложка строки высотой `height`, верх которой - `top` от верха полосы строк.
    fn row_rect(&self, (top, height): (i32, usize)) -> Rect {
        Rect {
            left: self.rect.left + self.inset,
            top: self.rect.top + self.list_top + top,
            width: self.rect.width - 2.0 * self.inset,
            height,
        }
    }

    /// Место крестика в строке с подложкой `row`.
    fn forget_rect(&self, row: Rect, painter: &Painter) -> Rect {
        painter.row_button_at(row, row.right() - painter.scaled(FORGET_GAP))
    }

    /// Левый и правый край имени в шапке: до правого оно обрезается, а полное видно в подсказке.
    fn name_edges(&self, painter: &Painter, title: &str) -> (f32, f32) {
        let filters_left = self
            .filters
            .first()
            .map(|&filters_left| self.rect_in_area(filters_left).left);
        let right = filters_left.unwrap_or(self.rect.right()) - painter.scaled(GAP);
        let left = self.rect.left + painter.scaled(HEADER_PAD);
        let title_width = painter.width(Face::Caption, title).min(right - left);

        (left + title_width + painter.scaled(NAME_GAP), right)
    }

    /// Что под точкой `at` и его место. `painter` должен быть с теми же стилем и шрифтами, с какими
    /// список нарисован.
    pub fn under(
        &self,
        painter: &Painter,
        view: &PopupView,
        at: (f64, f64),
    ) -> Option<(PopupSpot, Rect)> {
        let mut filters = self.filters.iter().map(|&filter| self.rect_in_area(filter));
        if let Some((index, filter)) = filters
            .by_ref()
            .enumerate()
            .find(|(_, rect)| rect.contains(at))
        {
            return Some((PopupSpot::Filter(index), filter));
        }
        if let PopupKind::Locations { title, name, .. } = view.kind {
            let (name_left, name_right) = self.name_edges(painter, title);
            let left = self.rect.left + painter.scaled(HEADER_PAD);
            let header = Rect {
                left,
                top: self.rect.top,
                width: (name_right - left).max(0.0),
                height: painter.style.scale.size(HEADER_HEIGHT),
            };
            if painter.width(Face::Mono, name) > name_right - name_left && header.contains(at) {
                return Some((PopupSpot::Name, header));
            }
        }
        let (_, height) = self.rows();
        let list_rect = Rect {
            top: self.rect.top + self.list_top,
            height,
            ..self.rect
        };
        let line_rect = |row_top: i32, height: usize| Rect {
            top: list_rect.top + row_top,
            height,
            ..list_rect
        };
        let mut rows = self.visible_row_spans(view).into_iter();
        let (index, row_top, row_height) = rows.find(|&(_, row_top, row_height)| {
            list_rect.contains(at) && line_rect(row_top, row_height).contains(at)
        })?;
        let forget_rect = self.forget_rect(self.row_rect((row_top, row_height)), painter);

        Some(match view.rows[index].forget && forget_rect.contains(at) {
            true => (PopupSpot::Forget(index), forget_rect),
            false => (PopupSpot::Row(index), line_rect(row_top, row_height)),
        })
    }

    /// Рисует список; `hovered` - что под указателем.
    pub fn paint(&self, painter: &mut Painter, view: &PopupView, hovered: Option<PopupSpot>) {
        let (rect, scale) = (self.rect, painter.style.scale);
        painter.float(rect, FloatingShape::Popup);
        match view.kind {
            PopupKind::Locations { .. } => self.locations_header(painter, view, hovered),
            PopupKind::Completion { summary } => {
                let footer_height = scale.size(LIST_FOOTER_HEIGHT);
                let footer = Rect {
                    top: rect.top + (rect.height - footer_height) as i32,
                    height: footer_height,
                    ..rect
                };
                let keys = [(KeyAction::CompletionInsert, t(UiText::DashInsert))];
                painter.list_foot(footer, &keys, summary);
            }
            PopupKind::Menu { .. } => {}
        }
        let (row_height, height) = self.rows();
        let top = self.rect.top + self.list_top;
        // Список, который едет за своей строкой, уходит за верхний край вместе с поверхностью.
        let hidden_height = (-top).max(0);
        let list_rect = PixelRect {
            left: 0,
            top: top.max(0) as usize,
            width: rect.right().ceil().max(0.0) as usize,
            height: height.saturating_sub(hidden_height as usize),
        };
        painter.viewport(list_rect, |painter| {
            if view.rows.is_empty() {
                let row_edges = (rect.left + self.inset, rect.right() - self.inset);
                let row_top = -hidden_height;
                painter.list_empty((row_edges, row_top, row_height), t(EMPTY_LIST_TEXT));
            }
            for (index, row_top, row_height) in self.visible_row_spans(view) {
                let row_rect = Rect {
                    top: row_top - hidden_height,
                    ..self.row_rect((row_top, row_height))
                };
                self.paint_row(painter, view, (index, row_rect), hovered);
            }
        });
    }

    /// Рисует шапку с видом мест и именем, а внизу - строку набранного.
    fn locations_header(
        &self,
        painter: &mut Painter,
        view: &PopupView,
        hovered: Option<PopupSpot>,
    ) {
        let PopupKind::Locations {
            title,
            name,
            typed_text,
            counter,
            filters,
            ..
        } = view.kind
        else {
            return;
        };
        let (theme, scale, rect) = (&painter.style.theme, painter.style.scale, self.rect);
        let header_height = scale.size(HEADER_HEIGHT);
        let (name_left, name_right) = self.name_edges(painter, title);
        let left = rect.left + painter.scaled(HEADER_PAD);
        let row_of = |edges| (edges, rect.top, header_height);
        let title_row = row_of((left, name_right));
        painter.write_row((Face::Caption, title), title_row, Fit::CutEnd, theme.dim);
        // Имя, от которого осталось одно многоточие, не показывается.
        if name_right - name_left > painter.scaled(MIN_NAME) {
            let name_row = row_of((name_left, name_right));
            painter.write_row((Face::Mono, name), name_row, Fit::CutEnd, theme.muted);
        }
        for (index, (&(icon, _, is_on), &rect)) in filters.iter().zip(&self.filters).enumerate() {
            let ghost = GhostButton {
                rect: self.rect_in_area(rect),
                radius: 4.0,
                surface: theme.raised,
                hovered: hovered == Some(PopupSpot::Filter(index)),
                is_on,
                disabled: false,
            };
            painter.icon_button((icon, theme.dim), ghost);
        }
        let bottom = rect.top + rect.height as i32 - header_height as i32;
        let border_color = painter.raised_hair();
        let edges = (rect.left, rect.right());
        painter
            .out
            .fill(edges, bottom, scale.size(1.0), border_color);
        let row_of = |edges| (edges, bottom, header_height);
        let right = rect.right() - painter.scaled(HEADER_PAD);
        let counter = (Face::Caption, counter);
        let counter_left = painter.row_aside(counter, row_of((left, right)), theme.dim);
        let typed_row = row_of((left, counter_left - painter.scaled(GAP)));
        painter.write_row(
            (Face::Mono, typed_text),
            typed_row,
            Fit::CutStart,
            theme.text,
        );
    }

    /// Рисует строку `index` списка на подложке `row_rect`.
    fn paint_row(
        &self,
        painter: &mut Painter,
        view: &PopupView,
        (index, row_rect): (usize, Rect),
        hovered: Option<PopupSpot>,
    ) {
        let (row, theme) = (&view.rows[index], &painter.style.theme);
        let is_selected = index == view.selected;
        let (is_hovered, is_forget_hovered) = (
            hovered == Some(PopupSpot::Row(index)),
            hovered == Some(PopupSpot::Forget(index)),
        );
        let row_colors = painter.row(RowBackground {
            rect: row_rect,
            mark: if is_selected {
                RowState::Selected
            } else {
                RowState::Plain
            },
            hovered: is_hovered,
            surface: Surface::Raised,
        });
        let (top, height) = (row_rect.top, row_rect.height);
        let mut right = row_rect.right();
        if row.forget {
            if is_selected || is_hovered || is_forget_hovered {
                painter.row_button(
                    Icon::X,
                    self.forget_rect(row_rect, painter),
                    (row_colors.fill, is_forget_hovered),
                );
            }
            right -= painter.scaled(ROW_BUTTON_ROOM);
        }
        let text_left = self.paint_row_icon(
            painter,
            row.icon,
            (row_rect.left + painter.scaled(PAD), top, height),
            row_colors,
        );
        let right = right - painter.scaled(PAD);
        match view.kind {
            PopupKind::Menu { is_tall, .. } => {
                let is_tall = is_tall || row.is_tall;
                let (color, faint) = match row.disabled {
                    true => (theme.disabled, theme.disabled),
                    false => (theme.text, row_colors.faint),
                };
                paint_menu_text(
                    painter,
                    row,
                    (is_tall, color, faint),
                    (text_left, right, top, height),
                );
            }
            PopupKind::Locations { .. } => paint_location_text(
                painter,
                row,
                row_colors.faint,
                (text_left, right, top, height),
            ),
            PopupKind::Completion { .. } => {
                paint_completion_text(painter, row, (text_left, right, top, height))
            }
        }
    }

    /// Рисует значок в начале строки. Возвращает левый край подписи.
    fn paint_row_icon(
        &self,
        painter: &mut Painter,
        row_icon: RowIcon,
        at: (f32, i32, usize),
        row_colors: super::RowColors,
    ) -> f32 {
        let (left, top, height) = at;
        match row_icon {
            RowIcon::None => left,
            RowIcon::Icon(icon) => painter.row_icon(icon, at, row_colors.faint),
            RowIcon::Warning(icon) => painter.row_icon(icon, at, painter.style.theme.warning),
            RowIcon::File(name) => {
                let (icon, color) = painter.file_icon(name, row_colors.faint);

                painter.row_icon(icon, at, color)
            }
            RowIcon::Kind(letter, color) => {
                let scale = painter.style.scale;
                let (badge_side, border) = (scale.size(BADGE), scale.size(1.0));
                let (badge_left, badge_width) = (left - painter.scaled(2.0), badge_side as f32);
                let badge_top = top + (height as i32 - badge_side as i32) / 2;
                painter.out.round(
                    (badge_left, badge_left + badge_width),
                    (badge_top, badge_side),
                    painter.scaled(4.0),
                    color,
                );
                let inner_edges = (
                    badge_left + border as f32,
                    badge_left + (badge_side - border) as f32,
                );
                let inner_rows = (badge_top + border as i32, badge_side - 2 * border);
                painter.out.round(
                    inner_edges,
                    inner_rows,
                    painter.scaled(3.0),
                    row_colors.fill,
                );
                let letter = letter.to_string();
                let letter_width = painter.width(Face::Small, &letter);
                let letter_left = badge_left + (badge_width - letter_width) / 2.0;
                let row = (
                    (letter_left, letter_left + letter_width),
                    badge_top,
                    badge_side,
                );
                painter.write_row((Face::Small, &letter), row, Fit::CutEnd, color);

                badge_left + badge_width + painter.scaled(GAP)
            }
        }
    }
}

/// Рисует пункт меню: подпись и клавишу справа, а у высокого - ещё и вторую строку.
fn paint_menu_text(
    painter: &mut Painter,
    row: &PopupRow,
    (is_tall, color, faint): (bool, u32, u32),
    (left, right, row_top, height): (f32, f32, i32, usize),
) {
    let scale = painter.style.scale;
    let key_left = painter.row_aside(
        (Face::Small, row.key),
        ((left, right), row_top, height),
        faint,
    );
    let max_width = key_left
        - left
        - if row.key.is_empty() {
            0.0
        } else {
            painter.scaled(PAD)
        };
    let edges = (left, left + max_width);
    let (text_row, second_row) = match is_tall && !row.sub.is_empty() {
        true => {
            let heights = (scale.line(Face::Body), scale.line(Face::Caption));
            let text_top = row_top + (height as i32 - (heights.0 + heights.1) as i32) / 2;
            let second_top = text_top + heights.0 as i32;

            (
                (edges, text_top, heights.0),
                Some((edges, second_top, heights.1)),
            )
        }
        false => ((edges, row_top, height), None),
    };
    let text = ((Face::Body, row.text), row.marks.0);
    painter.write_marked(text, text_row, Fit::CutEnd, color);
    if let Some(second_row) = second_row {
        let sub = ((Face::Caption, row.sub), row.marks.1);
        painter.write_marked(sub, second_row, Fit::CutStart, faint);
    }
}

/// Рисует место в файле: слева текст или строка кода, справа путь. Путь уступает место тексту
/// (`aside_width`).
fn paint_location_text(
    painter: &mut Painter,
    row: &PopupRow,
    faint: u32,
    (left, right, row_top, height): (f32, f32, i32, usize),
) {
    let scale = painter.style.scale;
    let face = if row.code.is_some() {
        Face::Mono
    } else {
        Face::Body
    };
    let max_width = right - left - painter.scaled(GAP);
    let text_width = match row.code {
        // Строка кода бывает очень длинной, а дальше места под неё ширина ничего не меняет.
        Some(_) => {
            let max_chars = (max_width / painter.width(face, "0").max(1.0)).max(0.0) as usize;
            let shown_text: String = row.text.chars().take(max_chars + 1).collect();

            painter.width(face, &shown_text).min(max_width)
        }
        None => painter.width(face, row.text),
    };
    let row_of = |edges| (edges, row_top, height);
    let path_width = (painter.width(Face::Small, row.sub)).min(aside_width(max_width, text_width));
    let text_max_width = (max_width - path_width).max(0.0);
    match row.code {
        Some((spans, match_range)) => {
            let at = (left, scale.centered(face, row_top, height));
            _ = painter.code_in_row((row.text, spans, match_range), at, text_max_width)
        }
        None => {
            let text = ((face, row.text), row.marks.0);
            let text_row = row_of((left, left + text_max_width));
            painter.write_marked(text, text_row, Fit::CutEnd, painter.style.theme.text);
        }
    }
    painter.write_marked_aside(
        ((Face::Small, row.sub), row.marks.1),
        row_of((right - path_width, right)),
        Fit::CutStart,
        faint,
    );
}

/// Место второй подписи справа в строке шириной `max_width`, где слева текст шириной `text_width`:
/// она уступает место тексту, но занимает не меньше двух пятых строки, если ей столько нужно.
fn aside_width(max_width: f32, text_width: f32) -> f32 {
    (max_width - text_width).max(max_width * 0.4)
}

/// Рисует вариант дополнения, а справа - его пояснение.
fn paint_completion_text(
    painter: &mut Painter,
    row: &PopupRow,
    (left, right, row_top, height): (f32, f32, i32, usize),
) {
    let max_width = (right - left - painter.scaled(GAP)).max(0.0);
    let row_of = |edges| (edges, row_top, height);
    let detail_max_width = aside_width(max_width, painter.width(Face::Mono, row.text));
    let detail_width = painter.width(Face::Small, row.sub).min(detail_max_width);
    let text_row = row_of((left, left + max_width - detail_width));
    let text = ((Face::Mono, row.text), row.marks.0);
    painter.write_marked(text, text_row, Fit::CutEnd, painter.style.theme.text);
    let color = painter.style.theme.syntax[HighlightKind::Type.index()];
    let detail_row = row_of((right - detail_width, right));
    painter.row_aside((Face::Small, row.sub), detail_row, color);
}

#[cfg(test)]
mod tests {
    use super::super::tests::window_area;
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList};

    const PLAIN: PopupRow = PopupRow {
        text: "",
        sub: "",
        is_tall: false,
        key: "",
        marks: (&[], &[]),
        icon: RowIcon::None,
        code: None,
        forget: false,
        disabled: false,
    };

    fn view<'a>(rows: &'a [PopupRow<'a>], kind: PopupKind<'a>) -> PopupView<'a> {
        PopupView {
            at: (40.25, 24.0),
            scroll_offset: 0.0,
            rows,
            selected: 1,
            kind,
        }
    }

    /// Тексты строк списка дополнения: левый и правый край каждого.
    fn completion_texts(row: PopupRow) -> Vec<(String, f32, f32)> {
        let (fonts, mut out) = (Fonts::new(), DrawList::default());
        let mut painter = Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        paint_completion_text(&mut painter, &row, (30.0, 340.0, 0, 24));
        let texts = out.texts().into_iter();

        texts
            .map(|it| (it.text.to_owned(), it.left, it.left + it.width))
            .collect()
    }

    /// Найденное подчёркнуто и во второй строке пункта.
    #[test]
    fn match_in_the_second_line_is_underlined() {
        let fill_count = |found: &[usize]| {
            let (fonts, mut out) = (Fonts::new(), DrawList::default());
            let mut painter = Painter {
                out: &mut out,
                style: &DEFAULT_STYLE,
                fonts: &fonts,
            };
            let row = PopupRow {
                text: "a.rs",
                sub: "src/lib",
                is_tall: true,
                marks: (&[], found),
                ..PLAIN
            };
            paint_menu_text(&mut painter, &row, (true, 0, 0), (10.0, 300.0, 0, 44));

            out.items().len()
        };
        assert!(fill_count(&[4, 5, 6]) > fill_count(&[]));
    }

    #[test]
    fn long_detail_leaves_room_for_the_name() {
        let row = |text, sub| PopupRow { text, sub, ..PLAIN };
        let wide_text = "漢".repeat(40);
        let long = "abcdefghij".repeat(4);
        for detail in [&long, &wide_text] {
            let name = "find_or_create_by";
            let texts = completion_texts(row(name, detail));
            assert_eq!(texts[0].0, name, "имя видно целиком");
            assert!(texts[1].0.ends_with('…'));
            assert!(texts[0].2 < texts[1].1, "{texts:?}");
            let texts = completion_texts(row(detail, detail));
            assert!(texts[0].2 < texts[1].1, "{texts:?}");
        }
        let texts = completion_texts(row("name", "string"));
        assert_eq!((&*texts[0].0, &*texts[1].0), ("name", "string"));
    }

    #[test]
    fn list_is_not_taller_than_its_area() {
        let fonts = Fonts::new();
        let rows = [PLAIN; 40];
        let kinds = [
            PopupKind::Menu {
                is_tall: false,
                tall_rows: 0,
            },
            PopupKind::Menu {
                is_tall: true,
                tall_rows: 0,
            },
            PopupKind::Completion { summary: "" },
            PopupKind::Locations {
                title: "Использования",
                name: "name",
                typed_text: "",
                counter: "40",
                is_wide: true,
                filters: &[],
            },
        ];
        for kind in kinds {
            for height in [100, 200, 300, 900] {
                let area = PixelRect {
                    height,
                    ..window_area()
                };
                let view = view(&rows, kind);
                let layout = PopupLayout::new((&DEFAULT_STYLE, &fonts), &view, area);
                let bottom = layout.rect.top + layout.rect.height as i32;
                assert!(layout.rect.top >= 0 && bottom <= height as i32);
                let page = popup_page(&DEFAULT_STYLE, kind, height);
                assert_eq!(layout.rows().1, page * layout.rows().0);
            }
        }
    }

    /// Пункт со второй строкой выше прочих: точка попадает в то, что под ней нарисовано, и меню не
    /// выходит за область.
    #[test]
    fn tall_item_moves_the_rows_below_it() {
        let (fonts, mut out) = (Fonts::new(), DrawList::default());
        let painter = Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let mut rows = [PLAIN; 5];
        (rows[1].is_tall, rows[1].sub) = (true, "4 строки · rustfmt");
        let kind = PopupKind::Menu {
            is_tall: false,
            tall_rows: 1,
        };
        let view = view(&rows, kind);
        for height in [100, 900] {
            let area = PixelRect {
                height,
                ..window_area()
            };
            let layout = PopupLayout::new((&DEFAULT_STYLE, &fonts), &view, area);
            assert!(layout.rect.height <= height);
            let top = f64::from(layout.rect.top) + f64::from(INSET);
            let row_at = |y: f64| {
                let at = (f64::from(layout.rect.left) + 20.0, top + y);

                layout.under(&painter, &view, at).map(|(spot, _)| spot)
            };
            assert_eq!(row_at(23.0), Some(PopupSpot::Row(0)));
            assert_eq!(row_at(25.0), Some(PopupSpot::Row(1)));
            assert_eq!(row_at(63.0), Some(PopupSpot::Row(1)));
            assert_eq!(row_at(65.0), Some(PopupSpot::Row(2)));
        }
    }

    /// Прокрученные строки стоят вплотную, и последняя кончается у низа полосы, где бы ни был
    /// высокий пункт.
    #[test]
    fn scrolled_rows_leave_no_gap_for_the_tall_one() {
        let (fonts, mut rows) = (Fonts::new(), [PLAIN; 8]);
        (rows[1].is_tall, rows[1].sub) = (true, "4 строки · rustfmt");
        let kind = PopupKind::Menu {
            is_tall: false,
            tall_rows: 1,
        };
        let area = PixelRect {
            height: 150,
            ..window_area()
        };
        let page = popup_page(&DEFAULT_STYLE, kind, area.height);
        assert!(page < rows.len());
        let last_offset = (rows.len() - page) as f64;
        for step in 0..=20 {
            let view = PopupView {
                scroll_offset: last_offset * f64::from(step) / 20.0,
                ..view(&rows, kind)
            };
            let layout = PopupLayout::new((&DEFAULT_STYLE, &fonts), &view, area);
            let spans = layout.visible_row_spans(&view);
            for pair in spans.windows(2) {
                assert_eq!(pair[0].1 + pair[0].2 as i32, pair[1].1);
            }
            let (_, top, height) = spans[spans.len() - 1];
            assert!(top + height as i32 >= layout.rows().1 as i32, "{step}");
            if step == 20 {
                assert_eq!(top + height as i32, layout.rows().1 as i32);
            }
        }
    }

    #[test]
    fn point_hits_what_is_drawn_there() {
        let (fonts, mut out) = (Fonts::new(), DrawList::default());
        let painter = Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let rows = [PLAIN; 40].map(|row| PopupRow {
            forget: true,
            ..row
        });
        let filters = [(Icon::Eye, "", false); 2];
        let kind = PopupKind::Locations {
            title: "Использования",
            name: &"имя".repeat(40),
            typed_text: "",
            counter: "",
            filters: &filters,
            is_wide: false,
        };
        let view = PopupView {
            scroll_offset: 2.5,
            at: (0.0, 0.0),
            ..view(&rows, kind)
        };
        let layout = PopupLayout::new(
            (&DEFAULT_STYLE, &fonts),
            &view,
            PixelRect {
                height: 600,
                ..window_area()
            },
        );
        let spot_at = |x: f64, y: f64| layout.under(&painter, &view, (x, y)).map(|(spot, _)| spot);
        let right = f64::from(layout.rect.right());
        assert_eq!(spot_at(50.0, 10.0), Some(PopupSpot::Name));
        assert_eq!(spot_at(right - 10.0, 10.0), Some(PopupSpot::Filter(1)));
        assert_eq!(spot_at(right - 30.0, 10.0), Some(PopupSpot::Filter(0)));
        assert_eq!(spot_at(right - 25.5, 10.0), None, "между кнопками");
        assert_eq!(spot_at(1.0, 24.0), Some(PopupSpot::Row(2)));
        assert_eq!(spot_at(50.0, 36.0), Some(PopupSpot::Row(3)));
        assert_eq!(spot_at(right - 20.0, 50.0), Some(PopupSpot::Forget(3)));
        let bottom = 24.0 + (POPUP_ROWS * 24) as f64;
        assert_eq!(spot_at(50.0, bottom - 1.0), Some(PopupSpot::Row(17)));
        assert_eq!(spot_at(50.0, bottom), None, "строка набранного");
        assert_eq!(spot_at(-1.0, 50.0), None);
    }
}
