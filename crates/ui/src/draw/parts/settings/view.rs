//! Что показывает экран настроек и его размеры по доскам "Настройки". Окно не больше 1100x760 с
//! полями до края стоит посреди затемнённого окна редактора. Слева разделы и файл настроек, справа
//! шапка раздела и его группы: карточки тем и стилей, короткие переключатели сеткой до 4 в ряду,
//! строки высотой 32 в рамке колонкой не шире 760. У раздела "Клавиши" свой вид (`keys`).

use crate::draw::{
    InputView, PixelRect,
    parts::settings::{
        about::AboutView,
        connections::ConnectionsView,
        keys::view::{KeySpot, KeysView},
        layout::{setting_row_layouts, settings_columns},
    },
};
use crate::text::UiText;

/// Чем управляет строка экрана и как она выглядит.
pub enum Control {
    /// Заголовок группы: подпись и пояснение рядом.
    Group,
    /// Пояснение под группой мелким текстом.
    Note,
    Toggle(bool),
    /// Переключатель в коротком пункте: такие строки, идущие подряд, встают сеткой.
    Tile(bool),
    /// Поле со значением: щелчок или Enter начинает его менять.
    Value(String),
    Button(String),
    /// Значение с кнопками "−" и "+" и отключены ли они: кнопка отключена, когда значение на
    /// пределе.
    Stepper(String, [bool; 2]),
    /// Сегменты и номер включённого.
    Segments(Vec<String>, usize),
    /// Значок "на месте" (галочка) или "не хватает" (предупреждение). Нажать можно всю строку.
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
    /// Цвет фона окна в этой теме: им закрашена панель на карточке.
    pub chrome: u32,
    pub text: u32,
    /// Строки образца: куски, каждый своего цвета. У карточки стиля это код, а у карточки темы -
    /// полосы такой же длины.
    pub sample: Vec<Vec<(&'static str, u32)>>,
    /// Это карточка стиля (образец - код), а не темы.
    pub code: bool,
}

/// Строка экрана настроек.
pub struct SettingRow<A = ()> {
    pub label: String,
    /// Пояснение после подписи.
    pub caption: String,
    pub control: Control,
    /// Что делает строка. Рисованию это не нужно, действие разбирает экран настроек.
    pub action: A,
}

/// Что на экране настроек под точкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPart {
    Section(usize),
    /// Строка раздела и её часть, если под точкой именно часть.
    Row(usize, Option<RowPart>),
    /// Кнопка закрытия в шапке.
    Close,
    /// Путь файла настроек внизу разделов.
    File,
    /// Затемнение вокруг экрана настроек.
    Outside,
    /// Шапка: за неё экран настроек можно тянуть.
    Head,
    /// Что под точкой во вкладке "Клавиши".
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
    /// Ссылка в строке обновления раздела "О программе".
    Link,
}

/// Содержимое раздела: строки, вкладка "Клавиши", раздел "Подключения" или "О программе".
pub enum Body<'a, A> {
    Rows(&'a [SettingRow<A>]),
    Keys(&'a KeysView),
    Connections(&'a ConnectionsView),
    About(&'a AboutView),
}

/// Что показывает экран настроек: разделы и номер выбранного, содержимое раздела и выбранная
/// строка, прокрутка, путь файла настроек.
pub struct SettingsView<'a, A> {
    pub sections: &'a [UiText],
    pub section: usize,
    pub body: Body<'a, A>,
    /// Сколько первых строк закреплено над прокручиваемой колонкой.
    pub pinned_rows: usize,
    pub selected: usize,
    /// Видно ли кольцо фокуса выбранной строки: выбор двигали клавишами (как `:focus-visible`).
    pub focus_visible: bool,
    /// На сколько пикселей прокручена колонка.
    pub scroll: f32,
    pub file: &'a str,
    /// Поле выбранной строки, пока её значение правят.
    pub editing: Option<InputView<'a>>,
}

impl<A> SettingsView<'_, A> {
    /// Выбранная строка, если у неё видно кольцо фокуса; у правимого поля оно видно всегда.
    pub(crate) fn focused(&self) -> Option<usize> {
        (self.focus_visible || self.editing.is_some()).then_some(self.selected)
    }
}

/// Размеры по макету при масштабе 1: колонка разделов 272 (строка 24, поля 12 и 8), подвал разделов
/// 68, шапка 36, поля содержимого 24 и 32, колонка строк не шире 760, строка 32 с полями 12, плитка
/// высотой 28 и шириной 240-340 с промежутками 12 и 2, не больше 4 в ряду, промежуток между
/// группами 24, карточки тем 134x158 и стилей 181x148 через 12.
pub(crate) const NAV: f32 = 272.0;
/// Наименьший размер экрана настроек: в нём видны все разделы, а подпись строки помещается рядом с
/// переключателем.
pub const SETTINGS_MIN_SIZE: (f32, f32) = (680.0, 320.0);
/// Размер экрана настроек по умолчанию и его поля до края окна.
pub(crate) const MODAL: (f32, f32) = (1100.0, 760.0);
pub(crate) const MODAL_MARGIN: f32 = 24.0;
pub(crate) const NAV_PAD: f32 = 12.0;
pub(crate) const NAV_ROW: f32 = 24.0;
pub(crate) const NAV_TOP: f32 = 46.0;
pub(crate) const FOOTER_HEIGHT: f32 = 68.0;
pub(crate) const HEADER_HEIGHT: f32 = 36.0;
pub(crate) const BODY_TOP: f32 = 24.0;
pub(crate) const BODY_SIDE: f32 = 32.0;
/// Поле между закреплёнными строками раздела и чертой под ними.
pub(crate) const PINNED_GAP: f32 = 12.0;
pub(crate) const COLUMN: f32 = 760.0;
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
/// Размеры управления в строке: высота (`control-sm`), переключатель, наименьшая ширина поля,
/// ширина значения с кнопками, поля.
pub(crate) const CONTROL: f32 = 24.0;
pub(crate) const SWITCH: (f32, f32) = (28.0, 16.0);
pub(crate) const VALUE_MIN: f32 = 120.0;
pub(crate) const STEPPER: f32 = 100.0;
pub(crate) const CONTROL_PAD: f32 = 12.0;

/// Высота прокручиваемой колонки раздела (строки после `pinned_rows` закреплённых) и видимой её
/// части. Ими ограничена прокрутка.
pub fn form_extent<A>(
    scale: f32,
    (rows, pinned_count): (&[SettingRow<A>], usize),
    rect: PixelRect,
) -> (f32, f32) {
    let frame = settings_columns(rect.width, scale);
    let (pinned_rows, scrolled_rows) = rows.split_at(pinned_count.min(rows.len()));

    (
        setting_row_layouts(scrolled_rows, frame.column, scale).1,
        rect.height as f32 - frame.body - pinned_height(pinned_rows, frame.column, scale),
    )
}

/// Какой отрезок прокручиваемой колонки должен быть виден, чтобы строка `selected` была видна
/// целиком, с полями 8. У закреплённой строки - `None`.
pub fn form_span<A>(
    scale: f32,
    (rows, pinned_count, selected): (&[SettingRow<A>], usize, usize),
    rect: PixelRect,
) -> Option<(f32, f32)> {
    let frame = settings_columns(rect.width, scale);
    let (layouts, _) = setting_row_layouts(rows.get(pinned_count..)?, frame.column, scale);
    let layout = layouts.get(selected.checked_sub(pinned_count)?)?;

    Some((
        layout.top - 8.0 * scale,
        layout.top + layout.height + 8.0 * scale,
    ))
}

/// Высота закреплённых строк `rows` вместе с полем сверху и `PINNED_GAP` снизу; если их нет - ноль.
pub(crate) fn pinned_height<A>(rows: &[SettingRow<A>], column: f32, scale: f32) -> f32 {
    match rows.is_empty() {
        true => 0.0,
        false => setting_row_layouts(rows, column, scale).1 - (BODY_TOP - PINNED_GAP) * scale,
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
        let area_edges = |width, height, scale| {
            let area_edges = settings_area((width, height), scale);
            (
                area_edges.left,
                area_edges.top,
                area_edges.width,
                area_edges.height,
            )
        };
        assert_eq!(area_edges(1920, 1080, 1.0), (410, 160, 1100, 760));
        assert_eq!(area_edges(800, 600, 1.0), (24, 24, 752, 552));
        assert_eq!(area_edges(1920, 1080, 2.0), (48, 48, 1824, 984));
        assert_eq!(area_edges(1200, 700, 1.5), (36, 36, 1128, 628));
        assert_eq!(area_edges(30, 30, 1.0).2, 0);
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
        let (_, visible_height) = form_extent(1.0, (&rows, 0), rect);
        assert_eq!(visible_height, 400.0 - HEADER_HEIGHT);
        let row_span = |selected| form_span(1.0, (&rows, 0, selected), rect).unwrap();
        assert_eq!(row_span(0).0, BODY_TOP - 8.0);
        assert_eq!(
            row_span(10),
            (
                BODY_TOP + 10.0 * SETTING_ROW_HEIGHT - 8.0,
                BODY_TOP + 11.0 * SETTING_ROW_HEIGHT + 8.0
            )
        );
        assert_eq!(
            row_span(30 - 1).1,
            BODY_TOP + 30.0 * SETTING_ROW_HEIGHT + 8.0
        );
    }
}
