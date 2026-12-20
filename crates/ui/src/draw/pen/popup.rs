//! Всплывающий список у точки: меню, места в файлах, дополнение. Место частей и строка под
//! указателем - по той же раскладке, по которой он нарисован.

use super::{Ghost, Mark, NOTHING, Pen, ROW_BUTTON_ROOM, Row, Surface, anchor_by, visible_rows};
use crate::{
    draw::base::{
        POPUP_ROWS, PopRow, PopupKind, PopupSpot, PopupView, Sign,
        editor::popup::{
            BADGE, COMPLETION, FILTER, GAP, HEAD, INSET, KEY_GAP, MENU_MIN, PAD, PLACES, ROW, TALL,
            USAGES,
        },
        kit::FOOT,
    },
    draw::{Area, Elevation, Face, Fonts, Icon, Look, Rect},
    keys::Act,
    syntax::Class,
    text::{Text, t},
};

/// Поля шапки и строки набранного, промежуток между заголовком и именем, до крестика строки.
const HEAD_PAD: f32 = 12.0;
const NAME_GAP: f32 = 6.0;
const FORGET_GAP: f32 = 4.0;

/// Место частей списка.
#[derive(Clone, Debug, PartialEq)]
pub struct PopupPlace {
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

impl PopupPlace {
    /// Список `view` в области `area`; `view.at` - от её угла.
    pub fn new((look, fonts): (&Look, &Fonts), view: &PopupView, area: Area) -> Self {
        let scale = look.scale;
        let ui = scale.ui;
        let width = |face, text: &str| fonts.width(face, text, scale);
        let shown = view.rows.len().clamp(1, POPUP_ROWS);
        let inset = INSET * ui;
        let (row, wide, above, below) = match view.look {
            PopupKind::Menu { tall } => {
                let widest = |row: &PopRow| {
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
            PopupKind::Places { wide, filters, .. } => {
                let wide = match wide || !filters.is_empty() {
                    true => USAGES,
                    false => PLACES,
                };

                (ROW, wide * ui, HEAD * ui, HEAD * ui + inset)
            }
            PopupKind::Completion { .. } => (ROW, COMPLETION * ui, inset, inset + FOOT * ui),
        };
        let (row, wide) = (scale.size(row), wide.min(area.width as f32));
        let height = (above + below) as usize + shown * row;
        let rect = anchor_by(look.line(), view.at, (wide, height), area, (0, 0.0));
        let count = match view.look {
            PopupKind::Places { filters, .. } => filters.len(),
            _ => 0,
        };
        let side = scale.size(FILTER);
        let filter = |at: usize| Rect {
            left: wide
                - inset
                - (count - at) as f32 * side as f32
                - (count - at - 1) as f32 * 2.0 * ui,
            top: (scale.size(HEAD) as i32 - side as i32) / 2,
            width: side as f32,
            height: side,
        };

        PopupPlace {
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
    fn forget(&self, fill: Rect, pen: &Pen) -> Rect {
        pen.row_button_at(fill, fill.right() - pen.ui(FORGET_GAP))
    }

    /// Место имени в шапке: левый край и ширина; полное оно в подсказке, если не влезло.
    fn head(&self, pen: &Pen, title: &str) -> (f32, f32) {
        let first = self.filters.first().map(|&first| self.part(first).left);
        let edge = first.unwrap_or(self.rect.right()) - pen.ui(GAP);
        let x = self.rect.left + pen.ui(HEAD_PAD);
        let title = pen
            .fonts
            .fit(Face::Caption, title, edge - x, pen.look.scale);

        (x + title.width() + pen.ui(NAME_GAP), edge)
    }

    /// Что под точкой `at` и его место; `pen` - чем список нарисован.
    pub fn under(&self, pen: &Pen, view: &PopupView, at: (f64, f64)) -> Option<(PopupSpot, Rect)> {
        let mut filters = self.filters.iter().map(|&filter| self.part(filter));
        if let Some((index, filter)) = filters.by_ref().enumerate().find(|(_, it)| it.contains(at))
        {
            return Some((PopupSpot::Filter(index), filter));
        }
        if let PopupKind::Places { title, name, .. } = view.look {
            let (from, edge) = self.head(pen, title);
            let left = self.rect.left + pen.ui(HEAD_PAD);
            let head = Rect {
                left,
                top: self.rect.top,
                width: (edge - left).max(0.0),
                height: pen.look.scale.size(HEAD),
            };
            if pen.width(Face::Mono, name) > edge - from && head.contains(at) {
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
        let forget = self.forget(self.fill(y), pen);

        Some(match view.rows[index].forget && forget.contains(at) {
            true => (PopupSpot::Forget(index), forget),
            false => (PopupSpot::Row(index), line(y)),
        })
    }

    /// Рисует список; `lit` - что под указателем.
    pub fn paint(&self, pen: &mut Pen, view: &PopupView, lit: Option<PopupSpot>) {
        let (rect, scale) = (self.rect, pen.look.scale);
        pen.float(rect, Elevation::Low);
        match view.look {
            PopupKind::Places { .. } => self.places(pen, view, lit),
            PopupKind::Completion { summary } => {
                let foot = scale.size(FOOT);
                let bottom = Rect {
                    top: rect.top + (rect.height - foot) as i32,
                    height: foot,
                    ..rect
                };
                let keys = [(Act::CompletionInsert, t(Text::DashInsert))];
                pen.list_foot(bottom, &keys, summary);
            }
            PopupKind::Menu { .. } => {}
        }
        let (row, height) = self.rows();
        let top = self.rect.top + self.list;
        let strip = Area {
            left: 0,
            top: top.max(0) as usize,
            width: rect.right().ceil().max(0.0) as usize,
            height,
        };
        pen.part(strip, |pen| {
            if view.rows.is_empty() {
                let sides = (rect.left + self.inset, rect.right() - self.inset);
                pen.list_empty((sides, 0, row), NOTHING);
            }
            for (index, y) in visible_rows(view.scrolled, row, height, view.rows.len()) {
                let fill = Rect {
                    top: y,
                    ..self.fill(y)
                };
                self.row(pen, view, (index, fill), lit);
            }
        });
    }

    /// Шапка с видом мест и именем, строка набранного внизу.
    fn places(&self, pen: &mut Pen, view: &PopupView, lit: Option<PopupSpot>) {
        let PopupKind::Places {
            title,
            name,
            typed,
            counter,
            filters,
            ..
        } = view.look
        else {
            return;
        };
        let (theme, scale, rect) = (&pen.look.theme, pen.look.scale, self.rect);
        let head = scale.size(HEAD);
        let (from, edge) = self.head(pen, title);
        let x = rect.left + pen.ui(HEAD_PAD);
        let title = pen.fonts.fit(Face::Caption, title, edge - x, scale);
        let at = (x, scale.centered(Face::Caption, rect.top, head));
        pen.out.text(&title, at, theme.dim);
        // Имя без единой буквы скрыто.
        let shown = pen.fonts.fit(Face::Mono, name, edge - from, scale);
        if shown.text() == name || shown.text().chars().count() > 1 {
            let at = (from, scale.centered(Face::Mono, rect.top, head));
            pen.out.text(&shown, at, theme.muted);
        }
        for (index, (&(sign, _, on), &place)) in filters.iter().zip(&self.filters).enumerate() {
            let ghost = Ghost {
                rect: self.part(place),
                radius: 4.0,
                surface: theme.raised,
                lit: lit == Some(PopupSpot::Filter(index)),
                on,
                disabled: false,
            };
            pen.icon_button((sign, theme.dim), ghost);
        }
        let bottom = rect.top + rect.height as i32 - head as i32;
        let hair = pen.raised_hair();
        let edges = (rect.left, rect.right());
        pen.out.fill(edges, bottom, scale.size(1.0), hair);
        let at = (x, scale.centered(Face::Mono, bottom, head));
        pen.write(Face::Mono, typed, at, theme.text);
        let right = rect.right() - pen.ui(HEAD_PAD) - pen.width(Face::Caption, counter);
        let at = (right, scale.centered(Face::Caption, bottom, head));
        pen.write(Face::Caption, counter, at, theme.dim);
    }

    /// Строка `index` списка на подложке `fill`.
    fn row(
        &self,
        pen: &mut Pen,
        view: &PopupView,
        (index, fill): (usize, Rect),
        lit: Option<PopupSpot>,
    ) {
        let (row, theme) = (&view.rows[index], &pen.look.theme);
        let picked = index == view.picked;
        let (over, cross) = (
            lit == Some(PopupSpot::Row(index)),
            lit == Some(PopupSpot::Forget(index)),
        );
        let ink = pen.row(Row {
            rect: fill,
            mark: if picked { Mark::Picked } else { Mark::Plain },
            lit: over,
            under: Surface::Raised,
        });
        let (y, height) = (fill.top, fill.height);
        let mut right = fill.right();
        if row.forget {
            if picked || over || cross {
                pen.row_button(Icon::X, self.forget(fill, pen), (ink.fill, cross));
            }
            right -= pen.ui(ROW_BUTTON_ROOM);
        }
        let x = self.sign(pen, row.sign, (fill.left + pen.ui(PAD), y, height), ink);
        let right = right - pen.ui(PAD);
        match view.look {
            PopupKind::Menu { tall } => {
                let (color, faint) = match row.off {
                    true => (theme.disabled, theme.disabled),
                    false => (theme.text, ink.faint),
                };
                menu_text(pen, row, (tall, color, faint), (x, right, y, height));
            }
            PopupKind::Places { .. } => place_text(pen, row, ink.faint, (x, right, y, height)),
            PopupKind::Completion { .. } => variant_text(pen, row, (x, right, y, height)),
        }
    }

    /// Знак в начале строки; возвращает левый край подписи.
    fn sign(&self, pen: &mut Pen, sign: Sign, at: (f32, i32, usize), ink: super::RowLook) -> f32 {
        let (x, y, height) = at;
        match sign {
            Sign::None => x,
            Sign::Icon(icon) => pen.row_icon(icon, at, ink.faint),
            Sign::Warm(icon) => pen.row_icon(icon, at, pen.look.theme.warning),
            Sign::File(name) => {
                let (icon, color) = pen.file_icon(name, ink.faint);

                pen.row_icon(icon, at, color)
            }
            Sign::Kind(letter, color) => {
                let scale = pen.look.scale;
                let (side, ring) = (scale.size(BADGE), scale.size(1.0));
                let (from, wide) = (x - pen.ui(2.0), side as f32);
                let top = y + (height as i32 - side as i32) / 2;
                pen.out
                    .round((from, from + wide), (top, side), pen.ui(4.0), color);
                let inner = (from + ring as f32, from + (side - ring) as f32);
                let place = (top + ring as i32, side - 2 * ring);
                pen.out.round(inner, place, pen.ui(3.0), ink.fill);
                let letter = letter.to_string();
                let left = from + (wide - pen.width(Face::Small, &letter)) / 2.0;
                let at = (left, scale.centered(Face::Small, top, side));
                pen.write(Face::Small, &letter, at, color);

                from + wide + pen.ui(GAP)
            }
        }
    }
}

/// Пункт меню: подпись с клавишей справа, у высокого - вторая строка.
fn menu_text(
    pen: &mut Pen,
    row: &PopRow,
    (tall, color, faint): (bool, u32, u32),
    (x, right, y, height): (f32, f32, i32, usize),
) {
    let scale = pen.look.scale;
    let key = pen.row_aside((Face::Small, row.key), (right, y, height), faint);
    let room = key - x - if row.key.is_empty() { 0.0 } else { pen.ui(PAD) };
    let (top, sub) = match tall && !row.sub.is_empty() {
        true => {
            let both = scale.line(Face::Body) + scale.line(Face::Caption);
            let top = y + (height as i32 - both as i32) / 2;

            (top, Some(top + scale.line(Face::Body) as i32))
        }
        false => (scale.centered(Face::Body, y, height), None),
    };
    let text = pen.fonts.fit(Face::Body, row.text, room, scale);
    pen.out.text(&text, (x, top), color);
    pen.underline(Face::Body, (text.text(), row.marks.0), (x, top));
    if let Some(top) = sub {
        let sub = pen.fonts.fit_start(Face::Caption, row.sub, room, scale);
        pen.out.text(&sub, (x, top), faint);
    }
}

/// Место: текст или строка кода, справа путь - уступает тексту, но не меньше двух пятых строки.
fn place_text(
    pen: &mut Pen,
    row: &PopRow,
    faint: u32,
    (x, end, y, height): (f32, f32, i32, usize),
) {
    let scale = pen.look.scale;
    let face = if row.code.is_some() {
        Face::Mono
    } else {
        Face::Body
    };
    let room = end - x - pen.ui(GAP);
    let least = (room - pen.width(face, row.text)).max(room * 0.4);
    let sub = pen.fonts.fit_start(Face::Small, row.sub, least, scale);
    let text_room = (room - sub.width()).max(0.0);
    let at = (x, scale.centered(face, y, height));
    match row.code {
        Some((spans, found)) => _ = pen.code_in_row((row.text, spans, found), at, text_room),
        None => label(pen, face, row, (at, text_room)),
    }
    let at = (end - sub.width(), scale.centered(Face::Small, y, height));
    pen.out.text(&sub, at, faint);
    if sub.text() == row.sub {
        pen.underline(Face::Small, (row.sub, row.marks.1), at);
    }
}

/// Вариант дополнения и его пояснение справа.
fn variant_text(pen: &mut Pen, row: &PopRow, (x, end, y, height): (f32, f32, i32, usize)) {
    let scale = pen.look.scale;
    let width = pen.width(Face::Small, row.sub);
    let room = (end - x - pen.ui(GAP) - width).max(0.0);
    label(
        pen,
        Face::Mono,
        row,
        ((x, scale.centered(Face::Mono, y, height)), room),
    );
    let color = pen.look.theme.syntax[Class::Type.index()];
    let at = (end - width, scale.centered(Face::Small, y, height));
    pen.write(Face::Small, row.sub, at, color);
}

/// Подпись строки не шире `room`, буквы набранного подчёркнуты.
fn label(pen: &mut Pen, face: Face, row: &PopRow, (at, room): ((f32, i32), f32)) {
    let text = pen.fonts.fit(face, row.text, room, pen.look.scale);
    pen.out.text(&text, at, pen.look.theme.text);
    pen.underline(face, (text.text(), row.marks.0), at);
}

#[cfg(test)]
mod tests {
    use super::super::tests::{SIZE, same};
    use super::*;
    use crate::{
        draw::base::Target,
        draw::{Display, USUAL},
        syntax::Span,
    };

    const PLAIN: PopRow = PopRow {
        text: "",
        sub: "",
        key: "",
        marks: (&[], &[]),
        sign: Sign::None,
        code: None,
        forget: false,
        off: false,
    };

    fn view<'a>(rows: &'a [PopRow<'a>], look: PopupKind<'a>) -> PopupView<'a> {
        PopupView {
            at: (40.25, 24.0),
            scrolled: 0.0,
            rows,
            picked: 1,
            look,
        }
    }

    fn whole() -> Area {
        Area {
            left: 0,
            top: 0,
            width: SIZE.0,
            height: SIZE.1,
        }
    }

    /// Список тот же, что рисует `Painter`, с любым местом под указателем.
    fn check(view: &PopupView, spots: &[Option<PopupSpot>]) {
        for &lit in spots {
            same(
                |painter, canvas, ui| {
                    painter.hover(lit.map_or(Target::Nothing, Target::Popup));
                    painter.popup(canvas, ui, *view);
                },
                |pen| {
                    let place = PopupPlace::new((pen.look, pen.fonts), view, whole());
                    place.paint(pen, view, lit);
                },
            );
        }
    }

    #[test]
    fn menus_are_drawn_as_by_the_painter() {
        let rows = [
            PopRow {
                text: "Вырезать",
                key: "Ctrl+X",
                off: true,
                ..PLAIN
            },
            PopRow {
                text: "pepecode",
                sub: "~/code/очень/длинный/путь/к/папке/проекта/который/не/влезает/в/меню/pepecode",
                sign: Sign::Icon(Icon::Folder),
                forget: true,
                marks: (&[0, 2], &[]),
                ..PLAIN
            },
            PopRow {
                text: "Исправить",
                sign: Sign::Warm(Icon::Bulb),
                forget: true,
                ..PLAIN
            },
        ];
        let spots = [
            None,
            Some(PopupSpot::Row(0)),
            Some(PopupSpot::Row(2)),
            Some(PopupSpot::Forget(2)),
            Some(PopupSpot::Forget(1)),
        ];
        for tall in [false, true] {
            check(&view(&rows, PopupKind::Menu { tall }), &spots);
        }
        // У края области - над строкой и левее; пустой список говорит об этом.
        let edge = PopupView {
            at: (390.0, 190.0),
            ..view(&rows, PopupKind::Menu { tall: false })
        };
        check(&edge, &[None]);
        check(&view(&[], PopupKind::Menu { tall: false }), &[None]);
        let many = [PLAIN; 40].map(|row| PopRow {
            text: "строка",
            ..row
        });
        let rolled = PopupView {
            scrolled: 3.4,
            picked: 5,
            at: (40.0, 0.0),
            ..view(&many, PopupKind::Menu { tall: false })
        };
        check(&rolled, &[Some(PopupSpot::Row(4))]);
    }

    #[test]
    fn places_are_drawn_as_by_the_painter() {
        let spans: &[Span] = &[(0, 2, Class(0))];
        let rows = [
            PopRow {
                text: "fn open(path: &Path) -> Result<Buffer>",
                sub: "crates/pepe/src/exec/очень/длинный/путь/view.rs:120",
                sign: Sign::File("view.rs"),
                code: Some((spans, (3, 7))),
                marks: (&[], &[1, 2]),
                ..PLAIN
            },
            PopRow {
                text: "Класс",
                sub: "a.php:1",
                sign: Sign::File("a.php"),
                marks: (&[1], &[0]),
                ..PLAIN
            },
        ];
        let filters = [
            (Icon::Eye, "чтение", true),
            (Icon::Pencil, "запись", false),
            (Icon::Import, "use", false),
        ];
        for (name, filters, wide) in [
            ("open", &filters[..], true),
            (
                "очень_длинное_имя_метода_которое_не_влезает_в_шапку_списка",
                &filters,
                true,
            ),
            ("open", &[], false),
        ] {
            let look = PopupKind::Places {
                title: "Использования · 2",
                name,
                typed: "op",
                counter: "2 из 5",
                filters,
                wide,
            };
            let spots = [None, Some(PopupSpot::Filter(1)), Some(PopupSpot::Row(0))];
            check(&view(&rows, look), &spots);
        }
    }

    #[test]
    fn completion_is_drawn_as_by_the_painter() {
        let rows = [
            PopRow {
                text: "открыть_файл",
                sub: "fn(&Path)",
                sign: Sign::Kind('ƒ', 0x66aaff),
                marks: (&[0, 1], &[]),
                ..PLAIN
            },
            PopRow {
                text: "очень_длинное_имя_варианта_дополнения_которое_не_влезает",
                sub: "Result<Buffer>",
                sign: Sign::Kind('T', 0xffaa66),
                ..PLAIN
            },
        ];
        let summary = "2 метода";
        check(&view(&rows, PopupKind::Completion { summary }), &[None]);
    }

    #[test]
    fn point_hits_what_is_drawn_there() {
        let (fonts, mut out) = (Fonts::new(), Display::default());
        let pen = Pen {
            out: &mut out,
            look: &USUAL,
            fonts: &fonts,
        };
        let rows = [PLAIN; 40].map(|row| PopRow {
            forget: true,
            ..row
        });
        let filters = [(Icon::Eye, "", false); 2];
        let look = PopupKind::Places {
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
            ..view(&rows, look)
        };
        let place = PopupPlace::new(
            (&USUAL, &fonts),
            &view,
            Area {
                height: 600,
                ..whole()
            },
        );
        let under = |x: f64, y: f64| place.under(&pen, &view, (x, y)).map(|(spot, _)| spot);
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
