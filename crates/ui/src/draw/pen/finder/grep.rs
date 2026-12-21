//! Окошко поиска по проекту: запрос с переключателями и полем замены, список найденного, место
//! предпросмотра.

use std::borrow::Cow;

use super::{
    super::{
        FOOT, FieldState, FilledButton, FilledButtonKind, FindSpot, Pen, RowBackground, Surface,
        find::switch_places, visible_rows,
    },
    FinderSpot, ListArea, draw_footer, mark,
};
use crate::{
    draw::{
        Area, Elevation, Face, FieldLayout, Icon, Rect, Size,
        fonts::face::line_height,
        geom::scaled,
        hits::{FindButton, SearchToggle},
        pen::{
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
    pub preview: Area,
    foot: Rect,
    wide: usize,
}

impl GrepLayout {
    /// Посреди области `area`; `replacing` - с полем замены.
    pub fn new(pen: &Pen, area: Area, replacing: bool) -> Self {
        let scale = pen.look.scale;
        let margin = scale.size(GREP_MARGIN);
        let width = pen
            .scaled(GREP_WIDTH)
            .min(area.width.saturating_sub(2 * margin) as f32);
        let height = scale
            .size(GREP_HEIGHT)
            .min(area.height.saturating_sub(2 * margin));
        let rect = Rect {
            left: ((area.width as f32 - width) / 2.0).max(0.0),
            top: ((area.height as i32 - height as i32) / 2).max(0),
            width,
            height,
        };
        let (pad, gap) = (pen.scaled(12.0), pen.scaled(8.0));
        let top = rect.top + scale.size(HEAD) as i32;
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
        let status = pen.width(Face::Small, &widest.to_string());
        let text = full.left + pen.scaled(32.0);
        let mut query = FieldLayout {
            rect: full,
            text: (
                text,
                (full.right() - status - pen.scaled(20.0) - text).max(0.0),
            ),
            face: Face::Plain,
            frame: Some(FieldBorder {
                radius: 6.0,
                surface_color: pen.look.theme.raised,
            }),
        };
        let replace = replacing.then(|| {
            let cut = (full.width + gap) / 2.0;
            query.rect.width -= cut;
            query.text.1 = (query.text.1 - cut).max(0.0);
            let label = (None, t(UiText::ReplaceAll), None);
            let width = pen.solid_width(full.height as f32, label);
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
                text: (left + pen.scaled(10.0), (room - pen.scaled(20.0)).max(0.0)),
                ..query
            };

            (field, button)
        });
        let foot = scale.size(FOOT);
        let body = Rect {
            left: rect.left,
            top: top + scale.size(FIELD_BAND) as i32,
            width: pen.scaled(LIST_WIDTH).min(width * 0.4).max(0.0),
            height: grep_body(scale.ui, area.height),
        };
        let tall = scale.size(PREVIEW_HEADER_HEIGHT).min(body.height);
        let head = Rect {
            left: rect.left + body.width,
            width: rect.right() - (rect.left + body.width),
            height: tall,
            ..body
        };
        let peek = Area {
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
            switches: switch_places(pen, (full.right() + gap, full.top, full.height)),
            body,
            list: ListArea {
                top: body.top + scale.size(LIST_PAD) as i32,
                row,
                height: grep_rows(scale.ui, area.height) * row,
            },
            head,
            preview: if shows { peek } else { Area::default() },
            foot: Rect {
                top: rect.top + height.saturating_sub(foot) as i32,
                height: foot,
                ..rect
            },
            wide: area.width,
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
    fn sides(&self, pen: &Pen) -> (f32, f32) {
        let pad = pen.look.scale.size(LIST_PAD) as f32;

        (self.body.left + pad, self.body.right() - pad)
    }

    /// Место подсказки о близком имени.
    fn hint(&self, pen: &Pen) -> Rect {
        let sides = self.sides(pen);

        Rect {
            left: sides.0,
            top: self.list.top,
            width: sides.1 - sides.0,
            height: pen.look.scale.size(32.0),
        }
    }

    fn check(&self, pen: &Pen, top: i32) -> Rect {
        Rect {
            left: self.sides(pen).0 + pen.scaled(4.0),
            top,
            width: pen.look.scale.size(CHECK) as f32 + pen.scaled(4.0),
            height: self.list.row,
        }
    }

    /// Часть под точкой и отключена ли она; `file` - у строки есть флажок.
    pub fn under(
        &self,
        pen: &Pen,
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
            let hint = self.hint(pen);
            let there = view.guess.is_some() && hint.contains(at);

            return there.then_some((FinderSpot::Line(0), hint, false));
        }
        if !(self.body.left..self.body.right()).contains(&(x as f32)) {
            return None;
        }
        let index = self.list.under(y, view.top, view.count)?;
        let mut rows = visible_rows(view.top, self.list.row, self.list.height, view.count);
        let top = rows.find(|(at, _)| *at == index)?.1 + self.list.top;
        let check = self.check(pen, top);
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

    pub fn paint(&self, pen: &mut Pen, view: &GrepView, lit: Option<FinderSpot>) {
        let theme = &pen.look.theme;
        let rect = self.rect;
        pen.float(rect, Elevation::High);
        self.top(pen, view, lit);
        let ring = pen.look.scale.size(1.0);
        let (wide, hair) = (ring as f32, pen.raised_hair());
        let (body, head) = (self.body, self.head);
        pen.out
            .fill((rect.left, rect.right()), body.top, ring, hair);
        let edge = (head.left, head.left + wide);
        pen.out.fill(edge, body.top, body.height, hair);
        let inner = (head.left + wide, head.right());
        pen.out
            .fill(inner, head.top + ring as i32, head.height, theme.inset);
        let bottom = head.top + head.height as i32 - ring as i32;
        pen.out.fill(inner, bottom, ring, hair);
        if let Some(place) = view.place {
            self.draw_preview_header(pen, place);
        }
        if view.count == 0 {
            self.empty(pen, view, lit);
        }
        let ListArea { row, height, .. } = self.list;
        self.list.part(pen, self.wide, |pen| {
            for (index, y) in visible_rows(view.top, row, height, view.count) {
                self.line(pen, (index, y), view, lit);
            }
        });
        draw_footer(pen, self.foot, view.more);
    }

    /// Название с клавишей, поле запроса со сводкой, переключатели, поле и кнопка замены.
    fn top(&self, pen: &mut Pen, view: &GrepView, lit: Option<FinderSpot>) {
        let (theme, scale) = (&pen.look.theme, pen.look.scale);
        let (rect, head) = (self.rect, scale.size(HEAD));
        let (title, act) = match view.replace {
            Some(_) => (UiText::ProjectReplace, KeyAction::ReplaceProject),
            None => (UiText::ProjectSearch, KeyAction::FindProject),
        };
        let x = rect.left + pen.scaled(16.0);
        let at = (x, scale.centered(Face::Title, rect.top, head));
        let wrote = pen.write(Face::Title, t(title), at, theme.text);
        pen.kbd(act, (x + wrote + pen.scaled(8.0), rect.top, head), None);
        let lit = match lit {
            Some(FinderSpot::Find(spot)) => Some(spot),
            _ => None,
        };
        let look = |id| FieldState {
            focus: view.focus && view.on_replace == (id == 1),
            lit: lit == Some(FindSpot::Field(id)),
            error: false,
        };
        pen.field(self.query, view.input, look(0));
        let field = self.query.rect;
        let at = (field.left + pen.scaled(8.0), field.top, field.height);
        pen.icon(Icon::Search, Size::S16, at, theme.dim);
        let at = (
            field.right() - pen.scaled(10.0) - pen.width(Face::Small, view.status),
            scale.centered(Face::Small, field.top, field.height),
        );
        let color = if view.bad { theme.error } else { theme.dim };
        pen.write(Face::Small, view.status, at, color);
        pen.switches(&self.switches, view.switches, lit);
        if let Some((input, (field, button))) = view.replace.zip(self.replace) {
            pen.field(field, input, look(1));
            let disabled = view.bad || view.count == 0;
            pen.solid(FilledButton {
                rect: button,
                kind: FilledButtonKind::Secondary,
                surface: theme.raised,
                lit: lit == Some(FindSpot::Button(FindButton::ReplaceAll)) && !disabled,
                disabled,
                focus: false,
                sign: None,
                label: t(UiText::ReplaceAll),
                key: None,
            });
        }
    }

    /// Шапка предпросмотра: каталог, имя и номер строки.
    fn draw_preview_header(&self, pen: &mut Pen, (dir, name, line): (&str, &str, usize)) {
        let (theme, scale, head) = (&pen.look.theme, pen.look.scale, self.head);
        let top = |face| scale.centered(face, head.top, head.height);
        let mut x = head.left + pen.scaled(12.0);
        x += pen.write(Face::Mono, dir, (x, top(Face::Mono)), theme.dim);
        x += pen.write(Face::Mono, name, (x, top(Face::Mono)), theme.text) + pen.scaled(4.0);
        pen.write(
            Face::Small,
            &format!(":{line}"),
            (x, top(Face::Small)),
            theme.dim,
        );
        let note = t(UiText::EditsSaveToFile);
        let x = head.right() - pen.scaled(12.0) - pen.width(Face::Caption, note);
        pen.write(Face::Caption, note, (x, top(Face::Caption)), theme.dim);
    }

    /// Пустой список: надпись, а при близком имени - подсказка искать его.
    fn empty(&self, pen: &mut Pen, view: &GrepView, lit: Option<FinderSpot>) {
        let (theme, scale) = (&pen.look.theme, pen.look.scale);
        let Some(guess) = view.guess else {
            let place = (self.sides(pen), self.list.top, scale.size(ROW));
            return pen.list_empty(place, view.empty);
        };
        let rect = self.hint(pen);
        let (edges, top, height) = ((rect.left, rect.right()), rect.top, rect.height);
        let fill = match lit == Some(FinderSpot::Line(0)) {
            true => pen.raised_active(),
            false => pen.raised_hover(),
        };
        let radius = pen.scaled(6.0);
        pen.out.round(edges, (top, height), radius, fill);
        let x = rect.left + pen.scaled(12.0);
        pen.icon(Icon::Info, Size::S16, (x, top, height), theme.dim);
        let caption = scale.centered(Face::Caption, top, height);
        let said = t(UiText::NothingFoundLooksLike);
        let x = x + pen.scaled(24.0);
        let x = x + pen.write(Face::Caption, said, (x, caption), theme.muted);
        let mono = scale.centered(Face::Mono, top, height);
        pen.write(Face::Mono, guess, (x, mono), theme.text);
        let action = t(UiText::SearchForIt);
        let width = pen.width(Face::Caption, action)
            + pen.kbd_width(KeyAction::ListAccept)
            + pen.scaled(6.0);
        let at = rect.right() - pen.scaled(12.0) - width;
        let wrote = pen.kbd(KeyAction::ListAccept, (at, top, height), None);
        let at = (at + wrote + pen.scaled(6.0), caption);
        pen.write(Face::Caption, action, at, theme.text);
    }

    /// Строка списка `index` с верхом `y` от верха полосы.
    fn line(
        &self,
        pen: &mut Pen,
        (index, y): (usize, i32),
        view: &GrepView,
        lit: Option<FinderSpot>,
    ) {
        let scale = pen.look.scale;
        let (row, sides) = (self.list.row, self.sides(pen));
        let on_check = lit == Some(FinderSpot::Check(index));
        let look = pen.row(RowBackground {
            rect: Rect {
                left: sides.0,
                top: y,
                width: sides.1 - sides.0,
                height: row,
            },
            mark: mark(index == view.picked),
            lit: lit == Some(FinderSpot::Line(index)),
            under: Surface::Raised,
        });
        let faint = look.faint;
        let edge = sides.1 - pen.scaled(8.0);
        let small = scale.centered(Face::Small, y, row);
        match (view.row_at)(index) {
            GrepRow::File {
                name,
                dir,
                count,
                checked,
                ..
            } => {
                let mut x = sides.0 + pen.scaled(4.0);
                if let Some(on) = checked {
                    let side = scale.size(CHECK);
                    let top = y + (row as i32 - side as i32) / 2;
                    pen.check_box((x, top), (on, on_check), look.fill);
                    x += side as f32 + pen.scaled(6.0);
                }
                let (sign, color) = pen.file_icon(name, faint);
                let x = pen.row_icon(sign, (x, y, row), color);
                let count = count.to_string();
                let count_at = pen.row_aside((Face::Small, &count), (edge, y, row), faint);
                let room = count_at - pen.scaled(8.0);
                let name = pen.fonts.fit(Face::Strong, name, room - x, scale);
                let at = (x, scale.centered(Face::Strong, y, row));
                pen.out.text(&name, at, pen.look.theme.text);
                let from = x + name.width() + pen.scaled(8.0);
                let dir = pen.fonts.fit_start(Face::Small, dir, room - from, scale);
                pen.out.text(&dir, (from, small), faint);
            }
            GrepRow::Hit {
                line,
                text,
                colors,
                found,
            } => {
                let number = (line + 1).to_string();
                let column = sides.0 + pen.scaled(4.0) + pen.scaled(NUMBER);
                let left = column - pen.scaled(12.0) - pen.width(Face::Small, &number);
                pen.write(Face::Small, &number, (left, small), faint);
                let at = (column, scale.centered(Face::Mono, y, row));
                pen.code_in_row((&text, &colors, found), at, edge - column);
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
pub(crate) const HEAD: f32 = 36.0;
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
    /// Поле замены, если окно открыто заменой; клавиши у него - `on_replace`.
    pub replace: Option<crate::draw::InputView<'a>>,
    pub on_replace: bool,
    /// Включены ли учёт регистра, целое слово и регулярное выражение.
    pub switches: [bool; 3],
    /// Ошибка в выражении - красным вместо сводки.
    pub bad: bool,
    /// Клавиши у поля запроса, а не у предпросмотра.
    pub focus: bool,
    pub count: usize,
    pub row_at: &'a dyn Fn(usize) -> GrepRow<'r>,
    pub top: f64,
    pub picked: usize,
    /// Сводка справа в поле запроса ("13 совпадений · 7 файлов", "ищу…").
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
    let taken = scaled(HEAD, scale) + scaled(FIELD_BAND, scale) + scaled(FOOT, scale);

    height.saturating_sub(taken)
}
