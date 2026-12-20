//! Всплывающие списки у точки редактора: меню, места в файлах, дополнение.

use crate::draw::base::{
    Face, Painter, Rect,
    chrome::welcome::FORGET_TIP,
    kit::{
        self, Area, Canvas, Elevation, FOOT, Ghost, Icon, Layer, ListRow, ListSurface, Mark,
        NOTHING, ROW_BUTTON_ROOM, Role, Target, Tip, list_part, visible_rows,
    },
    size,
};
use crate::syntax::Span;
use crate::text::{Text, t};

/// Сколько строк всплывающего списка видно сразу: длинный список листается.
pub const POPUP_ROWS: usize = 15;

/// Размеры при масштабе 1: строка (`size-row`), строка с подписью в меню, отступ меню внутри,
/// поля строки, промежуток между частями строки, шапка и строка набранного списка мест,
/// наименьшая ширина меню, ширина списка мест и дополнения, буква вида.
pub(crate) const ROW: f32 = 24.0;
pub(crate) const TALL: f32 = 40.0;
pub(crate) const INSET: f32 = 4.0;
pub(crate) const PAD: f32 = 8.0;
pub(crate) const GAP: f32 = 8.0;
pub(crate) const HEAD: f32 = 24.0;
pub(crate) const MENU_MIN: f32 = 240.0;
pub(crate) const PLACES: f32 = 440.0;
pub(crate) const USAGES: f32 = 640.0;
pub(crate) const COMPLETION: f32 = 360.0;
pub(crate) const BADGE: f32 = 18.0;
/// Сторона кнопки-переключателя вида мест в шапке.
pub(crate) const FILTER: f32 = 20.0;
/// Промежуток между подписью пункта меню и его клавишей.
pub(crate) const KEY_GAP: f32 = 24.0;

/// Знак в начале строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign<'a> {
    None,
    /// Значок набора.
    Icon(Icon),
    /// Значок набора цветом предупреждения (лампочка исправлений).
    Warm(Icon),
    /// Значок типа файла с этим именем.
    File(&'a str),
    /// Буква вида варианта дополнения в рамке своего цвета.
    Kind(char, u32),
}

/// Строка всплывающего списка.
#[derive(Clone, Copy)]
pub struct PopRow<'a> {
    pub text: &'a str,
    /// Вторая часть: путь места, пояснение варианта, подпись под пунктом меню.
    pub sub: &'a str,
    /// Клавиша пункта меню справа.
    pub key: &'a str,
    /// Совпавшие с набранным символы `text` и `sub`: подчёркнуты.
    pub marks: (&'a [usize], &'a [usize]),
    pub sign: Sign<'a>,
    /// `text` - код: участки подсветки и найденное имя (символы).
    pub code: Option<(&'a [Span], (usize, usize))>,
    /// Недавний проект: у выбранной и под указателем строки меню крестик "Убрать из
    /// недавних" (`PopupSpot::Forget`).
    pub forget: bool,
    /// Пункт меню сейчас не сработает: подпись и клавиша серые, выбрать его можно.
    pub off: bool,
}

/// Вид всплывающего списка.
#[derive(Clone, Copy)]
pub enum PopupKind<'a> {
    /// Меню; `tall` - пункты с подписью под текстом.
    Menu { tall: bool },
    /// Места в файлах: шапка с заголовком и именем, внизу набранное и счётчик; `filters` -
    /// переключатели видов мест (значок, подсказка и скрыт ли вид), у списка мест без них
    /// пусто; `wide` - строки с кодом.
    Places {
        title: &'a str,
        name: &'a str,
        typed: &'a str,
        counter: &'a str,
        filters: &'a [(Icon, &'static str, bool)],
        wide: bool,
    },
    /// Дополнение: подвал "Tab - вставить" и сводка вариантов.
    Completion { summary: &'a str },
}

/// Всплывающий список для отрисовки.
#[derive(Clone, Copy)]
pub struct PopupView<'a> {
    /// Точка, у которой стоит список: под ней, а если снизу мало места - над ней.
    pub at: (f64, f64),
    /// Прокрутка в строках, дробная.
    pub scrolled: f64,
    pub rows: &'a [PopRow<'a>],
    pub picked: usize,
    pub look: PopupKind<'a>,
}

/// Что под указателем во всплывающем списке.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PopupSpot {
    /// Строка с этим номером среди видимых.
    Row(usize),
    /// Переключатель вида мест в шапке с этим номером.
    Filter(usize),
    /// Укороченное или скрытое имя в шапке мест: полное - в подсказке.
    Name,
    /// Крестик "Убрать из недавних" у строки с этим номером среди видимых.
    Forget(usize),
}

/// Место частей списка.
struct Frame {
    rect: Rect,
    /// Верх первой строки, её высота, сколько строк видно, левый и правый край строк.
    list: i32,
    row: usize,
    shown: usize,
    sides: (f32, f32),
    /// Кнопки переключателей в шапке.
    filters: Vec<Rect>,
}

impl Painter {
    fn popup_frame(&mut self, scale: f32, view: &PopupView, area: Area) -> Frame {
        let count = view.rows.len();
        let shown = count.clamp(1, POPUP_ROWS);
        let (inset, pad) = (INSET * scale, PAD * scale);
        let (row, width, above, below, sides) = match view.look {
            PopupKind::Menu { tall } => {
                let widest = (view.rows.iter())
                    .map(|row| {
                        let text = self.measure(Face::Body, row.text, scale);
                        let sub = self.measure(Face::Caption, row.sub, scale);
                        let key = match row.key.is_empty() {
                            true => 0.0,
                            false => KEY_GAP * scale + self.measure(Face::Small, row.key, scale),
                        };
                        let forget = if row.forget {
                            ROW_BUTTON_ROOM * scale
                        } else {
                            0.0
                        };

                        text.max(sub) + key + forget
                    })
                    .fold(0.0, f32::max);
                let width = (widest + 2.0 * (pad + inset)).max(MENU_MIN * scale);
                let row = size(if tall { TALL } else { ROW }, scale);

                (row, width, inset, inset, inset)
            }
            PopupKind::Places { wide, filters, .. } => {
                let width = if wide || !filters.is_empty() {
                    USAGES
                } else {
                    PLACES
                } * scale;
                let head = HEAD * scale;

                (size(ROW, scale), width, head, head + inset, inset)
            }
            PopupKind::Completion { .. } => {
                let foot = FOOT * scale;

                (
                    size(ROW, scale),
                    COMPLETION * scale,
                    inset,
                    inset + foot,
                    inset,
                )
            }
        };
        let width = width.min(area.width as f32);
        let height = (above + below) as usize + shown * row;
        let rect = crate::draw::base::kit::anchor(scale, view.at, (width, height), area, (0, 0.0));
        let Rect { left, top, .. } = rect;
        // Переключатели - справа в шапке, по порядку слева направо.
        let mut filters = Vec::new();
        if let PopupKind::Places { filters: all, .. } = view.look {
            let side = size(FILTER, scale);
            let top = top + (size(HEAD, scale) as i32 - side as i32) / 2;
            let mut right = rect.right() - inset;
            for _ in all {
                right -= side as f32;
                filters.push(Rect {
                    left: right,
                    top,
                    width: side as f32,
                    height: side,
                });
                right -= 2.0 * scale;
            }
            filters.reverse();
        }

        Frame {
            rect,
            list: top + above as i32,
            row,
            shown,
            sides: (left + sides, rect.right() - sides),
            filters,
        }
    }

    /// Рисует всплывающий список `view`. Видно не больше `POPUP_ROWS` строк.
    /// В карте попаданий: строки - `PopupSpot::Row` (`Item`), переключатели шапки -
    /// `PopupSpot::Filter` (`Toggle`, с подсказкой), укороченное имя - `PopupSpot::Name`
    /// (`Glance`, полное в подсказке), крестики строк меню с `forget` - `PopupSpot::Forget`
    /// (`Button`), все в `Target::Popup`.
    pub fn popup(&mut self, canvas: &mut Canvas, scale: f32, view: PopupView) {
        let theme = self.theme;
        let frame = self.popup_frame(scale, &view, canvas.area);
        let rect = frame.rect;
        let canvas = &mut canvas.above(Layer::Popup);
        self.float(canvas, scale, rect, Elevation::Low);
        match view.look {
            PopupKind::Places {
                title,
                name,
                typed,
                counter,
                filters,
                ..
            } => {
                let head = size(HEAD, scale);
                let x = rect.left + 12.0 * scale;
                let top = Face::Caption.centered(rect.top, head, scale);
                // Заголовок и имя - левее переключателей; имя без единой буквы скрыто.
                let edge = frame
                    .filters
                    .first()
                    .map_or(rect.right(), |first| first.left);
                let edge = edge - GAP * scale;
                let title = self.fit(Face::Caption, title, edge - x, scale);
                let wrote = self.write(canvas, scale, Face::Caption, &*title, (x, top), theme.dim);
                let from = x + wrote + 6.0 * scale;
                let fitted = self.fit(Face::Mono, name, edge - from, scale);
                let cut = *fitted != *name;
                if fitted.chars().count() > 1 || !cut {
                    let at = (from, Face::Mono.centered(rect.top, head, scale));
                    self.write(canvas, scale, Face::Mono, &*fitted, at, theme.muted);
                }
                if cut {
                    let place = Rect {
                        left: x,
                        top: rect.top,
                        width: (edge - x).max(0.0),
                        height: head,
                    };
                    let target = Target::Popup(PopupSpot::Name);
                    self.hit_tip(canvas, place, target, Role::Glance, Tip::Text(name.into()));
                }
                // Нажатый переключатель - вид скрыт.
                for (index, (&(sign, name, on), &rect)) in
                    filters.iter().zip(&frame.filters).enumerate()
                {
                    let target = Target::Popup(PopupSpot::Filter(index));
                    let ghost = Ghost {
                        rect,
                        radius: 4.0,
                        surface: theme.raised,
                        target,
                        role: Role::Toggle,
                        disabled: false,
                    };
                    self.icon_button(canvas, scale, (sign, theme.dim), ghost, on);
                    self.tip(target, Tip::Button { name, act: None });
                }
                // Строка набранного: набранное и счётчик.
                let bottom = rect.top + rect.height as i32 - head as i32;
                let ring = size(1.0, scale);
                canvas.fill(rect.left, rect.right(), bottom, ring, self.raised_hair());
                let top = Face::Mono.centered(bottom, head, scale);
                self.write(canvas, scale, Face::Mono, typed, (x, top), theme.text);
                let width = self.measure(Face::Caption, counter, scale);
                let right = rect.right() - 12.0 * scale - width;
                let top = Face::Caption.centered(bottom, head, scale);
                self.write(
                    canvas,
                    scale,
                    Face::Caption,
                    counter,
                    (right, top),
                    theme.dim,
                );
            }
            PopupKind::Completion { summary } => {
                let foot = size(FOOT, scale);
                let bottom = Rect {
                    top: rect.top + (rect.height - foot) as i32,
                    height: foot,
                    ..rect
                };
                self.list_foot(
                    canvas,
                    scale,
                    bottom,
                    &[(crate::keys::Act::CompletionInsert, t(Text::DashInsert))],
                    summary,
                );
            }
            PopupKind::Menu { .. } => {}
        }
        // Строки - в части под шапкой.
        let height = frame.shown * frame.row;
        let canvas = &mut list_part(canvas, frame.list, height);
        if view.rows.is_empty() {
            self.list_empty(canvas, scale, (frame.sides, 0, frame.row), NOTHING);
        }
        for (index, y) in visible_rows(view.scrolled, frame.row, height, view.rows.len()) {
            self.popup_row(
                canvas,
                scale,
                &view,
                (&frame, y),
                (index, &view.rows[index]),
            );
        }
    }

    /// Строка `row` с номером `index` списка `view` с верхом `y`.
    fn popup_row(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        view: &PopupView,
        (frame, y): (&Frame, i32),
        (index, row): (usize, &PopRow),
    ) {
        let theme = self.theme;
        let (left, right) = frame.sides;
        let height = frame.row;
        let line = Rect {
            top: y,
            height,
            ..frame.rect
        };
        let mark = match index == view.picked {
            true => Mark::Picked,
            false => Mark::Plain,
        };
        let list_row = ListRow {
            hit: line,
            fill: Rect {
                left,
                width: right - left,
                ..line
            },
            target: Target::Popup(PopupSpot::Row(index)),
            role: Role::Item,
            mark,
            under: ListSurface::Raised,
        };
        let ink = self.list_row(canvas, scale, list_row);
        let mut right = right;
        if row.forget {
            let forget = (Icon::X, Target::Popup(PopupSpot::Forget(index)), FORGET_TIP);
            let edge = right - 4.0 * scale;
            self.row_button(canvas, scale, (&list_row, ink.fill, edge), forget);
            right -= ROW_BUTTON_ROOM * scale;
        }
        let pad = PAD * scale;
        let mut x = left + pad;
        let faint = ink.faint;
        match row.sign {
            Sign::None => {}
            Sign::Icon(sign) => x = self.row_icon(canvas, scale, sign, (x, y, height), faint),
            Sign::Warm(sign) => {
                let warm = self.theme.warning;
                x = self.row_icon(canvas, scale, sign, (x, y, height), warm);
            }
            Sign::File(name) => {
                let (sign, color) = self.file_sign(name, faint);
                x = self.row_icon(canvas, scale, sign, (x, y, height), color);
            }
            Sign::Kind(letter, color) => {
                let side = size(BADGE, scale);
                let top = y + (height as i32 - side as i32) / 2;
                let from = x - 2.0 * scale;
                let ring = size(1.0, scale);
                let edge = (from, from + side as f32);
                canvas.round(edge, top, side, 4.0 * scale, color);
                let inner = (from + ring as f32, from + (side - ring) as f32);
                let fill = ink.fill;
                let inner_top = top + ring as i32;
                canvas.round(inner, inner_top, side - 2 * ring, 3.0 * scale, fill);
                let letter = letter.to_string();
                let width = self.measure(Face::Small, &letter, scale);
                let at = (
                    from + (side as f32 - width) / 2.0,
                    Face::Small.centered(top, side, scale),
                );
                self.write(canvas, scale, Face::Small, &letter, at, color);
                x = from + side as f32 + GAP * scale;
            }
        }
        match view.look {
            PopupKind::Menu { tall } => {
                let key = (Face::Small, row.key);
                let (ink, faint) = match row.off {
                    true => (theme.disabled, theme.disabled),
                    false => (theme.text, faint),
                };
                let key_at = self.row_aside(canvas, scale, key, (right - pad, y, height), faint);
                let room = key_at - x - if row.key.is_empty() { 0.0 } else { pad };
                let (text_top, sub_top) = match tall && !row.sub.is_empty() {
                    true => {
                        let both = Face::Body.line(scale) + Face::Caption.line(scale);
                        let top = y + (height as i32 - both as i32) / 2;
                        (top, Some(top + Face::Body.line(scale) as i32))
                    }
                    false => (Face::Body.centered(y, height, scale), None),
                };
                let text = self.fit(Face::Body, row.text, room, scale);
                self.write(canvas, scale, Face::Body, &*text, (x, text_top), ink);
                self.underline(
                    canvas,
                    scale,
                    Face::Body,
                    (&text, row.marks.0),
                    (x, text_top),
                );
                if let Some(top) = sub_top {
                    let sub = self.fit_start(Face::Caption, row.sub, room, scale);
                    self.write(canvas, scale, Face::Caption, &*sub, (x, top), faint);
                }
            }
            PopupKind::Places { .. } | PopupKind::Completion { .. } => {
                let completion = matches!(view.look, PopupKind::Completion { .. });
                let (face, sub_face) = match (completion, row.code.is_some()) {
                    (true, _) => (Face::Mono, Face::Small),
                    (false, true) => (Face::Mono, Face::Small),
                    (false, false) => (Face::Body, Face::Small),
                };
                // Пояснение варианта и путь места - справа: путь уступает тексту, но не
                // меньше двух пятых строки, и укорачивается с начала.
                let end = right - pad;
                let room = end - x - GAP * scale;
                let sub = match completion {
                    true => row.sub.into(),
                    false => {
                        let text = self.measure(face, row.text, scale);
                        let sub_room = (room - text).max(room * 0.4);
                        self.fit_start(sub_face, row.sub, sub_room, scale)
                    }
                };
                let sub_width = self.measure(sub_face, &sub, scale);
                let text_room = (room - sub_width).max(0.0);
                let top = face.centered(y, height, scale);
                match row.code {
                    Some((spans, found)) => {
                        let code = (row.text, spans, found);
                        self.code_in_row(canvas, scale, code, (x, top), text_room);
                    }
                    None => {
                        let text = self.fit(face, row.text, text_room, scale);
                        self.write(canvas, scale, face, &*text, (x, top), theme.text);
                        self.underline(canvas, scale, face, (&text, row.marks.0), (x, top));
                    }
                }
                let at = (end - sub_width, sub_face.centered(y, height, scale));
                match completion {
                    true => {
                        let color = theme.syntax[crate::syntax::Class::Type.index()];
                        self.write(canvas, scale, sub_face, &*sub, at, color);
                    }
                    false => {
                        self.write(canvas, scale, sub_face, &*sub, at, faint);
                        if *sub == *row.sub {
                            let marks = (&*sub, row.marks.1);
                            self.underline(canvas, scale, sub_face, marks, at);
                        }
                    }
                }
            }
        }
    }

    /// Подчёркивает розовой чертой символы `marks` подписи `text` начертания `face`, написанной
    /// от точки `at` (верх строки начертания).
    pub(crate) fn underline(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        face: Face,
        (text, marks): (&str, &[usize]),
        (x, top): (f32, i32),
    ) {
        if marks.is_empty() {
            return;
        }
        let laid = kit::label(&mut self.labels, &mut self.fonts, face, text, scale);
        let stops = &laid.stops;
        let under = top + laid.baseline.round() as i32 + size(3.0, scale) as i32 - 1;
        let thick = size(1.0, scale);
        let count = text.chars().count();
        for &mark in marks.iter().filter(|&&mark| mark < count) {
            let (Some(&from), Some(&to)) = (stops.get(mark), stops.get(mark + 1)) else {
                continue;
            };
            canvas.fill(x + from, x + to, under, thick, self.theme.accent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(count: usize) -> Vec<String> {
        (0..count).map(|row| format!("строка {row}")).collect()
    }

    #[test]
    fn popup_rows_and_their_inset_are_hit_where_they_are_drawn() {
        let mut painter = Painter::new();
        let area = Area {
            left: 0,
            top: 0,
            width: 800,
            height: 600,
        };
        let texts = rows(40);
        let rows: Vec<PopRow> = (texts.iter())
            .map(|text| PopRow {
                text,
                sub: "",
                key: "",
                marks: (&[], &[]),
                sign: Sign::None,
                code: None,
                forget: false,
                off: false,
            })
            .collect();
        let at = (100.0, 50.0);
        let view = PopupView {
            at,
            scrolled: 0.0,
            rows: &rows,
            picked: 0,
            look: PopupKind::Menu { tall: false },
        };
        let (inset, line) = (f64::from(INSET), f64::from(ROW));
        let list = 50.0 + inset;
        let mut pixels = vec![0; 800 * 600];
        let mut row = |(x, y): (f64, f64)| {
            painter.begin();
            let mut canvas = Canvas::new(&mut pixels, 800, area);
            painter.popup(&mut canvas, 1.0, view);
            let hit = painter.hits().at((x, y));
            hit.map(|hit| (hit.target, hit.layer))
        };
        let spot = |spot| Some((Target::Popup(spot), Layer::Popup));
        assert_eq!(row((120.0, list + 0.5 * line)), spot(PopupSpot::Row(0)));
        assert_eq!(row((120.0, list + 2.5 * line)), spot(PopupSpot::Row(2)));
        // Отступ над первой строкой - поверхность списка; выше и левее - мимо.
        let float = Some((Target::Zone(crate::draw::base::Zone::Float), Layer::Popup));
        assert_eq!(row((120.0, 51.0)), float);
        assert_eq!(row((120.0, 40.0)), None);
        assert_eq!(row((10.0, 60.0)), None);
    }

    #[test]
    fn menu_is_never_narrower_than_its_minimum() {
        let mut painter = Painter::new();
        let area = Area {
            left: 0,
            top: 0,
            width: 800,
            height: 300,
        };
        let texts = rows(1);
        let rows = [PopRow {
            text: &texts[0],
            sub: "",
            key: "",
            marks: (&[], &[]),
            sign: Sign::None,
            code: None,
            forget: false,
            off: false,
        }];
        let view = PopupView {
            at: (100.0, 50.0),
            scrolled: 0.0,
            rows: &rows,
            picked: 0,
            look: PopupKind::Menu { tall: false },
        };
        assert_eq!(painter.popup_frame(1.0, &view, area).rect.width, MENU_MIN);
    }

    /// Список использований шириной `width` с именем `name`: нарисованное и карта.
    fn usages(
        painter: &mut Painter,
        width: usize,
        name: &str,
        rows: &[PopRow],
    ) -> Vec<crate::draw::base::drawn::Drawn> {
        let area = Area {
            left: 0,
            top: 0,
            width,
            height: 600,
        };
        let filters = [
            (Icon::Object, "$this", false),
            (Icon::Class, "self", true),
            (Icon::ClassStatic, "static", false),
            (Icon::ImplUp, "parent", false),
            (Icon::Import, "use", false),
            (Icon::Eye, "read", false),
            (Icon::Pencil, "write", false),
        ];
        let view = PopupView {
            at: (0.0, 10.0),
            scrolled: 0.0,
            rows,
            picked: 0,
            look: PopupKind::Places {
                title: "Uses · 12",
                name,
                typed: "",
                counter: "12",
                filters: &filters,
                wide: true,
            },
        };
        let mut pixels = vec![0; width * 600];
        painter.begin();
        let mut canvas = Canvas::new(&mut pixels, width, area);
        painter.popup(&mut canvas, 1.0, view);

        crate::draw::base::drawn::list()
    }

    #[test]
    fn usages_head_never_overlaps_and_filters_are_icons_with_tips() {
        use crate::draw::base::drawn::Kind;
        let long = "get_sources_collection_by_account_and_everything_else_too";
        for (width, name) in [(800, long), (420, long), (260, long), (800, "go")] {
            let mut painter = Painter::new();
            let list = usages(&mut painter, width, name, &[]);
            let icons: Vec<_> = (list.iter())
                .filter(|drawn| matches!(drawn.kind, Kind::Icon(_)))
                .collect();
            assert_eq!(icons.len(), 7, "{width}");
            let texts: Vec<_> = (list.iter())
                .filter(|drawn| matches!(drawn.kind, Kind::Text { .. }))
                .collect();
            let head: Vec<_> = (texts.iter())
                .filter(|drawn| drawn.place.top < icons[0].place.bottom)
                .collect();
            for text in &head {
                for icon in &icons {
                    assert!(!text.place.meets(&icon.place), "{width} {:?}", text.kind);
                }
            }
            // Подвал - только счётчик.
            let counter = crate::draw::base::drawn::text(&list, "12").unwrap().place;
            let foot = (texts.iter())
                .filter(|drawn| drawn.place.bottom > counter.top)
                .count();
            assert_eq!(foot, 1, "{width}");
            let tip = |painter: &Painter, (x, y): (f64, f64)| {
                painter.hits().at((x, y)).and_then(|hit| hit.tip.clone())
            };
            let first = icons[0].place;
            let middle = (
                f64::from(first.left + first.right) / 2.0,
                f64::from(first.top + first.bottom) / 2.0,
            );
            let button = Tip::Button {
                name: "$this",
                act: None,
            };
            assert_eq!(tip(&painter, middle), Some(button), "{width}");
            // Имя целиком - без подсказки, укороченное или скрытое - с полным в подсказке.
            let shown = head.iter().any(|drawn| {
                matches!(&drawn.kind, Kind::Text { text, .. } if text.starts_with(&name[..2]))
            });
            let named = tip(&painter, (16.0, middle.1));
            match name == "go" {
                true => assert!(shown && named.is_none()),
                false => assert_eq!(named, Some(Tip::Text(long.into())), "{width}"),
            }
        }
    }

    #[test]
    fn usage_paths_stand_at_the_right_edge_and_code_is_cut_before_them() {
        use crate::draw::base::drawn::Kind;
        let codes = [
            "x".repeat(200),
            "$a = 1;".to_owned(),
            "return $this->go();".to_owned(),
        ];
        let subs = [
            "app/bin/Commands/Some/Very/Long/Path/Here.php:304",
            "a.php:7",
            "src/b.php:12",
        ];
        let rows: Vec<PopRow> = (codes.iter().zip(subs))
            .map(|(code, sub)| PopRow {
                text: code,
                sub,
                key: "",
                marks: (&[], &[]),
                sign: Sign::None,
                code: Some((&[], (0, 1))),
                forget: false,
                off: false,
            })
            .collect();
        let mut painter = Painter::new();
        let list = usages(&mut painter, 800, "go", &rows);
        let texts: Vec<_> = (list.iter())
            .filter_map(|drawn| match &drawn.kind {
                Kind::Text { text, .. } => Some((text.as_str(), drawn.place)),
                _ => None,
            })
            .collect();
        let edge = USAGES - INSET - PAD;
        for (index, sub) in subs.iter().enumerate() {
            let tail = &sub[sub.len() - 4..];
            let path = (texts.iter())
                .find(|(text, _)| text.ends_with(tail))
                .map(|(_, place)| *place)
                .unwrap_or_else(|| panic!("{sub}"));
            assert!((path.right - edge).abs() <= 1.0, "{sub}: {}", path.right);
            let code = (texts.iter())
                .find(|(text, _)| text.starts_with(&codes[index][..1]))
                .map(|(_, place)| *place)
                .unwrap();
            assert!(code.right <= path.left, "{sub}");
        }
        // Длинный код обрезан многоточием, длинный путь - с начала.
        assert!(
            texts
                .iter()
                .any(|(text, _)| text.starts_with('x') && text.ends_with('…'))
        );
        assert!(
            texts
                .iter()
                .any(|(text, _)| text.starts_with('…') && text.ends_with(":304"))
        );
    }
}
