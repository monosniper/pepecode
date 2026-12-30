//! Окошко "Открыть MR" под кнопкой в заголовке: поле ссылки или номера, недавние запросы и отказ.

use super::{
    FieldState, LIST_FOOTER_HEIGHT, Painter, RowBackground, RowColors, RowState, Surface,
    field::FieldBorder, spinner,
};
use crate::{
    draw::{
        FILL_ACTIVE, Face, FieldLayout, Fit, FloatingShape, Icon, InputView, PixelRect, Rect, Size,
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
    /// Запрос по набранной ссылке: номер стоит в одной строке с названием, а не в колонке слева.
    pub is_new: bool,
    pub aside: RequestAside<'a>,
}

/// Что стоит у правого края строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RequestAside<'a> {
    Nothing,
    /// Название загружается: номер кадра вращения кольца.
    Loading(u32),
    /// Почему названия нет.
    Refusal(Icon, &'a str),
    /// Запрос уже скачан.
    Cached,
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
    error: Option<Rect>,
    connections: Option<Rect>,
}

pub fn request_row_height(painter: &Painter) -> usize {
    painter.style.scale.size(ROW)
}

/// Верх и низ каждой строки списка от его начала. Между запросом по новой ссылке и недавними стоит
/// подпись группы, а без нового она выше всех строк.
pub fn request_row_edges(painter: &Painter, view: &RequestsView) -> Vec<(f64, f64)> {
    let height = request_row_height(painter);
    let group_height = match view.group.0 {
        "" => 0,
        _ => painter.style.scale.size(GROUP),
    };
    let is_below_group = |index: usize| index > 0 || !view.rows[index].is_new;

    (0..view.rows.len())
        .map(|index| index * height + usize::from(is_below_group(index)) * group_height)
        .map(|top| (top as f64, (top + height) as f64))
        .collect()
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
        let bottom_height = px(INSET) + px(LIST_FOOTER_HEIGHT);
        let room = area.height.saturating_sub(top + bottom_height + px(PAD));
        let rows_bottom = (request_row_edges(painter, view).last()).map_or(0.0, |edges| edges.1);
        let list_height = (rows_bottom as usize)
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

    /// Рисует окошко, список которого прокручен на `list_top`.
    pub fn paint(
        &self,
        painter: &mut Painter,
        view: &RequestsView,
        list_top: f64,
        hovered: Option<RequestsSpot>,
    ) {
        let scale = painter.style.scale;
        painter.float(self.rect, FloatingShape::Dialog);
        self.paint_field(painter, view);
        if let (Some(rect), Some((icon, text))) = (self.error, view.error) {
            self.paint_error(painter, (rect, icon, text), hovered);
        }
        let edges = request_row_edges(painter, view);
        let first_recent = usize::from(view.rows.first().is_some_and(|row| row.is_new));
        let on_screen = |y: f64| (y - list_top).round() as i32;
        painter.viewport(self.list, |painter| {
            if let Some((top, _)) = edges.get(first_recent) {
                let group_top = on_screen(*top) - scale.size(GROUP) as i32;
                self.paint_group(painter, view.group, group_top);
            }
            for (index, (row, (top, bottom))) in view.rows.iter().zip(&edges).enumerate() {
                if on_screen(*bottom) > 0 && on_screen(*top) < self.list.height as i32 {
                    let marks = (
                        index == view.selected,
                        hovered == Some(RequestsSpot::Row(index)),
                    );
                    self.paint_row(painter, row, on_screen(*top), marks);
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

    /// Рисует подпись группы и сколько в ней запросов.
    fn paint_group(&self, painter: &mut Painter, (label, count): (&str, &str), top: i32) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let left = self.rect.left + painter.scaled(INSET + PAD);
        let height = scale.size(GROUP);
        let right = self.rect.right() - painter.scaled(INSET + PAD);
        let row_of = |left| ((left, right), top, height);
        let label = (Face::Label, label);
        let width = painter.write_row(label, row_of(left), Fit::CutEnd, theme.muted);
        let count_row = row_of(left + width + painter.scaled(INSET));
        painter.write_row((Face::Small, count), count_row, Fit::CutEnd, theme.dim);
    }

    fn paint_field(&self, painter: &mut Painter, view: &RequestsView) {
        let theme = painter.style.theme;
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
            painter.field_hint(layout, t(UiText::AskRequest));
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
        let row_of = |edges| (edges, rect.top, rect.height);
        let text_row = row_of((left, right - painter.scaled(PAD)));
        painter.write_row((Face::Body, text), text_row, Fit::CutEnd, theme.text);
        if let Some(button) = self.connections {
            if hovered == Some(RequestsSpot::Connections) {
                let inset = scale.size(INSET);
                let rows = (button.top + inset as i32, button.height - 2 * inset);
                let fill = blend(fill, theme.text, FILL_ACTIVE);
                (painter.out).round((button.left, button.right()), rows, radius, fill);
            }
            let padding = painter.scaled(PAD);
            let label_row = row_of((button.left + padding, button.right() - padding));
            let label = (Face::Body, t(UiText::SectionConnections));
            painter.write_row(label, label_row, Fit::CutEnd, theme.text);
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
        let RowColors { faint, fill } = painter.row(RowBackground {
            rect,
            mark: match is_selected {
                true => RowState::Selected,
                false => RowState::Plain,
            },
            hovered,
            surface: Surface::Raised,
        });
        let left = rect.left + painter.scaled(PAD);
        let right = rect.right() - painter.scaled(PAD);
        let right = Self::paint_aside(
            painter,
            row.aside,
            (left, right),
            (top, height),
            (faint, fill),
        );
        let title_padding = scale.size(PAD) as i32;
        let line = height / 2 - title_padding as usize;
        let title_rows = (top + title_padding, line);
        let link_rows = (top + (height / 2) as i32, line);
        let number = format!("!{}", row.number);
        if row.is_new {
            let gap = painter.scaled(INSET);
            let number_row = ((left, right), title_rows.0, title_rows.1);
            let number = (Face::Mono, &*number);
            let width = painter.write_row(number, number_row, Fit::CutEnd, faint);
            let title_left = left + width + gap;
            let title = (Face::Body, row.title, theme.text);
            Self::write_fitted(painter, title, (title_left, right), title_rows);
            let link = (Face::Caption, row.link, faint);

            return Self::write_fitted(painter, link, (left, right), link_rows);
        }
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
        let text_left = left + painter.scaled(NUMBER);
        let number_row = ((left, text_left), top, height);
        painter.write_row((Face::Small, &number), number_row, Fit::CutEnd, theme.dim);
        let title = (Face::Body, row.title, theme.text);
        Self::write_fitted(painter, title, (text_left, right), title_rows);
        let link = (Face::Caption, row.link, theme.dim);
        Self::write_fitted(painter, link, (text_left, right), link_rows);
    }

    /// Пишет текст между краями `left` и `right`, укорачивая с многоточием, посередине полосы с
    /// верхом `top` и высотой `height`.
    fn write_fitted(
        painter: &mut Painter,
        (face, text, color): (Face, &str, u32),
        (left, right): (f32, f32),
        (top, height): (i32, usize),
    ) {
        let row = ((left, right), top, height);
        painter.write_row((face, text), row, Fit::CutEnd, color);
    }

    /// Рисует у правого края строки то, что в ней стоит справа, и возвращает правый край её текста.
    /// Отказу достаётся не больше половины строки: остальное - названию.
    fn paint_aside(
        painter: &mut Painter,
        aside: RequestAside,
        (row_left, right): (f32, f32),
        (top, height): (i32, usize),
        (faint, row_fill): (u32, u32),
    ) -> f32 {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let gap = painter.scaled(INSET);
        let left = match aside {
            RequestAside::Nothing => return right,
            RequestAside::Loading(frame) => {
                let left = right - scale.icon(Size::S16);
                let colors = (blend(row_fill, theme.text, FILL_ACTIVE), theme.muted);
                spinner(painter.out, (left, top, height), frame, colors, scale);

                left
            }
            RequestAside::Refusal(icon, text) => {
                let max_width = ((right - row_left) / 2.0).max(0.0);
                let text_left = right - painter.width(Face::Caption, text).min(max_width);
                let left = text_left - gap - scale.icon(Size::S16);
                painter.icon(icon, Size::S16, (left, top, height), faint);
                let row = ((text_left, right), top, height);
                painter.write_row((Face::Caption, text), row, Fit::CutEnd, faint);

                left
            }
            RequestAside::Cached => {
                let label = t(UiText::FromCache);
                let icon = scale.icon(Size::S12);
                let width = painter.width(Face::Label, label) + icon + 3.0 * gap;
                let badge_height = scale.size(BADGE);
                let badge_top = top + (height - badge_height) as i32 / 2;
                let fill = blend(theme.raised, theme.text, FILL_ACTIVE);
                let radius = painter.scaled(4.0);
                let left = right - width;
                (painter.out).round((left, right), (badge_top, badge_height), radius, fill);
                let icon_place = (left + gap, top, height);
                painter.icon(Icon::Database, Size::S12, icon_place, theme.muted);
                let row = ((left + 2.0 * gap + icon, right - gap), top, height);
                painter.write_row((Face::Label, label), row, Fit::CutEnd, theme.muted);

                left
            }
        };

        left - painter.scaled(PAD)
    }
}
