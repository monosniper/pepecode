//! Раздел "Клавиши" экрана настроек: закреплённый верх (поле поиска с переключателем поиска по
//! нажатию, сегменты, "Сбросить все"), под чертой - действия группами: имя, плашки сочетаний,
//! кнопки "+" и "↺" у выбранной и наведённой строки; окошко записи у плашки
//! (`popup`).

use crate::draw::{
    ChipState, PixelRect,
    parts::settings::{
        keys::popup::RecordPopup,
        layout::SettingsColumns,
        view::{BODY_TOP, COLUMN, CONTROL, GROUP_GAP, GROUP_HEAD, PINNED_GAP, SETTING_ROW_HEIGHT},
    },
};

/// Поле поиска и переключатель рядом, их промежуток; промежуток до сегментов; поля значка в поле.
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

/// Вкладка "Клавиши" для отрисовки.
pub struct KeysView {
    pub search: KeySearch,
    /// Включён поиск по нажатию.
    pub searches_by_key_press: bool,
    /// Подписи сегментов и номер включённого.
    pub segments: Vec<String>,
    pub segment: usize,
    /// Есть изменённые действия: без них "Сбросить все" отключена.
    pub changed: bool,
    pub lines: Vec<KeyLineView>,
    /// Выбранная строка - номер в `lines`.
    pub selected: Option<usize>,
    /// Надпись пустого списка.
    pub empty: String,
    pub popup: Option<RecordPopup>,
}

/// Что в поле поиска.
pub enum KeySearch {
    /// Набранное: текст, курсор (`None` - поле не в фокусе) и выделение, номера символов.
    Text {
        text: String,
        caret: Option<usize>,
        selection: Option<(usize, usize)>,
    },
    /// Поиск по нажатию: нажатое сочетание; `None` - ждёт нажатия.
    Press(Option<String>),
}

/// Строка списка.
pub enum KeyLineView {
    /// Группа действий: имя и где действуют её сочетания.
    Group {
        name: String,
        context: String,
    },
    Act(KeyRow),
}

/// Действие в списке.
pub struct KeyRow {
    pub name: String,
    /// Номера символов имени, совпавших с поиском.
    pub letters: Vec<usize>,
    /// Изменено пользователем: имя цветом `accent`, кнопка "↺".
    pub changed: bool,
    /// Ошибка строки файла настроек об этом действии.
    pub problem: Option<String>,
    pub chips: Vec<KeyChipView>,
}

/// Плашка сочетания для отрисовки.
pub struct KeyChipView {
    pub label: String,
    pub state: ChipState,
    /// Подсказка у перекрытой или занятой.
    pub tooltip: Option<String>,
}

/// Место во вкладке "Клавиши". Номера - строка списка (`KeysView::lines`) и плашка в ней.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySpot {
    /// Переключатель поиска по нажатию.
    ByPress,
    Segment(usize),
    ResetAll,
    Row(usize),
    /// Значок ошибки файла у строки.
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
    Cancel,
    Confirm,
}

/// Высота закреплённого верха вкладки с полем сверху и `PINNED_GAP` снизу.
pub(crate) fn pinned(scale: f32) -> f32 {
    (BODY_TOP + SEARCH + SEGMENTS_GAP + CONTROL + PINNED_GAP) * scale
}

/// Верх и высота каждой строки списка от верха колонки и высота всей колонки с полем снизу.
pub(crate) fn plan(view: &KeysView, scale: f32) -> (Vec<(f32, f32)>, f32) {
    let mut y = 0.0;
    let places = view.lines.iter().map(|line| {
        let (gap, tall) = match line {
            KeyLineView::Group { .. } => (GROUP_GAP, GROUP_HEAD),
            KeyLineView::Act(_) => (0.0, SETTING_ROW_HEIGHT),
        };
        y += gap * scale;
        let place = (y, tall * scale);
        y += tall * scale;
        place
    });
    let places: Vec<(f32, f32)> = places.collect();
    let total = match places.is_empty() {
        true => (EMPTY_TOP + SETTING_ROW_HEIGHT) * scale,
        false => y + BODY_TOP * scale,
    };

    (places, total)
}

/// Левый край и ширина колонки вкладки.
pub(crate) fn column(frame: SettingsColumns, scale: f32) -> (f32, f32) {
    (frame.left, frame.column.min(COLUMN * scale))
}

/// Высота прокручиваемого списка вкладки `view` и видимая его часть на экране настроек `rect`.
pub fn keys_extent(scale: f32, view: &KeysView, rect: PixelRect) -> (f32, f32) {
    let frame = crate::draw::parts::settings::layout::settings_columns(rect.width, scale);

    (
        plan(view, scale).1,
        rect.height as f32 - frame.body - pinned(scale),
    )
}

/// Отрезок списка, видный целиком, когда видна строка `line` с полями 8.
pub fn keys_span(scale: f32, view: &KeysView, line: usize) -> Option<(f32, f32)> {
    let (places, _) = plan(view, scale);
    let (top, tall) = *places.get(line)?;

    Some((top - 8.0 * scale, top + tall + 8.0 * scale))
}
