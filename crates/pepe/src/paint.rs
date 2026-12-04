//! Раскладка и отрисовка редактора: видимые строки с номерами, курсор, выделение, подсветка,
//! знаки колонки номеров, полоса прокрутки; геометрия для поиска места клика.

use std::{borrow::Cow, collections::HashMap, sync::Arc};

use cosmic_text::{
    Attrs, AttrsList, Family, FontSystem, Hinting, LayoutGlyph, ShapeLine, Shaping, SwashCache,
    Wrap, fontdb,
};
use pepe_core::{Cursor, Editor};

use crate::{
    picture::Picture,
    syntax::{Colors, Span},
    theme::Theme,
};

mod archive;
mod blame;
mod chrome;
mod findbar;
mod finder;
mod form;
mod icons;
mod image;
mod info;
mod labels;
mod markdown;
mod modal;
mod pdf;
mod popup;
mod table;
mod title;
mod welcome;

pub use archive::archive_rows;
pub use chrome::{Layout, TAB_ROWS, layout, on_grip, tree_page, tree_row};
pub use finder::{FinderView, Row as FoundRow};
pub use form::{Card, Control, Field, Spot};
pub use image::{Shot, Zoom, fit_zoom};
pub use info::{InfoRow, wrap};
pub use pdf::{PdfPages, PdfStrip};
pub use popup::{POPUP_ROWS, PopupView, widest};
pub use title::{Button, title_button, title_height};
pub use welcome::{welcome_fit, welcome_row};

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

/// Поле ввода для отрисовки: текст, курсор и выделение, номера символов.
#[derive(Clone, Copy)]
pub struct Input<'a> {
    pub text: &'a str,
    pub caret: usize,
    pub selection: Option<(usize, usize)>,
}

impl Input<'_> {
    /// Первый видимый символ поля шириной `room` символов: курсор всегда в поле.
    pub fn start(&self, room: usize) -> usize {
        (self.caret + 1).saturating_sub(room.max(1))
    }
}

/// Символ поля под точкой `x`, когда поле начинается в `left` и вмещает `room` символов
/// шириной `cell`: ближайшая граница символов.
pub fn input_at(input: Input, x: f64, left: f32, room: usize, cell: f32) -> usize {
    let column = ((x - f64::from(left)) / f64::from(cell)).round().max(0.0) as usize;

    (input.start(room) + column).min(input.text.chars().count())
}

/// Нажимаемое место под указателем: оно подсвечено.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Hover {
    #[default]
    Nothing,
    /// Строка шапки панели файлов.
    Header(usize),
    /// Строка дерева или списка панели, номер в дереве или списке.
    Row(usize),
    /// Вкладка; `true` - указатель на её знаке закрытия.
    Tab(usize, bool),
    /// Кнопка настроек внизу панели.
    Footer,
    /// Строка стартового экрана: ноль - "Открыть папку", дальше недавние проекты.
    Welcome(usize),
    /// Кнопка окошка вопроса.
    Question(usize),
    /// Строка списка поиска по проекту.
    Line(usize),
    /// Кнопка окошка поиска по файлу: 0 - к предыдущему, 1 - к следующему, 2 - закрыть.
    Find(usize),
    /// Кнопка распаковки во вкладке архива.
    Unpack,
    /// Кнопка масштаба картинки: 0 - мельче, 1 - вписать или 100%, 2 - крупнее.
    Zoom(usize),
    /// Кнопка проигрывания видео.
    Play,
    /// Миниатюра страницы PDF.
    Thumb(usize),
}

const FONT: &[u8] = include_bytes!("../assets/DejaVuSansMono.ttf");
const FAMILY: &str = "DejaVu Sans Mono";
const ICONS: &[u8] = include_bytes!("../assets/icons.ttf");
/// Размер шрифта при масштабе 1.
pub const FONT_SIZE: f32 = 14.0;
const LINE_HEIGHT: f32 = 22.0;
const TAB_WIDTH: u16 = 4;
const PARAGRAPH_BREAKS: [char; 7] = ['\n', '\r', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2029}'];

/// Пробелы после номера строки: место знака реализаций и знака свёртки.
const GUTTER: &str = "     ";
/// На сколько ширин символа левее правого края колонки номеров стоит знак свёртки.
const FOLD: f32 = 1.5;
/// Доли (из 255) смешивания для отклика под указателем: строка списка смещена к цвету
/// выделения слабо, кнопка - сильно; кнопка на цвете выделения и миниатюра - к цвету текста.
const HOVER_ROW: u32 = 110;
const HOVER_BUTTON: u32 = 200;
const HOVER_TEXT: u32 = 60;
/// Знак реализаций: на сколько ширин символа левее правого края колонки он начинается
/// и какой он ширины.
const MARK_LEFT: f32 = 4.0;
const MARK: f32 = 2.0;
/// Цвет знака реализаций: зелёный в любой теме.
const MARK_COLOR: u32 = 0x59a869;
/// Волна под ошибкой и под предупреждением языкового сервера.
pub(crate) const ERROR_COLOR: u32 = 0xe5484d;
const WARNING_COLOR: u32 = 0xd9a420;
const CURSOR_WIDTH: f32 = 2.0;
/// Отступ подписи строки от её конца, в символах.
const NOTE_GAP: f32 = 4.0;
/// Надпись на месте текста файла, который не читается как текст.
const UNSUPPORTED: &str = "формат файла не поддерживается";
/// Ширина полосы прокрутки у правого края кадра и отступ ползунка от её краёв.
const BAR_WIDTH: f32 = 12.0;
const BAR_INSET: f32 = 2.0;
/// Непрозрачность полностью видимого ползунка, из 255.
const THUMB_ALPHA: u32 = 110;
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
    /// Строки начал замечаний и ошибка ли это: отметки у полосы прокрутки.
    pub starts: Arc<Vec<(usize, bool)>>,
    /// Подпись после конца строки с этим номером.
    pub note: Option<(usize, String)>,
    /// Изменённые строки, по порядку: их фон подкрашен.
    pub changed: Arc<Vec<usize>>,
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
    /// Масштаб и ширина символа при нём.
    cell: (f32, f32),
    /// Масштаб и разложенные при нём подписи вкладок и строк дерева.
    labels: labels::Labels,
    /// Масштаб и разложенные при нём иконки.
    signs: (f32, HashMap<char, Laid>),
    theme: Theme,
    /// Файлы с ошибками по порядку путей: их имена во вкладках и в дереве подчёркнуты волной.
    broken: Arc<Vec<std::path::PathBuf>>,
    /// Значок приложения для заголовка окна и он же, уменьшенный до стороны в пикселях.
    favicon: Option<Picture>,
    favicon_scaled: Option<(usize, Vec<u32>)>,
    /// Нажимаемое место под указателем.
    hover: Hover,
    /// Разложенный документ предпросмотра Markdown.
    document: markdown::Document,
    /// Нарисованная область картинки.
    scaled: image::Scaled,
}

/// Ширина кадра, масштаб, число цифр в номерах строк и ширина символа, при которых разложены
/// строки. По ширине символа из ключа поиск места под точкой сходится с разложенным.
type LaidFor = (usize, f32, usize, f32);

/// Разложенное окно строки файла.
struct Row {
    number: Laid,
    text: Laid,
    /// Символы строки, разложенные в `text`: с номера `from`, запрошено `limit` штук.
    source: String,
    from: usize,
    limit: usize,
    /// Ячейка, с которой начинается символ `from`.
    from_cell: usize,
    /// Номер текста (`Buffer::revision`), при котором окно разложено.
    revision: u64,
}

impl Row {
    /// Показывает ли окно ячейки от `start` до `end` строки `index` в её нынешнем виде.
    fn shows(&self, editor: &Editor, index: usize, start: usize, end: usize) -> bool {
        let (buffer, window) = (editor.buffer(), self.from..self.from + self.limit);
        // Символ не уже ячейки: `limit` символов занимают не меньше `limit` ячеек.
        let reaches = buffer.line_len(index) <= window.end || self.from_cell + self.limit >= end;
        // Окно не с начала строки зависит от всего текста левее него: от него отсчитаны и номер
        // первого символа, и его ячейка. Такое окно годится только для того же текста.
        let anchored = self.from == 0 || self.revision == buffer.revision();

        self.from_cell <= start
            && reaches
            && anchored
            && buffer.line_is(index, window, &self.source)
    }

    /// Положение символа `column` в пикселях от начала строки файла; для символа вне окна -
    /// ближайший край окна.
    fn stop(&self, column: usize, cell: f32) -> f32 {
        let within = column
            .saturating_sub(self.from)
            .min(self.text.stops.len() - 1);

        self.from_cell as f32 * cell + self.text.stops[within]
    }
}

struct Laid {
    glyphs: Vec<LayoutGlyph>,
    /// Расстояние от верха строки до базовой линии.
    baseline: f32,
    width: f32,
    /// Левый край каждого символа и правый край последнего, в порядке символов строки.
    stops: Vec<f32>,
}

/// Прямоугольник кадра, в пикселях.
#[derive(Clone, Copy)]
pub struct Area {
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub height: usize,
}

/// Область кадра, в которую рисуют: координаты отсчитываются от её левого верхнего угла,
/// за её края рисунок не выходит.
pub struct Canvas<'a> {
    pixels: &'a mut [u32],
    /// Ширина кадра.
    stride: usize,
    area: Area,
}

impl<'a> Canvas<'a> {
    /// `pixels` - кадр шириной `stride` в формате 0x00RRGGBB; `area` лежит внутри него.
    pub fn new(pixels: &'a mut [u32], stride: usize, area: Area) -> Self {
        debug_assert!(area.left + area.width <= stride);
        debug_assert!((area.top + area.height) * stride <= pixels.len());
        Self {
            pixels,
            stride,
            area,
        }
    }

    /// Часть области: прямоугольник от `left`, `top` размером `width` на `height` внутри неё.
    /// Рисунок в части не выходит за её края.
    pub fn part(&mut self, left: usize, top: usize, width: usize, height: usize) -> Canvas<'_> {
        let (left, top) = (left.min(self.area.width), top.min(self.area.height));
        let area = Area {
            left: self.area.left + left,
            top: self.area.top + top,
            width: width.min(self.area.width - left),
            height: height.min(self.area.height - top),
        };

        Canvas {
            pixels: &mut *self.pixels,
            stride: self.stride,
            area,
        }
    }

    /// Пиксели строки `y` области; ниже её края - пустой срез.
    fn row(&mut self, y: usize) -> &mut [u32] {
        if y >= self.area.height {
            return &mut [];
        }
        let start = (self.area.top + y) * self.stride + self.area.left;

        &mut self.pixels[start..start + self.area.width]
    }

    /// Прямоугольник от `left` до `right` с верхом `top` и высотой `height` цветом `fill` в
    /// рамке толщиной в пиксель цветом `border`.
    fn framed(
        &mut self,
        (left, right): (f32, f32),
        top: i32,
        height: usize,
        border: u32,
        fill: u32,
    ) {
        self.fill(left - 1.0, right + 1.0, top - 1, height + 2, border);
        self.fill(left, right, top, height, fill);
    }

    /// Копирует первые `rows` строк картинки `pixels` шириной `width` так, что её левый верхний
    /// угол встаёт в `left`, `top`; что не попало в область, отрезается.
    fn blit(&mut self, (pixels, width): (&[u32], usize), rows: usize, left: usize, top: i64) {
        let columns = width.min(self.area.width.saturating_sub(left));
        for (row, source) in pixels.chunks_exact(width).take(rows).enumerate() {
            let Ok(y) = usize::try_from(top + row as i64) else {
                continue;
            };
            if let Some(target) = self.row(y).get_mut(left..left + columns) {
                target.copy_from_slice(&source[..columns]);
            }
        }
    }

    /// Закрашивает колонки от `left` до `right` в полосе с верхом `top` и высотой `height`.
    fn fill(&mut self, left: f32, right: f32, top: i32, height: usize, color: u32) {
        let column = |x: f32| (x.round().max(0.0) as usize).min(self.area.width);
        let columns = column(left)..column(right);
        for y in top.max(0)..top + height as i32 {
            if let Some(pixels) = self.row(y as usize).get_mut(columns.clone()) {
                pixels.fill(color);
            }
        }
    }

    /// Закрашивает прямоугольник со скруглёнными углами радиуса `radius`; край сглажен
    /// на ширину пикселя.
    fn round(
        &mut self,
        (left, right): (f32, f32),
        top: i32,
        height: usize,
        radius: f32,
        color: u32,
    ) {
        let radius = radius.min((right - left) / 2.0).min(height as f32 / 2.0);
        let (first, last) = (
            left.floor().max(0.0) as usize,
            (right.ceil() as usize).min(self.area.width),
        );
        let bottom = top as f32 + height as f32;
        for y in top.max(0)..top + height as i32 {
            let middle = y as f32 + 0.5;
            let rise = (top as f32 + radius - middle)
                .max(middle - (bottom - radius))
                .max(0.0);
            let Some(pixels) = self.row(y as usize).get_mut(first..last) else {
                continue;
            };
            for (x, pixel) in pixels.iter_mut().enumerate() {
                let middle = (first + x) as f32 + 0.5;
                let run = (left + radius - middle)
                    .max(middle - (right - radius))
                    .max(0.0);
                let cover = (radius + 0.5 - run.hypot(rise)).clamp(0.0, 1.0);
                *pixel = blend(*pixel, color, (cover * 255.0) as u32);
            }
        }
    }
}

impl Painter {
    pub fn new() -> Self {
        let mut db = fontdb::Database::new();
        db.load_font_source(fontdb::Source::Binary(Arc::new(FONT)));
        db.load_font_source(fontdb::Source::Binary(Arc::new(ICONS)));

        Self {
            fonts: FontSystem::new_with_locale_and_db("en-US".into(), db),
            glyphs: SwashCache::new(),
            rows: HashMap::new(),
            rows_for: (0, 0.0, 0, 0.0),
            peek_rows: (HashMap::new(), (0, 0.0, 0, 0.0)),
            cell: (0.0, 0.0),
            labels: labels::Labels::default(),
            signs: (0.0, HashMap::new()),
            theme: Theme::DARK,
            broken: Arc::default(),
            favicon: None,
            favicon_scaled: None,
            hover: Hover::Nothing,
            document: markdown::Document::default(),
            scaled: image::Scaled::default(),
        }
    }

    /// Рисует редактор: текст файла (или картинку по `shot`, или надпись `note` посреди
    /// вкладки не с текстом) и под ним строку статуса: слева `status` и следом поле `input`,
    /// справа `aside`; `caret` - рисовать ли курсор.
    pub fn pane(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (editor, decor, shot, note): (Option<&Editor>, &Decor, Option<Shot>, Option<&str>),
        caret: bool,
        (status, aside, input): (&str, &str, Option<Input>),
    ) {
        self.labels.next_frame();
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.background);
        let status_top = text_height(height, scale) as i32;
        match editor {
            Some(editor) if editor.buffer().is_supported() => {
                self.text(canvas, scale, editor, decor, caret);
            }
            Some(_) if let Some(shot) = shot => {
                self.image(canvas, scale, status_top as usize, shot);
            }
            Some(_) => {
                let note = note.unwrap_or(UNSUPPORTED);
                let laid = labels::label(&mut self.labels, &mut self.fonts, note, scale);
                let left = ((width as f32 - laid.width) / 2.0).max(0.0);
                let top = (status_top - line_height(scale) as i32) / 2;
                draw(
                    canvas,
                    &mut self.fonts,
                    &mut self.glyphs,
                    laid,
                    left,
                    top,
                    theme.dim,
                );
            }
            None => {}
        }
        canvas.fill(
            0.0,
            width as f32,
            status_top,
            line_height(scale),
            theme.chrome,
        );
        self.write(canvas, scale, status, (0.0, status_top), theme.dim);
        // Справа - то, что относится к выделению.
        let right = width as f32 - self.measure(aside, scale) - self.cell_width(scale);
        self.write(canvas, scale, aside, (right, status_top), theme.dim);
        if let Some(input) = input {
            let (left, room) = self.status_field(width, scale, status, aside);
            self.input(canvas, scale, (left, status_top), room, input);
        }
    }

    /// Поле ввода в строке статуса шириной `width` после подписи `status`: его левый край и
    /// сколько символов в нём помещается до правой части `aside`.
    pub fn status_field(
        &mut self,
        width: usize,
        scale: f32,
        status: &str,
        aside: &str,
    ) -> (f32, usize) {
        let cell = self.cell_width(scale);
        let left = status.chars().count() as f32 * cell;
        let right = width as f32 - self.measure(aside, scale) - 2.0 * cell;

        (left, ((right - left) / cell).max(1.0) as usize)
    }

    fn text(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        editor: &Editor,
        decor: &Decor,
        caret: bool,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let cell = self.cell_width(scale);
        let buffer = editor.buffer();
        let digits = buffer.line_count().ilog10() as usize + 1;
        let Self {
            fonts,
            glyphs,
            rows,
            rows_for,
            labels,
            ..
        } = self;
        let laid_for = (width, scale, digits, cell);
        if *rows_for != laid_for {
            rows.clear();
            *rows_for = laid_for;
        }
        let line_height = line_height(scale);
        let status_top = text_height(height, scale);
        let (first, hidden) = origin(editor, scale);
        let count = (status_top + hidden)
            .div_ceil(line_height)
            .min(editor.rows() - first);
        // Строки файла в рядах экрана: свёрнутые строки пропущены.
        let lines: Vec<usize> = (first..first + count)
            .map(|row| editor.line_at(row))
            .collect();
        let cursor = editor.cursor();
        // Сдвиг текста влево в целых пикселях и видимые ячейки строки: от `start` до `end`.
        let shift = (editor.left() as f32 * cell).round();
        let cells = (
            (shift / cell) as usize,
            ((shift + width as f32) / cell).ceil() as usize,
        );
        rows.retain(|index, _| lines.binary_search(index).is_ok());
        for (place, index) in lines.into_iter().enumerate() {
            lay_row(rows, fonts, editor, index, cells, (digits, scale));
            let row = &rows[&index];
            let at = OnScreen {
                index,
                top: (place * line_height) as i32 - hidden as i32,
                row,
                gutter: row.number.width,
                shift,
                cell,
                height: line_height,
            };
            backgrounds(canvas, &at, editor, decor, &theme, scale);
            let origin = at.gutter - shift + row.from_cell as f32 * cell;
            // Участки цветов считаются в байтах от начала строки, глифы - от начала окна.
            let run = (decor.tokens.as_deref())
                .map_or(&[][..], |tokens| crate::semantic::on_line(tokens, index));
            let painted;
            let spans = match (decor.tints.as_ref()).and_then(|tints| tints.get(index)) {
                Some(spans) if !run.is_empty() => {
                    let text = buffer.line(index, 0..buffer.line_len(index));
                    painted = crate::semantic::overlay(spans, run, &text);
                    Some(&painted[..])
                }
                spans => spans.map(|spans| &spans[..]),
            };
            let tint = spans.map(|spans| {
                let base = match row.from {
                    0 => 0,
                    from => buffer.line_byte(index, from),
                };

                (spans, base, &theme.syntax)
            });
            let text_at = (origin, at.top);
            draw_tinted(canvas, fonts, glyphs, &row.text, text_at, theme.text, tint);
            underlines(canvas, &at, &decor.problems, scale);
            // Подпись строки стоит после её конца, если конец строки попал в разложенное окно.
            if let Some((_, text)) = decor.note.as_ref().filter(|(line, _)| *line == index)
                && buffer.line_len(index) <= row.from + row.limit
            {
                let left = at.stop(usize::MAX) + NOTE_GAP * cell;
                let laid = labels::label(labels, fonts, text.as_str(), scale);
                draw(canvas, fonts, glyphs, laid, left, at.top, theme.dim);
            }
            let laid = row.from..row.from + row.text.stops.len();
            if caret && cursor.line == index && laid.contains(&cursor.column) {
                let left = at.stop(cursor.column);
                let thick = (CURSOR_WIDTH * scale).round().max(1.0);
                canvas.fill(left, left + thick, at.top, line_height, theme.cursor);
            }
            let painter = (&mut *fonts, &mut *glyphs, &mut *labels);
            gutter(canvas, painter, &at, editor, decor, &theme, scale);
        }
    }

    /// Рисует ползунок полосы прокрутки поверх редактора; `alpha` - его видимость от 0 до 255.
    pub fn bar(&self, canvas: &mut Canvas, scale: f32, editor: &Editor, alpha: u32) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let Some((top, length)) = thumb(height, scale, editor) else {
            return;
        };
        let inset = (BAR_INSET * scale) as usize;
        let right = width.saturating_sub(inset);
        let left = (bar_left(width, scale) + inset).min(right);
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
                *pixel = blend(
                    *pixel,
                    theme.thumb,
                    (alpha * THUMB_ALPHA / 255 * (cover * 256.0) as u32) >> 8,
                );
            }
        }
    }

    /// Рисует у правого края отметки строк с ошибками и предупреждениями: место отметки по
    /// высоте отвечает месту строки в файле. Видны всегда, и когда полоса прокрутки скрыта.
    pub fn marks(&self, canvas: &mut Canvas, scale: f32, editor: &Editor, decor: &Decor) {
        let Area { width, height, .. } = canvas.area;
        let inset = BAR_INSET * scale;
        let (left, right) = (bar_left(width, scale) as f32 + inset, width as f32 - inset);
        let thick = (2.0 * scale).round().max(2.0) as usize;
        // Ошибки поверх предупреждений.
        for error in [false, true] {
            let lines = decor.starts.iter().filter(|start| start.1 == error);
            for &(line, _) in lines {
                let color = if error { ERROR_COLOR } else { WARNING_COLOR };
                let top = mark_top(line, height, scale, editor);
                canvas.fill(left, right, top, thick, color);
            }
        }
    }

    /// Есть ли у знака рисунок в шрифте, которым он раскладывается.
    #[cfg(test)]
    fn has_glyph(&mut self, sign: char) -> bool {
        let laid = shape_with(&mut self.fonts, &sign.to_string(), 1.0, icons::FAMILY);

        laid.glyphs.first().is_some_and(|glyph| glyph.glyph_id != 0)
    }

    /// Задаёт нажимаемое место под указателем: оно рисуется подсвеченным.
    pub fn hover(&mut self, hover: Hover) {
        self.hover = hover;
    }

    /// Задаёт значок приложения в заголовке окна.
    pub fn favicon(&mut self, picture: Picture) {
        (self.favicon, self.favicon_scaled) = (Some(picture), None);
    }

    /// Задаёт файлы с ошибками: их имена во вкладках подчёркиваются волной.
    pub fn broken(&mut self, broken: Arc<Vec<std::path::PathBuf>>) {
        self.broken = broken;
    }

    /// Рисует текст поля `input` с левого края `x` на строке `y`, не шире `room` символов:
    /// выделение на подложке, курсор - чертой.
    pub fn input(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (x, y): (f32, i32),
        room: usize,
        input: Input,
    ) {
        let theme = self.theme;
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let start = input.start(room);
        if let Some((from, to)) = input.selection {
            let (from, to) = (from.max(start) - start, to.max(start) - start);
            let (from, to) = (from.min(room), to.min(room));
            canvas.fill(
                x + from as f32 * cell,
                x + to as f32 * cell,
                y,
                line,
                theme.selection,
            );
        }
        let shown: String = input.text.chars().skip(start).take(room).collect();
        let laid = labels::label(&mut self.labels, &mut self.fonts, shown, scale);
        draw(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            x,
            y,
            theme.text,
        );
        let caret = x + (input.caret - start) as f32 * cell;
        canvas.fill(caret, caret + scale.max(1.0), y, line, theme.cursor);
    }

    /// Строка метода, знак перехода к методу интерфейса которого стоит под точкой.
    pub fn up_at(
        &self,
        (x, y): (f64, f64),
        height: usize,
        scale: f32,
        editor: &Editor,
        decor: &Decor,
    ) -> Option<usize> {
        let (line, _, row) = self.row(x, y, height, scale, editor)?;
        let sign = self.sign_zone(row).contains(&x);

        (sign && decor.ups.binary_search(&line).is_ok()).then_some(line)
    }

    /// Имя интерфейса или его метода, знак реализаций которого стоит под точкой.
    pub fn contract_at(
        &self,
        (x, y): (f64, f64),
        height: usize,
        scale: f32,
        editor: &Editor,
        decor: &Decor,
    ) -> Option<(usize, usize)> {
        let (line, _, row) = self.row(x, y, height, scale, editor)?;
        if !self.sign_zone(row).contains(&x) {
            return None;
        }
        let at = decor.contracts.partition_point(|mark| mark.line < line);
        let mark = decor.contracts.get(at).filter(|mark| mark.line == line)?;

        Some((mark.line, mark.column))
    }

    /// Свёртка, знак которой стоит под точкой: точка на знаке в колонке номеров строк.
    pub fn fold_at(
        &self,
        (x, y): (f64, f64),
        height: usize,
        scale: f32,
        editor: &Editor,
        decor: &Decor,
    ) -> Option<(usize, usize)> {
        let (line, _, row) = self.row(x, y, height, scale, editor)?;
        let gutter = f64::from(row.number.width);
        let sign = gutter - f64::from(FOLD * self.rows_for.3)..gutter;
        let find = |folds: &'_ [(usize, usize)]| {
            let at = folds.binary_search_by_key(&line, |fold| fold.0).ok()?;

            folds.get(at).copied()
        };
        let (folded, foldable) = (find(editor.folds()), || find(&decor.foldable));

        sign.contains(&x)
            .then(|| folded.or_else(foldable))
            .flatten()
    }

    /// Место знаков интерфейса в колонке номеров строки `row`, в пикселях по горизонтали.
    fn sign_zone(&self, row: &Row) -> std::ops::Range<f64> {
        let cell = self.rows_for.3;
        let left = f64::from(row.number.width - MARK_LEFT * cell);

        left..left + f64::from(MARK * cell)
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

    /// Ближайшая к точке кадра высотой `height` граница между символами.
    /// `None` - точка вне области текста или её строка не нарисована.
    pub fn locate(
        &self,
        x: f64,
        y: f64,
        height: usize,
        scale: f32,
        editor: &Editor,
    ) -> Option<Cursor> {
        let (line, x, row) = self.row(x, y, height, scale, editor)?;
        let stops = &row.text.stops;
        let right = stops.partition_point(|&stop| stop < x);
        let column = match (right.checked_sub(1), stops.get(right)) {
            (Some(left), Some(stop)) if x - stops[left] < stop - x => left,
            (Some(left), None) => left,
            _ => right,
        };

        Some(Cursor {
            line,
            column: row.from + column,
        })
    }

    /// Символ, в ячейку которого попала точка; за концом строки - её последний символ.
    pub fn cell(
        &self,
        x: f64,
        y: f64,
        height: usize,
        scale: f32,
        editor: &Editor,
    ) -> Option<Cursor> {
        let (line, x, row) = self.row(x, y, height, scale, editor)?;
        let stops = &row.text.stops;
        let right = stops.partition_point(|&stop| stop <= x);
        let column = right.saturating_sub(1).min(stops.len().saturating_sub(2));
        let last = editor.buffer().line_len(line).saturating_sub(1);

        Some(Cursor {
            line,
            column: (row.from + column).min(last),
        })
    }

    /// Строка файла под точкой, положение точки от начала разложенного окна строки и само окно.
    fn row(
        &self,
        x: f64,
        y: f64,
        height: usize,
        scale: f32,
        editor: &Editor,
    ) -> Option<(usize, f32, &Row)> {
        if y < 0.0 || y as usize >= text_height(height, scale) {
            return None;
        }
        let (first, hidden) = origin(editor, scale);
        let row = (first + (y as usize + hidden) / line_height(scale)).min(editor.rows() - 1);
        let line = editor.line_at(row);
        let row = self.rows.get(&line)?;
        let cell = self.rows_for.3;
        let shift = (editor.left() as f32 * cell).round();
        // Точка на номерах строк считается стоящей на их правом краю: левее него окно из кэша
        // и свежее окно могут начинаться с разных символов.
        let gutter = row.number.width;
        let x = (x as f32).max(gutter) - gutter + shift - row.from_cell as f32 * cell;

        Some((line, x, row))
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
        let columns = (width as f32 / self.cell_width(scale)) as f64 - gutter_cells(editor) as f64;

        columns.max(1.0)
    }
}

/// Ширина колонки номеров строк редактора в ячейках: пробел, цифры и место знаков.
pub fn gutter_cells(editor: &Editor) -> usize {
    let digits = editor.buffer().line_count().ilog10() as usize + 1;

    1 + digits + GUTTER.len()
}

/// Ячейка строки, в которой стоит курсор.
pub fn cursor_column(editor: &Editor) -> f64 {
    let cursor = editor.cursor();
    let (_, cell) = seek(
        editor.buffer().line_chars(cursor.line).take(cursor.column),
        usize::MAX,
    );

    cell as f64
}

/// Номер первого символа из `chars`, который начинается в ячейке не левее `cell`, и его ячейка;
/// если такого нет - число символов и ячейка за последним из них. Символ занимает одну ячейку,
/// таб тянется до ячейки, кратной `TAB_WIDTH`.
fn seek(chars: impl Iterator<Item = char>, cell: usize) -> (usize, usize) {
    let tab = TAB_WIDTH as usize;
    let mut at = (0, 0);
    for ch in chars {
        if at.1 >= cell {
            break;
        }
        at = (
            at.0 + 1,
            if ch == '\t' {
                (at.1 / tab + 1) * tab
            } else {
                at.1 + 1
            },
        );
    }

    at
}

/// Позиция области просмотра в целых пикселях:
/// первая видимая строка и её часть, ушедшая за верхний край.
fn origin(editor: &Editor, scale: f32) -> (usize, usize) {
    rows_from(editor.top(), line_height(scale))
}

/// Первая видимая строка списка с дробным верхом `top` (в строках высотой `line` пикселей) и
/// её часть в пикселях, ушедшая за верхний край.
fn rows_from(top: f64, line: usize) -> (usize, usize) {
    let offset = (top * line as f64).round() as usize;

    (offset / line, offset % line)
}

fn shape(fonts: &mut FontSystem, text: &str, scale: f32) -> Laid {
    shape_with(fonts, text, scale, FAMILY)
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

/// Раскладывает строку шрифтом `family`.
fn shape_with(fonts: &mut FontSystem, text: &str, scale: f32, family: &str) -> Laid {
    let text = unbroken(text);
    let attrs = AttrsList::new(&Attrs::new().family(Family::Name(family)));
    let line = ShapeLine::new(fonts, &text, &attrs, Shaping::Basic, TAB_WIDTH)
        .layout(
            FONT_SIZE * scale,
            None,
            Wrap::None,
            None,
            None,
            Hinting::Disabled,
        )
        .swap_remove(0);
    let mut glyphs = line.glyphs;
    let stops = glyphs.iter().map(|glyph| glyph.x).chain([line.w]).collect();
    // У таба нет глифа в шрифте, вместо него рисовалась бы заглушка.
    glyphs.retain(|glyph| text.as_bytes()[glyph.start] != b'\t');

    Laid {
        glyphs,
        baseline: (line_height(scale) as f32 + line.max_ascent - line.max_descent) / 2.0,
        width: line.w,
        stops,
    }
}

impl Painter {
    /// Пишет подпись `text` от точки `at` цветом `color` через кэш подписей; возвращает её
    /// ширину.
    fn write(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        text: impl AsRef<str>,
        (x, y): (f32, i32),
        color: u32,
    ) -> f32 {
        let laid = labels::label(&mut self.labels, &mut self.fonts, text, scale);
        draw(canvas, &mut self.fonts, &mut self.glyphs, laid, x, y, color);

        laid.width
    }

    /// Ширина подписи `text`: из того же кэша, что и `write`.
    fn measure(&mut self, text: impl AsRef<str>, scale: f32) -> f32 {
        labels::label(&mut self.labels, &mut self.fonts, text, scale).width
    }
}

/// Строка файла на экране: номер, верх, разложенное окно, ширина колонки номеров, сдвиг
/// текста влево, ширина символа и высота строки.
struct OnScreen<'a> {
    index: usize,
    top: i32,
    row: &'a Row,
    gutter: f32,
    shift: f32,
    cell: f32,
    height: usize,
}

impl OnScreen<'_> {
    /// Граница символа `column` от левого края кадра.
    fn stop(&self, column: usize) -> f32 {
        self.gutter - self.shift + self.row.stop(column, self.cell)
    }
}

/// Раскладывает строку `index`, если разложенное окно не показывает ячеек `cells` в её
/// нынешнем виде. При сдвиге окно раскладывается с запасом по краям, чтобы следующий сдвиг его
/// не раскладывал заново, и с ячейки, кратной ширине таба: от неё шейпер считает позиции табов
/// так же, как от начала строки.
fn lay_row(
    rows: &mut HashMap<usize, Row>,
    fonts: &mut FontSystem,
    editor: &Editor,
    index: usize,
    (start, end): (usize, usize),
    (digits, scale): (usize, f32),
) {
    if rows
        .get(&index)
        .is_some_and(|row| row.shows(editor, index, start, end))
    {
        return;
    }
    let buffer = editor.buffer();
    let margin = if start == 0 { 0 } else { (end - start) / 4 };
    let aligned = start.saturating_sub(margin) / TAB_WIDTH as usize * TAB_WIDTH as usize;
    let (from, from_cell) = seek(buffer.line_chars(index), aligned);
    let limit = end + margin - from_cell.min(end);
    let source = buffer.line(index, from..from + limit).into_owned();
    let number = shape(fonts, &format!(" {:>digits$}{GUTTER}", index + 1), scale);
    let text = shape(fonts, &source, scale);
    let row = Row {
        number,
        text,
        revision: buffer.revision(),
        source,
        from,
        limit,
        from_cell,
    };
    rows.insert(index, row);
}

/// Фоны строки под текстом: изменённая строка, вхождения поиска, слово-ссылка, выделение.
fn backgrounds(
    canvas: &mut Canvas,
    at: &OnScreen,
    editor: &Editor,
    decor: &Decor,
    theme: &Theme,
    scale: f32,
) {
    let (index, top, height) = (at.index, at.top, at.height);
    let width = canvas.area.width as f32;
    if decor.changed.binary_search(&index).is_ok() {
        canvas.fill(at.gutter, width, top, height, theme.changed);
    }
    let marks = &decor.marks[decor.marks.partition_point(|&(line, ..)| line < index)..];
    for &(_, from, to) in marks.iter().take_while(|mark| mark.0 == index) {
        canvas.fill(at.stop(from), at.stop(to), top, height, theme.found);
    }
    if let Some((_, from, to)) = decor.link.filter(|link| link.0 == index) {
        // Слово-ссылка: лёгкий фон и черта под ним.
        let thick = scale.ceil() as usize;
        let under = top + height as i32 - 2 * thick as i32;
        canvas.fill(at.stop(from), at.stop(to), top, height, theme.shown);
        canvas.fill(at.stop(from), at.stop(to), under, thick, theme.text);
    }
    if let Some((from, to)) = editor.selection()
        && (from.line..=to.line).contains(&index)
    {
        let left = match index == from.line {
            true => at.stop(from.column),
            false => at.gutter,
        };
        // Выделенный перевод строки показан ещё одной ячейкой.
        let right = match index == to.line {
            true => at.stop(to.column),
            false => at.stop(usize::MAX) + at.cell,
        };
        canvas.fill(left, right, top, height, theme.selection);
    }
}

/// Волны замечаний под строкой; конец за пределом строки - до её конца.
fn underlines(
    canvas: &mut Canvas,
    at: &OnScreen,
    problems: &[(usize, usize, usize, bool)],
    scale: f32,
) {
    let found = &problems[problems.partition_point(|&(line, ..)| line < at.index)..];
    for &(_, from, to, error) in found.iter().take_while(|place| place.0 == at.index) {
        let color = if error { ERROR_COLOR } else { WARNING_COLOR };
        let right = at
            .stop(to)
            .min(at.stop(usize::MAX))
            .max(at.stop(from) + at.cell);
        let bottom = at.top + at.height as i32;
        wave(canvas, at.stop(from), right, bottom, scale, color);
    }
}

/// Колонка номеров строки: номер поверх уехавших под него текста, выделения и курсора, знак
/// перехода между интерфейсом и реализацией и знак свёртки (вниз - развёрнуто, вправо -
/// свёрнуто; под свёрнутой строкой черта: ниже неё скрыты строки).
fn gutter(
    canvas: &mut Canvas,
    (fonts, glyphs, labels): (&mut FontSystem, &mut SwashCache, &mut labels::Labels),
    at: &OnScreen,
    editor: &Editor,
    decor: &Decor,
    theme: &Theme,
    scale: f32,
) {
    let (index, top, height, cell) = (at.index, at.top, at.height, at.cell);
    canvas.fill(0.0, at.gutter, top, height, theme.background);
    draw(canvas, fonts, glyphs, &at.row.number, 0.0, top, theme.dim);
    let folded = (editor.folds())
        .binary_search_by_key(&index, |fold| fold.0)
        .is_ok();
    let foldable = (decor.foldable)
        .binary_search_by_key(&index, |fold| fold.0)
        .is_ok();
    if folded {
        let thick = scale.ceil() as usize;
        let under = top + height as i32 - thick as i32;
        canvas.fill(at.gutter, canvas.area.width as f32, under, thick, theme.dim);
    }
    // Стрелка вниз - к реализациям, вверх - к методу интерфейса.
    let down = (decor
        .contracts
        .get(decor.contracts.partition_point(|mark| mark.line < index)))
    .is_some_and(|mark| mark.line == index);
    if down || decor.ups.binary_search(&index).is_ok() {
        let size = (height as f32 - 4.0 * scale).min(MARK * cell);
        let left = at.gutter - MARK_LEFT * cell;
        let above = top + ((height as f32 - size) / 2.0) as i32;
        canvas.round(
            (left, left + size),
            above,
            size as usize,
            size / 2.0,
            MARK_COLOR,
        );
        let sign = labels::label(labels, fonts, if down { "↓" } else { "↑" }, scale);
        let x = left + (size - cell) / 2.0;
        draw(canvas, fonts, glyphs, sign, x, top, theme.background);
    }
    if folded || foldable {
        let sign = labels::label(labels, fonts, if folded { "▸" } else { "▾" }, scale);
        draw(
            canvas,
            fonts,
            glyphs,
            sign,
            at.gutter - FOLD * cell,
            top,
            theme.dim,
        );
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
/// строки файла, байт строки, с которого начинается разложенное окно, и цвета классов; глиф вне
/// участков рисуется цветом `color`.
fn draw_tinted(
    canvas: &mut Canvas,
    fonts: &mut FontSystem,
    glyphs: &mut SwashCache,
    laid: &Laid,
    (left, top): (f32, i32),
    color: u32,
    tint: Option<(&[Span], usize, &[u32; crate::syntax::SCOPES.len()])>,
) {
    let mut span = 0;
    for glyph in &laid.glyphs {
        // Участок под глифом ищется с прошлого места: в тексте слева направо глифы идут
        // по порядку байтов.
        let color = tint.map_or(color, |(spans, base, palette)| {
            let byte = (base + glyph.start) as u32;
            while spans.get(span).is_some_and(|&(_, end, _)| end <= byte) {
                span += 1;
            }
            match spans.get(span) {
                Some(&(start, _, class)) if start <= byte => palette[class.index()],
                _ => color,
            }
        });
        // Глифы за левым или правым краем кадра не ищутся в кэше растров; запас в ширину глифа
        // оставляет выступающие за свою ячейку части.
        if left + glyph.x + 2.0 * glyph.w < 0.0
            || left + glyph.x - glyph.w >= canvas.area.width as f32
        {
            continue;
        }
        let physical = glyph.physical((left, top as f32 + laid.baseline), 1.0);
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

/// Верх отметки строки `line` у правого края редактора высотой `height`.
/// Масштаб тот же, что у ползунка (`thumb`): высота делится на все ряды прокрутки и ряды
/// экрана, поэтому строка с отметкой, когда она видна, стоит внутри ползунка на своём месте.
pub fn mark_top(line: usize, height: usize, scale: f32, editor: &Editor) -> i32 {
    let text = text_height(height, scale) as f64;
    let visible = text / line_height(scale) as f64;
    let rows = (editor.rows().saturating_sub(1)) as f64 + visible;
    let y = editor.row_of(line) as f64 / rows.max(1.0) * text;

    y.min(text - (2.0 * scale) as f64) as i32
}

/// Верх и длина ползунка в редакторе высотой `height`, в пикселях: ход ползунка по области текста
/// отвечает прокрутке от первой строки до последней. `None`, если прокручивать нечего.
pub fn thumb(height: usize, scale: f32, editor: &Editor) -> Option<(f64, f64)> {
    let height = text_height(height, scale) as f64;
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
    let travel = text_height(height, scale) as f64 - length;
    let last = (editor.rows() - 1) as f64;

    (y.clamp(0.0, travel) - top) / travel * last
}

/// Число строк текста, целиком помещающихся в кадр высотой `height`, не меньше одной.
pub fn page(height: usize, scale: f32) -> usize {
    (text_height(height, scale) / line_height(scale)).max(1)
}

pub fn line_height(scale: f32) -> usize {
    ((LINE_HEIGHT * scale).round() as usize).max(1)
}

/// Высота области текста в редакторе высотой `height`: всё выше строки статуса.
pub fn text_height(height: usize, scale: f32) -> usize {
    height.saturating_sub(line_height(scale))
}

/// Смешивает цвета 0x00RRGGBB; `alpha` от 0 (`under`) до 255 (`over`).
pub fn blend(under: u32, over: u32, alpha: u32) -> u32 {
    // Вес от 0 до 256, чтобы делить сдвигом; красный и синий считаются одним умножением.
    let alpha = alpha + (alpha >> 7);
    let mix = |mask: u32| (((under & mask) * (256 - alpha) + (over & mask) * alpha) >> 8) & mask;

    mix(0xff00ff) | mix(0x00ff00)
}

/// Волнистая черта от `left` до `right` над нижним краем строки `bottom`.
/// Зигзаг: по пикселю в столбце, вверх и вниз на `height` за полпериода.
pub(crate) fn wave(
    canvas: &mut Canvas,
    left: f32,
    right: f32,
    bottom: i32,
    scale: f32,
    color: u32,
) {
    let height = (2.0 * scale).round().max(2.0) as i32;
    let thick = scale.round().max(1.0) as usize;
    let (left, right) = (left.round() as i32, right.round() as i32);
    for x in left..right {
        let phase = (x - left) % (2 * height);
        let rise = if phase < height {
            phase
        } else {
            2 * height - phase
        };
        let y = bottom - thick as i32 - rise;
        canvas.fill(x as f32, x as f32 + 1.0, y, thick, color);
    }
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
    const THUMB: u32 = Theme::DARK.thumb;

    const WIDTH: usize = 400;
    const ROW: usize = LINE_HEIGHT as usize;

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
        let mut pixels = vec![0; width * ROW * rows];
        painter.pane(
            &mut whole(&mut pixels, width),
            scale,
            (Some(editor), decor, None, None),
            caret,
            (" статус", "", None),
        );

        pixels
    }

    #[test]
    fn status_line_field_shows_the_selection_and_follows_the_caret() {
        let mut painter = Painter::new();
        let text = "a".repeat(200);
        let input = Input {
            text: &text,
            caret: 200,
            selection: Some((190, 200)),
        };
        let mut pixels = vec![0; WIDTH * ROW * 4];
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (None, &Decor::default(), None, None),
            false,
            (" Имя: ", "ищу…", Some(input)),
        );
        let top = text_height(ROW * 4, 1.0);
        let status = &pixels[top * WIDTH..(top + ROW) * WIDTH];
        let columns = |color| {
            let mut columns: Vec<usize> = (status.iter().enumerate())
                .filter(|&(_, &pixel)| pixel == color)
                .map(|(at, _)| at % WIDTH)
                .collect();
            columns.sort_unstable();
            columns.dedup();
            columns
        };
        let (left, room) = painter.status_field(WIDTH, 1.0, " Имя: ", "ищу…");
        let cell = painter.cell_width(1.0);
        let caret = columns(painter.theme.cursor);
        assert_eq!(caret, [(left + (room - 1) as f32 * cell) as usize]);
        assert!(*caret.last().unwrap() < WIDTH - painter.measure("ищу…", 1.0) as usize);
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
        let pixels = frame("colors", "привет\n", 4);
        let (number, text) = (area(&pixels, 0, 0..30), area(&pixels, 0, 34..WIDTH));

        assert!(number.contains(&DIM) && !number.contains(&TEXT));
        assert!(text.contains(&TEXT) && !text.contains(&DIM));
        assert!(
            area(&pixels, 2, 0..WIDTH)
                .iter()
                .all(|&pixel| pixel == BACKGROUND)
        );
        assert!(area(&pixels, 3, 0..WIDTH).contains(&DIM));
        assert!(!area(&pixels, 3, 0..WIDTH).contains(&BACKGROUND));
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

        assert!(area(&pixels, 0, 0..30).contains(&DIM));
        assert!(
            area(&pixels, 0, 34..WIDTH)
                .iter()
                .all(|&pixel| pixel == BACKGROUND)
        );
        assert!(
            area(&pixels, 1, 34..WIDTH)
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
                let mut pixels = vec![0; WIDTH * ROW * 6];
                painter.pane(
                    &mut whole(&mut pixels, WIDTH),
                    1.0,
                    (Some(editor), &Decor::default(), None, None),
                    true,
                    (" статус", "", None),
                );
                let row = &pixels[line * ROW * WIDTH..][..WIDTH];
                let x = row.iter().position(|&pixel| pixel == CURSOR).unwrap();
                let y = (line * ROW + ROW / 2) as f64;

                assert_eq!(
                    painter.locate(x as f64, y, ROW * 6, 1.0, editor),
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
        let mut pixels = vec![0; WIDTH * ROW * 6];
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
            (" статус", "", None),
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
            &mut whole(&mut vec![0; WIDTH * ROW * 6], WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
            (" статус", "", None),
        );
        // Строка 3 при прокрутке на 2.5 строки занимает пиксели с 11 по 32.
        let locate = |x: f64| painter.locate(x, 20.0, ROW * 6, 1.0, &editor).unwrap();
        let (left, right) = (stops[6] as f64, stops[7] as f64);

        assert_eq!(locate(left + 1.0), Cursor { line: 3, column: 6 });
        assert_eq!(locate(right - 1.0), Cursor { line: 3, column: 7 });
        assert_eq!(locate(0.0), Cursor { line: 3, column: 0 });
        assert_eq!(
            painter
                .locate(left, 5.0, ROW * 6, 1.0, &editor)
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
        let mut pixels = vec![0; WIDTH * ROW * 6];
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
            (" статус", "", None),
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

        assert!(shown.contains(&CURSOR) && !hidden.contains(&CURSOR));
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
                .locate(60.0, 100.0, ROW * 6, 1.0, editor)
                .map(|cursor| cursor.line)
        };
        let mut pixels = vec![0; WIDTH * ROW * 6];
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
            (" статус", "", None),
        );
        assert_eq!(line(&painter, &editor), Some(4));

        editor.apply(Command::Scroll(7.0));
        assert_eq!(line(&painter, &editor), None);
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
            (" статус", "", None),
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
            (gutter..WIDTH)
                .filter(|&x| (0..ROW).any(|y| pixels[y * WIDTH + x] != BACKGROUND))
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
            painter.cell(x, 5.0, ROW * 4, 1.0, &editor),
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
                &mut whole(&mut vec![0; WIDTH * ROW * 4], WIDTH),
                1.0,
                (Some(editor), &Decor::default(), None, None),
                true,
                (" статус", "", None),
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
            let cell = |painter: &Painter| painter.cell(x, 5.0, ROW * 4, 1.0, &editor);
            assert_eq!(cell(&painter), cell(&fresh), "точка {x}");
        }
    }

    #[test]
    fn click_on_the_line_numbers_of_a_shifted_view_does_not_depend_on_the_cache() {
        let mut editor = editor("gutter-click", &format!("{}\nabc", "x".repeat(300)));
        let mut painter = Painter::new();
        let paint = |painter: &mut Painter, editor: &Editor| {
            painter.pane(
                &mut whole(&mut vec![0; WIDTH * ROW * 4], WIDTH),
                1.0,
                (Some(editor), &Decor::default(), None, None),
                true,
                (" статус", "", None),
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
                        painter.locate(x, y, ROW * 4, 1.0, &editor),
                        painter.cell(x, y, ROW * 4, 1.0, &editor),
                    )
                };
                assert_eq!(found(&painter), found(&fresh), "точка {x}, {y}");
            }
        }
        // За концом короткой строки, уехавшей за левый край, - её последний символ.
        assert_eq!(
            painter.cell(300.0, 30.0, ROW * 4, 1.0, &editor),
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
        let mut pixels = vec![0; WIDTH * ROW * 4];
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
            (" статус", "", None),
        );
        let row = &pixels[..WIDTH];

        assert!(!row[..gutter].contains(&SELECTION) && !row[..gutter].contains(&CURSOR));
        assert!(row[gutter..].contains(&SELECTION) && row[gutter..].contains(&CURSOR));
        editor.apply(Command::Shift(10.0));
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
            (" статус", "", None),
        );
        let row = &pixels[..WIDTH];
        assert!(!row.contains(&SELECTION) && !row.contains(&CURSOR));
    }

    #[test]
    fn seek_finds_the_character_at_a_cell() {
        let chars = || "ab\tcd\t\te".chars();

        assert_eq!(seek(chars(), 0), (0, 0));
        assert_eq!(seek(chars(), 2), (2, 2));
        // Ячейки 2-3 занимает таб: ближайший символ не левее третьей начинается в четвёртой.
        assert_eq!(seek(chars(), 3), (3, 4));
        assert_eq!(seek(chars(), 8), (6, 8));
        assert_eq!(seek(chars(), 12), (7, 12));
        // За концом строки: число символов и ячейка за последним.
        assert_eq!(seek(chars(), 99), (8, 13));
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
        assert_eq!(
            painter.text_columns(WIDTH, 1.0, &editor).floor(),
            (WIDTH as f32 / painter.cell_width(1.0)).floor() as f64 - 7.0
        );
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
        let mut pixels = vec![0; WIDTH * ROW * 4];
        Painter::new().pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
            (" статус", "", None),
        );

        assert!(!pixels.contains(&CURSOR));
    }

    #[test]
    fn cell_is_the_character_under_the_point() {
        let mut editor = editor("cell", "foo(бар");
        let mut painter = Painter::new();
        let stops = cursor_columns(&mut editor, &mut painter, 0, 7);
        let cell = |x: usize| {
            painter
                .cell(x as f64, 5.0, ROW * 6, 1.0, &editor)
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
            &mut whole(&mut vec![0; WIDTH * ROW * 4], WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
            (" статус", "", None),
        );
        let locate = |x, y| painter.locate(x, y, ROW * 4, 1.0, &editor);

        assert_eq!(locate(0.0, 0.0), Some(Cursor { line: 0, column: 0 }));
        assert_eq!(locate(399.0, 10.0), Some(Cursor { line: 0, column: 5 }));
        assert_eq!(locate(399.0, 60.0), Some(Cursor { line: 0, column: 5 }));
        assert_eq!(locate(100.0, 70.0), None);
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
                (" статус", "", None),
            );
            let mut edge = pixels[..WIDTH * 20]
                .chunks(WIDTH)
                .flat_map(|row| &row[WIDTH - 20..]);

            assert!(edge.any(|&pixel| pixel != BACKGROUND), "масштаб {scale}");
        }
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
            (" статус", "", None),
        );

        assert!(pixels.iter().all(|&pixel| pixel != BACKGROUND));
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
        // 11 строк текста и строка статуса; файл в 100 строк.
        let (height, text) = (ROW * 12, (ROW * 11) as f64);
        let mut editor = editor("thumb", &"строка\n".repeat(99));
        let (top, length) = thumb(height, 1.0, &editor).unwrap();
        assert_eq!((top, length), (0.0, text * 11.0 / 110.0));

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
        assert_eq!(thumb(ROW * 2, 1.0, &long), None);
        assert_eq!(thumb_scroll(5.0, ROW * 2, 1.0, &long), 0.0);
    }

    #[test]
    fn bar_tints_only_the_thumb() {
        let mut editor = editor("bar", &"строка\n".repeat(99));
        editor.apply(Command::Scroll(99.0));
        let plain = paint(&editor, 12);
        let mut pixels = plain.clone();
        Painter::new().bar(&mut whole(&mut pixels, WIDTH), 1.0, &editor, 255);
        let (top, _) = thumb(ROW * 12, 1.0, &editor).unwrap();
        let (top, left) = (top as usize, bar_left(WIDTH, 1.0) + BAR_INSET as usize);

        assert_eq!(pixels[..top * WIDTH], plain[..top * WIDTH]);
        assert_eq!(pixels[ROW * 11 * WIDTH..], plain[ROW * 11 * WIDTH..]);
        // Концы ползунка скруглены: угол не закрашен, строка ниже скругления закрашена целиком.
        assert_eq!(pixels[top * WIDTH + left], plain[top * WIDTH + left]);
        let row = (top + 4) * WIDTH..(top + 5) * WIDTH;
        assert_eq!(pixels[row.clone()][..left], plain[row.clone()][..left]);
        assert!(
            pixels[row][left..WIDTH - BAR_INSET as usize]
                .iter()
                .all(|&pixel| pixel == blend(BACKGROUND, THUMB, THUMB_ALPHA))
        );
        let mut hidden = plain.clone();
        Painter::new().bar(&mut whole(&mut hidden, WIDTH), 1.0, &editor, 0);
        assert_eq!(hidden, plain);
    }

    #[test]
    fn unsupported_file_shows_a_message_instead_of_text() {
        let path = std::env::temp_dir().join(format!("pepe-paint-{}-binary", std::process::id()));
        std::fs::write(&path, [0xff]).unwrap();
        let editor = Editor::new(Buffer::open(&path).unwrap());
        std::fs::remove_file(&path).unwrap();
        let pixels = paint(&editor, 6);

        // Номера строк и курсора нет, надпись стоит посередине области текста.
        assert!(
            area(&pixels, 0, 0..WIDTH)
                .iter()
                .all(|&pixel| pixel == BACKGROUND)
        );
        assert!(
            area(&pixels, 2, 0..40)
                .iter()
                .all(|&pixel| pixel == BACKGROUND)
        );
        assert!(
            area(&pixels, 2, 40..WIDTH - 40)
                .iter()
                .any(|&pixel| pixel != BACKGROUND)
        );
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
        let keyword = Theme::DARK.syntax[0];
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
        assert!(shifted.contains(&keyword) && shifted.contains(&TEXT));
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
    fn page_counts_whole_text_rows() {
        assert_eq!(page(1013, 1.0), 45);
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
                        .flat_map(|line| [token(line, 8, 5), token(line, 24, 5)])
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
                        painter.pane(
                            &mut whole(&mut pixels, width),
                            1.0,
                            (Some(&editor), &decor, None, None),
                            true,
                            (" статус", "", None),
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
                    painter.pane(
                        &mut whole(&mut pixels, width),
                        1.0,
                        (Some(&editor), &decor, None, None),
                        true,
                        (" статус", "", None),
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
                    painter.pane(
                        &mut whole(&mut pixels, width),
                        1.0,
                        (Some(&editor), &decor, None, None),
                        true,
                        (" статус", "", None),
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
                            (" статус", "", None),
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
