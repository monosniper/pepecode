//! Отрисовщик окна: шрифты и кэши разложенного, кадр редактора, общие константы. Шейпинг и
//! рисование глифов - `glyphs`, общие элементы - `kit`, текст редактора - `text`, экраны -
//! остальные модули.

use std::{collections::HashMap, sync::Arc};

use cosmic_text::{FontSystem, LayoutGlyph, SwashCache, fontdb};
use pepe_core::{Cursor, Editor};

use crate::{picture::Picture, syntax::Colors, theme::Theme};

pub(crate) mod chrome;
mod code_zoom;
#[cfg(any(test, feature = "drawn"))]
pub mod drawn;
pub(crate) mod editor;
mod files;
pub(crate) mod glyphs;
pub(crate) mod kit;
pub(crate) mod lang;
#[cfg(feature = "measure")]
pub mod measure;
mod search;
mod vcs;
mod viewers;

pub use chrome::form::{
    Body, Card, Control, Field, Form, KeyChipView, KeyLine, KeyPopup, KeyRow, KeySearch, KeySpot,
    KeysView, Part, ROW as FORM_ROW, Spot, Verdict, VerdictTone, form_area, form_extent,
    form_shift, form_span, keys_extent, keys_span,
};
pub use chrome::modal::{Check, Dialog, Focus, ModalSpot, Role};
pub use chrome::status::{Job, Status, Tone};
pub use chrome::title::title_height;
pub use chrome::title::{Button, Heading, Title};
pub use chrome::welcome::welcome_fit;
/// База шрифтов системы: приложение собирает её в фоне и отдаёт `Painter::system_fonts`.
pub use cosmic_text::fontdb::Database as FontBase;
pub(crate) use editor::crumbs::CRUMBS;
pub use editor::layout::{
    BorderDrag, Island, Layout, PaneSplit, SHEET_RADIUS, halves, layout, pane_gap, panel_gap,
    panel_width, room,
};
pub use editor::popup::{POPUP_ROWS, PopRow, PopupKind, PopupSpot, PopupView, Sign};
pub use editor::scrollbar::{
    CARET_MARK_INSET, MARK_THICK, PROBLEM_MARK, bar_left, mark_at, thumb, thumb_at, thumb_columns,
    thumb_path, thumb_scroll,
};
pub use editor::tabs::{TAB_ROWS, tab_places, tab_row_top, tab_slot, tab_spread, tab_width};
pub use editor::text::{MethodSign, Sheet, cursor_column};
use editor::text::{Row, rows_from};
pub use files::tree::{Head, HeadSpot, TreeEdit, TreeMarks, footer_height, row_height, tree_page};
pub(crate) use glyphs::Font;
use glyphs::{draw, draw_slanted, draw_tinted, shape, shape_font, shape_with};
pub use kit::{
    Area, BarButton, Canvas, ChipLook, Elevation, EmptyItem, FieldSpot, FindButton, Hits, Icon,
    Input, PointerHit, SearchToggle, Size, Target, Tip, WelcomeSpot, Zone, ZoomButton, file_icon,
};
pub(crate) use kit::{Layer, blend, squiggle};
pub use lang::doc::DocBlock;
pub use lang::info::{InfoRow, Link};
pub use search::findbar::FindView;
pub use search::finder::{FileRow, FilesView, GrepRow, GrepView, files_rows, grep_rows};
pub use vcs::branches::{BranchLine, BranchesView, branches_rows};
pub use viewers::archive::{ArchiveSheet, archive_rows};
pub use viewers::image::{ImageView, Zoom, fit_zoom};
pub use viewers::markdown::MarkdownSpot;
pub use viewers::pdf::{PdfPages, PdfStrip};
pub(crate) use viewers::viewer::VIEW_BAR;
pub use viewers::viewer::{Notice, ViewBar};

/// Прямоугольник на холсте: левый край и ширина в пикселях (дробные - для сглаживания), верх
/// и высота в строках пикселей. Одно и то же место берут и отрисовка, и попадание указателя.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: i32,
    pub(crate) width: f32,
    pub height: usize,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.left + self.width
    }

    /// Лежит ли точка внутри: левый и верхний края - внутри, правый и нижний - снаружи.
    pub(crate) fn contains(&self, (x, y): (f64, f64)) -> bool {
        x >= f64::from(self.left)
            && x < f64::from(self.right())
            && y >= f64::from(self.top)
            && y < f64::from(self.top) + self.height as f64
    }
}

const CODE_FONT: &[u8] = include_bytes!("../assets/JetBrainsMono.ttf");
const UI_FONT: &[u8] = include_bytes!("../assets/Onest.ttf");
/// Кегль кода при масштабе 1: от него считается масштаб из размера шрифта в настройках.
pub const FONT_SIZE: f32 = 13.0;
/// Высота строки кода при масштабе 1.
const LINE_HEIGHT: f32 = 20.0;
/// Высоты по токенам ДС при масштабе 1: строка дерева, списка и шапки (`size-row`), строка
/// статуса (`size-statusbar`), ряд вкладок и подвал панели (`size-head`).
const ROW: f32 = 24.0;
pub const STATUS: f32 = 24.0;
const HEAD: f32 = 36.0;

/// Подложки поверх фона (доли `text` из 255): под указателем (`fill-hover`), выбранное без
/// фокуса и плашка свёрнутого (`fill-selected`), нажатое и включённое (`fill-active`).
pub const FILL_HOVER: u32 = 0x0d;
pub const FILL_SELECTED: u32 = 0x1c;
pub const FILL_ACTIVE: u32 = 0x29;

/// Подложка на раме: `text` долей `alpha` поверх `chrome`.
fn on_frame(theme: &Theme, alpha: u32) -> u32 {
    blend(theme.chrome, theme.text, alpha)
}

/// Размер `pixels` при масштабе 1 в пикселях при масштабе `scale`, не меньше пикселя.
pub fn size(pixels: f32, scale: f32) -> usize {
    ((pixels * scale).round() as usize).max(1)
}

/// Начертание текста по стилям шрифтов дизайн-системы.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    /// Код в редакторе и области, разложенные в его ячейках (`code`): кегль следует за
    /// размером кода.
    Code,
    /// Моноширинный текст интерфейса кеглем кода по умолчанию: поле и имена файлов поиска по
    /// проекту; за размером кода не следует.
    Plain,
    /// Основной текст интерфейса: дерево, вкладки (`ui-body`).
    Body,
    /// Активная вкладка, имя проекта в заголовке (`ui-body-strong`).
    Strong,
    /// Строка статуса и подписи (`ui-caption`).
    Caption,
    /// Сегменты переключателей (`ui-label`).
    Label,
    /// Счётчики, git-буквы, даты в колонке авторов (`code-micro`).
    Small,
    /// Код в списках, подсказках и полях поиска (`code-small`).
    Mono,
    /// Поле запроса окна поиска файла (JetBrains Mono 15/20).
    Query,
    /// Заголовок окна поиска по проекту (Onest 14/20, 600).
    Title,
    /// Заголовок окошка вопроса (`ui-dialog`: Onest 16/22, 600).
    Dialog,
    /// Знак "PepeCode" стартового экрана (`ui-display`: Onest 28/32, 600).
    Display,
    /// Текст оформленного докблока: кегль кода, строка 125% (как "Rendered view" IDEA);
    /// следует за размером кода.
    Doc,
    /// Полужирный текст оформленного докблока.
    DocStrong,
    /// Код оформленного докблока: 96% кегля кода, строка 120%.
    DocCode,
    /// Подсказка в коде на плашке: 85% кегля кода; следует за размером кода.
    Inlay,
}

impl Face {
    pub(crate) const ALL: [Self; 16] = [
        Self::Code,
        Self::Plain,
        Self::Body,
        Self::Strong,
        Self::Caption,
        Self::Label,
        Self::Small,
        Self::Mono,
        Self::Query,
        Self::Title,
        Self::Dialog,
        Self::Display,
        Self::Doc,
        Self::DocStrong,
        Self::DocCode,
        Self::Inlay,
    ];

    /// Семейство, кегль и высота строки при масштабе 1, вес.
    const fn spec(self) -> (&'static str, f32, f32, u16) {
        match self {
            Self::Code | Self::Plain => ("JetBrains Mono", FONT_SIZE, LINE_HEIGHT, 400),
            Self::Body => ("Onest", 13.0, 18.0, 400),
            Self::Strong => ("Onest", 13.0, 18.0, 560),
            Self::Caption => ("Onest", 12.0, 16.0, 400),
            Self::Label => ("Onest", 12.0, 16.0, 560),
            Self::Small => ("JetBrains Mono", 11.0, 16.0, 400),
            Self::Mono => ("JetBrains Mono", 12.0, 18.0, 400),
            Self::Query => ("JetBrains Mono", 15.0, 20.0, 400),
            Self::Title => ("Onest", 14.0, 20.0, 600),
            Self::Dialog => ("Onest", 16.0, 22.0, 600),
            Self::Display => ("Onest", 28.0, 32.0, 600),
            Self::Doc => ("Onest", FONT_SIZE, FONT_SIZE * 1.25, 400),
            Self::DocStrong => ("Onest", FONT_SIZE, FONT_SIZE * 1.25, 700),
            Self::DocCode => (
                "JetBrains Mono",
                FONT_SIZE * 0.96,
                FONT_SIZE * 0.96 * 1.2,
                400,
            ),
            Self::Inlay => (
                "JetBrains Mono",
                FONT_SIZE * pepe_core::INLAY_SIZE,
                FONT_SIZE,
                400,
            ),
        }
    }

    /// Высота строки начертания в пикселях.
    pub(crate) fn line(self, scale: f32) -> usize {
        self.line_at(scale, code_zoom::get())
    }

    /// Высота строки начертания в пикселях при размере кода `code`.
    pub(crate) fn line_at(self, scale: f32, code: f32) -> usize {
        size(self.spec().2, scale * self.zoom(code))
    }

    /// Во сколько раз начертание крупнее своего кегля при масштабе интерфейса: у кода - `code`,
    /// размер кода к размеру шрифта интерфейса.
    fn zoom(self, code: f32) -> f32 {
        match self {
            Self::Code | Self::Doc | Self::DocStrong | Self::DocCode | Self::Inlay => code,
            _ => 1.0,
        }
    }

    /// Верх строки начертания, стоящей посередине полосы с верхом `top` и высотой `height`.
    pub(crate) fn centered(self, top: i32, height: usize, scale: f32) -> i32 {
        top + (height as i32 - self.line(scale) as i32) / 2
    }
}
const TAB_WIDTH: u16 = pepe_core::TAB_WIDTH as u16;
const PARAGRAPH_BREAKS: [char; 7] = ['\n', '\r', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2029}'];

pub const CURSOR_WIDTH: f32 = 2.0;
/// Поле ввода в строку: высота (`size-inline-control`) и поле текста внутри.
const INLINE: f32 = 20.0;
const FIELD_PAD: f32 = 6.0;
/// Отступ подписи строки от её конца, в символах.
const NOTE_GAP: f32 = 4.0;
/// Меньше стольких символов места - подпись строки не рисуется.
pub const NOTE_MIN: f32 = 12.0;

/// Оформление текста файла по его состоянию: цвета подсветки, вхождения поиска, знаки свёртки
/// и интерфейсов, ссылка, замечания, подпись строки и изменённые строки.
#[derive(Clone, Debug, Default)]
pub struct TextDecorations {
    pub tints: Option<Arc<Colors>>,
    /// Семантические токены сервера поверх `tints`: накладываются на рисуемые строки.
    pub tokens: Option<Arc<[crate::semantic::Token]>>,
    /// Вхождения поиска: строка и столбцы начала и конца, по порядку.
    pub marks: Arc<Vec<(usize, usize, usize)>>,
    /// Строки, с которых можно свернуть код, и последняя скрываемая строка каждой.
    pub foldable: Arc<Vec<(usize, usize)>>,
    /// Имена интерфейсов и их методов: у строки такого имени стоит знак реализаций.
    pub contracts: Arc<crate::syntax::Contracts>,
    /// Знаки у методов с родителем или наследниками, по порядку строк.
    pub method_signs: Arc<Vec<MethodSign>>,
    /// Слово, с которого можно перейти к определению: строка и границы в символах.
    pub link: Option<(usize, usize, usize)>,
    /// Места замечаний: строка, начало и конец в символах, ошибка ли это.
    pub problems: Arc<Vec<(usize, usize, usize, bool)>>,
    /// Строки начал замечаний: отметки у полосы прокрутки с подсказкой.
    pub starts: Arc<Vec<Start>>,
    /// Подпись после конца строки с этим номером.
    pub note: Option<(usize, String)>,
    /// Изменённые строки, по порядку: их фон подкрашен.
    pub changed: Arc<Vec<usize>>,
    /// Докблоки, которые показываются оформленными, по порядку: у первой строки каждого знак
    /// переключения вида, а свёрнутый высокой строкой рисуется оформленным.
    pub docs: Arc<Vec<DocBlock>>,
}

impl TextDecorations {
    /// Своё и чужое вместе: по каждому виду оформления - своё, если оно есть.
    pub fn or(self, other: &TextDecorations) -> Self {
        fn list<T>(own: Arc<Vec<T>>, other: &Arc<Vec<T>>) -> Arc<Vec<T>> {
            match own.is_empty() {
                true => Arc::clone(other),
                false => own,
            }
        }

        TextDecorations {
            tints: self.tints.or_else(|| other.tints.clone()),
            tokens: self.tokens.or_else(|| other.tokens.clone()),
            marks: list(self.marks, &other.marks),
            foldable: list(self.foldable, &other.foldable),
            contracts: list(self.contracts, &other.contracts),
            method_signs: list(self.method_signs, &other.method_signs),
            link: self.link.or(other.link),
            problems: list(self.problems, &other.problems),
            starts: list(self.starts, &other.starts),
            note: self.note.or_else(|| other.note.clone()),
            changed: list(self.changed, &other.changed),
            docs: list(self.docs, &other.docs),
        }
    }
}

/// Большое сравнивается по адресу: тот же список - то же оформление.
impl PartialEq for TextDecorations {
    fn eq(&self, other: &Self) -> bool {
        fn same<T: ?Sized>(own: &Option<Arc<T>>, other: &Option<Arc<T>>) -> bool {
            match (own, other) {
                (Some(own), Some(other)) => Arc::ptr_eq(own, other),
                (own, other) => own.is_none() && other.is_none(),
            }
        }

        same(&self.tints, &other.tints)
            && same(&self.tokens, &other.tokens)
            && Arc::ptr_eq(&self.marks, &other.marks)
            && Arc::ptr_eq(&self.foldable, &other.foldable)
            && Arc::ptr_eq(&self.contracts, &other.contracts)
            && Arc::ptr_eq(&self.method_signs, &other.method_signs)
            && Arc::ptr_eq(&self.problems, &other.problems)
            && Arc::ptr_eq(&self.starts, &other.starts)
            && Arc::ptr_eq(&self.changed, &other.changed)
            && Arc::ptr_eq(&self.docs, &other.docs)
            && (self.link, &self.note) == (other.link, &other.note)
    }
}

/// Строка, с которой начинаются замечания: среди них есть ошибка, их тексты через точку.
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub line: usize,
    pub error: bool,
    pub text: Arc<str>,
}

/// Отрисовщик окна: шрифты, кэши разложенного, значки, тема и карта попаданий кадра (`hits`).
/// Все элементы интерфейса рисуются его методами; нажимаемые при этом оставляют в карте своё
/// место с ролью.
pub struct Painter {
    fonts: FontSystem,
    glyphs: SwashCache,
    /// Видимые строки файла по индексу строки.
    rows: HashMap<(usize, usize), Row>,
    /// Для чего разложены `rows`.
    rows_for: LayoutKey,
    /// Нарисованный текст кадра и разложенные строки предпросмотра поиска и другой панели.
    grid: editor::text::Grid,
    /// `rows` разложены для правой панели.
    rows_right: bool,
    /// Масштаб и ширина символа при нём.
    cell: (f32, f32),
    /// Масштаб и разложенные при нём подписи вкладок и строк дерева.
    labels: kit::Labels,
    /// Растры значков при текущем масштабе.
    icons: kit::Rasters,
    theme: Theme,
    /// Файлы с замечаниями по порядку путей и есть ли ошибка: их имена во вкладках и в дереве
    /// подчёркнуты волной цвета худшего уровня.
    flagged: Arc<Vec<(std::path::PathBuf, bool)>>,
    /// Корень проекта, состояния файлов в git и красить ли папки с изменениями внутри: цвет
    /// имён (`name_color`).
    names: (
        std::path::PathBuf,
        Arc<crate::git_status::GitStatuses>,
        bool,
    ),
    /// Значок приложения для заголовка окна и он же, уменьшенный до стороны в пикселях.
    favicon: Option<Picture>,
    favicon_scaled: Option<(usize, Vec<u32>)>,
    /// Значок приложения, уменьшенный для стартового экрана.
    logo_scaled: Option<(usize, Vec<u32>)>,
    /// Нажимаемое место под указателем.
    hover: Target,
    /// Карта попаданий кадра.
    hits: Hits,
    /// Ожидание подсказки под указателем.
    tip_wait: kit::TipWait,
    /// Рисуется другая панель редактора: её элементы в карту не попадают.
    mute: bool,
    /// Поля ввода кадра в пикселях окна: место, сдвиг и границы символов для попадания в символ.
    fields: Vec<(usize, FieldSpot, f32, Vec<f32>)>,
    /// Разложенный документ предпросмотра Markdown.
    document: viewers::markdown::Document,
    /// Нарисованная область картинки.
    scaled: viewers::image::Scaled,
    shadows: kit::Shadows,
    /// Нажимаемые ссылки кадра по порядку (`Target::Link`): описания подсказки о слове и
    /// оформленных докблоков.
    links: Vec<Link>,
    /// Подписи сочетаний действий из раскладки приложения.
    keys: crate::keys::Labels,
}

/// Ширина кадра, масштаб, число цифр в номерах строк и ширина символа, при которых разложены
/// строки. По ширине символа из ключа поиск места под точкой сходится с разложенным.
type LayoutKey = (usize, f32, usize, f32);

#[derive(Clone)]
pub(crate) struct LaidOutLines {
    glyphs: Vec<LayoutGlyph>,
    /// Расстояние от верха строки до базовой линии.
    baseline: f32,
    pub(crate) width: f32,
    /// Левый край каждого символа и правый край последнего, в порядке символов строки.
    pub(crate) stops: Vec<f32>,
    /// Строка, шрифт и высота строки - для списка нарисованного.
    #[cfg(any(test, feature = "drawn"))]
    drawn: (String, &'static str, u16, f32),
}

/// Встроенные шрифты: JetBrains Mono и Onest.
pub(crate) fn own_fonts() -> FontSystem {
    let mut db = fontdb::Database::new();
    db.load_font_source(fontdb::Source::Binary(Arc::new(CODE_FONT)));
    db.load_font_source(fontdb::Source::Binary(Arc::new(UI_FONT)));

    FontSystem::new_with_locale_and_db("en-US".into(), db)
}

impl Painter {
    /// Отрисовщик со встроенными шрифтами (JetBrains Mono, Onest) и тёмной темой.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            fonts: own_fonts(),
            glyphs: SwashCache::new(),
            rows: HashMap::new(),
            rows_for: (0, 0.0, 0, 0.0),
            grid: Default::default(),
            rows_right: false,
            cell: (0.0, 0.0),
            labels: kit::Labels::default(),
            icons: kit::Rasters::default(),
            theme: Theme::DARK,
            keys: Default::default(),
            flagged: Arc::default(),
            names: Default::default(),
            favicon: None,
            favicon_scaled: None,
            links: Vec::new(),
            logo_scaled: None,
            hover: Target::Nothing,
            hits: Hits::default(),
            tip_wait: kit::TipWait::default(),
            mute: false,
            fields: Vec::new(),
            document: viewers::markdown::Document::default(),
            scaled: viewers::image::Scaled::default(),
            shadows: Default::default(),
        }
    }

    /// Рисует редактор: текст файла (или картинку по `shot`, или надпись `notice` посреди
    /// вкладки не с текстом); `caret` - рисовать ли курсор.
    pub fn pane(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (editor, decor, shot, notice): (
            Option<&Editor>,
            &TextDecorations,
            Option<ImageView>,
            Option<&Notice>,
        ),
        caret: bool,
    ) {
        self.labels.next_frame();
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.background);
        match editor {
            Some(editor) if editor.buffer().is_supported() => {
                self.text(canvas, scale, editor, decor, caret);
            }
            Some(_) if let Some(shot) = shot => {
                self.image(canvas, scale, height, shot);
            }
            Some(_) => {
                if let Some(notice) = notice {
                    self.notice(canvas, scale, notice);
                }
            }
            None => {}
        }
    }

    /// Клавиши у правой (`right`) или левой панели: её разложенные строки становятся основными.
    pub fn side(&mut self, right: bool) {
        if std::mem::replace(&mut self.rows_right, right) != right {
            self.swap_other();
        }
    }

    /// Рисует другую панель редактора: без курсора, подсветки под указателем и со своими
    /// разложенными строками.
    pub fn other_pane(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        parts: (
            Option<&Editor>,
            &TextDecorations,
            Option<ImageView>,
            Option<&Notice>,
        ),
    ) {
        let hover = std::mem::replace(&mut self.hover, Target::Nothing);
        self.swap_other();
        let sheet = self.grid.drawing(Sheet::Other);
        self.mute = true;
        self.pane(canvas, scale, parts, false);
        self.mute = false;
        self.grid.drawing(sheet);
        self.swap_other();
        self.hover = hover;
    }

    fn swap_other(&mut self) {
        std::mem::swap(&mut self.rows, &mut self.grid.other.0);
        std::mem::swap(&mut self.rows_for, &mut self.grid.other.1);
    }

    /// Рисуемое дальше не оставляет мест в карте кадра (`true`): оно о другой панели.
    pub fn set_hits_muted(&mut self, mute: bool) {
        self.mute = mute;
    }

    /// Задаёт нажимаемое место под указателем: оно рисуется подсвеченным.
    pub fn hover(&mut self, hover: Target) {
        self.hover = hover;
    }

    /// Задаёт значок приложения в заголовке окна.
    pub fn favicon(&mut self, picture: Picture) {
        (self.favicon, self.favicon_scaled, self.logo_scaled) = (Some(picture), None, None);
    }

    /// Задаёт файлы с замечаниями и есть ли среди них ошибка.
    pub fn flagged(&mut self, flagged: Arc<Vec<(std::path::PathBuf, bool)>>) {
        self.flagged = flagged;
    }

    /// Задаёт корень проекта `root` и состояния его файлов в git для цвета имён; `folders` -
    /// красить папки с изменениями внутри.
    pub fn names(
        &mut self,
        root: &std::path::Path,
        statuses: Arc<crate::git_status::GitStatuses>,
        folders: bool,
    ) {
        if self.names.0 != root {
            self.names.0 = root.to_owned();
        }
        (self.names.1, self.names.2) = (statuses, folders);
    }

    /// Цвет волны под именем `path` по худшему замечанию: ошибка - красный, одни
    /// предупреждения - жёлтый; у каталога (`dir`) - по файлам внутри. Без замечаний - `None`.
    fn squiggle_color(&self, path: &std::path::Path, dir: bool) -> Option<u32> {
        // Пути по порядку: файлы каталога идут подряд сразу за ним.
        let first = self
            .flagged
            .partition_point(|(file, _)| file.as_path() < path);
        let inside = self.flagged[first..]
            .iter()
            .take_while(|(file, _)| file == path || dir && file.starts_with(path));
        let error = inside.fold(None, |worst: Option<bool>, &(_, error)| {
            Some(worst.unwrap_or(false) || error)
        })?;

        Some(if error {
            self.theme.error
        } else {
            self.theme.warning
        })
    }

    /// Меняет цвета интерфейса.
    pub fn set_theme(&mut self, theme: Theme) {
        // Прозрачные места картинки смешаны с фоном прежней темы.
        self.scaled.reset();
        self.theme = theme;
    }

    /// Задаёт подписи сочетаний действий.
    pub fn set_keys(&mut self, keys: crate::keys::Labels) {
        self.keys = keys;
    }

    /// Забывает разложенные строки: показан другой файл.
    pub fn forget_rows(&mut self) {
        self.rows.clear();
    }

    /// Задаёт размер кода `zoom` к размеру шрифта интерфейса: код, его ячейка и строка
    /// раскладываются заново, интерфейс не меняется.
    pub fn set_code_zoom(&mut self, zoom: f32) {
        if !code_zoom::set(zoom) {
            return;
        }
        self.rows.clear();
        self.cell = (f32::NAN, 0.0);
        for face in [
            Face::Code,
            Face::Doc,
            Face::DocStrong,
            Face::DocCode,
            Face::Inlay,
        ] {
            self.labels.forget(face);
        }
    }

    /// Ширина символа в пикселях.
    pub fn cell_width(&mut self, scale: f32) -> f32 {
        if self.cell.0 != scale {
            self.cell = (scale, shape(&mut self.fonts, "0", scale).width);
        }

        self.cell.1
    }

    /// Сколько символов помещается правее номеров строк в редакторе шириной `width`, не меньше
    /// одного.
    pub fn text_columns(&mut self, width: usize, scale: f32, editor: &Editor) -> f64 {
        let cell = self.cell_width(scale);

        text_columns(width, scale, cell, editor)
    }
}

/// То же при ширине символа `cell`: без шрифтов, по готовой мерке.
pub fn text_columns(width: usize, scale: f32, cell: f32, editor: &Editor) -> f64 {
    let gutter = editor::text::gutter_width(editor::text::digits(editor), scale, cell);
    f64::from((width as f32 - gutter) / cell).max(1.0)
}

/// Число строк текста, целиком помещающихся в кадр высотой `height`, не меньше одной.
pub fn page(height: usize, scale: f32) -> usize {
    (height / line_height(scale)).max(1)
}

/// Высота строки кода.
pub fn line_height(scale: f32) -> usize {
    Face::Code.line(scale)
}

#[cfg(test)]
pub(super) mod tests {
    use pepe_core::Buffer;

    use super::*;

    const BACKGROUND: u32 = Theme::DARK.background;
    const WIDTH: usize = 400;

    pub(super) fn editor(name: &str, content: &str) -> Editor {
        let dir = crate::util::TempDir::new("paint");
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();

        Editor::new(Buffer::open(&path).unwrap())
    }

    /// Область во весь кадр шириной `width`.
    pub(super) fn whole(pixels: &mut [u32], width: usize) -> Canvas<'_> {
        let height = pixels.len() / width;
        let area = Area {
            left: 0,
            top: 0,
            width,
            height,
        };

        Canvas::new(pixels, width, area)
    }

    #[test]
    fn code_and_interface_fonts_have_every_letter() {
        let mut painter = Painter::new();
        let letters: String = ('!'..='~')
            .chain('А'..='я')
            .chain(['Ё', 'ё', '…', '·'])
            .collect();
        for face in [
            Face::Code,
            Face::Body,
            Face::Strong,
            Face::Caption,
            Face::Mono,
            Face::Query,
            Face::Title,
        ] {
            let laid = shape_with(&mut painter.fonts, &letters, 1.0, face);
            assert_eq!(laid.glyphs.len(), letters.chars().count(), "{face:?}");
            assert!(
                laid.glyphs.iter().all(|glyph| glyph.glyph_id != 0),
                "{face:?}"
            );
        }
        // Моноширинный: у всех букв кода одна ширина, полужирная Onest шире обычной.
        let code = shape_with(&mut painter.fonts, &letters, 1.0, Face::Code);
        assert!(code.glyphs.iter().all(|glyph| glyph.w == code.glyphs[0].w));
        let body = shape_with(&mut painter.fonts, "Настройки", 1.0, Face::Body).width;
        let strong = shape_with(&mut painter.fonts, "Настройки", 1.0, Face::Strong).width;
        assert!(strong > body);
    }

    #[test]
    fn wave_takes_the_color_of_the_worst_problem() {
        let mut painter = Painter::new();
        let path = std::path::PathBuf::from;
        painter.flagged(Arc::new(vec![
            (path("/p/a/x.php"), false),
            (path("/p/a/y.php"), true),
            (path("/p/b/z.php"), false),
        ]));
        let color = |file: &str, dir| painter.squiggle_color(std::path::Path::new(file), dir);
        let theme = painter.theme;
        assert_eq!(color("/p/a/x.php", false), Some(theme.warning));
        assert_eq!(color("/p/a/y.php", false), Some(theme.error));
        assert_eq!(color("/p/a", true), Some(theme.error));
        assert_eq!(color("/p/b", true), Some(theme.warning));
        assert_eq!(color("/p/c.php", false), None);
        assert_eq!(color("/p/a/x", true), None);
    }

    #[test]
    fn decorations_of_two_owners_are_drawn_together() {
        let found = TextDecorations {
            marks: Arc::new(vec![(1, 2, 3)]),
            link: Some((0, 1, 2)),
            ..Default::default()
        };
        let changed = TextDecorations {
            changed: Arc::new(vec![4]),
            link: Some((9, 9, 9)),
            ..Default::default()
        };
        let both = found.clone().or(&changed);
        assert_eq!((both.marks.len(), both.changed.len()), (1, 1));
        assert_eq!(both.link, found.link);
        assert!(both != found && both == both.clone());
    }

    #[test]
    fn page_counts_whole_text_rows() {
        assert_eq!(page(1013, 1.0), 50);
        assert_eq!(page(10, 1.0), 1);
    }

    #[test]
    fn unsupported_file_shows_its_notice_instead_of_text() {
        let dir = crate::util::TempDir::new("paint-binary");
        let path = dir.join("binary");
        std::fs::write(&path, [0x00, 0xff]).unwrap();
        let editor = Editor::new(Buffer::open(&path).unwrap());
        let height = 200;
        let mut pixels = vec![0; WIDTH * height];
        let mut canvas = tests::whole(&mut pixels, WIDTH);
        let notice = Notice {
            sign: Icon::File,
            error: false,
            title: "двоичный файл".into(),
            detail: "1 Б".into(),
        };
        let mut painter = Painter::new();
        let parts = (
            Some(&editor),
            &TextDecorations::default(),
            None,
            Some(&notice),
        );
        painter.pane(&mut canvas, 1.0, parts, true);

        // Номеров строк и курсора нет: верх и левый край пусты, надпись - посередине.
        let row = |y: usize| &pixels[y * WIDTH..(y + 1) * WIDTH];
        assert!(row(2).iter().all(|&pixel| pixel == BACKGROUND));
        assert!((0..height).all(|y| row(y)[..40].iter().all(|&pixel| pixel == BACKGROUND)));
        let drawn = (height / 3..2 * height / 3).any(|y| row(y).iter().any(|&p| p != BACKGROUND));
        assert!(drawn);
    }
}
