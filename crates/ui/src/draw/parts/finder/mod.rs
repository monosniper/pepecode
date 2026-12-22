//! Окошки поиска посреди редактора: файл по имени (`files`) и поиск по проекту (`grep`). Места
//! частей, что под точкой, рисование; предпросмотр рисует владелец текста.

pub(crate) mod files;
pub(crate) mod grep;

pub use files::FileFinderLayout;
pub use grep::GrepLayout;

use super::{FindSpot, Painter, RowState, visible_rows};
use crate::{
    draw::{PixelRect, Rect, geom::scaled, parts::list::LIST_FOOTER_HEIGHT},
    keys::KeyAction,
    text::{UiText, t},
};

/// Нажимаемое в окошке.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinderSpot {
    /// Поля, переключатели и кнопки - те же, что у поиска в файле.
    Find(FindSpot),
    /// Строка списка.
    Line(usize),
    /// Флажок замены у строки файла.
    Check(usize),
}

/// Клавиши подвала обоих окошек.
const KEYS: [(KeyAction, UiText); 2] = [
    (KeyAction::ListAccept, UiText::Open),
    (KeyAction::ListOpenAside, UiText::InOtherPane),
];

fn draw_footer(painter: &mut Painter, rect: Rect, aside: &str) {
    painter.list_foot(rect, &KEYS.map(|(act, label)| (act, t(label))), aside);
}

/// Полоса списка: верх, высота строки, высота полосы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListArea {
    pub top: i32,
    pub row: usize,
    pub height: usize,
}

impl ListArea {
    /// Строка списка из `count` с верхом `top` под высотой `y`.
    pub(super) fn under(&self, y: f64, top: f64, count: usize) -> Option<usize> {
        let y = y - f64::from(self.top);
        let mut rows = visible_rows(top, self.row, self.height, count);
        let hit = |at: i32| (f64::from(at)..f64::from(at) + self.row as f64).contains(&y);

        rows.find(|&(_, at)| (0.0..self.height as f64).contains(&y) && hit(at))
            .map(|(index, _)| index)
    }

    /// Строки рисуются внутри полосы во всю ширину области `wide`.
    pub(super) fn part(&self, painter: &mut Painter, wide: usize, draw: impl FnOnce(&mut Painter)) {
        let rect = PixelRect {
            left: 0,
            top: self.top.max(0) as usize,
            width: wide,
            height: self.height,
        };
        painter.part(rect, draw);
    }
}

fn mark(selected: bool) -> RowState {
    match selected {
        true => RowState::Selected,
        false => RowState::Plain,
    }
}

/// Окно поиска файла при масштабе 1 (`pc-pal`): ширина, отступ сверху, верхняя строка, строка
/// запроса, отступ списка, строка списка и промежуток между строками, наибольшее число строк.
pub(crate) const FILES_WIDTH: f32 = 720.0;
pub(crate) const FILES_TOP: f32 = 16.0;
pub(crate) const NAME_ROW: f32 = 30.0;
pub(crate) const QUERY: f32 = 44.0;
pub(crate) const LIST_PAD: f32 = 4.0;
pub(crate) const TALL: f32 = 36.0;
pub(crate) const ROW_GAP: f32 = 1.0;
const FILES_ROWS: usize = 10;

/// Сколько строк из `count` видно в окне поиска файла посреди области высотой `height`.
pub fn files_rows(scale: f32, height: usize, count: usize) -> usize {
    let pitch = scaled(TALL + ROW_GAP, scale);
    let top = scaled(FILES_TOP, scale);
    let fixed = scaled(NAME_ROW, scale) + scaled(QUERY, scale) + 2 * scaled(LIST_PAD, scale);
    let room = height.saturating_sub(fixed + scaled(LIST_FOOTER_HEIGHT, scale) + 2 * top);

    count.clamp(1, (room / pitch).clamp(1, FILES_ROWS))
}

/// Строка списка поиска файла: путь (по нему цвет имени), имя, каталог, номера символов
/// набранного в имени и место перехода в файле.
pub struct FoundFileRow<'a> {
    pub path: &'a std::path::Path,
    pub name: &'a str,
    pub dir: &'a str,
    pub letters: &'a [usize],
    pub position: Option<pepe_core::TextPosition>,
}

/// Окно поиска файла для отрисовки.
pub struct FileFinderView<'a, 'r> {
    pub input: crate::draw::InputView<'a>,
    /// Строк в списке; строку по номеру даёт `row_at`, спрашиваются только видимые.
    pub count: usize,
    pub row_at: &'a dyn Fn(usize) -> FoundFileRow<'r>,
    /// Верх списка в строках, дробный: список прокручивается плавно.
    pub top: f64,
    pub selected: usize,
    /// Надпись на месте пустого списка и сводка в подвале справа.
    pub empty: &'a str,
    pub total: &'a str,
}
