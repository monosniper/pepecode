//! Что показывает раздел "Клавиши" экрана настроек и где стоят его строки. Сверху закреплены поле
//! поиска с переключателем поиска по нажатию, сегменты и "Сбросить все". Под чертой - действия
//! группами: имя, плашки сочетаний, кнопки "+" и "↺" у выбранной строки и у той, что под
//! указателем. Окошко записи описано в `popup`.

use crate::draw::{
    ChipState, PixelRect,
    parts::settings::{
        keys::popup::RecordPopup,
        layout::SettingsColumns,
        view::{BODY_TOP, COLUMN, CONTROL, GROUP_GAP, GROUP_HEAD, PINNED_GAP, SETTING_ROW_HEIGHT},
    },
};

/// Высота поля поиска (она же - сторона переключателя рядом), промежуток между ними, промежуток до
/// сегментов, поля внутри поля поиска.
pub(crate) const SEARCH: f32 = 32.0;
pub(crate) const SEARCH_GAP: f32 = 8.0;
pub(crate) const SEGMENTS_GAP: f32 = 12.0;
pub(crate) const SEARCH_PAD: f32 = 10.0;
/// Промежуток между плашками строки и место под две кнопки строки (24 и 4).
pub(crate) const CHIP_GAP: f32 = 6.0;
pub(crate) const BUTTON: f32 = 24.0;
pub(crate) const BUTTONS: f32 = 2.0 * BUTTON + 4.0;
/// Верх надписи пустого списка.
pub(crate) const EMPTY_TOP: f32 = 48.0;

/// Что показывает вкладка "Клавиши".
#[derive(Clone, Debug, PartialEq)]
pub struct KeysView {
    pub search: KeySearch,
    /// Включён поиск по нажатию.
    pub searches_by_key_press: bool,
    /// Подписи сегментов и номер включённого.
    pub segments: Vec<String>,
    pub segment: usize,
    /// Есть ли изменённые действия: если нет, "Сбросить все" отключена.
    pub can_reset: bool,
    pub lines: Vec<KeyLineView>,
    /// Выбранная строка - номер в `lines`.
    pub selected: Option<usize>,
    /// Надпись пустого списка.
    pub empty: String,
    pub popup: Option<RecordPopup>,
}

/// Что ищет поле поиска.
#[derive(Clone, Debug, PartialEq)]
pub enum KeySearch {
    /// Набранный текст, курсор (`None` - поле не в фокусе) и выделение номерами символов.
    Text {
        text: String,
        caret: Option<usize>,
        selection: Option<(usize, usize)>,
        /// Неподтверждённый текст IME.
        preedit: Option<(usize, usize)>,
    },
    /// Поиск по нажатию: нажатое сочетание; `None` - его ещё ждут.
    Press(Option<String>),
}

/// Строка списка.
#[derive(Clone, Debug, PartialEq)]
pub enum KeyLineView {
    /// Группа действий: имя и где действуют её сочетания.
    Group {
        name: String,
        context: String,
    },
    Act(KeyRow),
}

/// Действие в списке.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyRow {
    pub name: String,
    /// Номера символов имени, совпавших с поиском.
    pub letters: Vec<usize>,
    /// Изменено пользователем: имя цвета `accent`, есть кнопка "↺".
    pub is_changed: bool,
    /// Ошибка в строке файла настроек про это действие.
    pub problem: Option<String>,
    pub chips: Vec<KeyChipView>,
}

/// Плашка сочетания.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyChipView {
    pub label: String,
    pub state: ChipState,
    /// Подсказка у перекрытой или занятой плашки.
    pub tooltip: Option<String>,
}

/// Что во вкладке "Клавиши" под указателем. Номера - строка списка (`KeysView::lines`) и плашка в
/// ней.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySpot {
    /// Переключатель поиска по нажатию.
    ByPress,
    Segment(usize),
    ResetAll,
    Row(usize),
    /// Значок ошибки файла настроек у строки.
    Problem(usize),
    Chip(usize, usize),
    /// Крестик плашки.
    Remove(usize, usize),
    /// "+" строки.
    Add(usize),
    /// "↺" строки.
    Reset(usize),
    /// Плашка, её крестик и "+" в окошке записи.
    PopupChip(usize),
    PopupRemove(usize),
    PopupAdd,
    /// Пустое место окошка записи: нажатия оно дальше не пропускает.
    PopupBody,
    Cancel,
    Confirm,
}

/// Высота закреплённого верха вкладки вместе с полем сверху и `PINNED_GAP` снизу.
pub(crate) fn header_height(scale: f32) -> f32 {
    (BODY_TOP + SEARCH + SEGMENTS_GAP + CONTROL + PINNED_GAP) * scale
}

/// Верх и высота каждой строки списка от верха колонки и высота всей колонки вместе с полем снизу.
pub(crate) fn line_rows(view: &KeysView, scale: f32) -> (Vec<(f32, f32)>, f32) {
    let mut next_top = 0.0;
    let rows = view.lines.iter().map(|line| {
        let (gap, height) = match line {
            KeyLineView::Group { .. } => (GROUP_GAP, GROUP_HEAD),
            KeyLineView::Act(_) => (0.0, SETTING_ROW_HEIGHT),
        };
        next_top += gap * scale;
        let row = (next_top, height * scale);
        next_top += height * scale;
        row
    });
    let rows: Vec<(f32, f32)> = rows.collect();
    let total_height = match rows.is_empty() {
        true => (EMPTY_TOP + SETTING_ROW_HEIGHT) * scale,
        false => next_top + BODY_TOP * scale,
    };

    (rows, total_height)
}

/// Левый край и ширина колонки вкладки.
pub(crate) fn column_edges(frame: SettingsColumns, scale: f32) -> (f32, f32) {
    (frame.left, frame.column.min(COLUMN * scale))
}

/// Высота прокручиваемого списка вкладки `view` и видимой его части на экране настроек `rect`.
pub fn keys_extent(scale: f32, view: &KeysView, rect: PixelRect) -> (f32, f32) {
    let frame = crate::draw::parts::settings::layout::settings_columns(rect.width, scale);

    (
        line_rows(view, scale).1,
        rect.height as f32 - frame.body - header_height(scale),
    )
}

/// Для каждой строки - какой отрезок списка должен быть виден, чтобы она была видна целиком, с
/// полями 8.
pub fn keys_spans(scale: f32, view: &KeysView) -> impl Iterator<Item = (f32, f32)> {
    let (rows, _) = line_rows(view, scale);

    rows.into_iter()
        .map(move |(top, height)| (top - 8.0 * scale, top + height + 8.0 * scale))
}
