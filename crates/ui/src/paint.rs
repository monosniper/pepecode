//! Отрисовщик окна: шрифты, шейпинг и кэши разложенного, рисование глифов, кадр редактора,
//! общие константы. Общие элементы - `kit`, текст редактора - `text`, экраны - остальные модули.

use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

use cosmic_text::{
    Attrs, AttrsList, CacheKeyFlags, Family, FontSystem, Hinting, LayoutGlyph, ShapeLine, Shaping,
    SwashCache, Wrap, fontdb,
};
use pepe_core::{Cursor, Editor};

use crate::{
    picture::Picture,
    syntax::{Colors, Span},
    theme::{BOLD, ITALIC, ROMAN, Theme},
};

mod chrome;
mod editor;
mod files;
mod kit;
mod lang;
mod search;
mod vcs;
mod viewers;

pub use chrome::form::{Card, Control, Field, Form, Part, ROW as FORM_ROW, Spot, form_area};
pub use chrome::modal::{Check, Dialog, Focus, ModalSpot, Role};
pub use chrome::status::{Job, Status, Tone};
pub(crate) use chrome::title::title_height;
pub use chrome::title::{Button, Heading};
pub use chrome::welcome::welcome_fit;
pub use editor::layout::{Grip, Halves, Layout, layout, pane_gap, panel_gap, panel_width};
pub use editor::popup::{Look, POPUP_ROWS, PopRow, PopupSpot, PopupView, Sign};
pub use editor::scrollbar::{bar_left, thumb, thumb_scroll};
pub use editor::tabs::{TAB_ROWS, tab_row_top};
pub use editor::text::cursor_column;
use editor::text::{Row, rows_from};
pub use files::tree::{Head, HeadSpot, TreeEdit, TreeMarks, footer_height, row_height, tree_page};
pub use kit::{
    Aim, Area, BarButton, Canvas, EmptyItem, FieldSpot, FindButton, Hits, Icon, Input, Size,
    Target, Tip, WelcomeSpot, Zone, ZoomButton, file_icon,
};
pub(crate) use kit::{Layer, blend, wave};
pub use lang::doc::DocBlock;
pub use lang::info::{InfoRow, Link};
pub use search::finder::{FileRow, FilesView, GrepRow, GrepView};
pub use vcs::branches::{BranchLine, BranchesView};
pub use viewers::archive::{ArchiveSheet, archive_rows};
pub use viewers::image::{Shot, Zoom, fit_zoom};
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
    pub(crate) fn right(&self) -> f32 {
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
/// Размер кода к размеру шрифта интерфейса (`Face::Code`). Общий на процесс: высоту строки кода
/// спрашивают и без отрисовщика (`line_height`).
static CODE_ZOOM: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
/// Высота строки кода при масштабе 1.
const LINE_HEIGHT: f32 = 20.0;
/// Высоты по токенам ДС при масштабе 1: строка дерева, списка и шапки (`size-row`), строка
/// статуса (`size-statusbar`), ряд вкладок и подвал панели (`size-head`).
const ROW: f32 = 24.0;
const STATUS: f32 = 24.0;
const HEAD: f32 = 36.0;

/// Подложки поверх фона (доли `text` из 255): под указателем (`fill-hover`), выбранное без
/// фокуса и плашка свёрнутого (`fill-selected`), нажатое и включённое (`fill-active`).
const FILL_HOVER: u32 = 0x0d;
const FILL_SELECTED: u32 = 0x1c;
const FILL_ACTIVE: u32 = 0x29;

/// Подложка на раме: `text` долей `alpha` поверх `chrome`.
fn on_frame(theme: &Theme, alpha: u32) -> u32 {
    blend(theme.chrome, theme.text, alpha)
}

/// Размер `pixels` при масштабе 1 в пикселях при масштабе `scale`, не меньше пикселя.
fn size(pixels: f32, scale: f32) -> usize {
    ((pixels * scale).round() as usize).max(1)
}

/// Начертание текста по стилям шрифтов дизайн-системы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Face {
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
}

impl Face {
    pub(crate) const ALL: [Self; 15] = [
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
        }
    }

    /// Высота строки начертания в пикселях.
    pub(crate) fn line(self, scale: f32) -> usize {
        size(self.spec().2, scale * self.zoom())
    }

    /// Во сколько раз начертание крупнее своего кегля при масштабе интерфейса: у кода - размер
    /// кода к размеру шрифта интерфейса.
    fn zoom(self) -> f32 {
        match self {
            Self::Code | Self::Doc | Self::DocStrong | Self::DocCode => {
                f32::from_bits(CODE_ZOOM.load(Ordering::Relaxed))
            }
            _ => 1.0,
        }
    }

    /// Верх строки начертания, стоящей посередине полосы с верхом `top` и высотой `height`.
    pub(crate) fn centered(self, top: i32, height: usize, scale: f32) -> i32 {
        top + (height as i32 - self.line(scale) as i32) / 2
    }
}
const TAB_WIDTH: u16 = 4;
const PARAGRAPH_BREAKS: [char; 7] = ['\n', '\r', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2029}'];

const CURSOR_WIDTH: f32 = 2.0;
/// Поле ввода в строку: высота (`size-inline-control`) и поле текста внутри.
const INLINE: f32 = 20.0;
const FIELD_PAD: f32 = 6.0;
/// Отступ подписи строки от её конца, в символах.
const NOTE_GAP: f32 = 4.0;

/// Оформление текста файла по его состоянию: цвета подсветки, вхождения поиска, знаки свёртки
/// и интерфейсов, ссылка, замечания, подпись строки и изменённые строки.
#[derive(Clone, Default)]
pub struct Decor {
    pub tints: Option<Arc<Colors>>,
    /// Семантические токены сервера поверх `tints`: накладываются на рисуемые строки.
    pub tokens: Option<Arc<[crate::semantic::Token]>>,
    /// Вхождения поиска: строка и столбцы начала и конца, по порядку.
    pub marks: Arc<Vec<(usize, usize, usize)>>,
    /// Строки, с которых можно свернуть код, и последняя скрываемая строка каждой.
    pub foldable: Arc<Vec<(usize, usize)>>,
    /// Имена интерфейсов и их методов: у строки такого имени стоит знак реализаций.
    pub contracts: Arc<crate::syntax::Contracts>,
    /// Строки методов, реализующих метод интерфейса: у них знак перехода к нему.
    pub ups: Arc<Vec<usize>>,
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
    rows: HashMap<usize, Row>,
    /// Для чего разложены `rows`.
    rows_for: LaidFor,
    /// Свои разложенные строки и их ключ у редактора предпросмотра поиска по проекту: он
    /// рисуется в том же кадре, что редактор под окошком.
    peek_rows: (HashMap<usize, Row>, LaidFor),
    /// Разложенные строки и их ключ у другой панели редактора: попадание указателя считается
    /// по `rows` панели с клавишами.
    other_rows: (HashMap<usize, Row>, LaidFor),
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
    /// Поля ввода кадра в пикселях окна: место для попадания в символ.
    fields: Vec<(usize, FieldSpot)>,
    /// Разложенный документ предпросмотра Markdown.
    document: viewers::markdown::Document,
    /// Нарисованная область картинки.
    scaled: viewers::image::Scaled,
    /// Маски теней по их ключу.
    shadows: Vec<(ShadowKey, kit::Mask)>,
    /// Нажимаемые ссылки кадра по порядку (`Target::Link`): описания подсказки о слове и
    /// оформленных докблоков.
    links: Vec<Link>,
}

/// Маска тени: ширина, высота и дробная часть левого края поверхности, вид, масштаб, тёмная
/// ли тема.
type ShadowKey = ((u32, usize, u32), kit::Lift, f32, bool);

/// Ширина кадра, масштаб, число цифр в номерах строк и ширина символа, при которых разложены
/// строки. По ширине символа из ключа поиск места под точкой сходится с разложенным.
type LaidFor = (usize, f32, usize, f32);

struct Laid {
    glyphs: Vec<LayoutGlyph>,
    /// Расстояние от верха строки до базовой линии.
    baseline: f32,
    width: f32,
    /// Левый край каждого символа и правый край последнего, в порядке символов строки.
    stops: Vec<f32>,
}

impl Painter {
    /// Отрисовщик со встроенными шрифтами (JetBrains Mono, Onest) и тёмной темой.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut db = fontdb::Database::new();
        db.load_font_source(fontdb::Source::Binary(Arc::new(CODE_FONT)));
        db.load_font_source(fontdb::Source::Binary(Arc::new(UI_FONT)));

        Self {
            fonts: FontSystem::new_with_locale_and_db("en-US".into(), db),
            glyphs: SwashCache::new(),
            rows: HashMap::new(),
            rows_for: (0, 0.0, 0, 0.0),
            peek_rows: (HashMap::new(), (0, 0.0, 0, 0.0)),
            other_rows: (HashMap::new(), (0, 0.0, 0, 0.0)),
            rows_right: false,
            cell: (0.0, 0.0),
            labels: kit::Labels::default(),
            icons: kit::Rasters::default(),
            theme: Theme::DARK,
            flagged: Arc::default(),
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
            shadows: Vec::new(),
        }
    }

    /// Рисует редактор: текст файла (или картинку по `shot`, или надпись `notice` посреди
    /// вкладки не с текстом); `caret` - рисовать ли курсор.
    pub fn pane(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (editor, decor, shot, notice): (Option<&Editor>, &Decor, Option<Shot>, Option<&Notice>),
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
        parts: (Option<&Editor>, &Decor, Option<Shot>, Option<&Notice>),
    ) {
        let hover = std::mem::replace(&mut self.hover, Target::Nothing);
        self.swap_other();
        self.mute = true;
        self.pane(canvas, scale, parts, false);
        self.mute = false;
        self.swap_other();
        self.hover = hover;
    }

    fn swap_other(&mut self) {
        std::mem::swap(&mut self.rows, &mut self.other_rows.0);
        std::mem::swap(&mut self.rows_for, &mut self.other_rows.1);
    }

    /// Рисуемое дальше не оставляет мест в карте кадра (`true`): оно о другой панели.
    pub fn mute(&mut self, mute: bool) {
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

    /// Цвет волны под именем `path` по худшему замечанию: ошибка - красный, одни
    /// предупреждения - жёлтый; у каталога (`dir`) - по файлам внутри. Без замечаний - `None`.
    fn wave_color(&self, path: &std::path::Path, dir: bool) -> Option<u32> {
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

    /// Забывает разложенные строки: показан другой файл.
    pub fn forget_rows(&mut self) {
        self.rows.clear();
    }

    /// Задаёт размер кода `zoom` к размеру шрифта интерфейса: код, его ячейка и строка
    /// раскладываются заново, интерфейс не меняется.
    pub fn set_code_zoom(&mut self, zoom: f32) {
        if CODE_ZOOM.swap(zoom.to_bits(), Ordering::Relaxed) == zoom.to_bits() {
            return;
        }
        self.rows.clear();
        self.cell = (f32::NAN, 0.0);
        for face in [Face::Code, Face::Doc, Face::DocStrong, Face::DocCode] {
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
        let columns = f64::from((width as f32 - self.gutter(editor, scale)) / cell);

        columns.max(1.0)
    }
}

fn shape(fonts: &mut FontSystem, text: &str, scale: f32) -> Laid {
    shape_with(fonts, text, scale, Face::Code)
}

/// Строка без разделителей параграфов: на строке из нескольких параграфов разного направления
/// ShapeLine паникует. Знак заменяется пробелом той же длины в байтах: байты глифов остаются
/// байтами исходной строки, по ним ищутся участки цвета.
fn unbroken(text: &str) -> Cow<'_, str> {
    if !text.contains(PARAGRAPH_BREAKS) {
        return text.into();
    }

    (text.chars())
        .map(|sign| match sign {
            '\u{85}' => '\u{a0}',
            '\u{2029}' => '\u{2007}',
            sign if PARAGRAPH_BREAKS.contains(&sign) => ' ',
            sign => sign,
        })
        .collect::<String>()
        .into()
}

/// Раскладывает строку начертанием `face`.
fn shape_with(fonts: &mut FontSystem, text: &str, scale: f32, face: Face) -> Laid {
    let (family, size, _, weight) = face.spec();
    let font = Font {
        family,
        size: size * scale * face.zoom(),
        line: face.line(scale) as f32,
        weight,
    };

    shape_font(fonts, text, font)
}

/// Шрифт строки в пикселях: семейство, кегль, высота строки, вес.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Font {
    pub(crate) family: &'static str,
    pub(crate) size: f32,
    pub(crate) line: f32,
    pub(crate) weight: u16,
}

/// Раскладывает строку шрифтом `font`. Onest - полным шейпингом (у вариативного шрифта Basic
/// берёт ширины исходного начертания, без веса), моноширинные - простым.
fn shape_font(fonts: &mut FontSystem, text: &str, font: Font) -> Laid {
    let text = unbroken(text);
    let attrs = Attrs::new()
        .family(Family::Name(font.family))
        .weight(cosmic_text::Weight(font.weight));
    let attrs = AttrsList::new(&attrs);
    let shaping = match font.family {
        "Onest" => Shaping::Advanced,
        _ => Shaping::Basic,
    };
    let line = ShapeLine::new(fonts, &text, &attrs, shaping, TAB_WIDTH)
        .layout(font.size, None, Wrap::None, None, None, Hinting::Disabled)
        .swap_remove(0);
    let mut glyphs = line.glyphs;
    let stops = glyphs.iter().map(|glyph| glyph.x).chain([line.w]).collect();
    // У таба нет глифа в шрифте, вместо него рисовалась бы заглушка.
    glyphs.retain(|glyph| text.as_bytes()[glyph.start] != b'\t');

    Laid {
        glyphs,
        baseline: (font.line + line.max_ascent - line.max_descent) / 2.0,
        width: line.w,
        stops,
    }
}

impl Painter {
    /// Пишет подпись `text` начертанием `face` от точки `at` (верх строки начертания) цветом
    /// `color` через кэш подписей; возвращает её ширину.
    fn write(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        face: Face,
        text: impl AsRef<str>,
        (x, y): (f32, i32),
        color: u32,
    ) -> f32 {
        let laid = kit::label(&mut self.labels, &mut self.fonts, face, text, scale);
        draw(canvas, &mut self.fonts, &mut self.glyphs, laid, x, y, color);

        laid.width
    }

    /// Ширина подписи `text` начертанием `face`: из того же кэша, что и `write`.
    fn measure(&mut self, face: Face, text: impl AsRef<str>, scale: f32) -> f32 {
        kit::label(&mut self.labels, &mut self.fonts, face, text, scale).width
    }
}

/// Рисует разложенную строку от точки (`left`, `top`) одним цветом.
fn draw(
    canvas: &mut Canvas,
    fonts: &mut FontSystem,
    glyphs: &mut SwashCache,
    laid: &Laid,
    left: f32,
    top: i32,
    color: u32,
) {
    draw_tinted(canvas, fonts, glyphs, laid, (left, top), color, None);
}

/// Рисует разложенную строку от точки. `tint` - подсветка синтаксиса: участки
/// строки файла, байт строки, с которого начинается разложенное окно, и тема с цветами и
/// начертаниями видов; глиф вне участков рисуется цветом `color`. Курсив наклоняет глиф, а
/// полужирный берёт вес вариативного шрифта: ширина глифа моноширинного шрифта от этого не
/// меняется, раскладка остаётся прежней.
fn draw_tinted(
    canvas: &mut Canvas,
    fonts: &mut FontSystem,
    glyphs: &mut SwashCache,
    laid: &Laid,
    (left, top): (f32, i32),
    color: u32,
    tint: Option<(&[Span], usize, &Theme)>,
) {
    draw_glyphs(
        canvas,
        (fonts, glyphs),
        laid,
        (left, top),
        (color, ROMAN),
        tint,
    );
}

/// Рисует разложенную строку от точки одним цветом; `slant` - курсив или полужирный поверх.
fn draw_slanted(
    canvas: &mut Canvas,
    (fonts, glyphs): (&mut FontSystem, &mut SwashCache),
    laid: &Laid,
    at: (f32, i32),
    (color, slant): (u32, u8),
) {
    draw_glyphs(canvas, (fonts, glyphs), laid, at, (color, slant), None);
}

fn draw_glyphs(
    canvas: &mut Canvas,
    (fonts, glyphs): (&mut FontSystem, &mut SwashCache),
    laid: &Laid,
    (left, top): (f32, i32),
    (color, plain): (u32, u8),
    tint: Option<(&[Span], usize, &Theme)>,
) {
    let mut span = 0;
    for glyph in &laid.glyphs {
        // Участок под глифом ищется с прошлого места: в тексте слева направо глифы идут
        // по порядку байтов.
        let (color, slant) = tint.map_or((color, plain), |(spans, base, theme)| {
            let byte = (base + glyph.start) as u32;
            while spans.get(span).is_some_and(|&(_, end, _)| end <= byte) {
                span += 1;
            }
            match spans.get(span) {
                Some(&(start, _, class)) if start <= byte => {
                    (theme.syntax[class.index()], theme.slant[class.index()])
                }
                _ => (color, ROMAN),
            }
        });
        // Глифы за левым или правым краем кадра не ищутся в кэше растров; запас в ширину глифа
        // оставляет выступающие за свою ячейку части.
        if left + glyph.x + 2.0 * glyph.w < 0.0
            || left + glyph.x - glyph.w >= canvas.area.width as f32
        {
            continue;
        }
        let mut physical = glyph.physical((left, top as f32 + laid.baseline), 1.0);
        match slant {
            ITALIC => physical.cache_key.flags |= CacheKeyFlags::FAKE_ITALIC,
            BOLD => physical.cache_key.font_weight = fontdb::Weight::BOLD,
            _ => {}
        }
        let Some(image) = glyphs.get_image(fonts, physical.cache_key) else {
            continue;
        };
        // Встроенный шрифт без цветных глифов: в `data` один байт покрытия на пиксель.
        let width = image.placement.width as usize;
        let left = physical.x + image.placement.left;
        let top = physical.y - image.placement.top;
        // Видимые колонки глифа.
        let from = (-left).clamp(0, width as i32) as usize;
        let to = (canvas.area.width as i32 - left).clamp(0, width as i32) as usize;
        if from == to {
            continue;
        }
        for (row, coverage) in image.data.chunks_exact(width).enumerate() {
            let y = top + row as i32;
            if y < 0 {
                continue;
            }
            let start = (left + from as i32) as usize;
            let Some(pixels) = canvas.row(y as usize).get_mut(start..start + to - from) else {
                break;
            };
            for (pixel, &alpha) in pixels.iter_mut().zip(&coverage[from..to]) {
                *pixel = blend(*pixel, color, alpha as u32);
            }
        }
    }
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

    #[test]
    fn paragraph_breaks_become_spaces_of_the_same_byte_length() {
        let text = "a\u{85}b\u{2029}c\rd";
        let plain = unbroken(text);
        assert_eq!(plain.len(), text.len());
        assert!(!plain.contains(PARAGRAPH_BREAKS));
        assert_eq!(plain.find('c'), text.find('c'));
        assert!(matches!(unbroken("abc"), Cow::Borrowed(_)));
    }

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
        let color = |file: &str, dir| painter.wave_color(std::path::Path::new(file), dir);
        let theme = painter.theme;
        assert_eq!(color("/p/a/x.php", false), Some(theme.warning));
        assert_eq!(color("/p/a/y.php", false), Some(theme.error));
        assert_eq!(color("/p/a", true), Some(theme.error));
        assert_eq!(color("/p/b", true), Some(theme.warning));
        assert_eq!(color("/p/c.php", false), None);
        assert_eq!(color("/p/a/x", true), None);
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
        std::fs::write(&path, [0xff]).unwrap();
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
        let parts = (Some(&editor), &Decor::default(), None, Some(&notice));
        painter.pane(&mut canvas, 1.0, parts, true);

        // Номеров строк и курсора нет: верх и левый край пусты, надпись - посередине.
        let row = |y: usize| &pixels[y * WIDTH..(y + 1) * WIDTH];
        assert!(row(2).iter().all(|&pixel| pixel == BACKGROUND));
        assert!((0..height).all(|y| row(y)[..40].iter().all(|&pixel| pixel == BACKGROUND)));
        let drawn = (height / 3..2 * height / 3).any(|y| row(y).iter().any(|&p| p != BACKGROUND));
        assert!(drawn);
    }
}
