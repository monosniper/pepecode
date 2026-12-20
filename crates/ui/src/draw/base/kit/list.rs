//! Список - один элемент на все места (окошко веток, поиск файла и по проекту, меню и
//! всплывающие списки, список и дерево панели, недавние проекты, флажки модалки): каркас
//! (часть холста под строки, видимые строки при дробном верхе, надпись пустого списка) и
//! строка (место в карте кадра, подложка выбранной и под указателем от поверхности под
//! списком, значок, подпись справа, цвет второстепенного текста), подвал с клавишами.

use crate::draw::base::rows_from;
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
pub const FOOT: f32 = 28.0;
pub(crate) const FOOT_PAD: f32 = 12.0;
pub(crate) const FOOT_GAP: f32 = 12.0;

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
