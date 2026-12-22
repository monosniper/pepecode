//! Строки списков: подложка, значок, подпись справа, кнопка строки, строка кода, подвал.

use super::{GhostButton, Painter};
use crate::{
    draw::{FILL_HOVER, Face, Icon, LineColors, Rect, Size, canvas::blend, code::rows_from},
    keys::KeyAction,
    syntax::Span,
    text::{UiText, t},
    util::byte,
};

/// Подложка строки списка.
#[derive(Clone, Copy)]
pub struct RowBackground {
    pub rect: Rect,
    pub mark: RowState,
    /// Под указателем.
    pub hovered: bool,
    pub surface: Surface,
}

/// Цвета строки на её подложке: второстепенный текст и сама подложка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowColors {
    pub faint: u32,
    pub fill: u32,
}

impl Painter<'_> {
    fn surface(&self, under: Surface) -> u32 {
        let theme = &self.style.theme;
        match under {
            Surface::Raised => theme.raised,
            Surface::Chrome => theme.chrome,
            Surface::Background => theme.background,
            Surface::Inset => theme.inset,
        }
    }

    /// Подложка строки: выбранной, показанной, под указателем.
    pub fn row(&mut self, row: RowBackground) -> RowColors {
        let theme = &self.style.theme;
        let under = self.surface(row.surface);
        let fill = match (row.mark, row.surface) {
            (RowState::Selected | RowState::Drop, Surface::Chrome) => Some(theme.picked),
            (RowState::Selected | RowState::Drop, _) => {
                Some(blend(under, theme.accent, SELECTED_ALPHA))
            }
            (RowState::Shown, Surface::Chrome) => Some(theme.shown),
            _ if row.hovered => Some(blend(under, theme.text, FILL_HOVER)),
            _ => None,
        };
        let rect = row.rect;
        if let Some(fill) = fill {
            let radius = match rect.height as f32 > self.scaled(TALL) {
                true => self.scaled(TALL_RADIUS),
                false => self.scaled(RADIUS),
            };
            let (edges, place) = ((rect.left, rect.right()), (rect.top, rect.height));
            match row.mark {
                RowState::Drop => {
                    let ring = self.style.scale.size(1.0) as f32;
                    self.bordered_rect(edges, place, (radius, ring), (theme.accent, fill));
                }
                _ => self.out.round(edges, place, radius, fill),
            }
        }
        let faint = match row.mark {
            RowState::Selected => theme.muted,
            _ => theme.dim,
        };

        RowColors {
            faint,
            fill: fill.unwrap_or(under),
        }
    }

    /// Значок в начале строки с верхом `y`; возвращает левый край подписи за ним.
    pub fn row_icon(&mut self, icon: Icon, (x, y, height): (f32, i32, usize), color: u32) -> f32 {
        let left = x + (self.scaled(SIGN) - self.style.scale.icon(Size::S16)) / 2.0;
        self.icon(icon, Size::S16, (left, y, height), color);

        x + self.scaled(SIGN + SIGN_GAP)
    }

    /// Подпись у правого края `right` строки; возвращает её левый край.
    pub fn row_aside(
        &mut self,
        (face, text): (Face, &str),
        (right, y, height): (f32, i32, usize),
        color: u32,
    ) -> f32 {
        if text.is_empty() {
            return right;
        }
        let left = right - self.width(face, text);
        let at = (left, self.style.scale.centered(face, y, height));
        self.write(face, text, at, color);

        left
    }

    /// Место кнопки у правого края `right` строки `row`.
    pub fn row_button_at(&self, row: Rect, right: f32) -> Rect {
        let side = self.scaled(ROW_BUTTON);

        Rect {
            left: right - side,
            top: row.top + (row.height as i32 - side as i32) / 2,
            width: side,
            height: side as usize,
        }
    }

    /// Кнопка-значок строки на её подложке `fill`.
    pub fn row_button(&mut self, icon: Icon, rect: Rect, (fill, hovered): (u32, bool)) {
        let ghost = GhostButton {
            rect,
            radius: RADIUS,
            surface: fill,
            hovered,
            is_on: false,
            disabled: false,
        };
        self.icon_button((icon, self.style.theme.dim), ghost);
    }

    /// Надпись пустого списка посередине между `sides` в строке с верхом `top`.
    pub fn list_empty(&mut self, (sides, top, row): ((f32, f32), i32, usize), text: &str) {
        let width = self.width(Face::Body, text);
        let left = sides.0 + ((sides.1 - sides.0 - width) / 2.0).max(0.0);
        let at = (left, self.style.scale.centered(Face::Body, top, row));
        self.write(Face::Body, text, at, self.style.theme.dim);
    }

    /// Подвал списка: черта, слева клавиши с подписями, справа `aside`.
    pub fn list_foot(&mut self, rect: Rect, keys: &[(KeyAction, &str)], aside: &str) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let hair = self.raised_hair();
        let edges = (rect.left, rect.right());
        self.out.fill(edges, rect.top, scale.size(1.0), hair);
        let top = scale.centered(Face::Caption, rect.top, rect.height);
        let mut x = rect.left + self.scaled(FOOT_PAD);
        for &(key, text) in keys {
            let wrote = self.kbd(key, (x, rect.top, rect.height), None);
            if wrote == 0.0 {
                continue;
            }
            x += wrote + self.scaled(4.0);
            x += self.write(Face::Caption, text, (x, top), theme.dim) + self.scaled(FOOT_GAP);
        }
        let right = rect.right() - self.scaled(FOOT_PAD) - self.width(Face::Caption, aside);
        self.write(Face::Caption, aside, (right, top), theme.dim);
    }

    /// Строка кода не шире `room`: участки подсветки в байтах, найденное в символах - на
    /// подложке и видно всегда. Возвращает занятую ширину.
    pub fn code_in_row(
        &mut self,
        (text, spans, found): (&str, &[Span], (usize, usize)),
        (x, top): (f32, i32),
        room: f32,
    ) -> f32 {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let cell = self.width(Face::Mono, "0").max(1.0);
        let fits = (room / cell).max(0.0) as usize;
        let skip = hidden_prefix_len(found, fits);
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
            let edges = (x + from as f32 * cell, x + to as f32 * cell);
            let place = (top, scale.line(Face::Mono));
            self.out.round(edges, place, self.scaled(2.0), theme.found);
        }
        let line = self.fonts.lay(Face::Mono, &shown, scale);
        let tint = LineColors {
            spans: spans.into(),
            base: byte(text, skip),
        };
        self.out.code(&line, (x, top), theme.text, Some(tint));

        line.width()
    }
}

/// Доля `accent` поверх поверхности у выбранной строки (`snout-row`).
pub(crate) const SELECTED_ALPHA: u32 = 0x29;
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
pub const EMPTY_LIST_TEXT: &str = t(UiText::NothingFound);

/// Поверхность под списком: от неё считаются подложки строк.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Surface {
    /// Окошко, меню (`raised`).
    Raised,
    /// Панель файлов на фоне окна: выбранная и показанная строки - цвета темы `picked`, `shown`.
    Chrome,
    /// Фон окна: стартовый экран.
    Background,
    /// Вдавленная рамка: список флажков окошка.
    Inset,
}

/// Отметка строки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowState {
    Plain,
    /// Выбранная клавишами.
    Selected,
    /// Файл показанной вкладки в дереве без фокуса.
    Shown,
    /// Папка, в которую ляжет перетаскиваемое: подложка выбранной в кольце `accent`.
    Drop,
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

/// Подвал списка (`pc-list-foot`): высота, поля, промежуток между пунктами.
pub const LIST_FOOTER_HEIGHT: f32 = 28.0;
pub(crate) const FOOT_PAD: f32 = 12.0;
pub(crate) const FOOT_GAP: f32 = 12.0;

/// Сколько символов строки пропустить слева, чтобы найденное `found` поместилось в `room`
/// ячеек вместе с десятком символов после него; начало найденного не пропускается.
pub(crate) fn hidden_prefix_len(found: (usize, usize), room: usize) -> usize {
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
        assert_eq!(hidden_prefix_len((5, 10), 80), 0);
        assert_eq!(hidden_prefix_len((100, 110), 80), 40);
        // Найденное длиннее места: видно его начало.
        assert_eq!(hidden_prefix_len((100, 300), 80), 100);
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
