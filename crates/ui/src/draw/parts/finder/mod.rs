//! Окошки поиска посреди редактора: поиск файла или символа по имени (`files`) и поиск по проекту (`grep`)
//! со строкой параметров (`scope`) и списками под её полями (`scope_list`). Они
//! раскладываются, определяют, что под точкой, и рисуются здесь, а предпросмотр рисует владелец
//! текста.

pub(crate) mod files;
pub(crate) mod grep;
pub(crate) mod scope;
pub(crate) mod scope_list;

pub use files::NameFinderLayout;
pub use grep::GrepLayout;
use scope::ScopeSpot;

use super::{FindSpot, Painter, RowState, visible_rows};
use crate::{
    draw::{Icon, PixelRect, Rect, geom::scaled, parts::list::LIST_FOOTER_HEIGHT},
    keys::KeyAction,
    syntax::HighlightKind,
    text::{UiText, t},
};

/// На что можно нажать в окошке поиска.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinderSpot {
    /// Поля, переключатели и кнопки - те же, что у поиска в файле.
    Find(FindSpot),
    /// Строка списка.
    Line(usize),
    /// Флажок замены у строки файла.
    Check(usize),
    /// Где искать по проекту: строка параметров, плашка и список под полем.
    Scope(ScopeSpot),
    /// Кнопка действия с клавиатуры.
    Action(KeyAction),
}

/// Действия, сочетания которых показаны в подвале обоих окошек.
const KEYS: [(KeyAction, UiText); 2] = [
    (KeyAction::ListAccept, UiText::Open),
    (KeyAction::ListOpenAside, UiText::InOtherPane),
];

fn draw_footer(painter: &mut Painter, rect: Rect, note: &str) {
    painter.list_foot(rect, &KEYS.map(|(action, label)| (action, t(label))), note);
}

/// Видимая полоса списка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListArea {
    pub top: i32,
    pub row: usize,
    pub height: usize,
}

impl ListArea {
    /// Какая строка списка из `count` стоит на высоте `y`, если список прокручен до `top`.
    pub(super) fn under(&self, y: f64, top: f64, count: usize) -> Option<usize> {
        let y = y - f64::from(self.top);
        let mut rows = visible_rows(top, self.row, self.height, count);
        let is_on_row =
            |row_top: i32| (f64::from(row_top)..f64::from(row_top) + self.row as f64).contains(&y);

        rows.find(|&(_, row_top)| (0.0..self.height as f64).contains(&y) && is_on_row(row_top))
            .map(|(index, _)| index)
    }

    /// Рисует через `draw` строки внутри полосы шириной `width`.
    pub(super) fn viewport(
        &self,
        painter: &mut Painter,
        width: usize,
        draw: impl FnOnce(&mut Painter),
    ) {
        let rect = PixelRect {
            left: 0,
            top: self.top.max(0) as usize,
            width,
            height: self.height,
        };
        painter.viewport(rect, draw);
    }
}

fn row_state(is_selected: bool) -> RowState {
    match is_selected {
        true => RowState::Selected,
        false => RowState::Plain,
    }
}

/// Размеры окна поиска по имени при масштабе 1 (`pc-pal`): ширина, отступ сверху, верхняя строка, поле
/// запроса, отступ списка, высота строки, промежуток между строками, наибольшее число строк.
pub(crate) const FILES_WIDTH: f32 = 720.0;
pub(crate) const FILES_TOP: f32 = 16.0;
pub(crate) const NAME_ROW: f32 = 30.0;
pub(crate) const QUERY: f32 = 44.0;
pub(crate) const LIST_PAD: f32 = 4.0;
pub(crate) const FILE_ROW: f32 = 36.0;
pub(crate) const ROW_GAP: f32 = 1.0;
const MAX_FILE_ROWS: usize = 10;

/// Сколько строк из `count` видно в окне поиска по имени посреди области высотой `height`.
pub fn files_rows(scale: f32, height: usize, count: usize) -> usize {
    let row_pitch = scaled(FILE_ROW + ROW_GAP, scale);
    let top = scaled(FILES_TOP, scale);
    let fixed_height = scaled(NAME_ROW, scale) + scaled(QUERY, scale) + 2 * scaled(LIST_PAD, scale);
    let list_height =
        height.saturating_sub(fixed_height + scaled(LIST_FOOTER_HEIGHT, scale) + 2 * top);

    count.clamp(1, (list_height / row_pitch).clamp(1, MAX_FILE_ROWS))
}

/// Строка списка поиска файла: путь (от него зависит цвет имени), имя, каталог, номера набранных
/// символов в имени и место перехода в файле.
pub struct FoundFileRow<'a> {
    pub path: &'a std::path::Path,
    pub name: &'a str,
    pub dir: &'a str,
    pub letters: &'a [usize],
    pub position: Option<pepe_core::TextPosition>,
}

/// Строка списка символов: значок и цвет вида, имя и номера набранных символов в нём, чему символ
/// принадлежит, файл (пусто, если он у всех один) и уровень вложенности.
pub struct FoundSymbolRow<'a> {
    pub icon: Icon,
    pub class: Option<HighlightKind>,
    pub name: &'a str,
    pub letters: &'a [usize],
    pub container: &'a str,
    pub place: &'a str,
    pub depth: usize,
}

pub enum NameRow<'a> {
    File(FoundFileRow<'a>),
    Symbol(FoundSymbolRow<'a>),
}

/// Что показывает окно поиска по имени.
pub struct NameFinderView<'a, 'r> {
    pub title: UiText,
    /// Действие, которое открывает окно: его сочетание стоит за заголовком.
    pub action: KeyAction,
    pub input: crate::draw::InputView<'a>,
    /// Число строк списка. Строку по номеру даёт `row_at`; спрашиваются только видимые.
    pub count: usize,
    pub row_at: &'a dyn Fn(usize) -> NameRow<'r>,
    /// До какой строки прокручен список. Число дробное: список прокручивается плавно.
    pub top: f64,
    pub selected: usize,
    /// Надпись вместо пустого списка и сводка в подвале справа.
    pub empty: &'a str,
    pub total: &'a str,
}
