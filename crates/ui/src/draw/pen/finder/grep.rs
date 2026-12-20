//! Окошко поиска по проекту: запрос с переключателями и полем замены, список найденного, место
//! предпросмотра.

use super::{
    super::{
        FOOT, FieldLook, Fill, FindSpot, Pen, Row, Solid, Surface, find::switch_places,
        visible_rows,
    },
    FinderSpot, Strip, foot, mark,
};
use crate::{
    draw::base::{
        FindButton, GrepRow, GrepView, Rect, SearchToggle, grep_rows,
        kit::{CHECK, Frame},
        line_height,
        search::{
            finder::{
                LIST_PAD,
                grep::{
                    FIELD, FIELD_BAND, GREP_HEIGHT, GREP_MARGIN, GREP_WIDTH, HEAD, LIST_WIDTH,
                    NUMBER, PEEK_HEAD, ROW, grep_body,
                },
            },
            switches::switches_width,
        },
    },
    draw::{Area, Elevation, Face, FieldSpot, Icon, Size},
    keys::Act,
    text::{Phrase, Text, t},
};

/// Окошко поиска по проекту; места - от угла области редактора.
pub struct GrepPlace {
    pub rect: Rect,
    query: FieldSpot,
    replace: Option<(FieldSpot, Rect)>,
    switches: [(SearchToggle, Rect); 3],
    body: Rect,
    pub list: Strip,
    head: Rect,
    /// Область предпросмотра; пустая - места под него нет.
    pub peek: Area,
    foot: Rect,
    wide: usize,
}

impl GrepPlace {
    /// Посреди области `area`; `replacing` - с полем замены.
    pub fn new(pen: &Pen, area: Area, replacing: bool) -> Self {
        let scale = pen.look.scale;
        let margin = scale.size(GREP_MARGIN);
        let width = pen
            .ui(GREP_WIDTH)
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
        let (pad, gap) = (pen.ui(12.0), pen.ui(8.0));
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
        let text = full.left + pen.ui(32.0);
        let mut query = FieldSpot {
            rect: full,
            text: (text, (full.right() - status - pen.ui(20.0) - text).max(0.0)),
            face: Face::Plain,
            frame: Some(Frame {
                radius: 6.0,
                under: pen.look.theme.raised,
            }),
        };
        let replace = replacing.then(|| {
            let cut = (full.width + gap) / 2.0;
            query.rect.width -= cut;
            query.text.1 = (query.text.1 - cut).max(0.0);
            let label = (None, t(Text::ReplaceAll), None);
            let width = pen.solid_width(full.height as f32, label);
            let button = Rect {
                left: full.right() - width,
                width,
                ..full
            };
            let left = query.rect.right() + gap;
            let room = button.left - gap - left;
            let field = FieldSpot {
                rect: Rect {
                    left,
                    width: room.max(0.0),
                    ..full
                },
                text: (left + pen.ui(10.0), (room - pen.ui(20.0)).max(0.0)),
                ..query
            };

            (field, button)
        });
        let foot = scale.size(FOOT);
        let body = Rect {
            left: rect.left,
            top: top + scale.size(FIELD_BAND) as i32,
            width: pen.ui(LIST_WIDTH).min(width * 0.4).max(0.0),
            height: grep_body(scale.ui, area.height),
        };
        let tall = scale.size(PEEK_HEAD).min(body.height);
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

        GrepPlace {
            rect,
            query,
            replace,
            switches: switch_places(pen, (full.right() + gap, full.top, full.height)),
            body,
            list: Strip {
                top: body.top + scale.size(LIST_PAD) as i32,
                row,
                height: grep_rows(scale.ui, area.height) * row,
            },
            head,
            peek: if shows { peek } else { Area::default() },
            foot: Rect {
                top: rect.top + height.saturating_sub(foot) as i32,
                height: foot,
                ..rect
            },
            wide: area.width,
        }
    }

    /// Поле запроса или замены (`replace`).
    pub fn field(&self, replace: bool) -> Option<FieldSpot> {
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
            left: self.sides(pen).0 + pen.ui(4.0),
            top,
            width: pen.look.scale.size(CHECK) as f32 + pen.ui(4.0),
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
            self.named(pen, place);
        }
        if view.count == 0 {
            self.empty(pen, view, lit);
        }
        let Strip { row, height, .. } = self.list;
        self.list.part(pen, self.wide, |pen| {
            for (index, y) in visible_rows(view.top, row, height, view.count) {
                self.line(pen, (index, y), view, lit);
            }
        });
        foot(pen, self.foot, view.more);
    }

    /// Название с клавишей, поле запроса со сводкой, переключатели, поле и кнопка замены.
    fn top(&self, pen: &mut Pen, view: &GrepView, lit: Option<FinderSpot>) {
        let (theme, scale) = (&pen.look.theme, pen.look.scale);
        let (rect, head) = (self.rect, scale.size(HEAD));
        let (title, act) = match view.replace {
            Some(_) => (Text::ProjectReplace, Act::ReplaceProject),
            None => (Text::ProjectSearch, Act::FindProject),
        };
        let x = rect.left + pen.ui(16.0);
        let at = (x, scale.centered(Face::Title, rect.top, head));
        let wrote = pen.write(Face::Title, t(title), at, theme.text);
        pen.kbd(act, (x + wrote + pen.ui(8.0), rect.top, head), None);
        let lit = match lit {
            Some(FinderSpot::Find(spot)) => Some(spot),
            _ => None,
        };
        let look = |id| FieldLook {
            focus: view.focus && view.on_replace == (id == 1),
            lit: lit == Some(FindSpot::Field(id)),
            error: false,
        };
        pen.field(self.query, view.input, look(0));
        let field = self.query.rect;
        let at = (field.left + pen.ui(8.0), field.top, field.height);
        pen.icon(Icon::Search, Size::S16, at, theme.dim);
        let at = (
            field.right() - pen.ui(10.0) - pen.width(Face::Small, view.status),
            scale.centered(Face::Small, field.top, field.height),
        );
        let color = if view.bad { theme.error } else { theme.dim };
        pen.write(Face::Small, view.status, at, color);
        pen.switches(&self.switches, view.switches, lit);
        if let Some((input, (field, button))) = view.replace.zip(self.replace) {
            pen.field(field, input, look(1));
            let disabled = view.bad || view.count == 0;
            pen.solid(Solid {
                rect: button,
                kind: Fill::Secondary,
                surface: theme.raised,
                lit: lit == Some(FindSpot::Button(FindButton::ReplaceAll)) && !disabled,
                disabled,
                focus: false,
                sign: None,
                label: t(Text::ReplaceAll),
                key: None,
            });
        }
    }

    /// Шапка предпросмотра: каталог, имя и номер строки.
    fn named(&self, pen: &mut Pen, (dir, name, line): (&str, &str, usize)) {
        let (theme, scale, head) = (&pen.look.theme, pen.look.scale, self.head);
        let top = |face| scale.centered(face, head.top, head.height);
        let mut x = head.left + pen.ui(12.0);
        x += pen.write(Face::Mono, dir, (x, top(Face::Mono)), theme.dim);
        x += pen.write(Face::Mono, name, (x, top(Face::Mono)), theme.text) + pen.ui(4.0);
        pen.write(
            Face::Small,
            &format!(":{line}"),
            (x, top(Face::Small)),
            theme.dim,
        );
        let note = t(Text::EditsSaveToFile);
        let x = head.right() - pen.ui(12.0) - pen.width(Face::Caption, note);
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
        let radius = pen.ui(6.0);
        pen.out.round(edges, (top, height), radius, fill);
        let x = rect.left + pen.ui(12.0);
        pen.icon(Icon::Info, Size::S16, (x, top, height), theme.dim);
        let caption = scale.centered(Face::Caption, top, height);
        let said = t(Text::NothingFoundLooksLike);
        let x = x + pen.ui(24.0);
        let x = x + pen.write(Face::Caption, said, (x, caption), theme.muted);
        let mono = scale.centered(Face::Mono, top, height);
        pen.write(Face::Mono, guess, (x, mono), theme.text);
        let action = t(Text::SearchForIt);
        let width = pen.width(Face::Caption, action) + pen.kbd_width(Act::ListAccept) + pen.ui(6.0);
        let at = rect.right() - pen.ui(12.0) - width;
        let wrote = pen.kbd(Act::ListAccept, (at, top, height), None);
        let at = (at + wrote + pen.ui(6.0), caption);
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
        let look = pen.row(Row {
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
        let edge = sides.1 - pen.ui(8.0);
        let small = scale.centered(Face::Small, y, row);
        match (view.row_at)(index) {
            GrepRow::File {
                name,
                dir,
                count,
                checked,
                ..
            } => {
                let mut x = sides.0 + pen.ui(4.0);
                if let Some(on) = checked {
                    let side = scale.size(CHECK);
                    let top = y + (row as i32 - side as i32) / 2;
                    pen.check_box((x, top), (on, on_check), look.fill);
                    x += side as f32 + pen.ui(6.0);
                }
                let (sign, color) = pen.file_icon(name, faint);
                let x = pen.row_icon(sign, (x, y, row), color);
                let count = count.to_string();
                let count_at = pen.row_aside((Face::Small, &count), (edge, y, row), faint);
                let room = count_at - pen.ui(8.0);
                let name = pen.fonts.fit(Face::Strong, name, room - x, scale);
                let at = (x, scale.centered(Face::Strong, y, row));
                pen.out.text(&name, at, pen.look.theme.text);
                let from = x + name.width() + pen.ui(8.0);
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
                let column = sides.0 + pen.ui(4.0) + pen.ui(NUMBER);
                let left = column - pen.ui(12.0) - pen.width(Face::Small, &number);
                pen.write(Face::Small, &number, (left, small), faint);
                let at = (column, scale.centered(Face::Mono, y, row));
                pen.code_in_row((&text, &colors, found), at, edge - column);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{borrow::Cow, path::Path};

    use super::{
        super::{
            super::{find::tests::input, tests::same_in},
            tests::{AREA, SIZE, aim, hit_the_same},
        },
        *,
    };
    use crate::{
        draw::base::{Painter, Target},
        draw::{Display, Fonts, Look, USUAL},
        syntax::Class,
    };

    #[test]
    fn project_window_is_drawn_and_hit_as_by_the_painter() {
        let spans = [(0, 3, Class(1)), (8, 11, Class(2))];
        let row = |checks: bool, index: usize| match index % 3 {
            0 => GrepRow::File {
                path: Path::new("/p/src/a.rs"),
                name: "a.rs",
                dir: "src/длинный/каталог",
                count: 2,
                checked: checks.then_some(index == 0),
            },
            _ => GrepRow::Hit {
                line: 40 * index,
                text: Cow::Borrowed("let x = run(1); // и дальше до конца строки"),
                colors: Cow::Borrowed(&spans),
                found: (8, 11),
            },
        };
        let switch = FinderSpot::Find(FindSpot::Switch(SearchToggle::Case));
        let all = FinderSpot::Find(FindSpot::Button(FindButton::ReplaceAll));
        for (count, replacing, guess, bad, lit) in [
            (0, false, None, false, None),
            (0, true, Some("foo_bar"), false, Some(FinderSpot::Line(0))),
            (9, false, None, false, Some(FinderSpot::Line(1))),
            (9, true, None, false, Some(FinderSpot::Check(0))),
            (9, true, None, false, Some(all)),
            (0, true, None, true, Some(switch)),
        ] {
            let rows = |index| row(replacing, index);
            let view = || GrepView {
                input: input("run"),
                replace: replacing.then(|| input("go")),
                on_replace: count == 9,
                switches: [true, false, bad],
                bad,
                focus: count == 9,
                count,
                row_at: &rows,
                top: if count > 0 { 0.5 } else { 0.0 },
                picked: 1,
                status: "3 совпадения · 2 файла",
                empty: "ничего не найдено",
                guess,
                more: "показаны первые 1000",
                place: (count > 0).then_some(("src/", "a.rs", 12)),
            };
            let place = |pen: &Pen| GrepPlace::new(pen, AREA, replacing);
            same_in(
                SIZE,
                |painter, canvas, ui| {
                    painter.hover(lit.map_or(Target::Nothing, aim));
                    painter.grep(canvas, ui, view());
                },
                |pen| place(pen).paint(pen, &view(), lit),
            );
            hit_the_same(
                |painter, canvas| painter.grep(canvas, 1.0, view()),
                |pen, at| {
                    let (spot, _, off) = place(pen).under(pen, at, &view())?;

                    Some((spot, off))
                },
            );
        }
        let (mut painter, look, fonts) = (Painter::new(), Look::clone(&USUAL), Fonts::new());
        let out = &mut Display::default();
        let pen = Pen {
            out,
            look: &look,
            fonts: &fonts,
        };
        for (width, height) in [(1300, 800), (800, 300), (800, 60), (3, 800)] {
            let area = Area {
                width,
                height,
                ..AREA
            };
            let own = GrepPlace::new(&pen, area, false).peek;
            let theirs = painter.peek_area(1.0, area).unwrap_or_default();
            assert_eq!(own, theirs, "{width} {height}");
        }
    }
}
