//! Список - один элемент на все места (окошко веток, поиск файла и по проекту, меню и
//! всплывающие списки, список и дерево панели, недавние проекты, флажки модалки): каркас
//! (часть холста под строки, видимые строки при дробном верхе, надпись пустого списка) и
//! строка (место в карте кадра, подложка выбранной и под указателем от поверхности под
//! списком, значок, подпись справа, цвет второстепенного текста), подвал с клавишами.

use super::{Canvas, Icon, Size, Target, blend, hits::Role};
use crate::draw::base::{FILL_HOVER, Face, Painter, Rect, rows_from, size};
use crate::text::{Text, t};

/// Доля `accent` поверх поверхности у выбранной строки (`snout-row`).
pub(crate) const PICKED: u32 = 0x29;
/// Ячейка значка в начале строки и промежуток после неё при масштабе 1.
pub(crate) const SIGN: f32 = 16.0;
pub(crate) const SIGN_GAP: f32 = 8.0;
/// Строка выше этой (при масштабе 1) скруглена `TALL_RADIUS`, остальные - `RADIUS`.
pub(crate) const TALL: f32 = 32.0;
pub(crate) const RADIUS: f32 = 4.0;
pub(crate) const TALL_RADIUS: f32 = 6.0;
/// Кнопка строки при масштабе 1: сторона и место под ней с промежутком до текста.
pub(crate) const ROW_BUTTON: f32 = 24.0;
pub const ROW_BUTTON_ROOM: f32 = 32.0;
/// Надпись пустого списка, если место не даёт своей.
pub const NOTHING: &str = t(Text::NothingFound);

/// Поверхность под списком: от неё считаются подложки строк.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ListSurface {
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
pub enum Mark {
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
pub(crate) struct ListRow {
    pub(crate) hit: Rect,
    pub(crate) fill: Rect,
    pub(crate) target: Target,
    pub(crate) role: Role,
    pub(crate) mark: Mark,
    pub(crate) under: ListSurface,
}

/// Цвета строки после подложки: второстепенный текст и цвет под содержимым строки.
#[derive(Clone, Copy)]
pub(crate) struct RowColors {
    pub(crate) faint: u32,
    pub(crate) fill: u32,
}

/// Видимые строки списка из `count` строк высотой `row` в полосе высотой `height` при
/// дробном верхе `top` (в строках): номер строки и её верх от верха полосы.
pub fn visible_rows(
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
pub(crate) fn list_part<'a>(canvas: &'a mut Canvas, top: i32, height: usize) -> Canvas<'a> {
    let width = canvas.area.width;

    canvas.part(0, top.max(0) as usize, width, height)
}

/// Подвал списка (`pc-list-foot`): высота, поля, промежуток между пунктами.
pub const FOOT: f32 = 28.0;
pub(crate) const FOOT_PAD: f32 = 12.0;
pub(crate) const FOOT_GAP: f32 = 12.0;

impl Painter {
    /// Рисует подвал списка в полосе `rect`: волосяная черта сверху, слева клавиши с
    /// подписями, справа `aside`.
    pub(crate) fn list_foot(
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
    pub(crate) fn picked_fill(&self, under: ListSurface) -> u32 {
        match under {
            ListSurface::Frame => self.theme.picked,
            _ => blend(self.under_color(under), self.theme.accent, PICKED),
        }
    }

    /// Подложка строки под указателем на поверхности `under` (`fill-hover`).
    pub(crate) fn hover_fill(&self, under: ListSurface) -> u32 {
        blend(self.under_color(under), self.theme.text, FILL_HOVER)
    }

    /// Строка списка `row`: оставляет место в карте кадра и рисует подложку - выбранной,
    /// показанной или под указателем (наведение подсвечивает строку, выбор не двигает).
    pub(crate) fn list_row(&mut self, canvas: &mut Canvas, scale: f32, row: ListRow) -> RowColors {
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
                    (radius * scale, crate::draw::base::size(1.0, scale) as f32),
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
    pub(crate) fn row_icon(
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

    /// Подпись `text` начертанием `face` с правым краем `right` посередине строки с верхом
    /// `y` и высотой `height`: счётчик, клавиша, пометка. Возвращает её левый край; пустая
    /// подпись не рисуется.
    pub(crate) fn row_aside(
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
    pub(crate) fn list_empty(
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
pub(crate) fn skip(found: (usize, usize), room: usize) -> usize {
    if found.1 <= room {
        return 0;
    }

    (found.1 + 10).saturating_sub(room).min(found.0)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
