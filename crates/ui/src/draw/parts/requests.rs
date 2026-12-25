//! Окошко "Открыть MR" под кнопкой в заголовке: поле ссылки или номера, недавние запросы и отказ.

use super::{
    FieldState, LIST_FOOTER_HEIGHT, Painter, RowBackground, RowState, Surface, field::FieldBorder,
};
use crate::{
    draw::{
        FILL_ACTIVE, Face, FieldLayout, FloatingShape, Icon, InputView, PixelRect, Rect, Size,
        canvas::blend,
    },
    keys::KeyAction,
    text::{UiText, t},
};

/// Размеры при масштабе 1: ширина, поле с отступами, место надписи в нём, шапка группы, строка,
/// колонка номера, отказ.
const WIDTH: f32 = 440.0;
const FIELD: f32 = 28.0;
const MARGIN: f32 = 8.0;
const FIELD_TEXT: f32 = 28.0;
const GROUP: f32 = 24.0;
const ROW: f32 = 52.0;
const NUMBER: f32 = 56.0;
const ERROR: f32 = 36.0;
const INSET: f32 = 4.0;
const PAD: f32 = 8.0;
const BADGE: f32 = 18.0;
/// Наибольшая высота списка: столько строк.
const MAX_ROWS: f32 = 8.0;
/// Доля цвета отказа в его фоне.
const ERROR_ALPHA: u32 = 0x33;

/// Место окошка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestsSpot {
    Outside,
    Background,
    Field,
    Row(usize),
    /// Кнопка в отказе: открыть настройки подключений.
    Connections,
}

pub struct RequestRow<'a> {
    pub number: &'a str,
    /// Сколько первых цифр номера совпало с набранным.
    pub matched_length: usize,
    pub title: &'a str,
    pub link: &'a str,
    /// Запрос ждут открыть, а он ещё скачивается.
    pub is_loading: bool,
    /// Уже скачан: на это указывает метка.
    pub is_cached: bool,
}

pub struct RequestsView<'a> {
    pub input: InputView<'a>,
    pub rows: &'a [RequestRow<'a>],
    pub selected: usize,
    /// Подпись группы и сколько в ней запросов; пустая - группы нет.
    pub group: (&'a str, &'a str),
    pub error: Option<(Icon, &'a str)>,
    /// Есть ли в отказе кнопка подключений.
    pub has_connections: bool,
}

/// Раскладка окошка. Места отсчитываются от угла области под заголовком.
pub struct RequestsLayout {
    pub rect: Rect,
    pub list: PixelRect,
    group_top: i32,
    error: Option<Rect>,
    connections: Option<Rect>,
}

pub fn request_row_height(painter: &Painter) -> usize {
    painter.style.scale.size(ROW)
}

impl RequestsLayout {
    /// Раскладывает окошко с левым краем `left` в области `area`.
    pub fn new(painter: &Painter, area: PixelRect, left: f32, view: &RequestsView) -> Self {
        let px = |size: f32| painter.style.scale.size(size);
        let width = painter.scaled(WIDTH).min(area.width as f32);
        let left = left.min(area.width as f32 - width).max(0.0);
        let mut top = 2 * px(MARGIN) + px(FIELD);
        let error = view.error.map(|_| {
            let rect = Rect {
                left: left + painter.scaled(MARGIN),
                top: top as i32,
                width: width - 2.0 * painter.scaled(MARGIN),
                height: px(ERROR),
            };
            top += px(ERROR) + px(INSET);

            rect
        });
        let connections = error.filter(|_| view.has_connections).map(|rect| {
            let label = t(UiText::SectionConnections);
            let width = painter.width(Face::Body, label) + 2.0 * painter.scaled(PAD);

            Rect {
                left: rect.right() - width - painter.scaled(INSET),
                width,
                ..rect
            }
        });
        let group_top = top as i32;
        if !view.group.0.is_empty() {
            top += px(GROUP);
        }
        let bottom_height = px(INSET) + px(LIST_FOOTER_HEIGHT);
        let room = area.height.saturating_sub(top + bottom_height + px(PAD));
        let list_height = (view.rows.len() * px(ROW))
            .min((MAX_ROWS * painter.scaled(ROW)) as usize)
            .min(room);

        RequestsLayout {
            rect: Rect {
                left,
                top: 0,
                width,
                height: top + list_height + bottom_height,
            },
            list: PixelRect {
                left: 0,
                top,
                width: area.width,
                height: list_height,
            },
            group_top,
            error,
            connections,
        }
    }

    pub fn field(&self, painter: &Painter) -> FieldLayout {
        let margin = painter.scaled(MARGIN);
        let rect = Rect {
            left: self.rect.left + margin,
            top: margin as i32,
            width: self.rect.width - 2.0 * margin,
            height: painter.style.scale.size(FIELD),
        };
        let left = rect.left + painter.scaled(FIELD_TEXT);

        FieldLayout {
            rect,
            text: (left, (rect.right() - painter.scaled(PAD) - left).max(0.0)),
            face: Face::Mono,
            frame: Some(FieldBorder {
                radius: 6.0,
                surface_color: painter.style.theme.raised,
            }),
        }
    }

    /// Что под точкой; `row` - строка списка на её высоте.
    pub fn under(&self, painter: &Painter, at: (f64, f64), row: Option<usize>) -> RequestsSpot {
        let list = (self.list.top as f64)..(self.list.top + self.list.height) as f64;
        match () {
            () if !self.rect.contains(at) => RequestsSpot::Outside,
            () if self.field(painter).rect.contains(at) => RequestsSpot::Field,
            () if self.connections.is_some_and(|rect| rect.contains(at)) => {
                RequestsSpot::Connections
            }
            () if list.contains(&at.1) => row.map_or(RequestsSpot::Background, RequestsSpot::Row),
            () => RequestsSpot::Background,
        }
    }

    /// Рисует окошко; у видимых строк - номер и верх от верха списка.
    pub fn paint(
        &self,
        painter: &mut Painter,
        view: &RequestsView,
        visible: impl Iterator<Item = (usize, i32)>,
        hovered: Option<RequestsSpot>,
    ) {
        let scale = painter.style.scale;
        painter.float(self.rect, FloatingShape::Dialog);
        self.paint_field(painter, view);
        if let (Some(rect), Some((icon, text))) = (self.error, view.error) {
            self.paint_error(painter, (rect, icon, text), hovered);
        }
        let theme = painter.style.theme;
        let left = self.rect.left + painter.scaled(INSET + PAD);
        let group_height = scale.size(GROUP);
        let at = (
            left,
            scale.centered(Face::Label, self.group_top, group_height),
        );
        let width = painter.write(Face::Label, view.group.0, at, theme.muted);
        let at = (
            left + width + painter.scaled(INSET),
            scale.centered(Face::Small, self.group_top, group_height),
        );
        painter.write(Face::Small, view.group.1, at, theme.dim);
        painter.part(self.list, |painter| {
            for (index, top) in visible {
                if let Some(row) = view.rows.get(index) {
                    let marks = (
                        index == view.selected,
                        hovered == Some(RequestsSpot::Row(index)),
                    );
                    self.paint_row(painter, row, top, marks);
                }
            }
        });
        let footer_height = scale.size(LIST_FOOTER_HEIGHT);
        let footer = Rect {
            top: (self.rect.height - footer_height) as i32,
            height: footer_height,
            ..self.rect
        };
        let keys = [
            (KeyAction::ListAccept, t(UiText::Open)),
            (KeyAction::CommonCancel, t(UiText::Close)),
        ];
        painter.list_foot(footer, &keys, "");
    }

    fn paint_field(&self, painter: &mut Painter, view: &RequestsView) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let layout = self.field(painter);
        let rect = layout.rect;
        let state = FieldState {
            focus: true,
            hovered: false,
            is_error: view.error.is_some(),
        };
        painter.field(layout, view.input, state);
        let icon_row = (rect.left + painter.scaled(PAD), rect.top, rect.height);
        painter.icon(Icon::Merge, Size::S16, icon_row, theme.dim);
        if view.input.text.is_empty() {
            let top = scale.centered(Face::Body, rect.top, rect.height);
            let at = (layout.text.0 + painter.scaled(2.0), top);
            painter.write(Face::Body, t(UiText::AskRequest), at, theme.dim);
        }
    }

    fn paint_error(
        &self,
        painter: &mut Painter,
        (rect, icon, text): (Rect, Icon, &str),
        hovered: Option<RequestsSpot>,
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let fill = blend(theme.raised, theme.error, ERROR_ALPHA);
        let radius = painter.scaled(6.0);
        (painter.out).round(
            (rect.left, rect.right()),
            (rect.top, rect.height),
            radius,
            fill,
        );
        let left = rect.left + painter.scaled(PAD);
        painter.icon(icon, Size::S16, (left, rect.top, rect.height), theme.error);
        let left = left + scale.icon(Size::S16) + painter.scaled(PAD);
        let right = self.connections.map_or(rect.right(), |button| button.left);
        let text = painter
            .fonts
            .fit(Face::Body, text, right - painter.scaled(PAD) - left, scale);
        let top = scale.centered(Face::Body, rect.top, rect.height);
        painter.out.text(&text, (left, top), theme.text);
        if let Some(button) = self.connections {
            if hovered == Some(RequestsSpot::Connections) {
                let inset = scale.size(INSET);
                let rows = (button.top + inset as i32, button.height - 2 * inset);
                let fill = blend(fill, theme.text, FILL_ACTIVE);
                (painter.out).round((button.left, button.right()), rows, radius, fill);
            }
            let at = (button.left + painter.scaled(PAD), top);
            painter.write(Face::Body, t(UiText::SectionConnections), at, theme.text);
        }
    }

    fn paint_row(
        &self,
        painter: &mut Painter,
        row: &RequestRow,
        top: i32,
        (is_selected, hovered): (bool, bool),
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let height = scale.size(ROW);
        let rect = Rect {
            left: self.rect.left + painter.scaled(INSET),
            top,
            width: self.rect.width - 2.0 * painter.scaled(INSET),
            height,
        };
        painter.row(RowBackground {
            rect,
            mark: match is_selected {
                true => RowState::Selected,
                false => RowState::Plain,
            },
            hovered,
            surface: Surface::Raised,
        });
        let mut left = rect.left + painter.scaled(PAD);
        if row.is_loading {
            painter.icon(Icon::Download, Size::S16, (left, top, height), theme.dim);
            left += scale.icon(Size::S16) + painter.scaled(PAD);
        }
        let number_top = scale.centered(Face::Small, top, height);
        let sign = painter.width(Face::Small, "!");
        if row.matched_length > 0 {
            let digits: String = row.number.chars().take(row.matched_length).collect();
            let width = painter.width(Face::Small, &digits);
            let line = scale.size(BADGE);
            let rows = (top + (height - line) as i32 / 2, line);
            painter.out.fill(
                (left + sign, left + sign + width),
                rows.0,
                rows.1,
                theme.found,
            );
        }
        let number = format!("!{}", row.number);
        painter.write(Face::Small, &number, (left, number_top), theme.dim);
        let text_left = left + painter.scaled(NUMBER);
        let mut right = rect.right() - painter.scaled(PAD);
        if row.is_cached {
            let label = t(UiText::FromCache);
            let icon = scale.icon(Size::S12);
            let gap = painter.scaled(INSET);
            let width = painter.width(Face::Label, label) + icon + 3.0 * gap;
            let badge_height = scale.size(BADGE);
            let badge_top = top + (height - badge_height) as i32 / 2;
            let fill = blend(theme.raised, theme.text, FILL_ACTIVE);
            let radius = painter.scaled(4.0);
            right -= width;
            let columns = (right, right + width);
            (painter.out).round(columns, (badge_top, badge_height), radius, fill);
            painter.icon(
                Icon::Database,
                Size::S12,
                (right + gap, top, height),
                theme.muted,
            );
            let at = (
                right + 2.0 * gap + icon,
                scale.centered(Face::Label, top, height),
            );
            painter.write(Face::Label, label, at, theme.muted);
            right -= painter.scaled(PAD);
        }
        let title_padding = scale.size(PAD) as i32;
        let line = height / 2 - title_padding as usize;
        let lines = [
            (Face::Body, row.title, top + title_padding, theme.text),
            (
                Face::Caption,
                row.link,
                top + (height / 2) as i32,
                theme.dim,
            ),
        ];
        for (face, text, line_top, color) in lines {
            let text = painter.fonts.fit(face, text, right - text_left, scale);
            let at = (text_left, scale.centered(face, line_top, line));
            painter.out.text(&text, at, color);
        }
    }
}
