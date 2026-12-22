//! Всплывающий список у точки: меню, места в файлах, дополнение. Место частей и строка под
//! указателем - по той же раскладке, по которой он нарисован.

pub(crate) mod view;

use super::{
    EMPTY_LIST_TEXT, GhostButton, Painter, ROW_BUTTON_ROOM, RowBackground, RowState, Surface,
    anchor_by, visible_rows,
};
use crate::{
    draw::{
        Face, FloatingShape, Fonts, Icon, PixelRect, Rect, UiStyle,
        parts::{
            list::LIST_FOOTER_HEIGHT,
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

/// Поля шапки и строки набранного, промежуток между заголовком и именем, до крестика строки.
const HEAD_PAD: f32 = 12.0;
const NAME_GAP: f32 = 6.0;
const FORGET_GAP: f32 = 4.0;

/// Место частей списка.
#[derive(Clone, Debug, PartialEq)]
pub struct PopupLayout {
    pub rect: Rect,
    /// Верх строк от верха списка, высота строки, сколько строк видно.
    list: i32,
    row: usize,
    shown: usize,
    /// Отступ строк от боков.
    inset: f32,
    /// Кнопки видов мест от угла списка.
    filters: Vec<Rect>,
}

impl PopupLayout {
    /// Список `view` в области `within`; `view.at` - от её угла.
    pub fn new((style, fonts): (&UiStyle, &Fonts), view: &PopupView, within: PixelRect) -> Self {
        let scale = style.scale;
        let ui = scale.ui;
        let width = |face, text: &str| fonts.width(face, text, scale);
        let shown = view.rows.len().clamp(1, POPUP_ROWS);
        let inset = INSET * ui;
        let (row, wide, above, below) = match view.kind {
            PopupKind::Menu { tall } => {
                let widest = |row: &PopupRow| {
                    let key = match row.key {
                        "" => 0.0,
                        key => KEY_GAP * ui + width(Face::Small, key),
                    };
                    let forget = if row.forget {
                        ROW_BUTTON_ROOM * ui
                    } else {
                        0.0
                    };
                    let text = width(Face::Body, row.text).max(width(Face::Caption, row.sub));

                    text + key + forget
                };
                let widest = view.rows.iter().map(widest).fold(0.0, f32::max);
                let wide = (widest + 2.0 * (PAD * ui + inset)).max(MENU_MIN * ui);

                (if tall { TALL } else { ROW }, wide, inset, inset)
            }
            PopupKind::Locations { wide, filters, .. } => {
                let wide = match wide || !filters.is_empty() {
                    true => USAGES_WIDTH,
                    false => LOCATIONS_WIDTH,
                };

                (
                    ROW,
                    wide * ui,
                    HEADER_HEIGHT * ui,
                    HEADER_HEIGHT * ui + inset,
                )
            }
            PopupKind::Completion { .. } => (
                ROW,
                COMPLETION_WIDTH * ui,
                inset,
                inset + LIST_FOOTER_HEIGHT * ui,
            ),
        };
        let (row, wide) = (scale.size(row), wide.min(within.width as f32));
        let height = (above + below) as usize + shown * row;
        let rect = anchor_by(style.line(), view.at, (wide, height), within, (0, 0.0));
        let count = match view.kind {
            PopupKind::Locations { filters, .. } => filters.len(),
            _ => 0,
        };
        let side = scale.size(FILTER);
        let filter = |at: usize| Rect {
            left: wide
                - inset
                - (count - at) as f32 * side as f32
                - (count - at - 1) as f32 * 2.0 * ui,
            top: (scale.size(HEADER_HEIGHT) as i32 - side as i32) / 2,
            width: side as f32,
            height: side,
        };

        PopupLayout {
            rect,
            list: above as i32,
            row,
            shown,
            inset,
            filters: (0..count).map(filter).collect(),
        }
    }

    /// Часть `part` места списка, стоящего в `rect`.
    fn part(&self, part: Rect) -> Rect {
        Rect {
            left: self.rect.left + part.left,
            top: self.rect.top + part.top,
            ..part
        }
    }

    /// Высота полосы строк и одной строки.
    pub fn rows(&self) -> (usize, usize) {
        (self.row, self.shown * self.row)
    }

    /// Строка `row` с верхом `y` от верха полосы строк: подложка.
    fn fill(&self, y: i32) -> Rect {
        Rect {
            left: self.rect.left + self.inset,
            top: self.rect.top + self.list + y,
            width: self.rect.width - 2.0 * self.inset,
            height: self.row,
        }
    }

    /// Крестик строки с подложкой `fill`.
    fn forget(&self, fill: Rect, painter: &Painter) -> Rect {
        painter.row_button_at(fill, fill.right() - painter.scaled(FORGET_GAP))
    }

    /// Место имени в шапке: левый край и ширина; полное оно в подсказке, если не влезло.
    fn head(&self, painter: &Painter, title: &str) -> (f32, f32) {
        let first = self.filters.first().map(|&first| self.part(first).left);
        let edge = first.unwrap_or(self.rect.right()) - painter.scaled(GAP);
        let x = self.rect.left + painter.scaled(HEAD_PAD);
        let title = painter
            .fonts
            .fit(Face::Caption, title, edge - x, painter.style.scale);

        (x + title.width() + painter.scaled(NAME_GAP), edge)
    }

    /// Что под точкой `at` и его место; `painter` - чем список нарисован.
    pub fn under(
        &self,
        painter: &Painter,
        view: &PopupView,
        at: (f64, f64),
    ) -> Option<(PopupSpot, Rect)> {
        let mut filters = self.filters.iter().map(|&filter| self.part(filter));
        if let Some((index, filter)) = filters.by_ref().enumerate().find(|(_, it)| it.contains(at))
        {
            return Some((PopupSpot::Filter(index), filter));
        }
        if let PopupKind::Locations { title, name, .. } = view.kind {
            let (from, edge) = self.head(painter, title);
            let left = self.rect.left + painter.scaled(HEAD_PAD);
            let head = Rect {
                left,
                top: self.rect.top,
                width: (edge - left).max(0.0),
                height: painter.style.scale.size(HEADER_HEIGHT),
            };
            if painter.width(Face::Mono, name) > edge - from && head.contains(at) {
                return Some((PopupSpot::Name, head));
            }
        }
        let (row, height) = self.rows();
        let strip = Rect {
            top: self.rect.top + self.list,
            height,
            ..self.rect
        };
        let mut rows = visible_rows(view.scrolled, row, height, view.rows.len());
        let line = |y: i32| Rect {
            top: strip.top + y,
            height: row,
            ..strip
        };
        let (index, y) = rows.find(|&(_, y)| strip.contains(at) && line(y).contains(at))?;
        let forget = self.forget(self.fill(y), painter);

        Some(match view.rows[index].forget && forget.contains(at) {
            true => (PopupSpot::Forget(index), forget),
            false => (PopupSpot::Row(index), line(y)),
        })
    }

    /// Рисует список; `hovered` - что под указателем.
    pub fn paint(&self, painter: &mut Painter, view: &PopupView, hovered: Option<PopupSpot>) {
        let (rect, scale) = (self.rect, painter.style.scale);
        painter.float(rect, FloatingShape::Popup);
        match view.kind {
            PopupKind::Locations { .. } => self.locations_header(painter, view, hovered),
            PopupKind::Completion { summary } => {
                let foot = scale.size(LIST_FOOTER_HEIGHT);
                let bottom = Rect {
                    top: rect.top + (rect.height - foot) as i32,
                    height: foot,
                    ..rect
                };
                let keys = [(KeyAction::CompletionInsert, t(UiText::DashInsert))];
                painter.list_foot(bottom, &keys, summary);
            }
            PopupKind::Menu { .. } => {}
        }
        let (row, height) = self.rows();
        let top = self.rect.top + self.list;
        let strip = PixelRect {
            left: 0,
            top: top.max(0) as usize,
            width: rect.right().ceil().max(0.0) as usize,
            height,
        };
        painter.part(strip, |painter| {
            if view.rows.is_empty() {
                let sides = (rect.left + self.inset, rect.right() - self.inset);
                painter.list_empty((sides, 0, row), EMPTY_LIST_TEXT);
            }
            for (index, y) in visible_rows(view.scrolled, row, height, view.rows.len()) {
                let fill = Rect {
                    top: y,
                    ..self.fill(y)
                };
                self.row(painter, view, (index, fill), hovered);
            }
        });
    }

    /// Шапка с видом мест и именем, строка набранного внизу.
    fn locations_header(
        &self,
        painter: &mut Painter,
        view: &PopupView,
        hovered: Option<PopupSpot>,
    ) {
        let PopupKind::Locations {
            title,
            name,
            typed,
            counter,
            filters,
            ..
        } = view.kind
        else {
            return;
        };
        let (theme, scale, rect) = (&painter.style.theme, painter.style.scale, self.rect);
        let head = scale.size(HEADER_HEIGHT);
        let (from, edge) = self.head(painter, title);
        let x = rect.left + painter.scaled(HEAD_PAD);
        let title = painter.fonts.fit(Face::Caption, title, edge - x, scale);
        let at = (x, scale.centered(Face::Caption, rect.top, head));
        painter.out.text(&title, at, theme.dim);
        // Имя без единой буквы скрыто.
        let shown = painter.fonts.fit(Face::Mono, name, edge - from, scale);
        if shown.text() == name || shown.text().chars().count() > 1 {
            let at = (from, scale.centered(Face::Mono, rect.top, head));
            painter.out.text(&shown, at, theme.muted);
        }
        for (index, (&(sign, _, on), &place)) in filters.iter().zip(&self.filters).enumerate() {
            let ghost = GhostButton {
                rect: self.part(place),
                radius: 4.0,
                surface: theme.raised,
                hovered: hovered == Some(PopupSpot::Filter(index)),
                is_on: on,
                disabled: false,
            };
            painter.icon_button((sign, theme.dim), ghost);
        }
        let bottom = rect.top + rect.height as i32 - head as i32;
        let hair = painter.raised_hair();
        let edges = (rect.left, rect.right());
        painter.out.fill(edges, bottom, scale.size(1.0), hair);
        let at = (x, scale.centered(Face::Mono, bottom, head));
        painter.write(Face::Mono, typed, at, theme.text);
        let right = rect.right() - painter.scaled(HEAD_PAD) - painter.width(Face::Caption, counter);
        let at = (right, scale.centered(Face::Caption, bottom, head));
        painter.write(Face::Caption, counter, at, theme.dim);
    }

    /// Строка `index` списка на подложке `fill`.
    fn row(
        &self,
        painter: &mut Painter,
        view: &PopupView,
        (index, fill): (usize, Rect),
        hovered: Option<PopupSpot>,
    ) {
        let (row, theme) = (&view.rows[index], &painter.style.theme);
        let selected = index == view.selected;
        let (over, cross) = (
            hovered == Some(PopupSpot::Row(index)),
            hovered == Some(PopupSpot::Forget(index)),
        );
        let ink = painter.row(RowBackground {
            rect: fill,
            mark: if selected {
                RowState::Selected
            } else {
                RowState::Plain
            },
            hovered: over,
            surface: Surface::Raised,
        });
        let (y, height) = (fill.top, fill.height);
        let mut right = fill.right();
        if row.forget {
            if selected || over || cross {
                painter.row_button(Icon::X, self.forget(fill, painter), (ink.fill, cross));
            }
            right -= painter.scaled(ROW_BUTTON_ROOM);
        }
        let x = self.sign(
            painter,
            row.icon,
            (fill.left + painter.scaled(PAD), y, height),
            ink,
        );
        let right = right - painter.scaled(PAD);
        match view.kind {
            PopupKind::Menu { tall } => {
                let (color, faint) = match row.disabled {
                    true => (theme.disabled, theme.disabled),
                    false => (theme.text, ink.faint),
                };
                menu_text(painter, row, (tall, color, faint), (x, right, y, height));
            }
            PopupKind::Locations { .. } => {
                location_text(painter, row, ink.faint, (x, right, y, height))
            }
            PopupKind::Completion { .. } => completion_text(painter, row, (x, right, y, height)),
        }
    }

    /// Значок в начале строки; возвращает левый край подписи.
    fn sign(
        &self,
        painter: &mut Painter,
        row_icon: RowIcon,
        at: (f32, i32, usize),
        ink: super::RowColors,
    ) -> f32 {
        let (x, y, height) = at;
        match row_icon {
            RowIcon::None => x,
            RowIcon::Icon(icon) => painter.row_icon(icon, at, ink.faint),
            RowIcon::Warning(icon) => painter.row_icon(icon, at, painter.style.theme.warning),
            RowIcon::File(name) => {
                let (icon, color) = painter.file_icon(name, ink.faint);

                painter.row_icon(icon, at, color)
            }
            RowIcon::Kind(letter, color) => {
                let scale = painter.style.scale;
                let (side, ring) = (scale.size(BADGE), scale.size(1.0));
                let (from, wide) = (x - painter.scaled(2.0), side as f32);
                let top = y + (height as i32 - side as i32) / 2;
                painter
                    .out
                    .round((from, from + wide), (top, side), painter.scaled(4.0), color);
                let inner = (from + ring as f32, from + (side - ring) as f32);
                let place = (top + ring as i32, side - 2 * ring);
                painter
                    .out
                    .round(inner, place, painter.scaled(3.0), ink.fill);
                let letter = letter.to_string();
                let left = from + (wide - painter.width(Face::Small, &letter)) / 2.0;
                let at = (left, scale.centered(Face::Small, top, side));
                painter.write(Face::Small, &letter, at, color);

                from + wide + painter.scaled(GAP)
            }
        }
    }
}

/// Пункт меню: подпись с клавишей справа, у высокого - вторая строка.
fn menu_text(
    painter: &mut Painter,
    row: &PopupRow,
    (tall, color, faint): (bool, u32, u32),
    (x, right, y, height): (f32, f32, i32, usize),
) {
    let scale = painter.style.scale;
    let key = painter.row_aside((Face::Small, row.key), (right, y, height), faint);
    let room = key
        - x
        - if row.key.is_empty() {
            0.0
        } else {
            painter.scaled(PAD)
        };
    let (top, sub) = match tall && !row.sub.is_empty() {
        true => {
            let both = scale.line(Face::Body) + scale.line(Face::Caption);
            let top = y + (height as i32 - both as i32) / 2;

            (top, Some(top + scale.line(Face::Body) as i32))
        }
        false => (scale.centered(Face::Body, y, height), None),
    };
    let text = painter.fonts.fit(Face::Body, row.text, room, scale);
    painter.out.text(&text, (x, top), color);
    painter.underline(Face::Body, (text.text(), row.marks.0), (x, top));
    if let Some(top) = sub {
        let sub = painter.fonts.fit_start(Face::Caption, row.sub, room, scale);
        painter.out.text(&sub, (x, top), faint);
    }
}

/// Место: текст или строка кода, справа путь - уступает тексту, но не меньше двух пятых строки.
fn location_text(
    painter: &mut Painter,
    row: &PopupRow,
    faint: u32,
    (x, end, y, height): (f32, f32, i32, usize),
) {
    let scale = painter.style.scale;
    let face = if row.code.is_some() {
        Face::Mono
    } else {
        Face::Body
    };
    let room = end - x - painter.scaled(GAP);
    let least = (room - painter.width(face, row.text)).max(room * 0.4);
    let sub = painter.fonts.fit_start(Face::Small, row.sub, least, scale);
    let text_room = (room - sub.width()).max(0.0);
    let at = (x, scale.centered(face, y, height));
    match row.code {
        Some((spans, found)) => _ = painter.code_in_row((row.text, spans, found), at, text_room),
        None => label(painter, face, row, (at, text_room)),
    }
    let at = (end - sub.width(), scale.centered(Face::Small, y, height));
    painter.out.text(&sub, at, faint);
    if sub.text() == row.sub {
        painter.underline(Face::Small, (row.sub, row.marks.1), at);
    }
}

/// Вариант дополнения и его пояснение справа.
fn completion_text(
    painter: &mut Painter,
    row: &PopupRow,
    (x, end, y, height): (f32, f32, i32, usize),
) {
    let scale = painter.style.scale;
    let width = painter.width(Face::Small, row.sub);
    let room = (end - x - painter.scaled(GAP) - width).max(0.0);
    label(
        painter,
        Face::Mono,
        row,
        ((x, scale.centered(Face::Mono, y, height)), room),
    );
    let color = painter.style.theme.syntax[HighlightKind::Type.index()];
    let at = (end - width, scale.centered(Face::Small, y, height));
    painter.write(Face::Small, row.sub, at, color);
}

/// Подпись строки не шире `room`, буквы набранного подчёркнуты.
fn label(painter: &mut Painter, face: Face, row: &PopupRow, (at, room): ((f32, i32), f32)) {
    let text = painter.fonts.fit(face, row.text, room, painter.style.scale);
    painter.out.text(&text, at, painter.style.theme.text);
    painter.underline(face, (text.text(), row.marks.0), at);
}

#[cfg(test)]
mod tests {
    use super::super::tests::SIZE;
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList};

    const PLAIN: PopupRow = PopupRow {
        text: "",
        sub: "",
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
            scrolled: 0.0,
            rows,
            selected: 1,
            kind,
        }
    }

    fn whole() -> PixelRect {
        PixelRect {
            left: 0,
            top: 0,
            width: SIZE.0,
            height: SIZE.1,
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
        let style = PopupKind::Locations {
            title: "Использования",
            name: &"имя".repeat(40),
            typed: "",
            counter: "",
            filters: &filters,
            wide: false,
        };
        let view = PopupView {
            scrolled: 2.5,
            at: (0.0, 0.0),
            ..view(&rows, style)
        };
        let place = PopupLayout::new(
            (&DEFAULT_STYLE, &fonts),
            &view,
            PixelRect {
                height: 600,
                ..whole()
            },
        );
        let under = |x: f64, y: f64| place.under(&painter, &view, (x, y)).map(|(spot, _)| spot);
        let right = f64::from(place.rect.right());
        assert_eq!(under(50.0, 10.0), Some(PopupSpot::Name));
        assert_eq!(under(right - 10.0, 10.0), Some(PopupSpot::Filter(1)));
        assert_eq!(under(right - 30.0, 10.0), Some(PopupSpot::Filter(0)));
        assert_eq!(under(right - 25.5, 10.0), None, "между кнопками");
        assert_eq!(under(1.0, 24.0), Some(PopupSpot::Row(2)));
        assert_eq!(under(50.0, 36.0), Some(PopupSpot::Row(3)));
        assert_eq!(under(right - 20.0, 50.0), Some(PopupSpot::Forget(3)));
        let bottom = 24.0 + (POPUP_ROWS * 24) as f64;
        assert_eq!(under(50.0, bottom - 1.0), Some(PopupSpot::Row(17)));
        assert_eq!(under(50.0, bottom), None, "строка набранного");
        assert_eq!(under(-1.0, 50.0), None);
    }
}
