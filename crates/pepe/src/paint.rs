//! Отрисовщик окна: шрифты, шейпинг и кэши разложенного, рисование глифов, кадр редактора,
//! полоса прокрутки и строка статуса. Холст - `canvas`, текст редактора - `text`.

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

mod archive;
mod blame;
mod branches;
mod button;
mod canvas;
mod chrome;
mod field;
mod findbar;
mod finder;
mod float;
mod form;
mod hits;
pub mod icons;
mod image;
mod info;
mod labels;
mod markdown;
mod modal;
mod pdf;
mod popup;
mod table;
mod text;
mod title;
mod viewer;
mod welcome;

pub use archive::{ArchiveSheet, archive_rows};
pub use branches::{BranchLine, BranchesView};
pub(crate) use canvas::wave;
pub use canvas::{Area, Canvas, blend};
pub use chrome::{
    Grip, Halves, Head, HeadSpot, Layout, TAB_ROWS, TreeEdit, footer_height, layout, pane_gap,
    panel_width, row_height, tree_page,
};
pub use field::{FieldSpot, Input};
pub use finder::{FileRow, FilesView, GrepRow, GrepView};
pub use form::{Card, Control, Field, Form, Spot};
pub use hits::{Aim, Hits, Layer, Tip, Zone};
pub use icons::{FOLDER, FOLDER_OPEN, file as file_icon, kind as file_kind};
pub use image::{Shot, Zoom, fit_zoom};
pub use info::InfoRow;
pub use modal::{Check, Dialog, Focus, ModalSpot, Role};
pub use pdf::{PdfPages, PdfStrip};
pub use popup::{Look, POPUP_ROWS, PopRow, PopupSpot, PopupView, Sign};
pub use text::cursor_column;
use text::{Row, rows_from};
pub use title::{Button, Heading, title_height};
pub use viewer::{Notice, VIEW_BAR, ViewBar};
pub use welcome::welcome_fit;

/// Прямоугольник на холсте: левый край и ширина в пикселях (дробные - для сглаживания), верх
/// и высота в строках пикселей. Одно и то же место берут и отрисовка, и попадание указателя.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: i32,
    pub width: f32,
    pub height: usize,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.left + self.width
    }

    /// Лежит ли точка внутри: левый и верхний края - внутри, правый и нижний - снаружи.
    pub fn contains(&self, (x, y): (f64, f64)) -> bool {
        x >= f64::from(self.left)
            && x < f64::from(self.right())
            && y >= f64::from(self.top)
            && y < f64::from(self.top) + self.height as f64
    }
}

/// Строка статуса для отрисовки.
#[derive(Clone, Copy)]
pub struct Status<'a> {
    /// Путь показанного файла от корня проекта.
    pub path: &'a str,
    /// Ошибки и предупреждения в показанном файле.
    pub problems: (usize, usize),
    /// Подпись строки ввода или запрос разрешения.
    pub text: &'a str,
    /// Сообщение и его вид.
    pub notice: Option<(&'a str, Tone)>,
    /// Фоновая работа: кольцо хода, подпись и проценты.
    pub job: Option<Job<'a>>,
    /// Строка ввода: стоит следом за `text`.
    pub input: Option<Input<'a>>,
    /// Пункты справа перед позицией: язык и сервер, кодировка, перевод строки, отступ.
    pub items: &'a [String],
    /// Работает ли языковой сервер показанного файла: точка перед первым пунктом.
    pub served: bool,
    /// Позиция курсора или её замена у вкладки не с текстом.
    pub position: &'a str,
}

/// Вид сообщения в строке статуса (`pc-status-msg`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tone {
    #[default]
    Plain,
    /// Отказ и ошибка: цветом `error` со значком.
    Error,
    /// Сделанное: галочка цветом `success`.
    Done,
}

/// Фоновая работа в строке статуса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Job<'a> {
    pub label: &'a str,
    /// Сделанная доля в процентах; без неё кольцо вращается.
    pub percent: Option<u64>,
    /// Кадр вращения кольца без процентов.
    pub turn: usize,
}

/// Элемент карты попаданий кадра: что под указателем подсвечено и что сработает при нажатии.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Target {
    #[default]
    Nothing,
    /// Часть окна целиком.
    Zone(Zone),
    /// Сегмент или кнопка шапки панели файлов.
    Head(HeadSpot),
    /// Строка дерева или списка панели, номер в дереве или списке.
    Row(usize),
    /// Вкладка; `true` - указатель на её знаке закрытия.
    Tab(usize, bool),
    /// Кнопка настроек внизу панели.
    Footer,
    /// Кнопка "Файлы" на полоске спрятанной панели.
    Rail,
    /// Строка стартового экрана: ноль - "Открыть папку", дальше недавние проекты.
    Welcome(usize),
    /// Пункт пустого редактора проекта, номер в `EMPTY_KEYS`.
    Empty(usize),
    /// Место модального окошка.
    Modal(ModalSpot),
    /// Строка списка поиска по проекту.
    Line(usize),
    /// Кнопка окошка поиска по файлу: 0 - к предыдущему, 1 - к следующему, 2 - закрыть.
    Find(usize),
    /// Кнопка распаковки во вкладке архива.
    Unpack,
    /// Кнопка масштаба картинки: 0 - мельче, 1 - вписать или 100%, 2 - крупнее, 3 - вписать.
    Zoom(usize),
    /// Кнопка полосы над просмотром.
    Bar(usize),
    /// Кнопка проигрывания видео.
    Play,
    /// Миниатюра страницы PDF.
    Thumb(usize),
    /// Знак реализаций или перехода к методу интерфейса у строки файла с этим номером.
    Sign(usize),
    /// Знак свёртки у строки файла с этим номером.
    Fold(usize),
    /// Плашка свёрнутого у строки файла с этим номером.
    Plate(usize),
    /// Место во всплывающем списке.
    Popup(PopupSpot),
    /// Место на экране настроек.
    Form(form::Spot),
    /// Кнопка заголовка окна.
    Title(Button),
    /// Текст предпросмотра окошка поиска по проекту.
    Peek,
    /// Карточка подсказки о слове.
    Info,
    /// Текст редактора с клавишами: текст, колонка номеров и знаков.
    Text,
    /// Полоса прокрутки редактора.
    Scrollbar,
    /// Отметка замечаний у строки с этим номером на полосе прокрутки.
    Mark(usize),
    /// Картинка во вкладке: её тянут.
    Picture,
    /// Ссылка в описании подсказки о слове, по порядку.
    InfoLink(usize),
    /// Поле ввода: на экране настроек - номер его строки, в остальных местах поле одно, 0.
    Field(usize),
}

const CODE_FONT: &[u8] = include_bytes!("../assets/JetBrainsMono.ttf");
const UI_FONT: &[u8] = include_bytes!("../assets/Onest.ttf");
const ICONS: &[u8] = include_bytes!("../assets/icons.ttf");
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
    /// Знаки шрифта иконок.
    Icon,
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
}

impl Face {
    pub const ALL: [Self; 13] = [
        Self::Code,
        Self::Plain,
        Self::Body,
        Self::Strong,
        Self::Caption,
        Self::Label,
        Self::Small,
        Self::Icon,
        Self::Mono,
        Self::Query,
        Self::Title,
        Self::Dialog,
        Self::Display,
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
            Self::Icon => (icons::FAMILY, 14.0, LINE_HEIGHT, 400),
            Self::Mono => ("JetBrains Mono", 12.0, 18.0, 400),
            Self::Query => ("JetBrains Mono", 15.0, 20.0, 400),
            Self::Title => ("Onest", 14.0, 20.0, 600),
            Self::Dialog => ("Onest", 16.0, 22.0, 600),
            Self::Display => ("Onest", 28.0, 32.0, 600),
        }
    }

    /// Высота строки начертания в пикселях.
    pub fn line(self, scale: f32) -> usize {
        size(self.spec().2, scale * self.zoom())
    }

    /// Во сколько раз начертание крупнее своего кегля при масштабе интерфейса: у кода - размер
    /// кода к размеру шрифта интерфейса.
    fn zoom(self) -> f32 {
        match self {
            Self::Code => f32::from_bits(CODE_ZOOM.load(Ordering::Relaxed)),
            _ => 1.0,
        }
    }

    /// Верх строки начертания, стоящей посередине полосы с верхом `top` и высотой `height`.
    pub fn centered(self, top: i32, height: usize, scale: f32) -> i32 {
        top + (height as i32 - self.line(scale) as i32) / 2
    }
}
const TAB_WIDTH: u16 = 4;
const PARAGRAPH_BREAKS: [char; 7] = ['\n', '\r', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2029}'];

const CURSOR_WIDTH: f32 = 2.0;
/// Отступ текста строки статуса от краёв и промежуток между её пунктами.
const STATUS_LEFT: f32 = 12.0;
const STATUS_GAP: f32 = 12.0;
/// Поле ввода строки статуса: высота (`size-inline-control`) и поле текста внутри.
const INLINE: f32 = 20.0;
const FIELD_PAD: f32 = 6.0;
/// Отступ подписи строки от её конца, в символах.
const NOTE_GAP: f32 = 4.0;
/// Ширина полосы прокрутки у правого края кадра и ширина ползунка посередине неё.
const BAR_WIDTH: f32 = 14.0;
const THUMB_WIDTH: f32 = 6.0;
/// Отметки у правого края: толщина, длина отметки замечания, отступ отметки строки курсора
/// от краёв полосы.
const MARK_THICK: f32 = 2.0;
const PROBLEM_MARK: f32 = 4.0;
/// Сколько пикселей над и под отметкой замечания ещё ловят указатель, при масштабе 1.
const MARK_REACH: f32 = 2.0;
const CARET_MARK_INSET: f32 = 2.0;
/// Наименьшая длина ползунка.
const THUMB_MIN: f32 = 24.0;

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
}

/// Строка, с которой начинаются замечания: среди них есть ошибка, их тексты через точку.
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub line: usize,
    pub error: bool,
    pub text: Arc<str>,
}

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
    labels: labels::Labels,
    /// Масштаб и разложенные при нём иконки.
    signs: (f32, HashMap<char, Laid>),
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
    /// Рисуется другая панель редактора: её элементы в карту не попадают.
    mute: bool,
    /// Поля ввода кадра в пикселях окна: место для попадания в символ.
    fields: Vec<(usize, FieldSpot)>,
    /// Разложенный документ предпросмотра Markdown.
    document: markdown::Document,
    /// Нарисованная область картинки.
    scaled: image::Scaled,
    /// Маски теней по их ключу.
    shadows: Vec<(ShadowKey, canvas::Mask)>,
    /// Адреса ссылок описания нарисованной подсказки по порядку.
    info_links: Vec<String>,
}

/// Маска тени: ширина, высота и дробная часть левого края поверхности, вид, масштаб, тёмная
/// ли тема.
type ShadowKey = ((u32, usize, u32), float::Lift, f32, bool);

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
    pub fn new() -> Self {
        let mut db = fontdb::Database::new();
        db.load_font_source(fontdb::Source::Binary(Arc::new(CODE_FONT)));
        db.load_font_source(fontdb::Source::Binary(Arc::new(UI_FONT)));
        db.load_font_source(fontdb::Source::Binary(Arc::new(ICONS)));

        Self {
            fonts: FontSystem::new_with_locale_and_db("en-US".into(), db),
            glyphs: SwashCache::new(),
            rows: HashMap::new(),
            rows_for: (0, 0.0, 0, 0.0),
            peek_rows: (HashMap::new(), (0, 0.0, 0, 0.0)),
            other_rows: (HashMap::new(), (0, 0.0, 0, 0.0)),
            rows_right: false,
            cell: (0.0, 0.0),
            labels: labels::Labels::default(),
            signs: (0.0, HashMap::new()),
            theme: Theme::DARK,
            flagged: Arc::default(),
            favicon: None,
            favicon_scaled: None,
            info_links: Vec::new(),
            logo_scaled: None,
            hover: Target::Nothing,
            hits: Hits::default(),
            mute: false,
            fields: Vec::new(),
            document: markdown::Document::default(),
            scaled: image::Scaled::default(),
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

    /// Рисует строку статуса во всю ширину окна: слева путь файла, счётчики замечаний и
    /// сообщение (при строке ввода - её подпись и поле), справа пункты и позиция курсора.
    pub fn status(&mut self, canvas: &mut Canvas, scale: f32, status: &Status) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let top = Face::Caption.centered(0, height, scale);
        let icon_top = Face::Icon.centered(0, height, scale);
        let (pad, gap) = (STATUS_LEFT * scale, STATUS_GAP * scale);
        let mut left = pad;
        if !status.path.is_empty() {
            left += self.write(
                canvas,
                scale,
                Face::Caption,
                status.path,
                (left, top),
                theme.dim,
            );
            left += gap;
        }
        let (errors, warnings) = status.problems;
        let counters = [
            (errors, icons::ERROR, theme.error),
            (warnings, icons::WARNING, theme.warning),
        ];
        for (count, sign, color) in counters.into_iter().filter(|counter| counter.0 > 0) {
            self.sign(canvas, scale, sign, left, icon_top, color);
            left += self.sign_width(scale, sign) + 4.0 * scale;
            let count = count.to_string();
            left += self.write(
                canvas,
                scale,
                Face::Caption,
                count,
                (left, top),
                theme.muted,
            );
            left += gap;
        }
        if let Some((text, tone)) = status.notice {
            let (sign, color, ink) = match tone {
                Tone::Plain => (None, theme.muted, theme.muted),
                Tone::Error => (Some(icons::ERROR), theme.error, theme.error),
                Tone::Done => (Some(icons::CHECK), theme.success, theme.muted),
            };
            if let Some(sign) = sign {
                self.sign(canvas, scale, sign, left, icon_top, color);
                left += self.sign_width(scale, sign) + 6.0 * scale;
            }
            left += self.write(canvas, scale, Face::Caption, text, (left, top), ink) + gap;
        }
        if let Some(job) = status.job {
            // Кольцо хода 12: дорожка `fill-active`, сделанное - `ink-muted`; без процентов
            // вращается четверть кольца.
            let (radius, thick) = (5.0 * scale, 1.5 * scale);
            let center = (left + 6.0 * scale, height as f32 / 2.0);
            let track = on_frame(&theme, FILL_ACTIVE);
            canvas.ring(center, (radius, thick), (0.0, 1.0), track);
            let (from, sweep) = match job.percent {
                Some(percent) => (0.0, percent.min(100) as f32 / 100.0),
                None => ((job.turn % 12) as f32 / 12.0, 0.25),
            };
            canvas.ring(center, (radius, thick), (from, sweep), theme.muted);
            left += 12.0 * scale + 6.0 * scale;
            left += self.write(
                canvas,
                scale,
                Face::Caption,
                job.label,
                (left, top),
                theme.muted,
            );
            if let Some(percent) = job.percent {
                let mono = Face::Small.centered(0, height, scale);
                let at = (left + 4.0 * scale, mono);
                left += 4.0 * scale
                    + self.write(
                        canvas,
                        scale,
                        Face::Small,
                        format!("{percent}%"),
                        at,
                        theme.muted,
                    );
            }
            left += gap;
        }
        self.write(
            canvas,
            scale,
            Face::Caption,
            status.text,
            (left, top),
            theme.muted,
        );
        let mut right = width as f32 - pad;
        right -= self.measure(Face::Caption, status.position, scale);
        self.write(
            canvas,
            scale,
            Face::Caption,
            status.position,
            (right, top),
            theme.accent,
        );
        for (index, item) in status.items.iter().enumerate().rev() {
            right -= gap + self.measure(Face::Caption, item, scale);
            self.write(
                canvas,
                scale,
                Face::Caption,
                item,
                (right, top),
                theme.muted,
            );
            // Работающий языковой сервер - зелёная точка перед первым пунктом.
            if index == 0 && status.served {
                let side = size(6.0, scale);
                let dot = right - 6.0 * scale - side as f32;
                let dot_top = (height as i32 - side as i32) / 2;
                canvas.round(
                    (dot, dot + side as f32),
                    dot_top,
                    side,
                    side as f32,
                    theme.success,
                );
            }
        }
        if let Some(input) = status.input {
            let spot = self.status_spot(width, scale, status);
            let look = field::Look {
                id: 0,
                focus: true,
                error: false,
            };
            self.input_field(canvas, scale, spot, input, look);
        }
    }

    /// Поле ввода строки статуса шириной `width` на месте сообщения, после подписи
    /// `status.text` и до пунктов справа (`size-inline-control`, утоплено, в рамке).
    fn status_spot(&mut self, width: usize, scale: f32, status: &Status) -> FieldSpot {
        let (gap, pad) = (STATUS_GAP * scale, FIELD_PAD * scale);
        let left =
            STATUS_LEFT * scale + self.measure(Face::Caption, status.text, scale) + 2.0 * pad;
        let items = (status.items.iter())
            .map(|item| self.measure(Face::Caption, item, scale) + gap)
            .sum::<f32>();
        let position = self.measure(Face::Caption, status.position, scale);
        let right = width as f32 - STATUS_LEFT * scale - position - items - gap - pad;
        let room = (right - left).max(1.0);
        let (height, inline) = (size(STATUS, scale), size(INLINE, scale));

        FieldSpot {
            rect: Rect {
                left: left - pad,
                top: (height as i32 - inline as i32) / 2,
                width: room + 2.0 * pad,
                height: inline,
            },
            text: (left, room),
            face: Face::Mono,
            frame: Some(field::Frame {
                radius: 4.0,
                under: self.theme.chrome,
            }),
        }
    }

    /// Рисует полосу прокрутки поверх редактора: волосяную черту у её левого края и ползунок
    /// посередине; `alpha` - её видимость от 0 до 255.
    pub fn bar(&self, canvas: &mut Canvas, scale: f32, editor: &Editor, alpha: u32) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let Some((top, length)) = thumb(height, scale, editor) else {
            return;
        };
        let track = bar_left(width, scale);
        let hair = (track + size(1.0, scale)).min(width);
        for y in 0..height {
            for pixel in &mut canvas.row(y)[track..hair] {
                *pixel = blend(*pixel, theme.hair, alpha);
            }
        }
        let (left, right) = thumb_columns(width, scale);
        let (top, bottom) = (top as usize, (top + length) as usize);
        let radius = (right - left) as f32 / 2.0;
        for y in top..bottom {
            // Расстояние по вертикали от центра пикселя до центра скругления ближнего конца.
            let depth = (y - top).min(bottom - 1 - y) as f32 + 0.5;
            let rise = (radius - depth).max(0.0);
            for (x, pixel) in canvas.row(y)[left..right].iter_mut().enumerate() {
                let run = x as f32 + 0.5 - radius;
                // Доля пикселя внутри скругления: край сглажен на ширину пикселя.
                let cover = (radius + 0.5 - run.hypot(rise)).clamp(0.0, 1.0);
                *pixel = blend(*pixel, theme.thumb, (alpha * (cover * 256.0) as u32) >> 8);
            }
        }
    }

    /// Рисует у правого края отметку строки курсора и отметки строк с ошибками и
    /// предупреждениями: место отметки по высоте отвечает месту строки в файле. Видны всегда, и
    /// когда полоса прокрутки скрыта.
    pub fn marks(&mut self, canvas: &mut Canvas, scale: f32, editor: &Editor, decor: &Decor) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let right = width as f32;
        let thick = size(MARK_THICK, scale);
        let inset = CARET_MARK_INSET * scale;
        let caret = mark_top(editor.cursor().line, height, scale, editor);
        let track = bar_left(width, scale) as f32;
        if thumb(height, scale, editor).is_some() {
            let bar = Rect {
                left: track,
                top: 0,
                width: right - track,
                height,
            };
            self.hit(canvas, bar, Target::Scrollbar, hits::Role::Scrollbar);
        }
        canvas.fill(track + inset, right - inset, caret, thick, theme.accent);
        // Ошибки поверх предупреждений; отметка ловит указатель на полосу шире себя.
        let reach = size(MARK_REACH, scale);
        for error in [false, true] {
            let lines = decor.starts.iter().filter(|start| start.error == error);
            for start in lines {
                let color = if error { theme.error } else { theme.warning };
                let top = mark_top(start.line, height, scale, editor);
                let left = right - PROBLEM_MARK * scale;
                canvas.fill(left, right, top, thick, color);
                let place = Rect {
                    left,
                    top: top - reach as i32,
                    width: right - left,
                    height: thick + 2 * reach,
                };
                let tip = hits::Tip {
                    text: start.text.clone(),
                    error,
                };
                let target = Target::Mark(start.line);
                self.hit_tip(canvas, place, target, hits::Role::Marker, tip);
            }
        }
    }

    /// Есть ли у знака рисунок в шрифте, которым он раскладывается.
    #[cfg(test)]
    fn has_glyph(&mut self, sign: char) -> bool {
        let laid = shape_with(&mut self.fonts, &sign.to_string(), 1.0, Face::Icon);

        laid.glyphs.first().is_some_and(|glyph| glyph.glyph_id != 0)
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

    /// Цвет значка файла с именем `name`: цвет его типа из темы, у прочих - `plain`.
    fn file_color(&self, name: &str, plain: u32) -> u32 {
        icons::kind(name).map_or(plain, |kind| self.theme.files[kind as usize])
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
        self.labels.forget(Face::Code);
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
    pub family: &'static str,
    pub size: f32,
    pub line: f32,
    pub weight: u16,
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
        let laid = labels::label(&mut self.labels, &mut self.fonts, face, text, scale);
        draw(canvas, &mut self.fonts, &mut self.glyphs, laid, x, y, color);

        laid.width
    }

    /// Ширина подписи `text` начертанием `face`: из того же кэша, что и `write`.
    fn measure(&mut self, face: Face, text: impl AsRef<str>, scale: f32) -> f32 {
        labels::label(&mut self.labels, &mut self.fonts, face, text, scale).width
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

/// Левый край полосы прокрутки в редакторе шириной `width`.
pub fn bar_left(width: usize, scale: f32) -> usize {
    width.saturating_sub((BAR_WIDTH * scale) as usize)
}

/// Левый и правый край ползунка в редакторе шириной `width`.
fn thumb_columns(width: usize, scale: f32) -> (usize, usize) {
    let left = bar_left(width, scale) + ((BAR_WIDTH - THUMB_WIDTH) * scale / 2.0) as usize;

    (
        left.min(width),
        (left + size(THUMB_WIDTH, scale)).min(width),
    )
}

/// Верх отметки строки `line` у правого края редактора высотой `height`.
/// Масштаб тот же, что у ползунка (`thumb`): высота делится на все ряды прокрутки и ряды
/// экрана, поэтому строка с отметкой, когда она видна, стоит внутри ползунка на своём месте.
pub fn mark_top(line: usize, height: usize, scale: f32, editor: &Editor) -> i32 {
    let text = height as f64;
    let visible = text / line_height(scale) as f64;
    let rows = (editor.rows().saturating_sub(1)) as f64 + visible;
    let y = editor.row_of(line) as f64 / rows.max(1.0) * text;

    y.min(text - f64::from(MARK_THICK * scale)) as i32
}

/// Верх и длина ползунка в редакторе высотой `height`, в пикселях: ход ползунка по области текста
/// отвечает прокрутке от первой строки до последней. `None`, если прокручивать нечего.
pub fn thumb(height: usize, scale: f32, editor: &Editor) -> Option<(f64, f64)> {
    let height = height as f64;
    let rows = height / line_height(scale) as f64;
    let last = (editor.rows() - 1) as f64;
    let length = (height * rows / (last + rows)).max(f64::from(THUMB_MIN * scale));

    (last > 0.0 && length < height).then(|| ((height - length) * editor.top() / last, length))
}

/// Прокрутка в строках, после которой верх ползунка встанет на высоту `y` или на ближайший
/// к ней край своего хода.
pub fn thumb_scroll(y: f64, height: usize, scale: f32, editor: &Editor) -> f64 {
    let Some((top, length)) = thumb(height, scale, editor) else {
        return 0.0;
    };
    let travel = height as f64 - length;
    let last = (editor.rows() - 1) as f64;

    (y.clamp(0.0, travel) - top) / travel * last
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
mod tests {
    use std::time::Instant;

    use pepe_core::{Buffer, Command, Motion};

    use super::*;
    use crate::syntax::Class;

    const BACKGROUND: u32 = Theme::DARK.background;
    const CURSOR: u32 = Theme::DARK.cursor;
    const SELECTION: u32 = Theme::DARK.selection;
    const TEXT: u32 = Theme::DARK.text;
    const DIM: u32 = Theme::DARK.dim;
    /// Колонка номеров строк в файле до 99 строк.
    const NUMBERS: usize = 44;
    const THUMB: u32 = Theme::DARK.thumb;

    const WIDTH: usize = 400;
    const ROW: usize = LINE_HEIGHT as usize;

    /// Высота кадра в `rows` строк текста.
    fn tall(rows: usize) -> usize {
        ROW * rows
    }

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
        // Номер вызова в имени: тесты идут параллельно и могут взять одно имя.
        static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("pepe-paint-{}-{call}-{name}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        Editor::new(buffer)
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

    /// Кадр области редактора шириной `width` в `rows` строк при масштабе `scale`: редактор
    /// `editor` с оформлением `decor`, курсор виден при `caret`.
    fn render(
        painter: &mut Painter,
        (editor, decor): (&Editor, &Decor),
        (width, rows, scale): (usize, usize, f32),
        caret: bool,
    ) -> Vec<u32> {
        let mut pixels = vec![0; width * tall(rows)];
        painter.pane(
            &mut whole(&mut pixels, width),
            scale,
            (Some(editor), decor, None, None),
            caret,
        );

        pixels
    }

    #[test]
    fn status_line_field_shows_the_selection_and_follows_the_caret() {
        let mut painter = Painter::new();
        let text = "a".repeat(200);
        let input = Input {
            text: &text,
            caret: Some(200),
            selection: Some((190, 200)),
        };
        let items = ["ищу…".to_owned()];
        let status = Status {
            path: "",
            problems: (0, 0),
            text: "Имя: ",
            notice: None,
            job: None,
            input: Some(input),
            items: &items,
            served: false,
            position: "",
        };
        let mut pixels = vec![0; WIDTH * 24];
        painter.status(&mut whole(&mut pixels, WIDTH), 1.0, &status);
        let spot = painter.status_spot(WIDTH, 1.0, &status);
        let (left, room) = spot.text;
        // Внутри рамки: курсор того же цвета, что и рамка в фокусе.
        let inner = spot.rect.left as usize + 2..spot.rect.right() as usize - 2;
        let columns = |color| {
            let mut columns: Vec<usize> = (pixels.iter().enumerate())
                .filter(|&(at, &pixel)| {
                    pixel == color
                        && inner.contains(&(at % WIDTH))
                        && (6..18).contains(&(at / WIDTH))
                })
                .map(|(at, _)| at % WIDTH)
                .collect();
            columns.sort_unstable();
            columns.dedup();
            columns
        };
        let caret = columns(painter.theme.cursor);
        // Курсор в конце длинного текста - у правого края поля.
        assert!(
            caret.len() == 2
                && caret[0] as f32 >= left + room - 4.0
                && caret[1] as f32 <= left + room
        );
        assert_eq!(
            painter.field_hit(1.0, spot, input, (f64::from(left + room), 12.0)),
            Some(200)
        );
        assert!(
            *caret.last().unwrap() < WIDTH - painter.measure(Face::Caption, "ищу…", 1.0) as usize
        );
        assert!(!columns(painter.theme.selection).is_empty());
    }

    fn frame(name: &str, content: &str, rows: usize) -> Vec<u32> {
        paint(&editor(name, content), rows)
    }

    fn paint(editor: &Editor, rows: usize) -> Vec<u32> {
        render(
            &mut Painter::new(),
            (editor, &Decor::default()),
            (WIDTH, rows, 1.0),
            true,
        )
    }

    /// Пиксели строки `row` в колонках `columns`.
    fn area(pixels: &[u32], row: usize, columns: std::ops::Range<usize>) -> Vec<u32> {
        (row * ROW..(row + 1) * ROW)
            .flat_map(|y| pixels[y * WIDTH..][columns.clone()].iter().copied())
            .collect()
    }

    #[test]
    fn numbers_are_dim_and_text_is_bright() {
        let mut editor = editor("colors", "привет\n");
        // Курсор на второй строке: номер первой - обычного цвета.
        editor.apply(Command::Place {
            cursor: Cursor { line: 1, column: 0 },
            select: false,
        });
        let pixels = paint(&editor, 4);
        let (number, text) = (
            area(&pixels, 0, 0..NUMBERS),
            area(&pixels, 0, NUMBERS..WIDTH),
        );

        assert!(number.contains(&DIM) && !number.contains(&TEXT));
        assert!(text.contains(&TEXT) && !text.contains(&DIM));
        // Строка курсора - на своём фоне, номер - цветом `accent`, слева черта.
        let current = area(&pixels, 1, 0..NUMBERS);
        assert!(current.contains(&Theme::DARK.accent) && current.contains(&Theme::DARK.current));
        assert!(
            area(&pixels, 2, 0..WIDTH)
                .iter()
                .all(|&pixel| pixel == BACKGROUND)
        );
    }

    #[test]
    fn tab_stops_do_not_depend_on_line_number_width() {
        let pixels = frame("tabs", &format!("{}\tx\n    x", "\n".repeat(9)), 13);

        assert!(
            area(&pixels, 9, 44..WIDTH)
                .iter()
                .any(|&pixel| pixel != BACKGROUND)
        );
        assert_eq!(area(&pixels, 9, 44..WIDTH), area(&pixels, 10, 44..WIDTH));
    }

    #[test]
    fn paragraph_separators_of_mixed_direction_do_not_panic() {
        frame("bidi", "x\u{2029}שלום\n\u{1c}ש\u{85}x", 4);
    }

    #[test]
    fn rounded_shape_fills_its_middle_and_leaves_its_corners() {
        let mut pixels = vec![0u32; 40 * 20];
        let area = Area {
            left: 0,
            top: 0,
            width: 40,
            height: 20,
        };
        Canvas::new(&mut pixels, 40, area).round((4.0, 36.0), 2, 16, 8.0, 0xffffff);
        let at = |x: usize, y: usize| pixels[y * 40 + x];

        assert_eq!(
            (at(20, 10), at(5, 10), at(34, 10)),
            (0xffffff, 0xffffff, 0xffffff)
        );
        assert_eq!((at(4, 2), at(35, 17), at(3, 10), at(20, 1)), (0, 0, 0, 0));
        // Край сглажен: на дуге есть полутон.
        assert!((0..40).any(|x| !matches!(at(x, 3), 0 | 0xffffff)));
    }

    #[test]
    fn blend_spans_from_under_to_over() {
        assert_eq!(blend(BACKGROUND, TEXT, 0), BACKGROUND);
        assert_eq!(blend(BACKGROUND, TEXT, 255), TEXT);
        assert_eq!(blend(0x000000, 0xffffff, 128), 0x808080);
        assert_eq!(blend(0xff0000, 0x0000ff, 64), 0xbf003f);
    }

    #[test]
    fn scrolled_frame_starts_from_the_top_line() {
        let mut editor = editor("scrolled", "x\n\ny");
        editor.apply(Command::Scroll(1.0));
        let pixels = paint(&editor, 4);

        assert!(area(&pixels, 0, 0..NUMBERS).contains(&DIM));
        assert!(
            area(&pixels, 0, NUMBERS..WIDTH)
                .iter()
                .all(|&pixel| pixel == BACKGROUND)
        );
        assert!(
            area(&pixels, 1, NUMBERS..WIDTH)
                .iter()
                .any(|&pixel| pixel != BACKGROUND)
        );
        assert!(
            area(&pixels, 2, 0..WIDTH)
                .iter()
                .all(|&pixel| pixel == BACKGROUND)
        );
    }

    #[test]
    fn reused_painter_draws_the_same_as_a_fresh_one() {
        let content: String = (0..200)
            .map(|index| format!("{index} {}\n", "длинная строка ".repeat(40)))
            .collect();
        let mut editor = editor("reuse", &content);
        let mut painter = Painter::new();
        // Сдвиг, возврат на строку, прыжок, затем на месте: кадр шире и другой масштаб.
        for (scroll, width, scale) in [
            (0.0, 250, 1.0),
            (1.3, 250, 1.0),
            (-1.0, 250, 1.0),
            (150.0, 250, 1.0),
            (0.0, WIDTH, 1.0),
            (0.0, WIDTH, 1.5),
        ] {
            editor.apply(Command::Scroll(scroll));
            let frame = |painter: &mut Painter| {
                render(
                    painter,
                    (&editor, &Decor::default()),
                    (width, 6, scale),
                    true,
                )
            };

            assert_eq!(
                frame(&mut painter),
                frame(&mut Painter::new()),
                "прокрутка {scroll}, ширина {width}, масштаб {scale}"
            );
        }
    }

    /// Колонки кадра, в которых курсор нарисован в каждой позиции строки `line` из `len` символов.
    fn cursor_columns(
        editor: &mut Editor,
        painter: &mut Painter,
        line: usize,
        len: usize,
    ) -> Vec<usize> {
        (0..=len)
            .map(|column| {
                editor.apply(Command::Place {
                    cursor: Cursor { line, column },
                    select: false,
                });
                let mut pixels = vec![0; WIDTH * tall(5)];
                painter.pane(
                    &mut whole(&mut pixels, WIDTH),
                    1.0,
                    (Some(editor), &Decor::default(), None, None),
                    true,
                );
                // Левее текста цвета курсора - черта и номер строки курсора.
                let text = painter.gutter(editor, 1.0) as usize;
                let row = &pixels[line * ROW * WIDTH..][..WIDTH];
                let x = text
                    + row[text..]
                        .iter()
                        .position(|&pixel| pixel == CURSOR)
                        .unwrap();
                let y = (line * ROW + ROW / 2) as f64;

                assert_eq!(
                    painter.locate(x as f64, y, tall(5), 1.0, editor),
                    Some(Cursor { line, column })
                );

                x
            })
            .collect()
    }

    #[test]
    fn cursor_advances_one_cell_per_character_and_to_the_tab_stop() {
        let mut editor = editor("cells", "привет\nя🙂z\nя\tz");
        let mut painter = Painter::new();
        let plain = cursor_columns(&mut editor, &mut painter, 0, 6);
        let cell = (plain[6] - plain[0]) as f32 / 6.0;
        let cells = |columns: Vec<usize>| -> Vec<f32> {
            columns
                .iter()
                .map(|&x| ((x - plain[0]) as f32 / cell).round())
                .collect()
        };

        // Курсор в начале строки стоит вплотную к левому краю её первой буквы.
        editor.apply(Command::Place {
            cursor: Cursor { line: 1, column: 0 },
            select: false,
        });
        let mut pixels = vec![0; WIDTH * tall(5)];
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
        );
        let ink = (plain[0] - 4..WIDTH)
            .find(|&x| (0..ROW).any(|y| pixels[y * WIDTH + x] != BACKGROUND))
            .unwrap();
        assert!(
            (plain[0]..plain[0] + 3).contains(&ink),
            "{ink} и {}",
            plain[0]
        );

        assert_eq!(cells(plain.clone()), [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(
            cells(cursor_columns(&mut editor, &mut painter, 1, 3)),
            [0.0, 1.0, 2.0, 3.0]
        );
        assert_eq!(
            cells(cursor_columns(&mut editor, &mut painter, 2, 3)),
            [0.0, 1.0, 4.0, 5.0]
        );
    }

    #[test]
    fn click_picks_the_nearest_boundary_also_in_a_scrolled_frame() {
        let mut editor = editor("click", "раз\nдва\nтри\nпривет мир\nпять\nшесть\nсемь");
        let mut painter = Painter::new();
        let stops = cursor_columns(&mut editor, &mut painter, 3, 10);
        editor.apply(Command::Scroll(2.5));
        painter.pane(
            &mut whole(&mut vec![0; WIDTH * tall(5)], WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
        );
        // Строка 3 при прокрутке на 2.5 строки занимает пиксели с 11 по 32.
        let locate = |x: f64| painter.locate(x, 20.0, tall(5), 1.0, &editor).unwrap();
        let (left, right) = (stops[6] as f64, stops[7] as f64);

        assert_eq!(locate(left + 1.0), Cursor { line: 3, column: 6 });
        assert_eq!(locate(right - 1.0), Cursor { line: 3, column: 7 });
        assert_eq!(locate(0.0), Cursor { line: 3, column: 0 });
        assert_eq!(
            painter
                .locate(left, 5.0, tall(5), 1.0, &editor)
                .unwrap()
                .line,
            2
        );
    }

    #[test]
    fn selection_covers_exactly_the_selected_characters_and_line_breaks() {
        let content = "первая\nвторая\n\nчетвёртая";
        let mut painter = Painter::new();
        let mut plain = editor("stops", content);
        let second = cursor_columns(&mut plain, &mut painter, 1, 6);
        let fourth = cursor_columns(&mut plain, &mut painter, 3, 9);
        let cell = second[1] - second[0];

        let mut editor = editor("selection", content);
        let mut place = |line, column, select| {
            let cursor = Cursor { line, column };
            editor.apply(Command::Place { cursor, select });
        };
        place(1, 3, false);
        place(3, 2, true);
        let mut pixels = vec![0; WIDTH * tall(5)];
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
        );
        // Колонки кадра, закрашенные выделением в верхнем ряду пикселей строки `line`.
        let selected = |line: usize| -> Vec<usize> {
            (0..WIDTH)
                .filter(|x| pixels[line * ROW * WIDTH + x] == SELECTION)
                .collect()
        };
        // Левый край и ширина сплошной закрашенной полосы.
        let band = |line: usize| {
            let columns = selected(line);
            let left = columns[0];
            assert_eq!(columns, (left..left + columns.len()).collect::<Vec<_>>());

            (left, columns.len())
        };
        // Ширина ячейки дробная, поэтому полоса из целого числа ячеек может быть шире на пиксель.
        let cells =
            |width: usize, count: usize| (count * cell..=count * cell + count).contains(&width);

        assert!(selected(0).is_empty());
        assert_eq!(band(1).0, second[3]);
        assert!(cells(band(1).1, 4), "{:?}", band(1));
        assert_eq!(band(2).0, second[0]);
        assert!(cells(band(2).1, 1), "{:?}", band(2));
        assert_eq!(band(3), (fourth[0], fourth[2] - fourth[0]));
        // Буквы нарисованы поверх выделения.
        let letters = area(&pixels, 1, second[3]..second[6]);
        assert!(letters.iter().any(|&pixel| pixel != SELECTION));
        assert!(!letters.contains(&BACKGROUND));
    }

    #[test]
    fn hidden_caret_leaves_the_rest_of_the_frame_intact() {
        let editor = editor("blink", "привет");
        let mut painter = Painter::new();
        let mut frame = |caret| {
            render(
                &mut painter,
                (&editor, &Decor::default()),
                (WIDTH, 4, 1.0),
                caret,
            )
        };
        let (shown, hidden) = (frame(true), frame(false));
        // Левее текста цвета курсора - черта и номер строки курсора.
        let text =
            |pixels: &[u32]| (pixels.chunks(WIDTH)).any(|row| row[NUMBERS..].contains(&CURSOR));

        assert!(text(&shown) && !text(&hidden));
        assert!(
            shown
                .iter()
                .zip(&hidden)
                .all(|(shown, hidden)| shown == hidden || *shown == CURSOR)
        );
    }

    #[test]
    fn scrolled_in_line_is_located_only_after_its_frame_is_painted() {
        let content: String = (0..50).map(|index| format!("строка {index}\n")).collect();
        let mut editor = editor("fresh", &content);
        let mut painter = Painter::new();
        let line = |painter: &Painter, editor: &Editor| {
            painter
                .locate(60.0, 90.0, tall(5), 1.0, editor)
                .map(|cursor| cursor.line)
        };
        let mut pixels = vec![0; WIDTH * tall(5)];
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
        );
        assert_eq!(line(&painter, &editor), Some(4));

        editor.apply(Command::Scroll(7.0));
        assert_eq!(line(&painter, &editor), None);
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
        );
        assert_eq!(line(&painter, &editor), Some(11));
    }

    #[test]
    fn edited_line_is_repainted() {
        let mut editor = editor("edited", "было\nвторая");
        let mut painter = Painter::new();
        let frame = |painter: &mut Painter, editor: &Editor| {
            render(painter, (editor, &Decor::default()), (WIDTH, 4, 1.0), false)
        };
        let before = frame(&mut painter, &editor);
        editor.apply(Command::SelectAll);
        editor.apply(Command::Insert("стало\nвторая".into()));
        editor.apply(Command::Place {
            cursor: Cursor { line: 0, column: 0 },
            select: false,
        });
        let after = frame(&mut painter, &editor);

        assert_ne!(after, before);
        assert_eq!(after, frame(&mut Painter::new(), &editor));
    }

    #[test]
    fn shifted_view_slides_the_text_under_the_line_numbers() {
        let line = format!("начало{}x", " ".repeat(244));
        let mut editor = editor("shifted", &format!("{line}\n{line}"));
        let mut painter = Painter::new();
        let gutter = cursor_columns(&mut editor, &mut painter, 0, 0)[0];
        let cell = painter.cell_width(1.0);
        let frame = |painter: &mut Painter, editor: &Editor| {
            render(painter, (editor, &Decor::default()), (WIDTH, 4, 1.0), false)
        };
        // Колонки кадра правее номеров, в которых на первой строке что-то нарисовано.
        let ink = |pixels: &[u32]| -> Vec<usize> {
            let back = pixels[WIDTH - 1];
            (gutter..WIDTH)
                .filter(|&x| (0..ROW).any(|y| pixels[y * WIDTH + x] != back))
                .collect()
        };
        let still = frame(&mut painter, &editor);
        editor.apply(Command::Shift(250.0));
        let shifted = frame(&mut painter, &editor);

        // Номера строк стоят на месте, слово "начало" уехало под них, а символ из колонки 250
        // встал вплотную к ним.
        assert_eq!(area(&shifted, 0, 0..gutter), area(&still, 0, 0..gutter));
        assert!(ink(&still).len() > 3 * cell as usize);
        let letter = ink(&shifted);
        assert!(
            !letter.is_empty() && letter.len() <= cell.ceil() as usize,
            "{letter:?}"
        );
        assert!(letter[0] - gutter <= 2, "{letter:?}");
        // Кадр переиспользованного отрисовщика совпадает с кадром свежего.
        assert_eq!(shifted, frame(&mut Painter::new(), &editor));
        // Клик попадает в символ с учётом сдвига.
        let x = f64::from(gutter as f32 + 3.0 * cell + 1.0);
        assert_eq!(
            painter.cell(x, 5.0, tall(3), 1.0, &editor),
            Some(Cursor {
                line: 0,
                column: 250
            })
        );
    }

    #[test]
    fn reused_painter_matches_a_fresh_one_after_shifts_scrolls_and_edits() {
        let line = format!("\tначало {} конец", "середина\t".repeat(60));
        let content = format!("{line}\nкороткая\n").repeat(40);
        let mut editor = editor("sequence", &content);
        let mut painter = Painter::new();
        let place = |line, column| Command::Place {
            cursor: Cursor { line, column },
            select: false,
        };
        for (step, command) in [
            Command::Shift(40.0),
            Command::Shift(300.0),
            Command::Shift(-250.0),
            Command::Scroll(7.4),
            place(8, 120),
            Command::Type("правка".into()),
            Command::NewLine,
            Command::Undo,
            Command::Shift(-90.0),
            Command::Delete(Motion::WordLeft),
            Command::Scroll(-3.0),
            Command::Shift(500.0),
        ]
        .into_iter()
        .enumerate()
        {
            editor.apply(command);
            let frame = |painter: &mut Painter| {
                render(painter, (&editor, &Decor::default()), (WIDTH, 6, 1.0), true)
            };

            assert!(
                frame(&mut painter) == frame(&mut Painter::new()),
                "шаг {step}"
            );
        }
    }

    #[test]
    fn text_typed_at_the_end_of_a_laid_line_is_painted() {
        let mut painter = Painter::new();
        // Строка ровно во всю ширину кадра: её окно без сдвига кончается вместе с ней.
        let cells = (WIDTH as f32 / painter.cell_width(1.0)).ceil() as usize;
        let mut editor = editor("tail", &"x".repeat(cells));
        let frame = |painter: &mut Painter, editor: &Editor| {
            render(painter, (editor, &Decor::default()), (WIDTH, 4, 1.0), true)
        };
        frame(&mut painter, &editor);
        editor.apply(Command::Move {
            motion: Motion::LineEnd,
            select: false,
        });
        editor.apply(Command::Type("конец".into()));
        editor.apply(Command::Shift(20.0));
        let reused = frame(&mut painter, &editor);

        assert!(reused.contains(&CURSOR));
        assert!(reused == frame(&mut Painter::new(), &editor));
    }

    #[test]
    fn edit_left_of_a_shifted_window_moves_its_characters() {
        let mut editor = editor("anchor", &format!("a\t{}", "x".repeat(300)));
        let mut painter = Painter::new();
        let paint = |painter: &mut Painter, editor: &Editor| {
            painter.pane(
                &mut whole(&mut vec![0; WIDTH * tall(3)], WIDTH),
                1.0,
                (Some(editor), &Decor::default(), None, None),
                true,
            );
        };
        editor.apply(Command::Shift(100.0));
        paint(&mut painter, &editor);
        // Таб поглощает вставленный символ: ячейки букв x те же, а их номера растут на один.
        editor.apply(Command::Type("b".into()));
        paint(&mut painter, &editor);
        let mut fresh = Painter::new();
        paint(&mut fresh, &editor);

        for x in [60.0, 200.0, 399.0] {
            let cell = |painter: &Painter| painter.cell(x, 5.0, tall(3), 1.0, &editor);
            assert_eq!(cell(&painter), cell(&fresh), "точка {x}");
        }
    }

    #[test]
    fn click_on_the_line_numbers_of_a_shifted_view_does_not_depend_on_the_cache() {
        let mut editor = editor("gutter-click", &format!("{}\nabc", "x".repeat(300)));
        let mut painter = Painter::new();
        let paint = |painter: &mut Painter, editor: &Editor| {
            painter.pane(
                &mut whole(&mut vec![0; WIDTH * tall(3)], WIDTH),
                1.0,
                (Some(editor), &Decor::default(), None, None),
                true,
            );
        };
        editor.apply(Command::Shift(72.0));
        paint(&mut painter, &editor);
        editor.apply(Command::Shift(-9.0));
        paint(&mut painter, &editor);
        let mut fresh = Painter::new();
        paint(&mut fresh, &editor);

        for x in [0.0, 10.0, 20.0, 300.0] {
            for y in [5.0, 30.0] {
                let found = |painter: &Painter| {
                    (
                        painter.locate(x, y, tall(3), 1.0, &editor),
                        painter.cell(x, y, tall(3), 1.0, &editor),
                    )
                };
                assert_eq!(found(&painter), found(&fresh), "точка {x}, {y}");
            }
        }
        // За концом короткой строки, уехавшей за левый край, - её последний символ.
        assert_eq!(
            painter.cell(300.0, 30.0, tall(3), 1.0, &editor),
            Some(Cursor { line: 1, column: 2 })
        );
    }

    #[test]
    fn cursor_and_selection_stay_out_of_the_line_numbers() {
        let mut editor = editor("under", &"x".repeat(200));
        let mut painter = Painter::new();
        let gutter = cursor_columns(&mut editor, &mut painter, 0, 0)[0];
        editor.apply(Command::Place {
            cursor: Cursor {
                line: 0,
                column: 30,
            },
            select: true,
        });
        editor.apply(Command::Shift(28.5));
        let mut pixels = vec![0; WIDTH * tall(3)];
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
        );
        let row = &pixels[..WIDTH];

        // В колонках номеров цвета курсора - только черта и номер строки курсора.
        assert!(!row[..gutter].contains(&SELECTION) && !row[NUMBERS..gutter].contains(&CURSOR));
        assert!(row[gutter..].contains(&SELECTION) && row[gutter..].contains(&CURSOR));
        editor.apply(Command::Shift(10.0));
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
        );
        let row = &pixels[..WIDTH];
        assert!(!row.contains(&SELECTION) && !row[NUMBERS..].contains(&CURSOR));
    }

    #[test]
    fn cursor_column_counts_a_tab_as_its_stop() {
        let mut editor = editor("columns", "я\tz конец");
        editor.apply(Command::Place {
            cursor: Cursor { line: 0, column: 3 },
            select: false,
        });
        let mut painter = Painter::new();

        assert_eq!(cursor_column(&editor), 5.0);
        let gutter = painter.gutter(&editor, 1.0);
        assert_eq!(gutter, 90.0);
        assert_eq!(
            painter.text_columns(WIDTH, 1.0, &editor),
            f64::from((WIDTH as f32 - gutter) / painter.cell_width(1.0))
        );
    }

    #[test]
    fn gutter_signs_are_hit_in_their_columns() {
        let editor = editor("signs", "a {\nb\n}");
        let decor = Decor {
            foldable: Arc::new(vec![(0, 2)]),
            ups: Arc::new(vec![1]),
            ..Decor::default()
        };
        let mut painter = Painter::new();
        render(&mut painter, (&editor, &decor), (WIDTH, 4, 1.0), false);
        let height = tall(4);
        // Номера 44, знак реализаций 18, git-полоса 8, свёртка 14, отступ 6.
        assert!(height > 30);
        let at = |x, y| painter.hits().at((x, y)).map(|hit| (hit.target, hit.role));
        let (sign, text) = (hits::Role::Button, hits::Role::Text);
        assert_eq!(at(77.0, 10.0), Some((Target::Fold(0), sign)));
        assert_eq!(at(69.0, 10.0), Some((Target::Text, text)));
        assert_eq!(at(85.0, 10.0), Some((Target::Text, text)));
        assert_eq!(at(53.0, 30.0), Some((Target::Sign(1), sign)));
        assert_eq!(at(43.0, 30.0), Some((Target::Text, text)));
        assert_eq!(at(63.0, 30.0), Some((Target::Text, text)));
        assert_eq!(painter.gutter(&editor, 1.0), 90.0);
    }

    #[test]
    fn cursor_beyond_the_laid_columns_is_not_drawn() {
        let mut editor = editor("beyond", &"x".repeat(500));
        editor.apply(Command::Place {
            cursor: Cursor {
                line: 0,
                column: 400,
            },
            select: false,
        });
        let mut pixels = vec![0; WIDTH * tall(3)];
        Painter::new().pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
        );

        assert!(
            !pixels
                .chunks(WIDTH)
                .any(|row| row[NUMBERS..].contains(&CURSOR))
        );
    }

    #[test]
    fn cell_is_the_character_under_the_point() {
        let mut editor = editor("cell", "foo(бар");
        let mut painter = Painter::new();
        let stops = cursor_columns(&mut editor, &mut painter, 0, 7);
        let cell = |x: usize| {
            painter
                .cell(x as f64, 5.0, tall(5), 1.0, &editor)
                .unwrap()
                .column
        };

        // Правая половина последней буквы слова - всё ещё эта буква, а не скобка за ней.
        assert_eq!(cell(stops[3] - 1), 2);
        assert_eq!(cell(stops[3] + 1), 3);
        assert_eq!(cell(0), 0);
        assert_eq!(cell(WIDTH - 1), 6);
    }

    #[test]
    fn click_outside_the_text_is_not_located() {
        let editor = editor("outside", "текст");
        let mut painter = Painter::new();
        painter.pane(
            &mut whole(&mut vec![0; WIDTH * tall(3)], WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
        );
        let locate = |x, y| painter.locate(x, y, tall(3), 1.0, &editor);

        assert_eq!(locate(0.0, 0.0), Some(Cursor { line: 0, column: 0 }));
        assert_eq!(locate(399.0, 10.0), Some(Cursor { line: 0, column: 5 }));
        assert_eq!(locate(399.0, 50.0), Some(Cursor { line: 0, column: 5 }));
        assert_eq!(locate(100.0, 65.0), None);
        assert_eq!(locate(100.0, -1.0), None);
    }

    #[test]
    fn fractional_scroll_shifts_the_frame_by_pixels() {
        let mut editor = editor("fraction", "один\nдва\nтри\nчетыре\nпять\nшесть");
        let whole = paint(&editor, 6);
        editor.apply(Command::Scroll(0.5));
        let shifted = paint(&editor, 6);
        let (half, text) = (ROW / 2, ROW * 4 * WIDTH);

        assert_eq!(shifted[..text], whole[half * WIDTH..][..text]);
    }

    #[test]
    fn position_a_rounding_error_below_a_line_draws_that_line() {
        let mut editor = editor("rounding", "один\nдва\nтри\nчетыре");
        editor.apply(Command::Scroll(2.0));
        let exact = paint(&editor, 4);
        editor.apply(Command::Scroll(-1e-14));

        assert!(editor.top() < 2.0);
        assert_eq!(paint(&editor, 4), exact);
    }

    #[test]
    fn line_longer_than_the_frame_reaches_its_right_edge() {
        let editor = editor("wide", &"x".repeat(500));
        for scale in [1.0, 1.5] {
            let mut pixels = vec![0; WIDTH * 100];
            Painter::new().pane(
                &mut whole(&mut pixels, WIDTH),
                scale,
                (Some(&editor), &Decor::default(), None, None),
                true,
            );
            let mut edge = pixels[..WIDTH * 20]
                .chunks(WIDTH)
                .flat_map(|row| &row[WIDTH - 20..]);

            assert!(edge.any(|&pixel| pixel != BACKGROUND), "масштаб {scale}");
        }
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
    fn frame_lower_than_a_line_is_painted_without_panic() {
        let editor = editor("low", "текст");
        let mut pixels = vec![0; WIDTH * 5];
        Painter::new().pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
        );

        assert!(pixels.iter().all(|&pixel| pixel != 0));
    }

    #[test]
    fn error_mark_stands_inside_the_thumb_when_its_line_is_shown() {
        let text = "x\n".repeat(432);
        let mut editor = editor("marks", &text);
        editor.apply(Command::Scroll(340.0));
        let height = 1000;
        let (top, length) = thumb(height, 1.0, &editor).unwrap();
        // Строка 368 видна на экране с 340-й - отметка внутри ползунка.
        let mark = f64::from(mark_top(367, height, 1.0, &editor));
        assert!(
            mark >= top && mark <= top + length,
            "{mark} не в {top}..{}",
            top + length
        );
    }

    #[test]
    fn thumb_travels_the_text_height_and_follows_the_pointer() {
        // 13 строк текста; файл в 100 строк.
        let (height, text) = (tall(13), (ROW * 13) as f64);
        let mut editor = editor("thumb", &"строка\n".repeat(99));
        let (top, length) = thumb(height, 1.0, &editor).unwrap();
        assert_eq!((top, length), (0.0, text * 13.0 / 112.0));

        // Ползунок ведут в середину хода и за нижний край.
        let middle = (text - length) / 2.0;
        editor.apply(Command::Scroll(thumb_scroll(middle, height, 1.0, &editor)));
        assert_eq!(editor.top(), 49.5);
        assert_eq!(thumb(height, 1.0, &editor).unwrap().0, middle);
        editor.apply(Command::Scroll(thumb_scroll(1e6, height, 1.0, &editor)));
        assert_eq!(editor.top(), 99.0);
        assert_eq!(thumb(height, 1.0, &editor).unwrap().0, text - length);

        // Короткий ползунок не короче наименьшего; в файле из одной строки его нет.
        let long = self::editor("thumb-long", &"строка\n".repeat(9999));
        assert_eq!(thumb(height, 1.0, &long).unwrap().1, f64::from(THUMB_MIN));
        let one = self::editor("thumb-one", "строка");
        assert_eq!(thumb(height, 1.0, &one), None);
        // В окне ниже наименьшего ползунка его тоже нет.
        assert_eq!(thumb(tall(1), 1.0, &long), None);
        assert_eq!(thumb_scroll(5.0, tall(1), 1.0, &long), 0.0);
    }

    #[test]
    fn bar_tints_only_the_thumb() {
        let mut editor = editor("bar", &"строка\n".repeat(99));
        editor.apply(Command::Scroll(99.0));
        let plain = paint(&editor, 12);
        let mut pixels = plain.clone();
        Painter::new().bar(&mut whole(&mut pixels, WIDTH), 1.0, &editor, 255);
        let (top, _) = thumb(tall(12), 1.0, &editor).unwrap();
        let (top, track) = (top as usize, bar_left(WIDTH, 1.0));
        let (left, right) = thumb_columns(WIDTH, 1.0);
        assert_eq!(right - left, 6);

        // Левее полосы ничего не тронуто; у её края - волосяная черта, справа от ползунка пусто.
        for y in [0, top - 1, top + 4, ROW * 12 - 1] {
            let row = y * WIDTH..(y + 1) * WIDTH;
            assert_eq!(pixels[row.clone()][..track], plain[row.clone()][..track]);
            assert_eq!(pixels[row.start + track], Theme::DARK.hair);
            assert_eq!(pixels[row.clone()][right..], plain[row][right..]);
        }
        // Концы ползунка скруглены: угол не закрашен, строка ниже скругления закрашена целиком.
        assert_eq!(pixels[top * WIDTH + left], plain[top * WIDTH + left]);
        let row = (top + 4) * WIDTH..(top + 5) * WIDTH;
        assert!(pixels[row][left..right].iter().all(|&pixel| pixel == THUMB));
        let mut hidden = plain.clone();
        Painter::new().bar(&mut whole(&mut hidden, WIDTH), 1.0, &editor, 0);
        assert_eq!(hidden, plain);
    }

    #[test]
    fn unsupported_file_shows_its_notice_instead_of_text() {
        let path = std::env::temp_dir().join(format!("pepe-paint-{}-binary", std::process::id()));
        std::fs::write(&path, [0xff]).unwrap();
        let editor = Editor::new(Buffer::open(&path).unwrap());
        std::fs::remove_file(&path).unwrap();
        let height = 200;
        let mut pixels = vec![0; WIDTH * height];
        let mut canvas = tests::whole(&mut pixels, WIDTH);
        let notice = Notice {
            sign: icons::BINARY,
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

    #[test]
    fn line_starting_with_an_icon_is_laid_out_as_text() {
        let mut painter = Painter::new();
        let cell = painter.cell_width(1.0);
        let laid = shape(&mut painter.fonts, "\u{e68b}абв", 1.0);

        // Знак иконки в начале строки файла не меняет шрифт остального текста.
        assert_eq!(laid.stops.len(), 5);
        assert!((laid.stops[4] - laid.stops[1] - 3.0 * cell).abs() < 0.01);
    }

    #[test]
    fn search_matches_are_highlighted_under_the_text() {
        let editor = editor("marks", "раз два\nтри\n");
        let mut painter = Painter::new();
        let frame = |painter: &mut Painter, decor: &Decor| {
            render(painter, (&editor, decor), (WIDTH, 4, 1.0), false)
        };
        let plain = frame(&mut painter, &Decor::default());
        let decor = Decor {
            marks: Arc::new(vec![(0, 4, 7), (1, 0, 3)]),
            ..Decor::default()
        };
        let marked = frame(&mut painter, &decor);
        let found = Theme::DARK.found;

        assert_ne!(plain, marked);
        assert!(area(&marked, 0, 0..WIDTH).contains(&found));
        assert!(area(&marked, 1, 0..WIDTH).contains(&found));
        assert!(!area(&marked, 2, 0..WIDTH).contains(&found));
        assert!(!plain.contains(&found));
    }

    #[test]
    fn syntax_spans_color_their_bytes_also_in_a_shifted_view() {
        let mut editor = editor("tint", &format!("{}fn я\n", "ж".repeat(60)));
        let mut painter = Painter::new();
        let frame = |painter: &mut Painter, editor: &Editor, decor: &Decor| {
            render(painter, (editor, decor), (WIDTH, 3, 1.0), false)
        };
        // Свой цвет слова: у Графита цвет ключевого слова совпадает с цветом строки статуса.
        let keyword = 0x00ff00;
        let mut theme = Theme::DARK;
        theme.syntax[0] = keyword;
        painter.set_theme(theme);
        assert!(!frame(&mut painter, &editor, &Decor::default()).contains(&keyword));

        // Слово `fn` стоит после 60 двухбайтовых букв: байты 120..122.
        let decor = Decor {
            tints: Some(Arc::new(vec![
                [(120, 122, Class::Keyword)].into(),
                Arc::new([]),
            ])),
            ..Decor::default()
        };
        assert!(!frame(&mut painter, &editor, &decor).contains(&keyword));
        editor.apply(Command::Shift(55.0));
        let shifted = frame(&mut painter, &editor, &decor);
        // Буквы вне участка - цвета текста: у тонких букв нет пикселя полного покрытия, поэтому
        // ищется красный канал ярче номеров строк (у зелёного слова его нет).
        assert!(shifted.contains(&keyword));
        assert!(
            area(&shifted, 0, 0..WIDTH)
                .iter()
                .any(|&pixel| pixel >> 16 > 0xc0)
        );
    }

    #[test]
    fn note_is_drawn_after_the_end_of_its_line() {
        let editor = editor("note", "раз\nдва\n");
        let mut painter = Painter::new();
        let frame = |painter: &mut Painter, decor: &Decor| {
            render(painter, (&editor, decor), (WIDTH, 4, 1.0), false)
        };
        let plain = frame(&mut painter, &Decor::default());
        let decor = Decor {
            note: Some((1, "подпись".into())),
            ..Decor::default()
        };
        let noted = frame(&mut painter, &decor);

        // Первая строка и начало второй не изменились, правее текста второй появилась подпись.
        assert_eq!(area(&plain, 0, 0..WIDTH), area(&noted, 0, 0..WIDTH));
        assert_eq!(area(&plain, 1, 0..90), area(&noted, 1, 0..90));
        assert_ne!(area(&plain, 1, 90..WIDTH), area(&noted, 1, 90..WIDTH));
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
    fn page_counts_whole_text_rows() {
        assert_eq!(page(1013, 1.0), 50);
        assert_eq!(page(10, 1.0), 1);
    }

    /// Критерии приёмки этапов 2 и 4: `cargo test --release -- --ignored --nocapture`.
    /// Медиана, p99 и худший из замеров.
    fn spread(times: &mut [f64]) -> (f64, f64, f64) {
        times.sort_by(f64::total_cmp);
        let count = times.len();

        (times[count / 2], times[count * 99 / 100], times[count - 1])
    }

    #[test]
    #[ignore = "замер бюджета кадра: cargo test --release -- --ignored"]
    fn frame_fits_the_budget() {
        const BUDGET: f64 = 8.3;
        let (width, height) = (1920, 1013);
        let line = "    let value = compute(index, &mut state); // комментарий к строке";
        let files = [
            ("обычные строки", format!("{line}\n").repeat(300_000)),
            (
                "строки шире окна",
                format!("{}\n", line.repeat(30)).repeat(10_000),
            ),
            // Токены по всей длине: наложение не должно идти по всей строке.
            (
                "длинные строки с токенами",
                format!("{}\n", line.repeat(3_000)).repeat(300),
            ),
        ];
        let mut pixels = vec![0; width * height];
        let page = page(height, 1.0) as f64;
        for (kind, content) in files {
            let mut painter = Painter::new();
            let mut editor = editor("budget", &content);
            let lines = editor.buffer().line_count() as f64;
            // Подсветка, токены сервера и замечание на каждой строке.
            let count = editor.buffer().line_count();
            let spans: Arc<[crate::syntax::Span]> = [
                (4, 7, Class::Keyword),
                (16, 23, Class::Function),
                (43, 80, Class::Comment),
            ]
            .into();
            let token = |line, start, length| crate::semantic::Token {
                line,
                start,
                length,
                class: Class::Type,
            };
            let decor = Decor {
                tints: Some(Arc::new(vec![spans; count])),
                tokens: Some(
                    (0..count)
                        .flat_map(|index| {
                            let repeats = editor.buffer().line_len(index) / line.chars().count();
                            (0..repeats.max(1)).flat_map(move |at| {
                                let at = at * line.chars().count();
                                [token(index, at + 8, 5), token(index, at + 24, 5)]
                            })
                        })
                        .collect(),
                ),
                problems: Arc::new((0..count).map(|line| (line, 4, 7, line % 2 == 0)).collect()),
                ..Decor::default()
            };
            // Прокрутка идёт кадр за кадром, поэтому в бюджет должен попасть p99;
            // кадр со всеми новыми строками одиночный, для него проверяется медиана.
            for (name, step, sustained) in [
                ("доезд", 0.3, true),
                ("скролл", 3.3, true),
                ("страница", page, false),
                ("прыжок", 7919.5 * 131.0, false),
            ] {
                let mut times: Vec<f64> = (0..300)
                    .map(|_| {
                        let target = (editor.top() + step) % lines;
                        editor.apply(Command::Scroll(target - editor.top()));
                        let started = Instant::now();
                        painter.begin();
                        painter.pane(
                            &mut whole(&mut pixels, width),
                            1.0,
                            (Some(&editor), &decor, None, None),
                            true,
                        );

                        started.elapsed().as_secs_f64() * 1e3
                    })
                    .collect();
                let (median, p99, _) = spread(&mut times);
                println!("{kind}, {name}: медиана {median:.2} мс, p99 {p99:.2} мс");

                let checked = if sustained { p99 } else { median };
                assert!(checked < BUDGET, "{kind}, {name}: {checked:.2} мс");
            }
            // Прокрутка вбок туда и обратно в пределах длины строки.
            let room = editor.buffer().line_len(0) as f64 - 60.0;
            let mut step = 3.3;
            let mut times: Vec<f64> = (0..300)
                .map(|_| {
                    if !(0.0..=room).contains(&(editor.left() + step)) {
                        step = -step;
                    }
                    editor.apply(Command::Shift(step));
                    let started = Instant::now();
                    painter.begin();
                    painter.pane(
                        &mut whole(&mut pixels, width),
                        1.0,
                        (Some(&editor), &decor, None, None),
                        true,
                    );

                    started.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            let (median, p99, worst) = spread(&mut times);
            println!(
                "{kind}, вбок: медиана {median:.2} мс, p99 {p99:.2} мс, худший кадр {worst:.2} мс"
            );
            assert!(p99 < BUDGET, "{kind}, вбок: {p99:.2} мс");

            // Страница при области просмотра, сдвинутой к концу строк: все строки кадра новые.
            editor.apply(Command::Shift(room - editor.left()));
            let mut times: Vec<f64> = (0..300)
                .map(|_| {
                    let target = (editor.top() + page) % lines;
                    editor.apply(Command::Scroll(target - editor.top()));
                    let started = Instant::now();
                    painter.begin();
                    painter.pane(
                        &mut whole(&mut pixels, width),
                        1.0,
                        (Some(&editor), &decor, None, None),
                        true,
                    );

                    started.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            let (median, p99, _) = spread(&mut times);
            println!("{kind}, страница при сдвиге: медиана {median:.2} мс, p99 {p99:.2} мс");
            assert!(
                median < BUDGET,
                "{kind}, страница при сдвиге: {median:.2} мс"
            );

            // Правка в середине файла: сначала при сдвиге к концу строк, затем без сдвига.
            let middle = (lines / 2.0) as usize;
            editor.apply(Command::Scroll(middle as f64 - editor.top()));
            let cursor = Cursor {
                line: middle + 5,
                column: 10,
            };
            editor.apply(Command::Place {
                cursor,
                select: false,
            });
            for name in ["правка при сдвиге", "правка"] {
                let mut times: Vec<f64> = (0..300)
                    .map(|_| {
                        let started = Instant::now();
                        editor.apply(Command::Type("я".into()));
                        painter.pane(
                            &mut whole(&mut pixels, width),
                            1.0,
                            (Some(&editor), &decor, None, None),
                            true,
                        );

                        started.elapsed().as_secs_f64() * 1e3
                    })
                    .collect();
                let (median, p99, _) = spread(&mut times);
                println!("{kind}, {name}: медиана {median:.2} мс, p99 {p99:.2} мс");

                assert!(median < BUDGET, "{kind}, {name}: {median:.2} мс");
                editor.apply(Command::Shift(-editor.left()));
            }
        }
    }
}
