//! Что показывает экран настроек и его размеры по доскам "Настройки". Окно не больше 1100x760 с
//! полями до края стоит посреди затемнённого окна редактора. Слева разделы и файл настроек, справа
//! шапка раздела и его группы: карточки тем и стилей, короткие переключатели сеткой до 4 в ряду,
//! строки высотой 32 в рамке колонкой не шире 760. У раздела "Клавиши" свой вид (`keys`).

use crate::{
    draw::{
        Icon, InputView, PixelRect,
        parts::{
            language_list::{LanguageListSpot, LanguageListView},
            settings::{
                about::AboutView,
                connections::ConnectionsView,
                font_list::FontListView,
                keys::view::{KeySpot, KeysView},
                layout::{setting_row_layouts, settings_columns},
            },
        },
    },
    text::UiText,
};

/// Чем управляет строка экрана и как она выглядит.
pub enum Control {
    /// Заголовок группы: подпись и пояснение рядом.
    Group,
    /// Пояснение под группой мелким текстом.
    Note,
    Toggle(bool),
    /// Переключатель, который сейчас ничего не меняет, и почему.
    LockedToggle(String),
    /// Значение, которое выбирают из списка. Подпись такой строки стоит над пояснением.
    Select(SelectValue),
    /// Переключатель в коротком пункте: такие строки, идущие подряд, встают сеткой.
    Tile(bool),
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
    /// Заголовок группы с переключателем справа: чьи правила показаны.
    RuleSwitch(RuleSwitch),
    /// Подписи колонок над правилами.
    RuleHeads,
    /// Правило "шаблон пути → язык".
    Rule(RuleView),
    /// Кнопка без рамки под списком: добавить строку.
    AddRow,
    /// Путь файла, где лежат правила: он открывает файл.
    FilePath(String),
}

/// Переключатель "для этого проекта / для всех".
#[derive(Debug, Clone, PartialEq)]
pub struct RuleSwitch {
    /// Сколько правил у проекта и сколько общих.
    pub counts: [usize; 2],
    pub chosen: usize,
    pub has_project: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RuleView {
    pub pattern: String,
    /// Почему правило не действует: строка под ним и красная рамка у шаблона.
    pub problem: Option<String>,
    pub language: RuleSelect,
    /// Язык результата; он есть только у языка шаблонов.
    pub result: Option<RuleSelect>,
    /// Правило можно перетащить: оно уже записано.
    pub is_movable: bool,
    pub is_dragged: bool,
    /// Черта, куда встанет перетаскиваемое: под этой строкой (`true`) или над ней.
    pub drop_line: Option<bool>,
}

/// Значение выбора языка в правиле.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleSelect {
    pub icon: Option<Icon>,
    pub text: String,
    /// Язык не выбран: `text` - подсказка.
    pub is_empty: bool,
}

/// Значение строки с выбором из списка.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectValue {
    pub text: String,
    /// Значение не действует: перед ним стоит знак предупреждения.
    pub is_warning: bool,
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
    /// Строка списка шрифтов.
    Font(usize),
    /// Место списка шрифтов между строками и полем.
    FontList,
    /// Место списка языков, раскрытого у правила.
    Languages(LanguageListSpot),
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
    /// Части правила: ручка, выбор языка и языка результата, кнопка удаления.
    Grip,
    Language,
    Result,
    Delete,
    /// Место строки, где нечего нажать.
    Blank,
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
    pub selected: usize,
    /// Видно ли кольцо фокуса выбранной строки: выбор двигали клавишами (как `:focus-visible`).
    pub focus_visible: bool,
    /// На сколько пикселей прокручена колонка.
    pub scroll: f32,
    pub file: &'a str,
    /// Поле выбранной строки, пока её значение правят.
    pub editing: Option<InputView<'a>>,
    /// Раскрытый список шрифтов кода.
    pub font_list: Option<FontListView<'a>>,
    /// Список языков, раскрытый у правила: строка, её часть и сам список.
    pub languages: Option<(usize, RowPart, LanguageListView<'a>)>,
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
/// Поле между закреплённым верхом вкладки "Клавиши" и чертой под ним.
pub(crate) const PINNED_GAP: f32 = 12.0;
pub(crate) const COLUMN: f32 = 760.0;
pub const SETTING_ROW_HEIGHT: f32 = 32.0;
/// Высота строки с выбором из списка: подпись и до двух строк пояснения под ней.
pub(crate) const SELECT_ROW_HEIGHT: f32 = 60.0;
/// Ширина выбора из списка и доля строки, больше которой не занимает никакое управление: остальное -
/// подписи.
pub(crate) const SELECT_WIDTH: f32 = 260.0;
pub(crate) const MAX_CONTROL_SHARE: f32 = 0.75;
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
/// Группа правил: заголовок с переключателем, подписи колонок, строка правила с промежутком после
/// неё, добавка с причиной ошибки, кнопка под списком, строка с путём файла.
pub(crate) const RULE_SWITCH: f32 = 36.0;
pub(crate) const RULE_HEADS: f32 = 26.0;
pub(crate) const RULE: f32 = 36.0;
pub(crate) const RULE_GAP: f32 = 2.0;
pub(crate) const RULE_PROBLEM: f32 = 18.0;
pub(crate) const ADD_ROW: f32 = 28.0;
pub(crate) const FILE_PATH: f32 = 24.0;
/// Размеры управления в строке: высота (`control-sm`), переключатель, ширина значения с кнопками,
/// поля.
pub(crate) const CONTROL: f32 = 24.0;
pub(crate) const SWITCH: (f32, f32) = (28.0, 16.0);
pub(crate) const STEPPER: f32 = 100.0;
pub(crate) const CONTROL_PAD: f32 = 12.0;

/// Высота колонки строк раздела и видимой её части. Ими ограничена прокрутка.
pub fn form_extent<A>(scale: f32, rows: &[SettingRow<A>], rect: PixelRect) -> (f32, f32) {
    let frame = settings_columns(rect.width, scale);

    (
        setting_row_layouts(rows, frame.column, scale).1,
        rect.height as f32 - frame.body,
    )
}

/// Для каждой строки - какой отрезок колонки должен быть виден, чтобы она была видна целиком, с
/// полями 8.
pub fn form_spans<A>(
    scale: f32,
    rows: &[SettingRow<A>],
    rect: PixelRect,
) -> impl Iterator<Item = (f32, f32)> {
    let frame = settings_columns(rect.width, scale);
    let (layouts, _) = setting_row_layouts(rows, frame.column, scale);

    layouts.into_iter().map(move |layout| {
        (
            layout.top - 8.0 * scale,
            layout.top + layout.height + 8.0 * scale,
        )
    })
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
        let (_, visible_height) = form_extent(1.0, &rows, rect);
        assert_eq!(visible_height, 400.0 - HEADER_HEIGHT);
        let row_span = |selected| form_spans(1.0, &rows, rect).nth(selected).unwrap();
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
