//! Список шрифтов кода у строки "Шрифт кода": поле поиска, шрифты с образцами, подвал. Каждое имя
//! написано своим шрифтом.

use super::{SettingsPart, SettingsSpot};
use crate::{
    draw::{
        Face, FieldLayout, FloatingShape, Icon, InputView, PixelRect, Rect, Size,
        parts::{
            EMPTY_LIST_TEXT, FieldState, Painter, RowBackground, RowState, Surface,
            field::FieldBorder,
        },
    },
    keys::KeyAction,
    text::{Phrase, UiText, shown, t},
};

/// Размеры списка при масштабе 1: ширина, отступ от строки, поле поиска с полями вокруг, заголовок,
/// строка шрифта, черта с полями над подвалом, подвал с полем под ним.
const WIDTH: f32 = 400.0;
const OFFSET: f32 = 4.0;
const FIELD: f32 = 28.0;
const FIELD_MARGIN: f32 = 8.0;
const FIELD_TEXT: f32 = 28.0;
const FIELD_GAP: f32 = 4.0;
const GROUP: f32 = 24.0;
const ROW: f32 = 40.0;
const SEPARATOR: f32 = 9.0;
const FOOT: f32 = 26.0;
const INSET: f32 = 4.0;
const PAD: f32 = 8.0;
/// Знак выбранного и промежуток за ним.
const CHECK_ROOM: f32 = 24.0;
/// Сколько строк видно самое большее.
const MAX_ROWS: usize = 7;
/// Поле между списком и краем экрана настроек.
const MARGIN: f32 = 8.0;
/// Кегль и высота строки имени и образца; отступ имени от верха строки.
const NAME: (f32, f32) = (13.0, 18.0);
const SAMPLE: (f32, f32) = (12.0, 16.0);
const NAME_TOP: f32 = 3.0;
const SAMPLE_TEXT: &str = "fn main() => != ===";

/// Шрифт в списке.
#[derive(Clone, Debug, PartialEq)]
pub struct FontOption {
    pub family: String,
    /// Имя, которое показано: у встроенного шрифта оно с пометкой.
    pub label: String,
    pub supports_ligatures: bool,
    /// Этот шрифт выбран в настройках.
    pub is_chosen: bool,
}

/// Что показывает список шрифтов.
pub struct FontListView<'a> {
    /// Строка настроек, у которой раскрыт список.
    pub row: usize,
    pub input: InputView<'a>,
    /// Найденные шрифты.
    pub fonts: &'a [FontOption],
    /// Строка, которую выберет Enter.
    pub selected: usize,
    /// На сколько строк прокручен список.
    pub scroll: f32,
}

/// Раскладка списка в точках экрана настроек.
pub(super) struct FontListLayout {
    rect: Rect,
    list_top: i32,
    /// Сколько строк видно.
    pub(super) page: usize,
}

impl FontListLayout {
    /// Раскладывает список из `count` строк под управлением `select` строки настроек, а если снизу
    /// места меньше, чем сверху, - над ним. `area` - размер экрана настроек.
    pub(super) fn new(
        painter: &Painter,
        select: Rect,
        (area_width, area_height): (f32, usize),
        count: usize,
    ) -> Self {
        let scale = painter.style.scale;
        let head = [FIELD_MARGIN, FIELD, FIELD_GAP, GROUP].map(|part| scale.size(part));
        let head: usize = head.iter().sum();
        let foot: usize = [SEPARATOR, FOOT, INSET]
            .map(|part| scale.size(part))
            .iter()
            .sum();
        let row_height = scale.size(ROW);
        let (offset, margin) = (scale.size(OFFSET) as i32, scale.size(MARGIN) as i32);
        let select_bottom = select.top + select.height as i32;
        let room_below = area_height as i32 - margin - select_bottom - offset;
        let room_above = select.top - offset - margin;
        let wanted_rows = count.clamp(1, MAX_ROWS);
        let wanted_height = (head + wanted_rows * row_height + foot) as i32;
        let is_below = wanted_height <= room_below || room_below >= room_above;
        let room = if is_below { room_below } else { room_above };
        let fitting_rows = (room - (head + foot) as i32).max(0) as usize / row_height;
        let page = wanted_rows.min(fitting_rows).max(1);
        let height = head + page * row_height + foot;
        let top = match is_below {
            true => select_bottom + offset,
            false => select.top - offset - height as i32,
        };
        // В совсем низком экране список заходит на саму строку, но остаётся виден.
        let max_top = area_height as i32 - margin - height as i32;
        let top = top.min(max_top).max(0);
        let width = painter.scaled(WIDTH).min(area_width);
        let left = (select.right() - width).max(0.0);

        FontListLayout {
            rect: Rect {
                left,
                top,
                width,
                height,
            },
            list_top: top + head as i32,
            page,
        }
    }

    fn row_rect(&self, painter: &Painter, top: i32) -> Rect {
        let inset = painter.scaled(INSET);

        Rect {
            left: self.rect.left + inset,
            top,
            width: self.rect.width - 2.0 * inset,
            height: painter.style.scale.size(ROW),
        }
    }

    pub(super) fn field(&self, painter: &Painter) -> FieldLayout {
        let scale = painter.style.scale;
        let margin = painter.scaled(FIELD_MARGIN);
        let rect = Rect {
            left: self.rect.left + margin,
            top: self.rect.top + scale.size(FIELD_MARGIN) as i32,
            width: self.rect.width - 2.0 * margin,
            height: scale.size(FIELD),
        };
        let left = rect.left + painter.scaled(FIELD_TEXT);
        // Справа стоит число найденных.
        let count_room = painter.width(Face::Small, "0000") + 2.0 * painter.scaled(PAD);

        FieldLayout {
            rect,
            text: (left, (rect.right() - count_room - left).max(0.0)),
            face: Face::Body,
            frame: Some(FieldBorder {
                radius: 6.0,
                surface_color: painter.style.theme.raised,
            }),
        }
    }

    /// Что в списке под точкой `at`; `None` - точка мимо него.
    pub(super) fn under(
        &self,
        painter: &Painter,
        view: &FontListView,
        at: (f64, f64),
    ) -> Option<SettingsSpot> {
        if !self.rect.contains(at) {
            return None;
        }
        if self.field(painter).rect.contains(at) {
            return Some(SettingsSpot::Field(view.row));
        }
        let row_height = painter.style.scale.size(ROW);
        let list = Rect {
            height: self.page * row_height,
            ..self.row_rect(painter, self.list_top)
        };
        let y = (at.1 - f64::from(self.list_top)) / row_height as f64 + f64::from(view.scroll);
        let part = match y as usize {
            row if list.contains(at) && row < view.fonts.len() => SettingsPart::Font(row),
            _ => SettingsPart::FontList,
        };

        Some(SettingsSpot::Spot(part))
    }

    pub(super) fn paint(
        &self,
        painter: &mut Painter,
        view: &FontListView,
        hovered: Option<SettingsPart>,
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        painter.float(self.rect, FloatingShape::Popup);
        self.paint_field(painter, view);
        let left = self.rect.left + painter.scaled(INSET + PAD);
        let group_height = scale.size(GROUP);
        let group_top = self.list_top - group_height as i32;
        let title_top = scale.centered(Face::Label, group_top, group_height);
        let title = t(UiText::MonospacedFonts);
        painter.write(Face::Label, title, (left, title_top), theme.muted);

        let row_height = scale.size(ROW);
        let list_height = self.page * row_height;
        let list = PixelRect {
            left: 0,
            top: self.list_top.max(0) as usize,
            width: self.rect.right().ceil() as usize,
            height: list_height,
        };
        painter.viewport(list, |painter| {
            if view.fonts.is_empty() {
                let row = self.row_rect(painter, 0);
                let edges = (row.left, row.right());
                painter.list_empty((edges, 0, row_height), t(EMPTY_LIST_TEXT));
            }
            let first = view.scroll.max(0.0) as usize;
            let rows = view.fonts.iter().enumerate();
            for (index, font) in rows.skip(first).take(self.page + 1) {
                let top = ((index as f32 - view.scroll) * row_height as f32).round() as i32;
                let rect = self.row_rect(painter, top);
                let is_hovered = hovered == Some(SettingsPart::Font(index));
                paint_font(painter, font, rect, (index == view.selected, is_hovered));
            }
        });

        let foot_top = self.list_top + list_height as i32;
        let line_top = foot_top + scale.size(INSET) as i32;
        let line_edges = (left, self.rect.right() - painter.scaled(INSET + PAD));
        let line_color = painter.raised_hair();
        (painter.out).fill(line_edges, line_top, scale.size(1.0), line_color);
        let keys = &painter.style.keys;
        let note = Phrase::FontListNote {
            accept: shown(keys.get(KeyAction::ListAccept)),
            close: shown(keys.get(KeyAction::CommonCancel)),
        }
        .to_string();
        let room = line_edges.1 - line_edges.0;
        let note = painter.fonts.fit(Face::Caption, &note, room, scale);
        let note_row = foot_top + scale.size(SEPARATOR) as i32;
        let note_top = scale.centered(Face::Caption, note_row, scale.size(FOOT));
        painter.out.text(&note, (left, note_top), theme.dim);
    }

    fn paint_field(&self, painter: &mut Painter, view: &FontListView) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let layout = self.field(painter);
        let rect = layout.rect;
        let state = FieldState {
            focus: true,
            ..FieldState::default()
        };
        painter.field(layout, view.input, state);
        let padding = painter.scaled(PAD);
        let icon_row = (rect.left + padding, rect.top, rect.height);
        painter.icon(Icon::Search, Size::S16, icon_row, theme.dim);
        if view.input.text.is_empty() {
            let top = scale.centered(Face::Body, rect.top, rect.height);
            let at = (layout.text.0 + painter.scaled(2.0), top);
            painter.write(Face::Body, t(UiText::FindFont), at, theme.dim);
        }
        let count = view.fonts.len().to_string();
        let right = (rect.right() - padding, rect.top, rect.height);
        painter.row_aside((Face::Small, &count), right, theme.dim);
    }
}

fn paint_font(
    painter: &mut Painter,
    font: &FontOption,
    rect: Rect,
    (is_selected, is_hovered): (bool, bool),
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    painter.row(RowBackground {
        rect,
        mark: match is_selected {
            true => RowState::Selected,
            false => RowState::Plain,
        },
        hovered: is_hovered,
        surface: Surface::Raised,
    });
    let padding = painter.scaled(PAD);
    let left = rect.left + padding;
    if font.is_chosen {
        let row = (left, rect.top, rect.height);
        painter.icon(Icon::Check, Size::S16, row, theme.text);
    }
    let mut right = rect.right() - padding;
    if !font.supports_ligatures {
        let aside = (Face::Small, t(UiText::NoLigatures));
        right = painter.row_aside(aside, (right, rect.top, rect.height), theme.dim) - padding;
    }
    let text_left = left + painter.scaled(CHECK_ROOM);
    let name_top = rect.top + scale.size(NAME_TOP) as i32;
    let sample_top = name_top + scale.size(NAME.1) as i32;
    let sample_color = match is_selected || is_hovered {
        true => theme.muted,
        false => theme.dim,
    };
    for (text, size, top, color) in [
        (&*font.label, NAME, name_top, theme.text),
        (SAMPLE_TEXT, SAMPLE, sample_top, sample_color),
    ] {
        let mut line = painter.fonts.sample(&font.family, size, text, scale);
        let char_count = text.chars().count();
        let room = right - text_left;
        if line.width() > room {
            // Все знаки одной ширины, поэтому сколько их поместится, видно сразу.
            let fitting = (room / line.width() * char_count as f32).max(1.0) as usize;
            let cut_text: String = text.chars().take(fitting - 1).chain(['…']).collect();
            line = (painter.fonts).sample(&font.family, size, &cut_text, scale);
        }
        painter.out.text(&line, (text_left, top), color);
    }
}
