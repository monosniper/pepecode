//! Всплывающие списки у точки редактора: меню, места в файлах, дополнение.

use super::{
    Area, Canvas, Face, Layer, Painter, Rect, Target,
    button::Ghost,
    draw_tinted,
    float::{FOOT, Lift},
    hits::Role,
    labels, size,
};
use super::{Icon, Size};
use crate::syntax::Span;

/// Сколько строк всплывающего списка видно сразу: длинный список листается.
pub const POPUP_ROWS: usize = 15;

/// Размеры при масштабе 1: строка (`size-row`), строка с подписью в меню, отступ меню внутри,
/// поля строки, промежуток между частями строки, шапка и строка набранного списка мест,
/// наименьшая ширина меню, ширина списка мест и дополнения, значок и буква вида.
const ROW: f32 = 24.0;
const TALL: f32 = 40.0;
const INSET: f32 = 4.0;
const PAD: f32 = 8.0;
const GAP: f32 = 8.0;
const HEAD: f32 = 24.0;
const MENU_MIN: f32 = 240.0;
const PLACES: f32 = 440.0;
const USAGES: f32 = 640.0;
const COMPLETION: f32 = 360.0;
const SIGN: f32 = 16.0;
const BADGE: f32 = 18.0;
/// Промежуток между подписью пункта меню и его клавишей.
const KEY_GAP: f32 = 24.0;

/// Знак в начале строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign {
    None,
    /// Значок набора.
    Icon(Icon),
    /// Значок типа файла и тип для цвета.
    File(Icon, Option<crate::theme::FileKind>),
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
    pub sign: Sign,
    /// `text` - код: участки подсветки и найденное имя (символы).
    pub code: Option<(&'a [Span], (usize, usize))>,
}

/// Вид всплывающего списка.
#[derive(Clone, Copy)]
pub enum Look<'a> {
    /// Меню; `tall` - пункты с подписью под текстом.
    Menu { tall: bool },
    /// Места в файлах: шапка с заголовком и именем, внизу набранное и счётчик; `filters` -
    /// переключатели видов мест (подпись и скрыт ли вид), у списка мест без них пусто;
    /// `wide` - строки с кодом.
    Places {
        title: &'a str,
        name: &'a str,
        typed: &'a str,
        counter: &'a str,
        filters: &'a [(&'a str, bool)],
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
    pub look: Look<'a>,
}

/// Что под указателем во всплывающем списке.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PopupSpot {
    /// Строка с этим номером среди видимых.
    Row(usize),
    /// Переключатель вида мест в шапке с этим номером.
    Filter(usize),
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
        let shown = count.min(POPUP_ROWS);
        let (inset, pad) = (INSET * scale, PAD * scale);
        let (row, width, above, below, sides) = match view.look {
            Look::Menu { tall } => {
                let widest = (view.rows.iter())
                    .map(|row| {
                        let text = self.measure(Face::Body, row.text, scale);
                        let sub = self.measure(Face::Caption, row.sub, scale);
                        let key = match row.key.is_empty() {
                            true => 0.0,
                            false => KEY_GAP * scale + self.measure(Face::Small, row.key, scale),
                        };

                        text.max(sub) + key
                    })
                    .fold(0.0, f32::max);
                let width = (widest + 2.0 * (pad + inset)).max(MENU_MIN * scale);
                let row = size(if tall { TALL } else { ROW }, scale);

                (row, width, inset, inset, inset)
            }
            Look::Places { wide, filters, .. } => {
                let width = if wide || !filters.is_empty() {
                    USAGES
                } else {
                    PLACES
                } * scale;
                let head = HEAD * scale;

                (size(ROW, scale), width, head, head + inset, inset)
            }
            Look::Completion { .. } => {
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
        let left = (view.at.0 as f32).min(area.width as f32 - width).max(0.0);
        let line = super::line_height(scale) as i32;
        let below_at = view.at.1 as i32;
        let top = match below_at + height as i32 <= area.height as i32 {
            true => below_at,
            false => (below_at - line - height as i32).max(0),
        };
        let rect = Rect {
            left,
            top,
            width,
            height,
        };
        // Переключатели - справа в шапке, по порядку слева направо.
        let mut filters = Vec::new();
        if let Look::Places {
            filters: labels, ..
        } = view.look
        {
            let (side, pad) = (size(ROW, scale), 6.0 * scale);
            let mut right = rect.right() - inset;
            for (label, _) in labels.iter().rev() {
                let width = self.measure(Face::Small, label, scale) + 2.0 * pad;
                right -= width;
                filters.push(Rect {
                    left: right,
                    top,
                    width,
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
    pub fn popup(&mut self, canvas: &mut Canvas, scale: f32, view: PopupView) {
        let theme = self.theme;
        let frame = self.popup_frame(scale, &view, canvas.area);
        let rect = frame.rect;
        let canvas = &mut canvas.above(Layer::Popup);
        self.float(canvas, scale, rect, Lift::Low);
        match view.look {
            Look::Places {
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
                let wrote = self.write(canvas, scale, Face::Caption, title, (x, top), theme.dim);
                let at = (
                    x + wrote + 6.0 * scale,
                    Face::Mono.centered(rect.top, head, scale),
                );
                self.write(canvas, scale, Face::Mono, name, at, theme.muted);
                // Нажатый переключатель - вид скрыт; под указателем - подсказка вместо имени.
                for (index, ((label, on), button)) in filters.iter().zip(&frame.filters).enumerate()
                {
                    let ghost = Ghost {
                        rect: Rect {
                            top: button.top + (3.0 * scale) as i32,
                            height: button.height - size(6.0, scale),
                            ..*button
                        },
                        radius: 4.0,
                        surface: theme.raised,
                        target: Target::Popup(PopupSpot::Filter(index)),
                        role: Role::Toggle,
                        disabled: false,
                    };
                    let color = self.ghost(canvas, scale, ghost, *on, theme.dim);
                    let at = (
                        button.left + 6.0 * scale,
                        Face::Small.centered(button.top, button.height, scale),
                    );
                    self.write(canvas, scale, Face::Small, label, at, color);
                    if *on {
                        let middle = button.top + button.height as i32 / 2;
                        canvas.fill(
                            at.0,
                            button.right() - 6.0 * scale,
                            middle,
                            size(1.0, scale),
                            color,
                        );
                    }
                }
                // Строка набранного: набранное и счётчик.
                let bottom = rect.top + rect.height as i32 - head as i32;
                let ring = size(1.0, scale);
                canvas.fill(rect.left, rect.right(), bottom, ring, self.raised_hair());
                let top = Face::Mono.centered(bottom, head, scale);
                match typed.is_empty() {
                    true => {
                        let hint = "набор букв - фильтр";
                        let top = Face::Caption.centered(bottom, head, scale);
                        self.write(canvas, scale, Face::Caption, hint, (x, top), theme.dim);
                    }
                    false => {
                        self.write(canvas, scale, Face::Mono, typed, (x, top), theme.text);
                    }
                }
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
            Look::Completion { summary } => {
                let foot = size(FOOT, scale);
                let bottom = Rect {
                    top: rect.top + (rect.height - foot) as i32,
                    height: foot,
                    ..rect
                };
                self.list_foot(canvas, scale, bottom, &[("Tab", "- вставить")], summary);
            }
            Look::Menu { .. } => {}
        }
        // Строки - в части под шапкой: сдвинутая на долю строки за её края не выходит.
        let (first, hidden) = super::rows_from(view.scrolled, frame.row);
        let mut part = canvas.part(
            0,
            frame.list.max(0) as usize,
            canvas.area.width,
            frame.shown * frame.row,
        );
        let canvas = &mut part;
        let shown = view.rows.iter().enumerate().skip(first);
        for (index, row) in shown.take(frame.shown + 1) {
            let y = ((index - first) * frame.row) as i32 - hidden as i32;
            let line = Rect {
                top: y,
                height: frame.row,
                ..rect
            };
            let target = Target::Popup(PopupSpot::Row(index));
            self.hit(canvas, line, target, Role::Item);
            self.popup_row(canvas, scale, &view, (&frame, y), (index, row));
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
        let picked = index == view.picked;
        let radius = match view.look {
            Look::Places { .. } => 6.0,
            _ => 4.0,
        } * scale;
        if picked {
            canvas.round((left, right), y, height, radius, self.raised_picked());
        }
        let pad = PAD * scale;
        let mut x = left + pad;
        let faint = if picked { theme.muted } else { theme.dim };
        match row.sign {
            Sign::None => {}
            Sign::Icon(sign) | Sign::File(sign, _) => {
                let color = match row.sign {
                    Sign::File(_, Some(kind)) => theme.files[kind as usize],
                    _ => faint,
                };
                let top = Size::S16.top(y, height, scale);
                let width = Size::S16.width(scale);
                let at = x + (SIGN * scale - width) / 2.0;
                self.icons
                    .draw(canvas, scale, sign, Size::S16, (at, top), color);
                x += (SIGN + GAP) * scale;
            }
            Sign::Kind(letter, color) => {
                let side = size(BADGE, scale);
                let top = y + (height as i32 - side as i32) / 2;
                let from = x - 2.0 * scale;
                let ring = size(1.0, scale);
                let edge = (from, from + side as f32);
                canvas.round(edge, top, side, 4.0 * scale, color);
                let inner = (from + ring as f32, from + (side - ring) as f32);
                let fill = if picked {
                    self.raised_picked()
                } else {
                    theme.raised
                };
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
            Look::Menu { tall } => {
                let key_width = self.measure(Face::Small, row.key, scale);
                let key_at = right - pad - key_width;
                if !row.key.is_empty() {
                    let top = Face::Small.centered(y, height, scale);
                    self.write(canvas, scale, Face::Small, row.key, (key_at, top), faint);
                }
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
                self.write(canvas, scale, Face::Body, &*text, (x, text_top), theme.text);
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
            Look::Places { .. } | Look::Completion { .. } => {
                let completion = matches!(view.look, Look::Completion { .. });
                let (face, sub_face) = match (completion, row.code.is_some()) {
                    (true, _) => (Face::Mono, Face::Small),
                    (false, true) => (Face::Mono, Face::Small),
                    (false, false) => (Face::Body, Face::Small),
                };
                // Пояснение варианта - справа цветом типа, путь места - следом за текстом.
                let sub_width = self.measure(sub_face, row.sub, scale);
                let end = right - pad;
                // Путь места уступает тексту, но не меньше двух пятых строки.
                let room = end - x - GAP * scale;
                let text_room = match completion {
                    true => room - sub_width,
                    false => room - sub_width.min(room * 0.4),
                };
                let text_room = text_room.max(0.0);
                let top = face.centered(y, height, scale);
                let wrote = match row.code {
                    Some((spans, found)) => self.code_in_row(
                        canvas,
                        scale,
                        (row.text, spans, found),
                        (x, top),
                        text_room,
                    ),
                    None => {
                        let text = self.fit(face, row.text, text_room, scale);
                        let wrote = self.write(canvas, scale, face, &*text, (x, top), theme.text);
                        self.underline(canvas, scale, face, (&text, row.marks.0), (x, top));

                        wrote
                    }
                };
                let sub_top = sub_face.centered(y, height, scale);
                match completion {
                    true => {
                        let color = theme.syntax[crate::syntax::Class::Type.index()];
                        let at = (end - sub_width, sub_top);
                        self.write(canvas, scale, sub_face, row.sub, at, color);
                    }
                    false => {
                        let from = x + wrote + GAP * scale;
                        let sub = self.fit_start(sub_face, row.sub, end - from, scale);
                        self.write(canvas, scale, sub_face, &*sub, (from, sub_top), faint);
                        let cut = sub.chars().count() < row.sub.chars().count();
                        if !cut {
                            let marks = (&*sub, row.marks.1);
                            self.underline(canvas, scale, sub_face, marks, (from, sub_top));
                        }
                    }
                }
            }
        }
    }

    /// Пишет строку кода `text` (участки подсветки `spans`, найденное `found` на подложке)
    /// моноширинным мелким шрифтом не шире `room`; найденное правее края сдвигает строку
    /// влево. Возвращает занятую ширину.
    fn code_in_row(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (text, spans, found): (&str, &[Span], (usize, usize)),
        (x, top): (f32, i32),
        room: f32,
    ) -> f32 {
        let theme = self.theme;
        let cell = self.measure(Face::Mono, "0", scale).max(1.0);
        let fits = (room / cell) as usize;
        let skip = super::finder::skip(found, fits);
        let shown: String = text.chars().skip(skip).take(fits).collect();
        let (from, to) = (
            found.0.saturating_sub(skip),
            found.1.saturating_sub(skip).min(fits),
        );
        let line = Face::Mono.line(scale);
        if to > from {
            let (from, to) = (x + from as f32 * cell, x + to as f32 * cell);
            canvas.round((from, to), top, line, 2.0 * scale, theme.found);
        }
        let base = text
            .char_indices()
            .nth(skip)
            .map_or(text.len(), |(at, _)| at);
        let laid = labels::label(&mut self.labels, &mut self.fonts, Face::Mono, &shown, scale);
        let width = laid.width;
        let tint = Some((spans, base, &theme));
        draw_tinted(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            (x, top),
            theme.text,
            tint,
        );

        width
    }

    /// Подчёркивает розовой чертой символы `marks` подписи `text` начертания `face`, написанной
    /// от точки `at` (верх строки начертания).
    pub(super) fn underline(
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
        let laid = labels::label(&mut self.labels, &mut self.fonts, face, text, scale);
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
    fn popup_row_follows_the_fractional_scroll() {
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
            })
            .collect();
        let at = (100.0, 50.0);
        let view = |scrolled| PopupView {
            at,
            scrolled,
            rows: &rows,
            picked: 0,
            look: Look::Menu { tall: false },
        };
        let (inset, line) = (f64::from(INSET), f64::from(ROW));
        let list = 50.0 + inset;
        let mut pixels = vec![0; 800 * 600];
        let mut row = |(x, y): (f64, f64), scrolled| {
            painter.begin();
            let mut canvas = Canvas::new(&mut pixels, 800, area);
            painter.popup(&mut canvas, 1.0, view(scrolled));
            let hit = painter.hits().at((x, y));
            hit.map(|hit| (hit.target, hit.layer))
        };
        let spot = |spot| Some((Target::Popup(spot), Layer::Popup));
        assert_eq!(
            row((120.0, list + 0.5 * line), 0.0),
            spot(PopupSpot::Row(0))
        );
        assert_eq!(
            row((120.0, list + 2.5 * line), 0.0),
            spot(PopupSpot::Row(2))
        );
        // Прокрутка на полторы строки: под той же точкой - строка на полторы ниже.
        assert_eq!(
            row((120.0, list + 0.2 * line), 1.5),
            spot(PopupSpot::Row(1))
        );
        assert_eq!(
            row((120.0, list + 0.6 * line), 1.5),
            spot(PopupSpot::Row(2))
        );
        // Отступ над первой строкой - поверхность списка; выше и левее - мимо.
        let float = Some((Target::Zone(super::super::Zone::Float), Layer::Popup));
        assert_eq!(row((120.0, 51.0), 0.0), float);
        assert_eq!(row((120.0, 40.0), 0.0), None);
        assert_eq!(row((10.0, 60.0), 0.0), None);
    }

    #[test]
    fn list_without_room_below_stands_above_the_point() {
        let mut painter = Painter::new();
        let area = Area {
            left: 0,
            top: 0,
            width: 800,
            height: 300,
        };
        let texts = rows(10);
        let rows: Vec<PopRow> = (texts.iter())
            .map(|text| PopRow {
                text,
                sub: "",
                key: "Ctrl+W",
                marks: (&[], &[]),
                sign: Sign::None,
                code: None,
            })
            .collect();
        let view = PopupView {
            at: (700.0, 250.0),
            scrolled: 0.0,
            rows: &rows,
            picked: 0,
            look: Look::Menu { tall: false },
        };
        let frame = painter.popup_frame(1.0, &view, area);
        assert!(frame.rect.top + (frame.rect.height as i32) < 250);
        assert!(frame.rect.right() <= 800.0 && frame.rect.width >= MENU_MIN);
    }
}
