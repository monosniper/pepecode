//! Опубликованное о тексте: снимок, видимое, курсор, журнал правок.

use std::{path::PathBuf, sync::Arc};

use pepe_core::{CaretRange, Snapshot, TextChange, TextPosition};
use pepe_lib::session::file_view_states::FileViewState;
use pepe_ui::draw::{Line, TextDecorations};

use super::journal::EditJournal;
use crate::{
    config::view::Language,
    exec::{
        AnyPublisher, ComponentId, SinglePublisher, TrackingReader, ViewReader, ViewType,
        view::{AreaId, AreaKey, MoveAnimationXY, Place, PlaceId, Point},
    },
    panes::view::{ShownFiles, text_area},
    system::FileStamp,
    widget::scroll::MoveAnimation,
};

pub(crate) const CHUNK_SIZE: usize = 64;
/// Кусков; вместе - столько же правок, сколько помнит буфер.
pub(crate) const MAX_CHUNKS: usize = 64;

#[derive(Clone, Debug)]
pub struct TextView {
    pub snapshot: Snapshot,
    /// Номер открытия: первая ревизия. Не меняется до закрытия, как бы файл ни звался.
    pub opened: u64,
    /// Первая ревизия истории правок: перечитанный с диска начинает её заново.
    pub loaded: u64,
    /// Состояние текста в его истории правок.
    pub state: u64,
    /// Открыт только ради предпросмотра.
    pub temporary: bool,
    /// Есть несохранённые правки.
    pub dirty: bool,
    /// Отметка файла, при которой содержимое и диск совпадали; `None` - файла не было.
    pub disk: Option<FileStamp>,
    pub language: Option<Language>,
    /// Прочитан ли файл как текст.
    pub supported: bool,
    pub line_break: &'static str,
    /// Перенос строк, если его переключали у этого текста; иначе - по настройке.
    pub wraps: Option<bool>,
}

impl TextView {
    pub fn revision(&self) -> u64 {
        self.snapshot.revision()
    }

    /// Язык, которым текст разбирают: язык файла, если текст не больше его порога.
    pub fn parsed_as(&self) -> Option<Language> {
        self.language
            .filter(|language| self.snapshot.len_bytes() <= language.limit())
    }
}

/// Содержимое сравнивается по ревизии.
impl PartialEq for TextView {
    fn eq(&self, other: &Self) -> bool {
        let content = |it: &Self| (it.revision(), it.state, it.snapshot.encoding());
        let rest = |it: &Self| {
            (
                it.opened,
                it.loaded,
                it.dirty,
                it.temporary,
                it.disk,
                it.language,
                it.wraps,
            )
        };

        content(self) == content(other) && rest(self) == rest(other)
    }
}

/// Ряд экрана: строка и символы от начала до конца.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub line: usize,
    /// Который это ряд строки.
    pub row_in_line: usize,
    pub start: usize,
    pub end: usize,
    /// Последний ли это ряд строки.
    pub last: bool,
    /// Верх от верха области текста.
    pub top: i32,
    /// Отступ продолжения перенесённой строки.
    pub continuation_indent: f32,
    /// Разложенные символы строки: от `from` до `to`.
    pub from: usize,
    pub to: usize,
    /// Место символа `from` от начала ряда.
    pub first_char_x: f32,
    pub laid: Arc<Line>,
}

impl Row {
    /// Граница символа `column` от начала ряда; для символа вне окна - ближайший край окна.
    pub fn char_edge(&self, column: usize) -> f32 {
        let stops = self.laid.stops();
        let within = column.saturating_sub(self.from).min(stops.len() - 1);

        self.first_char_x + stops[within]
    }
}

/// Колонки области текста.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    /// Ширина символа.
    pub cell: f32,
    /// Левый край текста: ширина колонок номеров и значков.
    pub gutter: f32,
    /// Сдвиг текста влево в целых точках.
    pub shift: f32,
    /// Высота ряда.
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewportView {
    /// Верх в рядах; нарисован - с добавкой плавной прокрутки.
    pub top: f64,
    pub left: f64,
    pub grid: Grid,
    pub vertical_animation: Option<MoveAnimation>,
    /// То же у `left`, в ячейках.
    pub horizontal_animation: Option<MoveAnimation>,
    /// Видимые ряды с `top`; у скрытого текста - пусто.
    pub rows: Vec<Row>,
    /// Рядов во всём тексте.
    pub total: usize,
}

impl ViewportView {
    /// Левый верхний угол символа от угла области текста; `None` - его не видно.
    pub fn find(&self, (line, column): (usize, usize)) -> Option<Point> {
        let ends = |row: &Row| column < row.end || row.last && column == row.end;
        let has = |row: &&Row| row.line == line && row.start <= column && ends(row);
        let row = self.rows.iter().find(has)?;
        let Grid { gutter, shift, .. } = self.grid;

        Some(Point {
            x: (gutter + row.continuation_indent - shift + row.char_edge(column)).into(),
            y: row.top.into(),
        })
    }
}

/// Где место показанного текста.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PositionOnScreen {
    /// Видно: точка под ним и плавная прокрутка текста.
    Visible(Point, MoveAnimationXY),
    /// За верхним или нижним краем: точка под ближайшим к нему рядом за краем.
    OutOfView(Point),
}

/// Где место `at` текста `path`; `None` - текста на экране нет.
pub fn text_position(
    path: &PathBuf,
    at: (usize, usize),
    views: &mut TrackingReader,
) -> Option<PositionOnScreen> {
    let (_, place) = views.place(&text_area(path.clone()))?;
    let view = views.read::<Viewport>(path)?;
    let first = view.rows.first()?;
    let (cell, line) = (f64::from(view.grid.cell), view.grid.line as f64);
    let Some(spot) = view.find(at) else {
        let above = at < (first.line, first.start);
        let text = (views.read::<Text>(path)).filter(|it| at.0 < it.snapshot.line_count())?;
        // Ограничение: у продолжения перенесённой строки ячейка - от начала всей строки; край текста
        // её всё равно держит. Мешает - взять ряд у `Texts`.
        let before: String = (text.snapshot.line(at.0).chars()).take(at.1).collect();
        let cells = pepe_core::cells::advance(&before, 0) as f64;

        return Some(PositionOnScreen::OutOfView(Point {
            x: place.rect.x + f64::from(view.grid.gutter) + (cells - view.left) * cell,
            y: match above {
                true => place.rect.y,
                false => place.rect.y + place.rect.height + line,
            },
        }));
    };
    // Ряды нарисованы по округлённому верху: место - по точному, и движется с рядами точка в точку.
    let part = |exact: f64| exact.round() - exact;
    let point = Point {
        x: place.rect.x + spot.x + part(view.left * cell),
        y: place.rect.y + spot.y + line + part(view.top * line),
    };
    let slide = MoveAnimationXY {
        x: view
            .horizontal_animation
            .map(|glide| glide.reversed_in_units(cell)),
        y: view
            .vertical_animation
            .map(|glide| glide.reversed_in_units(line)),
    };

    Some(PositionOnScreen::Visible(point, slide))
}

#[derive(Clone, Debug, PartialEq)]
pub struct CaretView {
    pub position: TextPosition,
    pub selection: Option<(TextPosition, TextPosition)>,
    /// Все курсоры, главный - последним.
    pub carets: Vec<CaretRange>,
    /// Ячейка курсора от начала строки.
    pub cell: usize,
    /// Сколько символов выделено главным курсором.
    pub selected: usize,
    /// Шаг отступа строки курсора.
    pub indent: &'static str,
}

/// Последние правки текста.
#[derive(Clone, Debug, PartialEq)]
pub struct JournalView(pub(super) EditJournal);

impl JournalView {
    /// Правки от текста `revision` до нынешнего; `None` - журнал эту ревизию не помнит.
    pub fn changes_since(&self, revision: u64) -> Option<Vec<TextChange>> {
        self.0.changes_since(revision)
    }

    #[cfg(test)]
    pub fn remembered(&self) -> usize {
        self.0.remembered()
    }
}

/// Оформление текста `PathBuf` от владельца `ComponentId`: подсветка, замечания, найденное, значки,
/// подпись строки. `Texts` рисует опубликованное всеми и не знает, чьё оно.
pub struct Decorations;

impl ViewType for Decorations {
    type Publisher = AnyPublisher;
    type Id = (ComponentId, PathBuf);
    type Value = TextDecorations;
}

/// Текст, показанный предпросмотром поверх вкладок.
pub fn search_preview_text<'a>(views: &ViewReader<'a>) -> Option<&'a PathBuf> {
    let over = |id: &&PlaceId| views.read::<Place>(id).is_some_and(|it| it.on_top);
    let mut places = views.ids::<Place>().filter(over);

    places.find_map(|id| match &id.area {
        AreaKey {
            component: ComponentId::Texts,
            area: AreaId::Text(path),
        } => Some(path),
        _ => None,
    })
}

/// Текст перед пользователем: предпросмотр, без него - вкладка активной панели.
pub fn current_text<'a>(views: &ViewReader<'a>) -> Option<&'a PathBuf> {
    search_preview_text(views).or_else(|| views.read::<ShownFiles>(&())?.active())
}

/// Всё оформление текста `path`.
pub(crate) fn decorations(path: &PathBuf, views: &ViewReader) -> TextDecorations {
    let own = views.ids::<Decorations>().filter(|(_, of)| of == path);

    own.filter_map(|id| views.read::<Decorations>(id))
        .fold(TextDecorations::default(), TextDecorations::merged_with)
}

pub struct Text;
pub struct Viewport;
/// Место текста под свободным указателем: файл, строка, символ.
pub struct HoveredChar;
pub struct Caret;
pub struct Journal;
/// Место в тексте для сеанса: курсоры, прокрутка, свёртки; `None` - помнить нечего.
pub struct TextViewState;

impl ViewType for TextViewState {
    type Publisher = SinglePublisher<super::Texts>;
    type Id = PathBuf;
    type Value = Option<FileViewState>;
}

impl ViewType for Text {
    type Publisher = SinglePublisher<super::Texts>;
    type Id = PathBuf;
    type Value = TextView;
}

impl ViewType for Viewport {
    type Publisher = SinglePublisher<super::Texts>;
    type Id = PathBuf;
    type Value = ViewportView;
}

impl ViewType for Caret {
    type Publisher = SinglePublisher<super::Texts>;
    type Id = PathBuf;
    type Value = CaretView;
}

impl ViewType for HoveredChar {
    type Publisher = SinglePublisher<super::Texts>;
    type Id = ();
    type Value = (PathBuf, (usize, usize));
}

impl ViewType for Journal {
    type Publisher = SinglePublisher<super::Texts>;
    type Id = PathBuf;
    type Value = JournalView;
}
