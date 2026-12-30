//! Что тексты публикуют о себе: содержимое, видимые ряды, курсоры, журнал правок и место для
//! сеанса.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{CaretRange, EditHistory, Gap, Indentation, Snapshot, TextChange, TextPosition};
use pepe_lib::{
    lang::syntax::edit_tracking::position_after_edit, session::file_view_states::FileViewState,
    viewers::kind::ContentKind,
};
use pepe_ui::{
    draw::{Line, TextDecorations},
    text::{Phrase, UiText, Wording},
};

use super::journal::EditJournal;
use crate::{
    config::view::{Language, LanguageChain},
    exec::{
        AnyPublisher, ComponentId, SinglePublisher, TrackingReader, ViewReader, ViewType,
        view::{AreaId, AreaKey, FileQuestion, MoveAnimationXY, Place, PlaceId, Point},
    },
    panes::view::{ShownFiles, text_area},
    system::FileStamp,
    vcs::view::is_in_request,
    widget::scroll::MoveAnimation,
};

/// Сколько правок в одном куске журнала правок.
pub(crate) const JOURNAL_CHUNK_SIZE: usize = 64;
/// Сколько кусков помнит журнал правок. Правок в них столько же, сколько помнит буфер.
pub(crate) const MAX_JOURNAL_CHUNKS: usize = 64;

#[derive(Clone, Debug)]
pub struct TextView {
    pub snapshot: Snapshot,
    /// Номер открытия: первая ревизия текста. Она не меняется до закрытия, даже если файл
    /// переименуют.
    pub opening_id: u64,
    /// Первая ревизия истории правок. Если файл перечитан с диска, история начинается заново.
    pub history_start: u64,
    /// Состояние текста в его истории правок.
    pub state: u64,
    /// Открыт только ради предпросмотра.
    pub temporary: bool,
    /// Есть несохранённые правки.
    pub is_dirty: bool,
    /// Сколько правок отделяют текст от записанного; `None` - не сосчитать.
    pub unsaved_edits: Option<usize>,
    /// История правок безымянного текста: она уходит в его копию.
    pub history: Option<EditHistory>,
    /// Отметка файла, при которой содержимое и диск совпадали; `None` - файла не было.
    pub disk: Option<FileStamp>,
    /// Языки текста; `None` и тогда, когда модуль внешнего языка выключен.
    pub languages: Option<LanguageChain>,
    /// Прочитан ли файл как текст.
    pub is_supported: bool,
    pub line_break: &'static str,
    pub indentation: Indentation,
    /// Перенос строк, если его переключали у этого текста; иначе - по настройке.
    pub wraps: Option<bool>,
    /// Директория окна сохранения безымянного текста; `None` - директория проекта.
    pub save_folder: Option<PathBuf>,
}

impl TextView {
    pub fn revision(&self) -> u64 {
        self.snapshot.revision()
    }

    /// Язык текста, у шаблона - внешний.
    pub fn language(&self) -> Option<Language> {
        self.languages.as_ref().map(LanguageChain::main)
    }

    /// Языки, по которым текст разбирают. Файл больше порога своего языка не разбирается.
    pub fn parsed_as(&self) -> Option<&LanguageChain> {
        (self.languages.as_ref())
            .filter(|languages| self.snapshot.len_bytes() <= languages.main().limit())
    }

    /// Язык, по которому текстом занимаются сервер языка и подсказки. Файл больше порога им не
    /// показывается.
    pub fn served_as(&self) -> Option<Language> {
        self.language()
            .filter(|language| self.snapshot.len_bytes() <= language.served_limit())
    }

    /// Почему текст не показывается серверу языка, словами для пользователя; `None` -
    /// показывается.
    pub fn server_refusal(&self) -> Option<Wording> {
        if self.is_supported && self.served_as().is_some() {
            return None;
        }
        let language = self.language().filter(|_| self.is_supported);

        Some(match language {
            Some(language) => {
                let megabytes = language.served_limit() >> 20;

                Phrase::FileTooLargeForServer(megabytes).into()
            }
            None => UiText::NoLanguageForFile.into(),
        })
    }
}

/// Содержимое сравнивается по ревизии.
impl PartialEq for TextView {
    fn eq(&self, other: &Self) -> bool {
        let content = |it: &Self| (it.revision(), it.state, it.snapshot.encoding());
        let other_fields = |it: &Self| {
            (
                it.opening_id,
                it.history_start,
                it.is_dirty,
                it.temporary,
                it.disk,
                it.wraps,
                it.indentation,
            )
        };

        content(self) == content(other)
            && other_fields(self) == other_fields(other)
            && self.languages == other.languages
            && self.save_folder == other.save_folder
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
    pub laid_line: Arc<Line>,
}

impl Row {
    /// Граница символа `column` от начала ряда; для символа вне окна - ближайший край окна.
    pub fn char_edge(&self, column: usize) -> f32 {
        let stops = self.laid_line.stops();
        let index = column.saturating_sub(self.from).min(stops.len() - 1);

        self.first_char_x + stops[index]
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
    /// Верх в рядах. Пока идёт плавная прокрутка, текст нарисован со сдвигом от него.
    pub top: f64,
    pub left: f64,
    pub grid: Grid,
    pub vertical_animation: Option<MoveAnimation>,
    /// Плавная прокрутка вбок: сдвиг от `left` в ячейках.
    pub horizontal_animation: Option<MoveAnimation>,
    /// Видимые ряды, начиная с `top`; у скрытого текста их нет.
    pub rows: Vec<Row>,
    /// Видимые промежутки между строками: строка за промежутком и верх его первого ряда.
    pub gaps: Vec<(usize, i32)>,
    /// Рядов во всём тексте.
    pub total: usize,
    /// Самый нижний верх: последний ряд стоит у нижнего края.
    pub max_top: f64,
}

impl ViewportView {
    /// Строки видимых рядов; у скрытого текста - `None`.
    pub fn visible_lines(&self) -> Option<Range<usize>> {
        let (first, last) = (self.rows.first()?, self.rows.last()?);

        Some(first.line..last.line + 1)
    }

    /// Видимые строки и ещё по странице сверху и снизу.
    pub fn lines_around(&self) -> Option<Range<usize>> {
        let visible_lines = self.visible_lines()?;
        let page = visible_lines.len();

        Some(visible_lines.start.saturating_sub(page)..visible_lines.end + page)
    }
}

impl ViewportView {
    /// Левый верхний угол символа от угла области текста; `None` - символа не видно.
    pub fn find(&self, (line, column): (usize, usize)) -> Option<Point> {
        let is_before_end = |row: &Row| column < row.end || row.last && column == row.end;
        let contains = |row: &&Row| row.line == line && row.start <= column && is_before_end(row);
        let row = self.rows.iter().find(contains)?;
        let Grid { gutter, shift, .. } = self.grid;

        Some(Point {
            x: (gutter + row.continuation_indent - shift + row.char_edge(column)).into(),
            y: row.top.into(),
        })
    }
}

/// Где на экране место показанного текста.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PositionOnScreen {
    /// Место видно: точка под ним и плавная прокрутка текста.
    Visible(Point, MoveAnimationXY),
    /// Место за верхним или нижним краем: точка у этого края, под рядом с этим местом.
    OutOfView(Point),
}

/// Где на экране место `at` текста `path`; `None` - текста на экране нет.
pub fn text_position(
    path: &PathBuf,
    at: (usize, usize),
    views: &mut TrackingReader,
) -> Option<PositionOnScreen> {
    let (_, place) = views.place(&text_area(path.clone()))?;
    let viewport = views.read::<Viewport>(path)?;
    let first_row = viewport.rows.first()?;
    let (cell_width, line_height) = (f64::from(viewport.grid.cell), viewport.grid.line as f64);
    let Some(point_in_area) = viewport.find(at) else {
        let is_above = at < (first_row.line, first_row.start);
        let text = (views.read::<Text>(path)).filter(|it| at.0 < it.snapshot.line_count())?;
        // Ограничение: в продолжении перенесённой строки ячейка считается от начала всей строки,
        // поэтому точка уходит вправо и остаётся у края текста. Если это станет мешать, ряд нужно
        // взять у `Texts`.
        let text_before = text.snapshot.line_before(TextPosition {
            line: at.0,
            column: at.1,
        });
        let cells = pepe_core::cells::advance(&text_before, 0, text.indentation.tab_width) as f64;

        return Some(PositionOnScreen::OutOfView(Point {
            x: place.rect.x
                + f64::from(viewport.grid.gutter)
                + (cells - viewport.left) * cell_width,
            y: match is_above {
                true => place.rect.y,
                false => place.rect.y + place.rect.height + line_height,
            },
        }));
    };
    // Ряды рисуются по округлённому верху, а точка считается по точному. Поправка на округление
    // удерживает её на месте относительно рядов, когда они движутся.
    let rounding_shift = |exact: f64| exact.round() - exact;
    let point = Point {
        x: place.rect.x + point_in_area.x + rounding_shift(viewport.left * cell_width),
        y: place.rect.y
            + point_in_area.y
            + line_height
            + rounding_shift(viewport.top * line_height),
    };
    let animation = MoveAnimationXY {
        x: viewport
            .horizontal_animation
            .map(|animation| animation.reversed_in_units(cell_width)),
        y: viewport
            .vertical_animation
            .map(|animation| animation.reversed_in_units(line_height)),
    };

    Some(PositionOnScreen::Visible(point, animation))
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
}

/// Последние правки текста.
#[derive(Clone, Debug, PartialEq)]
pub struct JournalView(pub(super) EditJournal);

impl JournalView {
    /// Правки от текста `revision` до нынешнего; `None` - журнал эту ревизию не помнит.
    pub fn changes_since(&self, revision: u64) -> Option<Vec<TextChange>> {
        self.0.changes_since(revision)
    }

    /// Место `position` текста `revision` в нынешнем тексте. Если журнал эту ревизию не помнит,
    /// место остаётся прежним.
    pub fn position_now(&self, position: TextPosition, revision: u64) -> TextPosition {
        let changes = self.changes_since(revision).unwrap_or_default();
        let ((line, column), _) =
            position_after_edit((position.line, position.column), &changes, |place| {
                place.chars
            });

        TextPosition { line, column }
    }

    /// Место `position` нынешнего текста в тексте `revision`: обратное к `position_now`. Место внутри
    /// вставленного с тех пор переходит туда, где вставка кончается в прежнем тексте.
    pub fn position_before(&self, position: TextPosition, revision: u64) -> TextPosition {
        let changes = self.changes_since(revision).unwrap_or_default();
        let undone_changes: Vec<TextChange> = (changes.into_iter().rev())
            .map(|change| TextChange {
                old_end: change.new_end,
                new_end: change.old_end,
                ..change
            })
            .collect();
        let ((line, column), _) =
            position_after_edit((position.line, position.column), &undone_changes, |place| {
                place.chars
            });

        TextPosition { line, column }
    }

    #[cfg(test)]
    pub fn remembered(&self) -> usize {
        self.0.remembered()
    }
}

/// Чем показан открытый файл: от имени это не зависит, если на диске лежит указатель Git LFS.
pub fn content_kind(path: &Path, views: &ViewReader) -> ContentKind {
    let text = views.read::<Text>(&path.to_owned());

    ContentKind::of_read(path, text.is_some_and(|text| text.snapshot.is_pointer()))
}

/// Почему текст нельзя править: это файл запроса на слияние, о нём открыт вопрос о диске, или его
/// вкладка показывает не текст. `None` - можно.
pub fn edit_refusal(path: &Path, views: &ViewReader) -> Option<UiText> {
    if is_in_request(path, views) {
        return Some(UiText::RequestReadOnly);
    }
    let is_asked = (views.read::<FileQuestion>(&(ComponentId::Disk, path.to_owned()))).is_some();

    (is_asked || !content_kind(path, views).edits_text()).then_some(UiText::EditNotEditable)
}

/// Оформление, которое владелец `ComponentId` публикует для текста `PathBuf`: подсветка, замечания,
/// найденное, значки, подпись строки. `Texts` рисует опубликованное всеми и не знает, чьё оно.
pub struct Decorations;

impl ViewType for Decorations {
    type Publisher = AnyPublisher;
    type Id = (ComponentId, PathBuf);
    type Value = TextDecorations;
}

/// Текст, который показывает предпросмотр поверх вкладок.
pub fn search_preview_text<'a>(views: &ViewReader<'a>) -> Option<&'a PathBuf> {
    let is_on_top = |id: &&PlaceId| views.read::<Place>(id).is_some_and(|place| place.on_top);
    let mut preview_places = views.ids::<Place>().filter(is_on_top);

    preview_places.find_map(|id| match &id.area {
        AreaKey {
            component: ComponentId::Texts,
            area: AreaId::Text(path),
        } => Some(path),
        _ => None,
    })
}

/// Текст перед пользователем: предпросмотр, а без него вкладка активной панели.
pub fn current_text<'a>(views: &ViewReader<'a>) -> Option<&'a PathBuf> {
    search_preview_text(views).or_else(|| views.read::<ShownFiles>(&())?.active())
}

/// Оформление текста `path` от всех владельцев вместе.
pub(crate) fn decorations(path: &PathBuf, views: &ViewReader) -> TextDecorations {
    let ids = views
        .ids::<Decorations>()
        .filter(|(_, decorated_path)| decorated_path == path);

    ids.filter_map(|id| views.read::<Decorations>(id))
        .fold(TextDecorations::default(), TextDecorations::merged_with)
}

/// Пустые ряды, которые владелец просит раздвинуть в тексте `revision`, чтобы рисовать в них.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineGapsView {
    pub revision: u64,
    pub gaps: Vec<Gap>,
    /// Прокрутить текст так, чтобы новый промежуток был виден.
    pub is_revealed: bool,
    /// Что свернуть: видимая строка и последняя скрытая под ней.
    pub folds: Vec<(usize, usize)>,
    /// Сколько строк в прежнем тексте, чьи номера нужны слева.
    pub old_line_count: Option<usize>,
    /// Ширина в ячейках самой длинной строки кода в промежутках.
    pub columns: usize,
}

pub struct LineGaps;

impl ViewType for LineGaps {
    type Publisher = AnyPublisher;
    type Id = (ComponentId, PathBuf);
    type Value = LineGapsView;
}

pub struct Text;
pub struct Viewport;
/// Символ под указателем, если кнопки мыши не нажаты: файл, строка и столбец.
pub struct HoveredChar;
pub struct Caret;
pub struct Journal;
/// Место в тексте, которое помнит сеанс: курсоры, прокрутка, свёртки; `None` - помнить нечего.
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
