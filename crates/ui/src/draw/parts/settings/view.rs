//! Экран настроек посреди окна по доскам "Настройки": затемнение, окно с тенью не больше
//! 1100x760 с полями до края окна; слева разделы и файл настроек, справа шапка раздела и
//! группы по ширине экрана настроек: карточки тем и стилей, короткие переключатели
//! сеткой в 1-4 колонки, строки 32 в рамке колонкой не шире 760 с полями, кнопками и сегментами;
//! раздел "Клавиши" - своим видом (`keys`). Подписи - Onest по измеренной ширине.

use crate::draw::{
    InputView, PixelRect,
    parts::settings::{
        keys::view::{KeySpot, KeysView},
        layout::{setting_row_layouts, settings_columns},
    },
};

/// Чем управляет строка экрана.
pub enum Control {
    /// Заголовок группы: подпись и пояснение рядом.
    Group,
    /// Пояснение под группой мелким текстом.
    Note,
    /// Переключатель.
    Toggle(bool),
    /// Переключатель коротким пунктом: подряд идущие встают сеткой.
    Tile(bool),
    /// Поле со значением: щелчок или Enter - изменить.
    Value(String),
    /// Кнопка с надписью.
    Button(String),
    /// Значение с кнопками "−" и "+" и отключены ли они: значение на пределе.
    Stepper(String, [bool; 2]),
    /// Сегменты и номер включённого.
    Segments(Vec<String>, usize),
    /// Значок "на месте" (галочка) или "не хватает" (предупреждение); нажимается вся строка.
    StatusIcon(bool),
    /// Карточки тем или стилей и номер выбранной.
    Cards(Vec<Card>, usize),
}

/// Карточка темы или стиля подсветки.
#[derive(Debug, Clone)]
pub struct Card {
    pub name: String,
    /// Пояснение справа от имени ("тёмная", "Helix").
    pub note: String,
    pub background: u32,
    /// Цвет фона окна у темы: у карточки темы - её панель.
    pub chrome: u32,
    pub text: u32,
    /// Строки образца: куски со своими цветами. У карточки стиля - код, у карточки темы -
    /// полосы длиной в кусок.
    pub sample: Vec<Vec<(&'static str, u32)>>,
    /// Карточка стиля (образец - код), а не темы.
    pub code: bool,
}

/// Строка экрана настроек.
pub struct SettingRow<A = ()> {
    pub label: String,
    /// Пояснение под подписью (у группы - рядом).
    pub caption: String,
    pub control: Control,
    /// Что делает строка: его разбирает экран настроек, отрисовке оно не нужно.
    pub action: A,
}

/// Что на экране настроек стоит под точкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPart {
    Section(usize),
    /// Строка раздела и часть в ней.
    Row(usize, Option<RowPart>),
    /// Кнопка закрытия в шапке.
    Close,
    /// Путь файла настроек внизу разделов.
    File,
    /// Затемнение вокруг экрана настроек.
    Outside,
    /// Шапка: за неё экран настроек тянут.
    Head,
    /// Место вкладки "Клавиши".
    Keys(KeySpot),
}

/// Часть строки раздела.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowPart {
    /// Карточка или сегмент с этим номером.
    Pick(usize),
    /// "−" у значения.
    Less,
    /// "+" у значения.
    More,
}

/// Содержимое раздела: строки или вкладка "Клавиши" со своим видом.
pub enum Body<'a, A> {
    Rows(&'a [SettingRow<A>]),
    Keys(&'a KeysView),
}

/// Экран настроек для отрисовки: разделы и выбранный, содержимое раздела и выбранная строка,
/// сдвиг колонки, путь файла настроек.
pub struct SettingsView<'a, A> {
    pub sections: &'a [&'a str],
    pub section: usize,
    pub body: Body<'a, A>,
    /// Сколько первых строк закреплено над прокручиваемой колонкой.
    pub pinned: usize,
    pub selected: usize,
    /// Сдвиг колонки вверх, в пикселях.
    pub scroll: f32,
    pub file: &'a str,
    /// Правка значения выбранной строки: текст, курсор и выделение её поля.
    pub editing: Option<InputView<'a>>,
    /// Сдвиг экрана настроек от места посреди окна, в пикселях.
    pub shift: (f32, f32),
}

/// Размеры по макету при масштабе 1: разделы 272 (строка 24, поля 12 и 8), подвал разделов
/// 68, шапка 36, поля содержимого 24/32, колонка строк не шире 760, строка 32 с полями 12,
/// пункт сетки 28 шириной 240-340 через 12 и 2, не больше 4 в ряду, промежуток групп 24,
/// карточки тем 134x158 и стилей 181x148 через 12.
pub(crate) const NAV: f32 = 272.0;
/// Экран настроек не больше 1100x760, поля до края окна 24.
pub(crate) const MODAL: (f32, f32) = (1100.0, 760.0);
pub(crate) const MODAL_MARGIN: f32 = 24.0;
pub(crate) const NAV_PAD: f32 = 12.0;
pub(crate) const NAV_ROW: f32 = 24.0;
pub(crate) const NAV_TOP: f32 = 46.0;
pub(crate) const FOOTER_HEIGHT: f32 = 68.0;
pub(crate) const HEADER_HEIGHT: f32 = 36.0;
pub(crate) const BODY_TOP: f32 = 24.0;
pub(crate) const BODY_SIDE: f32 = 32.0;
/// Поле под закреплёнными строками раздела до черты.
pub(crate) const PINNED_GAP: f32 = 12.0;
pub(crate) const COLUMN: f32 = 760.0;
/// Высота строки настроек при масштабе 1.
pub const SETTING_ROW_HEIGHT: f32 = 32.0;
pub(crate) const ROW_PAD: f32 = 12.0;
pub(crate) const TILE: f32 = 28.0;
pub(crate) const TILE_WIDTH: (f32, f32) = (240.0, 340.0);
pub(crate) const TILE_GAP: (f32, f32) = (12.0, 2.0);
pub(crate) const TILES: usize = 4;
pub(crate) const GROUP_GAP: f32 = 24.0;
pub(crate) const GROUP_HEAD: f32 = 26.0;
pub(crate) const NOTE: f32 = 20.0;
pub(crate) const THEME_CARD: (f32, f32) = (134.0, 158.0);
pub(crate) const STYLE_CARD: (f32, f32) = (181.0, 148.0);
pub(crate) const CARD_GAP: f32 = 12.0;
/// Высота контрола в строке (`control-sm`), переключатель 28x16, поле не уже 120, значение с кнопками 100.
pub(crate) const CONTROL: f32 = 24.0;
pub(crate) const SWITCH: (f32, f32) = (28.0, 16.0);
pub(crate) const VALUE_MIN: f32 = 120.0;
pub(crate) const STEPPER: f32 = 100.0;
pub(crate) const CONTROL_PAD: f32 = 12.0;

/// Высота прокручиваемой колонки раздела (строки после `pinned` закреплённых) и видимая её часть:
/// по ним ограничивается сдвиг.
pub fn form_extent<A>(
    scale: f32,
    (rows, pinned): (&[SettingRow<A>], usize),
    rect: PixelRect,
) -> (f32, f32) {
    let frame = settings_columns(rect.width, scale);
    let (head, rest) = rows.split_at(pinned.min(rows.len()));

    (
        setting_row_layouts(rest, frame.column, scale).1,
        rect.height as f32 - frame.body - pinned_height(head, frame.column, scale),
    )
}

/// Отрезок прокручиваемой колонки, видный целиком, когда видна строка `selected` с полями 8;
/// у закреплённой строки - `None`.
pub fn form_span<A>(
    scale: f32,
    (rows, pinned, selected): (&[SettingRow<A>], usize, usize),
    rect: PixelRect,
) -> Option<(f32, f32)> {
    let frame = settings_columns(rect.width, scale);
    let (placed, _) = setting_row_layouts(rows.get(pinned..)?, frame.column, scale);
    let row = placed.get(selected.checked_sub(pinned)?)?;

    Some((row.top - 8.0 * scale, row.top + row.height + 8.0 * scale))
}

/// Высота закреплённых строк `head` с полем сверху и `PINNED_GAP` снизу; без них - 0.
pub(crate) fn pinned_height<A>(head: &[SettingRow<A>], column: f32, scale: f32) -> f32 {
    match head.is_empty() {
        true => 0.0,
        false => setting_row_layouts(head, column, scale).1 - (BODY_TOP - PINNED_GAP) * scale,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::draw::parts::settings::layout::settings_area;

    pub(in crate::draw::parts::settings) fn row(control: Control) -> SettingRow {
        SettingRow {
            label: "строка".into(),
            caption: String::new(),
            control,
            action: (),
        }
    }

    #[test]
    fn modal_fits_the_window_with_margins() {
        let area = |width, height, scale| {
            let area = settings_area((width, height), scale);
            (area.left, area.top, area.width, area.height)
        };
        assert_eq!(area(1920, 1080, 1.0), (410, 160, 1100, 760));
        assert_eq!(area(800, 600, 1.0), (24, 24, 752, 552));
        assert_eq!(area(1920, 1080, 2.0), (48, 48, 1824, 984));
        assert_eq!(area(1200, 700, 1.5), (36, 36, 1128, 628));
        assert_eq!(area(30, 30, 1.0).2, 0);
    }

    #[test]
    fn picked_row_span_has_margins_of_8() {
        let rows: Vec<SettingRow> = (0..30).map(|_| row(Control::Toggle(false))).collect();
        let rect = PixelRect {
            left: 0,
            top: 0,
            width: 1150,
            height: 400,
        };
        let (_, view) = form_extent(1.0, (&rows, 0), rect);
        assert_eq!(view, 400.0 - HEADER_HEIGHT);
        let span = |selected| form_span(1.0, (&rows, 0, selected), rect).unwrap();
        assert_eq!(span(0).0, BODY_TOP - 8.0);
        assert_eq!(
            span(10),
            (
                BODY_TOP + 10.0 * SETTING_ROW_HEIGHT - 8.0,
                BODY_TOP + 11.0 * SETTING_ROW_HEIGHT + 8.0
            )
        );
        assert_eq!(span(30 - 1).1, BODY_TOP + 30.0 * SETTING_ROW_HEIGHT + 8.0);
    }
}
