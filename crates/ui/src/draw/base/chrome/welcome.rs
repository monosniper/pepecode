//! Стартовый экран по доске "Стартовый экран": колонка 680 посередине области редактора -
//! знак и имя, кнопка "Открыть папку" и недавние проекты строками 52. Пустой редактор проекта
//! по доске EmptyEditor: приглушённый знак и сочетания.

use crate::keys::Act;

use crate::draw::base::kit::EmptyItem;
use crate::text::{Text, t};

/// Размеры доски при масштабе 1: колонка 680 с полями 24, отступ сверху 48, знак 88, кнопка
/// 32 через 116 от верха, заголовок списка через 184, строки 52 через 218 (поиска проекта
/// нет), поле снизу 24.
pub(crate) const COLUMN: f32 = 680.0;
pub(crate) const SIDE: f32 = 24.0;
pub(crate) const TOP: f32 = 48.0;
pub(crate) const LOGO: f32 = 88.0;
pub(crate) const BUTTON_TOP: f32 = 116.0;
pub(crate) const BUTTON: f32 = 32.0;
pub(crate) const HEADING_TOP: f32 = 184.0;
pub(crate) const ROWS_TOP: f32 = 218.0;
pub(crate) const ROW: f32 = 52.0;
pub(crate) const BOTTOM: f32 = 24.0;
pub(crate) const OPEN: &str = t(Text::OpenFolder);
pub(crate) const OPEN_KEY: Act = Act::ProjectOpen;

/// Пустой редактор при масштабе 1: знак 56, промежутки между знаком, заголовком и сочетаниями
/// 16, строки сочетаний 18 через 8, колонки через 24.
pub(crate) const QUIET_LOGO: f32 = 56.0;
pub(crate) const EMPTY_GAP: f32 = 16.0;
pub(crate) const KEY_ROW: f32 = 18.0;
pub(crate) const KEY_ROW_GAP: f32 = 8.0;
pub(crate) const KEY_COLUMN_GAP: f32 = 24.0;
/// Сочетания пустого редактора по порядку: пункт, подпись и клавиши.
pub(crate) const EMPTY_KEYS: [(EmptyItem, &str, Act); 2] = [
    (EmptyItem::File, t(Text::FindFile), Act::FindFile),
    (EmptyItem::Grep, t(Text::ProjectSearch), Act::FindProject),
];

/// Левый край текста колонки и верх экрана в области шириной `width`.
pub(crate) fn origin(width: usize, scale: f32) -> (f32, f32) {
    let column = (COLUMN * scale).min(width as f32);

    ((width as f32 - column) / 2.0 + SIDE * scale, TOP * scale)
}

/// Сколько недавних проектов помещается в области высотой `height`.
pub fn welcome_fit(height: usize, scale: f32) -> usize {
    let room = height as f32 - (TOP + ROWS_TOP + BOTTOM) * scale;

    (room / (ROW * scale)).max(0.0) as usize
}
