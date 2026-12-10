//! Список - один элемент на все места (окошко веток, поиск файла и по проекту, меню и
//! всплывающие списки, список и дерево панели, недавние проекты, флажки модалки): каркас
//! (часть холста под строки, видимые строки при дробном верхе, надпись пустого списка) и
//! строка (место в карте кадра, подложка выбранной и под указателем от поверхности под
//! списком, значок, подпись справа, цвет второстепенного текста), подвал с клавишами.

use super::{Canvas, Ghost, Icon, Size, Target, Tip, blend, hits::Role, labels};
use crate::paint::{FILL_HOVER, Face, Painter, Rect, draw_tinted, rows_from, size};
use crate::syntax::Span;
use crate::text::{Text, t};

/// Доля `accent` поверх поверхности у выбранной строки (`snout-row`).
const PICKED: u32 = 0x29;
/// Ячейка значка в начале строки и промежуток после неё при масштабе 1.
const SIGN: f32 = 16.0;
const SIGN_GAP: f32 = 8.0;
/// Строка выше этой (при масштабе 1) скруглена `TALL_RADIUS`, остальные - `RADIUS`.
const TALL: f32 = 32.0;
const RADIUS: f32 = 4.0;
const TALL_RADIUS: f32 = 6.0;
/// Кнопка строки при масштабе 1: сторона и место под ней с промежутком до текста.
const ROW_BUTTON: f32 = 24.0;
pub(in crate::paint) const ROW_BUTTON_ROOM: f32 = 32.0;
/// Надпись пустого списка, если место не даёт своей.
pub(in crate::paint) const NOTHING: &str = t(Text::NothingFound);

/// Поверхность под списком: от неё считаются подложки строк.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::paint) enum ListSurface {
    /// Окошко, меню (`raised`).
    Raised,
    /// Панель файлов на раме: выбранная и показанная строки - цвета темы `picked`, `shown`.
    Frame,
    /// Фон окна: стартовый экран.
    Ground,
    /// Вдавленная рамка: список флажков модалки.
    Inset,
}

/// Отметка строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::paint) enum Mark {
    Plain,
    /// Выбранная клавишами.
    Picked,
    /// Файл показанной вкладки в дереве без фокуса.
    Shown,
    /// Папка, в которую ляжет перетаскиваемое: подложка выбранной в кольце `accent`.
    Drop,
}

/// Строка списка: место в карте кадра `hit` с `target` и ролью `role`, подложка `fill`.
#[derive(Clone, Copy)]
pub(in crate::paint) struct ListRow {
    pub(crate) hit: Rect,
    pub(crate) fill: Rect,
    pub(crate) target: Target,
    pub(crate) role: Role,
    pub(crate) mark: Mark,
    pub(crate) under: ListSurface,
}

/// Цвета строки после подложки: второстепенный текст и цвет под содержимым строки.
#[derive(Clone, Copy)]
pub(in crate::paint) struct RowColors {
    pub(crate) faint: u32,
    pub(crate) fill: u32,
}

/// Видимые строки списка из `count` строк высотой `row` в полосе высотой `height` при
/// дробном верхе `top` (в строках): номер строки и её верх от верха полосы.
pub(in crate::paint) fn visible_rows(
    top: f64,
    row: usize,
    height: usize,
    count: usize,
) -> impl Iterator<Item = (usize, i32)> {
    let (first, hidden) = rows_from(top, row.max(1));
    let shown = (height + hidden).div_ceil(row.max(1));
    let end = (first + shown).min(count);

    (first.min(end)..end).map(move |index| (index, ((index - first) * row) as i32 - hidden as i32))
}

/// Часть холста `canvas` под строки списка: полоса с верхом `top` высотой `height` во всю
/// ширину; сдвинутая на долю строки строка за её края не выходит.
pub(in crate::paint) fn list_part<'a>(
    canvas: &'a mut Canvas,
    top: i32,
    height: usize,
) -> Canvas<'a> {
    let width = canvas.area.width;

    canvas.part(0, top.max(0) as usize, width, height)
}

/// Подвал списка (`pc-list-foot`): высота, поля, промежуток между пунктами.
pub(crate) const FOOT: f32 = 28.0;
const FOOT_PAD: f32 = 12.0;
const FOOT_GAP: f32 = 12.0;

impl Painter {
    /// Рисует подвал списка в полосе `rect`: волосяная черта сверху, слева клавиши с
    /// подписями, справа `aside`.
    pub(in crate::paint) fn list_foot(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        rect: Rect,
        keys: &[(crate::keys::Act, &str)],
        aside: &str,
    ) {
        let theme = self.theme;
        let ring = size(1.0, scale);
        canvas.fill(rect.left, rect.right(), rect.top, ring, self.raised_hair());
        let (pad, gap) = (FOOT_PAD * scale, FOOT_GAP * scale);
        let top = Face::Caption.centered(rect.top, rect.height, scale);
        let mut x = rect.left + pad;
        for &(key, text) in keys {
            let wrote = self.kbd(canvas, scale, key, (x, rect.top, rect.height), None);
            if wrote == 0.0 {
                continue;
            }
            x += wrote + 4.0 * scale;
            x += self.write(canvas, scale, Face::Caption, text, (x, top), theme.dim) + gap;
        }
        let width = self.measure(Face::Caption, aside, scale);
        let right = rect.right() - pad - width;
        self.write(canvas, scale, Face::Caption, aside, (right, top), theme.dim);
    }

    fn under_color(&self, under: ListSurface) -> u32 {
        match under {
            ListSurface::Raised => self.theme.raised,
            ListSurface::Frame => self.theme.chrome,
            ListSurface::Ground => self.theme.background,
            ListSurface::Inset => self.theme.inset,
        }
    }

    /// Подложка выбранной строки на поверхности `under`.
    pub(in crate::paint) fn picked_fill(&self, under: ListSurface) -> u32 {
        match under {
            ListSurface::Frame => self.theme.picked,
            _ => blend(self.under_color(under), self.theme.accent, PICKED),
        }
    }

    /// Подложка строки под указателем на поверхности `under` (`fill-hover`).
    pub(in crate::paint) fn hover_fill(&self, under: ListSurface) -> u32 {
        blend(self.under_color(under), self.theme.text, FILL_HOVER)
    }

    /// Строка списка `row`: оставляет место в карте кадра и рисует подложку - выбранной,
    /// показанной или под указателем (наведение подсвечивает строку, выбор не двигает).
    pub(in crate::paint) fn list_row(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        row: ListRow,
    ) -> RowColors {
        self.hit(canvas, row.hit, row.target, row.role);
        let fill = match row.mark {
            Mark::Picked | Mark::Drop => Some(self.picked_fill(row.under)),
            Mark::Shown if row.under == ListSurface::Frame => Some(self.theme.shown),
            _ if self.hover == row.target => Some(self.hover_fill(row.under)),
            _ => None,
        };
        let rect = row.fill;
        if let Some(fill) = fill {
            let radius = match rect.height as f32 > TALL * scale {
                true => TALL_RADIUS,
                false => RADIUS,
            };
            let sides = (rect.left, rect.right());
            match row.mark {
                Mark::Drop => canvas.ringed(
                    sides,
                    (rect.top, rect.height),
                    (radius * scale, crate::paint::size(1.0, scale) as f32),
                    (self.theme.accent, fill),
                ),
                _ => canvas.round(sides, rect.top, rect.height, radius * scale, fill),
            }
        }
        let faint = match row.mark {
            Mark::Picked => self.theme.muted,
            _ => self.theme.dim,
        };

        RowColors {
            faint,
            fill: fill.unwrap_or_else(|| self.under_color(row.under)),
        }
    }

    /// Значок `icon` цветом `color` в ячейке 16 с левым краем `x` посередине строки с верхом
    /// `y` и высотой `height`; возвращает левый край подписи за ним.
    pub(in crate::paint) fn row_icon(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        icon: Icon,
        (x, y, height): (f32, i32, usize),
        color: u32,
    ) -> f32 {
        let at = (
            x + (SIGN * scale - Size::S16.width(scale)) / 2.0,
            Size::S16.top(y, height, scale),
        );
        self.icons.draw(canvas, scale, icon, Size::S16, at, color);

        x + (SIGN + SIGN_GAP) * scale
    }

    /// Пишет строку кода `text` (участки подсветки `spans` в байтах, найденное `found` в
    /// символах на подложке) моноширинным шрифтом не шире `room`, обрезанный конец - многоточием;
    /// найденное правее края сдвигает строку влево. Возвращает занятую ширину.
    pub(in crate::paint) fn code_in_row(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (text, spans, found): (&str, &[Span], (usize, usize)),
        (x, top): (f32, i32),
        room: f32,
    ) -> f32 {
        let theme = self.theme;
        let cell = self.measure(Face::Mono, "0", scale).max(1.0);
        let fits = (room / cell).max(0.0) as usize;
        let skip = skip(found, fits);
        let mut shown: String = text.chars().skip(skip).take(fits).collect();
        if fits > 0 && skip + fits < text.chars().count() {
            shown.pop();
            shown.push('…');
        }
        let (from, to) = (
            found.0.saturating_sub(skip),
            found.1.saturating_sub(skip).min(fits),
        );
        if to > from {
            let line = Face::Mono.line(scale);
            let (from, to) = (x + from as f32 * cell, x + to as f32 * cell);
            canvas.round((from, to), top, line, 2.0 * scale, theme.found);
        }
        let base = crate::util::byte(text, skip);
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

    /// Кнопка-значок `sign` с правым краем `right` посередине строки `row` на её подложке
    /// `fill`: видна у выбранной клавишами строки, под указателем строки и самой кнопки.
    /// Оставляет себя в карте кадра поверх строки: `target` (`Button`) с подсказкой `tip`.
    pub(in crate::paint) fn row_button(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (row, fill, right): (&ListRow, u32, f32),
        (sign, target, tip): (Icon, Target, Tip),
    ) {
        let shown = row.mark == Mark::Picked || self.hover == row.target || self.hover == target;
        if !shown {
            return;
        }
        let side = ROW_BUTTON * scale;
        let ghost = Ghost {
            rect: Rect {
                left: right - side,
                top: row.fill.top + (row.fill.height as i32 - side as i32) / 2,
                width: side,
                height: side as usize,
            },
            radius: RADIUS,
            surface: fill,
            target,
            role: Role::Button,
            disabled: false,
        };
        self.icon_button(canvas, scale, (sign, self.theme.dim), ghost, false);
        self.tip(target, tip);
    }

    /// Подпись `text` начертанием `face` с правым краем `right` посередине строки с верхом
    /// `y` и высотой `height`: счётчик, клавиша, пометка. Возвращает её левый край; пустая
    /// подпись не рисуется.
    pub(in crate::paint) fn row_aside(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (face, text): (Face, &str),
        (right, y, height): (f32, i32, usize),
        color: u32,
    ) -> f32 {
        if text.is_empty() {
            return right;
        }
        let left = right - self.measure(face, text, scale);
        let at = (left, face.centered(y, height, scale));
        self.write(canvas, scale, face, text, at, color);

        left
    }

    /// Надпись пустого списка `text` посередине между `sides` в первой строке с верхом `top`
    /// и высотой `row`.
    pub(in crate::paint) fn list_empty(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (sides, top, row): ((f32, f32), i32, usize),
        text: &str,
    ) {
        let width = self.measure(Face::Body, text, scale);
        let at = (
            sides.0 + ((sides.1 - sides.0 - width) / 2.0).max(0.0),
            Face::Body.centered(top, row, scale),
        );
        self.write(canvas, scale, Face::Body, text, at, self.theme.dim);
    }
}

/// Сколько символов строки пропустить слева, чтобы найденное `found` поместилось в `room`
/// ячеек вместе с десятком символов после него; начало найденного не пропускается.
fn skip(found: (usize, usize), room: usize) -> usize {
    if found.1 <= room {
        return 0;
    }

    (found.1 + 10).saturating_sub(room).min(found.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_in_row_stays_within_its_room() {
        let mut painter = Painter::new();
        let width = 400;
        let mut pixels = vec![0; width * 30];
        let canvas = &mut crate::paint::tests::whole(&mut pixels, width);
        let cell = painter.measure(Face::Mono, "0", 1.0);
        let text = "x".repeat(200);
        let room = 20.5 * cell;
        let wrote = painter.code_in_row(canvas, 1.0, (&text, &[], (150, 153)), (0.0, 0), room);
        assert!(wrote <= room, "{wrote} > {room}");
        assert!(wrote > room - cell);
    }

    #[test]
    fn far_match_shifts_the_line_into_view() {
        assert_eq!(skip((5, 10), 80), 0);
        assert_eq!(skip((100, 110), 80), 40);
        // Найденное длиннее места: видно его начало.
        assert_eq!(skip((100, 300), 80), 100);
        assert_eq!(crate::util::byte("аб", 1), 2);
    }

    #[test]
    fn visible_rows_follow_the_fractional_top_and_stop_at_the_end() {
        let rows: Vec<_> = visible_rows(0.0, 10, 30, 100).collect();
        assert_eq!(rows, [(0, 0), (1, 10), (2, 20)]);
        // Сдвинутый на полстроки список показывает ещё одну строку снизу.
        let rows: Vec<_> = visible_rows(1.5, 10, 30, 100).collect();
        assert_eq!(rows, [(1, -5), (2, 5), (3, 15), (4, 25)]);
        assert_eq!(visible_rows(98.0, 10, 30, 100).count(), 2);
        assert_eq!(visible_rows(0.0, 10, 30, 0).count(), 0);
    }

    #[test]
    fn rows_of_the_list_part_are_hit_at_the_fractional_top_and_cut_by_the_part() {
        let mut painter = Painter::new();
        let width = 100;
        let mut pixels = vec![0; width * 80];
        let mut canvas = crate::paint::tests::whole(&mut pixels, width);
        let list = &mut list_part(&mut canvas, 20, 30);
        for (index, y) in visible_rows(1.5, 10, 30, 100) {
            let place = Rect {
                left: 0.0,
                top: y,
                width: width as f32,
                height: 10,
            };
            let row = ListRow {
                hit: place,
                fill: place,
                target: Target::Line(index),
                role: Role::Item,
                mark: Mark::Plain,
                under: ListSurface::Raised,
            };
            painter.list_row(list, 1.0, row);
        }
        let at = |y| painter.hits().at((50.0, y)).map(|hit| hit.target);
        // Верх на 1.5 строки: строка 1 видна нижней половиной, над частью и под ней - мимо.
        assert_eq!(at(18.0), None);
        assert_eq!(at(22.0), Some(Target::Line(1)));
        assert_eq!(at(26.0), Some(Target::Line(2)));
        assert_eq!(at(49.0), Some(Target::Line(4)));
        assert_eq!(at(51.0), None);
    }

    #[test]
    fn row_fills_picked_shown_and_hovered_by_its_surface_and_leaves_its_place() {
        let mut painter = Painter::new();
        let theme = painter.theme;
        let (width, height) = (100, 60);
        let mut pixels = vec![0; width * height];
        let mut canvas = crate::paint::tests::whole(&mut pixels, width);
        let place = |top| Rect {
            left: 0.0,
            top,
            width: width as f32,
            height: 20,
        };
        let row = |top, mark, under| ListRow {
            hit: place(top),
            fill: place(top),
            target: Target::Line(top as usize),
            role: Role::Item,
            mark,
            under,
        };
        let ink = painter.list_row(&mut canvas, 1.0, row(0, Mark::Picked, ListSurface::Raised));
        assert_eq!(ink.faint, theme.muted);
        assert_eq!(ink.fill, blend(theme.raised, theme.accent, PICKED));
        let ink = painter.list_row(&mut canvas, 1.0, row(20, Mark::Shown, ListSurface::Frame));
        assert_eq!((ink.faint, ink.fill), (theme.dim, theme.shown));
        let ink = painter.list_row(&mut canvas, 1.0, row(40, Mark::Plain, ListSurface::Inset));
        assert_eq!(ink.fill, theme.inset);
        assert_eq!(pixels[50 * width + 50], 0);
        let hit = painter.hits().at((50.0, 45.0)).map(|hit| hit.target);
        assert_eq!(hit, Some(Target::Line(40)));
        // Под указателем - подложка наведения, выбор при этом не двигается.
        painter.hover = Target::Line(40);
        let mut canvas = crate::paint::tests::whole(&mut pixels, width);
        let ink = painter.list_row(&mut canvas, 1.0, row(40, Mark::Plain, ListSurface::Inset));
        assert_eq!(ink.fill, blend(theme.inset, theme.text, FILL_HOVER));
        assert_eq!(pixels[50 * width + 50], ink.fill);
        assert_eq!(painter.picked_fill(ListSurface::Frame), theme.picked);
    }
}
