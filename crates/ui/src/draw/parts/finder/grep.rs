//! Окошко поиска по проекту: запрос с переключателями и полем замены, список найденного, место
//! предпросмотра.

use std::borrow::Cow;

use super::{
    super::{
        FieldState, FilledButton, FilledButtonKind, FindSpot, LIST_FOOTER_HEIGHT, Painter,
        RowBackground, Surface, find::switch_rects, visible_rows,
    },
    FinderSpot, ListArea, draw_footer, mark,
};
use crate::{
    draw::{
        Face, FieldLayout, FloatingShape, Icon, PixelRect, Rect, Size,
        buttons::{FindButton, SearchToggle},
        fonts::face::line_height,
        geom::scaled,
        parts::{
            button::CHECK, field::FieldBorder, find::switches::switches_width, finder::LIST_PAD,
        },
    },
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

/// Окошко поиска по проекту; места - от угла области редактора.
pub struct GrepLayout {
    pub rect: Rect,
    query: FieldLayout,
    replace: Option<(FieldLayout, Rect)>,
    switches: [(SearchToggle, Rect); 3],
    body: Rect,
    pub list: ListArea,
    head: Rect,
    /// Область предпросмотра; пустая - места под него нет.
    pub preview: PixelRect,
    foot: Rect,
    wide: usize,
}

impl GrepLayout {
    /// Посреди области `within`; `replacing` - с полем замены.
    pub fn new(painter: &Painter, within: PixelRect, replacing: bool) -> Self {
        let scale = painter.style.scale;
        let margin = scale.size(GREP_MARGIN);
        let width = painter
            .scaled(GREP_WIDTH)
            .min(within.width.saturating_sub(2 * margin) as f32);
        let height = scale
            .size(GREP_HEIGHT)
            .min(within.height.saturating_sub(2 * margin));
        let rect = Rect {
            left: ((within.width as f32 - width) / 2.0).max(0.0),
            top: ((within.height as i32 - height as i32) / 2).max(0),
            width,
            height,
        };
        let (pad, gap) = (painter.scaled(12.0), painter.scaled(8.0));
        let top = rect.top + scale.size(HEADER_HEIGHT) as i32;
        let full = Rect {
            left: rect.left + pad,
            top,
            width: width - 2.0 * pad - switches_width(scale.ui) - gap,
            height: scale.size(FIELD),
        };
        let widest = Phrase::MatchesInFiles {
            matches: 99_999,
            more: true,
            files: 9_999,
        };
        let status = painter.width(Face::Small, &widest.to_string());
        let text = full.left + painter.scaled(32.0);
        let mut query = FieldLayout {
            rect: full,
            text: (
                text,
                (full.right() - status - painter.scaled(20.0) - text).max(0.0),
            ),
            face: Face::Plain,
            frame: Some(FieldBorder {
                radius: 6.0,
                surface_color: painter.style.theme.raised,
            }),
        };
        let replace = replacing.then(|| {
            let cut = (full.width + gap) / 2.0;
            query.rect.width -= cut;
            query.text.1 = (query.text.1 - cut).max(0.0);
            let label = (None, t(UiText::ReplaceAll), None);
            let width = painter.solid_width(full.height as f32, label);
            let button = Rect {
                left: full.right() - width,
                width,
                ..full
            };
            let left = query.rect.right() + gap;
            let room = button.left - gap - left;
            let field = FieldLayout {
                rect: Rect {
                    left,
                    width: room.max(0.0),
                    ..full
                },
                text: (
                    left + painter.scaled(10.0),
                    (room - painter.scaled(20.0)).max(0.0),
                ),
                ..query
            };

            (field, button)
        });
        let foot = scale.size(LIST_FOOTER_HEIGHT);
        let body = Rect {
            left: rect.left,
            top: top + scale.size(FIELD_BAND) as i32,
            width: painter.scaled(LIST_WIDTH).min(width * 0.4).max(0.0),
            height: grep_body(scale.ui, within.height),
        };
        let tall = scale.size(PREVIEW_HEADER_HEIGHT).min(body.height);
        let head = Rect {
            left: rect.left + body.width,
            width: rect.right() - (rect.left + body.width),
            height: tall,
            ..body
        };
        let peek = PixelRect {
            left: head.left as usize,
            top: (body.top + tall as i32).max(0) as usize,
            width: head.width.max(0.0) as usize,
            height: body.height - tall,
        };
        let shows = peek.height >= line_height(scale.ui) && head.width >= 1.0;
        let row = scale.size(ROW);

        GrepLayout {
            rect,
            query,
            replace,
            switches: switch_rects(painter, (full.right() + gap, full.top, full.height)),
            body,
            list: ListArea {
                top: body.top + scale.size(LIST_PAD) as i32,
                row,
                height: grep_rows(scale.ui, within.height) * row,
            },
            head,
            preview: if shows { peek } else { PixelRect::default() },
            foot: Rect {
                top: rect.top + height.saturating_sub(foot) as i32,
                height: foot,
                ..rect
            },
            wide: within.width,
        }
    }

    /// Поле запроса или замены (`replace`).
    pub fn field(&self, replace: bool) -> Option<FieldLayout> {
        match replace {
            false => Some(self.query),
            true => self.replace.map(|(field, _)| field),
        }
    }

    /// Левый край строк и правый.
    fn sides(&self, painter: &Painter) -> (f32, f32) {
        let pad = painter.style.scale.size(LIST_PAD) as f32;

        (self.body.left + pad, self.body.right() - pad)
    }

    /// Место подсказки о близком имени.
    fn hint(&self, painter: &Painter) -> Rect {
        let sides = self.sides(painter);

        Rect {
            left: sides.0,
            top: self.list.top,
            width: sides.1 - sides.0,
            height: painter.style.scale.size(32.0),
        }
    }

    fn check(&self, painter: &Painter, top: i32) -> Rect {
        Rect {
            left: self.sides(painter).0 + painter.scaled(4.0),
            top,
            width: painter.style.scale.size(CHECK) as f32 + painter.scaled(4.0),
            height: self.list.row,
        }
    }

    /// Часть под точкой и отключена ли она; `file` - у строки есть флажок.
    pub fn under(
        &self,
        painter: &Painter,
        (x, y): (f64, f64),
        view: &GrepView,
    ) -> Option<(FinderSpot, Rect, bool)> {
        let at = (x, y);
        let off = view.bad || view.count == 0;
        let find = |spot, rect, off| (FinderSpot::Find(spot), rect, off);
        let replace = self.replace.iter().flat_map(|(field, button)| {
            [
                find(FindSpot::Field(1), field.rect, false),
                find(FindSpot::Button(FindButton::ReplaceAll), *button, off),
            ]
        });
        let mut parts = [find(FindSpot::Field(0), self.query.rect, false)]
            .into_iter()
            .chain(replace)
            .chain(
                (self.switches.iter())
                    .map(|&(switch, rect)| find(FindSpot::Switch(switch), rect, false)),
            );
        if let Some(part) = parts.find(|(_, rect, _)| rect.contains(at)) {
            return Some(part);
        }
        if view.count == 0 {
            let hint = self.hint(painter);
            let there = view.guess.is_some() && hint.contains(at);

            return there.then_some((FinderSpot::Line(0), hint, false));
        }
        if !(self.body.left..self.body.right()).contains(&(x as f32)) {
            return None;
        }
        let index = self.list.under(y, view.top, view.count)?;
        let mut rows = visible_rows(view.top, self.list.row, self.list.height, view.count);
        let top = rows.find(|(at, _)| *at == index)?.1 + self.list.top;
        let check = self.check(painter, top);
        let checks = matches!(
            (view.row_at)(index),
            GrepRow::File {
                checked: Some(_),
                ..
            }
        );
        if checks && check.contains(at) {
            return Some((FinderSpot::Check(index), check, false));
        }
        let row = Rect {
            top,
            height: self.list.row,
            ..self.body
        };

        Some((FinderSpot::Line(index), row, false))
    }

    pub fn paint(&self, painter: &mut Painter, view: &GrepView, hovered: Option<FinderSpot>) {
        let theme = &painter.style.theme;
        let rect = self.rect;
        painter.float(rect, FloatingShape::Dialog);
        self.top(painter, view, hovered);
        let ring = painter.style.scale.size(1.0);
        let (wide, hair) = (ring as f32, painter.raised_hair());
        let (body, head) = (self.body, self.head);
        painter
            .out
            .fill((rect.left, rect.right()), body.top, ring, hair);
        let edge = (head.left, head.left + wide);
        painter.out.fill(edge, body.top, body.height, hair);
        let inner = (head.left + wide, head.right());
        painter
            .out
            .fill(inner, head.top + ring as i32, head.height, theme.inset);
        let bottom = head.top + head.height as i32 - ring as i32;
        painter.out.fill(inner, bottom, ring, hair);
        if let Some(place) = view.place {
            self.draw_preview_header(painter, place);
        }
        if view.count == 0 {
            self.empty(painter, view, hovered);
        }
        let ListArea { row, height, .. } = self.list;
        self.list.part(painter, self.wide, |painter| {
            for (index, y) in visible_rows(view.top, row, height, view.count) {
                self.line(painter, (index, y), view, hovered);
            }
        });
        draw_footer(painter, self.foot, view.more);
    }

    /// Название с клавишей, поле запроса со сводкой, переключатели, поле и кнопка замены.
    fn top(&self, painter: &mut Painter, view: &GrepView, hovered: Option<FinderSpot>) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let (rect, head) = (self.rect, scale.size(HEADER_HEIGHT));
        let (title, act) = match view.replace {
            Some(_) => (UiText::ProjectReplace, KeyAction::ReplaceProject),
            None => (UiText::ProjectSearch, KeyAction::FindProject),
        };
        let x = rect.left + painter.scaled(16.0);
        let at = (x, scale.centered(Face::Title, rect.top, head));
        let wrote = painter.write(Face::Title, t(title), at, theme.text);
        painter.kbd(act, (x + wrote + painter.scaled(8.0), rect.top, head), None);
        let hovered_spot = match hovered {
            Some(FinderSpot::Find(spot)) => Some(spot),
            _ => None,
        };
        let style = |id| FieldState {
            focus: view.focus && view.on_replace == (id == 1),
            hovered: hovered_spot == Some(FindSpot::Field(id)),
            is_error: false,
        };
        painter.field(self.query, view.input, style(0));
        let field = self.query.rect;
        let at = (field.left + painter.scaled(8.0), field.top, field.height);
        painter.icon(Icon::Search, Size::S16, at, theme.dim);
        let at = (
            field.right() - painter.scaled(10.0) - painter.width(Face::Small, view.status),
            scale.centered(Face::Small, field.top, field.height),
        );
        let color = if view.bad { theme.error } else { theme.dim };
        painter.write(Face::Small, view.status, at, color);
        painter.switches(&self.switches, view.switches, hovered_spot);
        if let Some((input, (field, button))) = view.replace.zip(self.replace) {
            painter.field(field, input, style(1));
            let disabled = view.bad || view.count == 0;
            painter.solid(FilledButton {
                rect: button,
                kind: FilledButtonKind::Secondary,
                surface: theme.raised,
                hovered: hovered_spot == Some(FindSpot::Button(FindButton::ReplaceAll))
                    && !disabled,
                disabled,
                focus: false,
                icon: None,
                label: t(UiText::ReplaceAll),
                key: None,
            });
        }
    }

    /// Шапка предпросмотра: каталог, имя и номер строки.
    fn draw_preview_header(&self, painter: &mut Painter, (dir, name, line): (&str, &str, usize)) {
        let (theme, scale, head) = (&painter.style.theme, painter.style.scale, self.head);
        let top = |face| scale.centered(face, head.top, head.height);
        let mut x = head.left + painter.scaled(12.0);
        x += painter.write(Face::Mono, dir, (x, top(Face::Mono)), theme.dim);
        x +=
            painter.write(Face::Mono, name, (x, top(Face::Mono)), theme.text) + painter.scaled(4.0);
        painter.write(
            Face::Small,
            &format!(":{line}"),
            (x, top(Face::Small)),
            theme.dim,
        );
        let note = t(UiText::EditsSaveToFile);
        let x = head.right() - painter.scaled(12.0) - painter.width(Face::Caption, note);
        painter.write(Face::Caption, note, (x, top(Face::Caption)), theme.dim);
    }

    /// Пустой список: надпись, а при близком имени - подсказка искать его.
    fn empty(&self, painter: &mut Painter, view: &GrepView, hovered: Option<FinderSpot>) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let Some(guess) = view.guess else {
            let place = (self.sides(painter), self.list.top, scale.size(ROW));
            return painter.list_empty(place, view.empty);
        };
        let rect = self.hint(painter);
        let (edges, top, height) = ((rect.left, rect.right()), rect.top, rect.height);
        let fill = match hovered == Some(FinderSpot::Line(0)) {
            true => painter.raised_active(),
            false => painter.raised_hover(),
        };
        let radius = painter.scaled(6.0);
        painter.out.round(edges, (top, height), radius, fill);
        let x = rect.left + painter.scaled(12.0);
        painter.icon(Icon::Info, Size::S16, (x, top, height), theme.dim);
        let caption = scale.centered(Face::Caption, top, height);
        let said = t(UiText::NothingFoundLooksLike);
        let x = x + painter.scaled(24.0);
        let x = x + painter.write(Face::Caption, said, (x, caption), theme.muted);
        let mono = scale.centered(Face::Mono, top, height);
        painter.write(Face::Mono, guess, (x, mono), theme.text);
        let action = t(UiText::SearchForIt);
        let width = painter.width(Face::Caption, action)
            + painter.kbd_width(KeyAction::ListAccept)
            + painter.scaled(6.0);
        let at = rect.right() - painter.scaled(12.0) - width;
        let wrote = painter.kbd(KeyAction::ListAccept, (at, top, height), None);
        let at = (at + wrote + painter.scaled(6.0), caption);
        painter.write(Face::Caption, action, at, theme.text);
    }

    /// Строка списка `index` с верхом `y` от верха полосы.
    fn line(
        &self,
        painter: &mut Painter,
        (index, y): (usize, i32),
        view: &GrepView,
        hovered: Option<FinderSpot>,
    ) {
        let scale = painter.style.scale;
        let (row, sides) = (self.list.row, self.sides(painter));
        let on_check = hovered == Some(FinderSpot::Check(index));
        let style = painter.row(RowBackground {
            rect: Rect {
                left: sides.0,
                top: y,
                width: sides.1 - sides.0,
                height: row,
            },
            mark: mark(index == view.selected),
            hovered: hovered == Some(FinderSpot::Line(index)),
            surface: Surface::Raised,
        });
        let faint = style.faint;
        let edge = sides.1 - painter.scaled(8.0);
        let small = scale.centered(Face::Small, y, row);
        match (view.row_at)(index) {
            GrepRow::File {
                name,
                dir,
                count,
                checked,
                ..
            } => {
                let mut x = sides.0 + painter.scaled(4.0);
                if let Some(on) = checked {
                    let side = scale.size(CHECK);
                    let top = y + (row as i32 - side as i32) / 2;
                    painter.check_box((x, top), (on, on_check), style.fill);
                    x += side as f32 + painter.scaled(6.0);
                }
                let (icon, color) = painter.file_icon(name, faint);
                let x = painter.row_icon(icon, (x, y, row), color);
                let count = count.to_string();
                let count_at = painter.row_aside((Face::Small, &count), (edge, y, row), faint);
                let room = count_at - painter.scaled(8.0);
                let name = painter.fonts.fit(Face::Strong, name, room - x, scale);
                let at = (x, scale.centered(Face::Strong, y, row));
                painter.out.text(&name, at, painter.style.theme.text);
                let from = x + name.width() + painter.scaled(8.0);
                let dir = painter
                    .fonts
                    .fit_start(Face::Small, dir, room - from, scale);
                painter.out.text(&dir, (from, small), faint);
            }
            GrepRow::Hit {
                line,
                text,
                colors,
                found,
            } => {
                let number = (line + 1).to_string();
                let column = sides.0 + painter.scaled(4.0) + painter.scaled(NUMBER);
                let left = column - painter.scaled(12.0) - painter.width(Face::Small, &number);
                painter.write(Face::Small, &number, (left, small), faint);
                let at = (column, scale.centered(Face::Mono, y, row));
                painter.code_in_row((&text, &colors, found), at, edge - column);
            }
        }
    }
}

/// Окно поиска по проекту при масштабе 1: наибольшие ширина и высота, поле от краёв области,
/// шапка, поле запроса и полоса вокруг него, ширина списка, строка списка, шапка
/// предпросмотра, колонка номеров строк.
pub(crate) const GREP_WIDTH: f32 = 1160.0;
pub(crate) const GREP_HEIGHT: f32 = 740.0;
pub(crate) const GREP_MARGIN: f32 = 12.0;
pub(crate) const HEADER_HEIGHT: f32 = 36.0;
pub(crate) const FIELD: f32 = 32.0;
pub(crate) const FIELD_BAND: f32 = 44.0;
pub(crate) const LIST_WIDTH: f32 = 464.0;
pub(crate) const ROW: f32 = 24.0;
pub(crate) const PREVIEW_HEADER_HEIGHT: f32 = 32.0;
pub(crate) const NUMBER: f32 = 36.0;

/// Строка списка поиска по проекту.
pub enum GrepRow<'a> {
    /// Файл: путь (по нему цвет имени), имя, каталог, сколько в нём найдено и, при замене,
    /// отмечен ли он к замене.
    File {
        path: &'a std::path::Path,
        name: &'a str,
        dir: &'a str,
        count: usize,
        checked: Option<bool>,
    },
    /// Найденная строка: номер, текст (при замене - с заменой на месте найденного), цвета
    /// подсветки (байты) и найденное или замена (символы).
    Hit {
        line: usize,
        text: Cow<'a, str>,
        colors: Cow<'a, [crate::syntax::Span]>,
        found: (usize, usize),
    },
}

/// Окно поиска по проекту для отрисовки.
pub struct GrepView<'a, 'r> {
    pub input: crate::draw::InputView<'a>,
    /// Поле замены, если окно открыто заменой; фокус у него - `on_replace`.
    pub replace: Option<crate::draw::InputView<'a>>,
    pub on_replace: bool,
    /// Включены ли учёт регистра, целое слово и регулярное выражение.
    pub switches: [bool; 3],
    /// Ошибка в выражении - красным вместо сводки.
    pub bad: bool,
    /// Фокус у поля запроса, а не у предпросмотра.
    pub focus: bool,
    pub count: usize,
    pub row_at: &'a dyn Fn(usize) -> GrepRow<'r>,
    pub top: f64,
    pub selected: usize,
    /// Сводка справа в поле запроса ("13 совпадений · 7 файлов", "поиск…").
    pub status: &'a str,
    /// Надпись на месте пустого списка и близкое имя, которое можно искать вместо набранного.
    pub empty: &'a str,
    pub guess: Option<&'a str>,
    /// Подвал справа: найдено больше показанного.
    pub more: &'a str,
    /// Файл предпросмотра: каталог, имя и номер строки.
    pub place: Option<(&'a str, &'a str, usize)>,
}

/// Строк списка окошка поиска по проекту в области текста высотой `height`.
pub fn grep_rows(scale: f32, height: usize) -> usize {
    let pad = scaled(LIST_PAD, scale);

    (grep_body(scale, height).saturating_sub(2 * pad) / scaled(ROW, scale)).max(1)
}

/// Высота тела окошка поиска по проекту (список и предпросмотр) в области высотой `height`.
pub(crate) fn grep_body(scale: f32, height: usize) -> usize {
    let margin = scaled(GREP_MARGIN, scale);
    let height = scaled(GREP_HEIGHT, scale).min(height.saturating_sub(2 * margin));
    let taken = scaled(HEADER_HEIGHT, scale)
        + scaled(FIELD_BAND, scale)
        + scaled(LIST_FOOTER_HEIGHT, scale);

    height.saturating_sub(taken)
}
