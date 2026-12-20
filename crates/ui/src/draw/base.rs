//! Отрисовщик окна: шрифты и кэши разложенного, кадр редактора, общие константы. Шейпинг и
//! рисование глифов - `glyphs`, общие элементы - `kit`, текст редактора - `text`, экраны -
//! остальные модули.

use std::{collections::HashMap, sync::Arc};

use cosmic_text::{FontSystem, LayoutGlyph, SwashCache, fontdb};
use pepe_core::{Cursor, Editor};

use crate::{picture::Picture, theme::Theme};

pub(crate) mod chrome;
mod code_zoom;
mod decor;
#[cfg(any(test, feature = "drawn"))]
pub mod drawn;
pub(crate) mod editor;
mod face;
pub(crate) mod files;
pub(crate) mod glyphs;
pub(crate) mod kit;
pub(crate) mod lang;
#[cfg(feature = "measure")]
pub mod measure;
pub(crate) mod search;
pub(crate) mod vcs;
pub(crate) mod viewers;

pub use chrome::form::{
    Body, Card, Control, Field, Form, KeyChipView, KeyLine, KeyPopup, KeyRow, KeySearch, KeySpot,
    KeysView, Part, ROW as FORM_ROW, Spot, Verdict, VerdictTone, form_area, form_extent, form_span,
    keys_extent, keys_span, style_cards, theme_cards,
};
pub use chrome::modal::{Check, Dialog, Focus, ModalSpot, Role};
pub use chrome::status::{Job, Status, Tone};
pub use chrome::title::title_height;
pub use chrome::title::{Button, Heading, Title};
pub use chrome::welcome::welcome_fit;
/// База шрифтов системы: приложение собирает её в фоне и отдаёт `Painter::system_fonts`.
pub use cosmic_text::fontdb::Database as FontBase;
pub use decor::{Start, TextDecorations};
pub use editor::layout::{
    BorderDrag, Island, Layout, PaneSplit, SHEET_RADIUS, SPACE, aside, halves, layout, pane_gap,
    panel_gap, panel_width, room,
};
pub use editor::popup::{POPUP_ROWS, PopRow, PopupKind, PopupSpot, PopupView, Sign};
pub use editor::scrollbar::{
    CARET_MARK_INSET, MARK_REACH, MARK_THICK, PROBLEM_MARK, bar_left, mark_at, thumb_at,
    thumb_columns, thumb_path,
};
pub use editor::tabs::{TAB_ROWS, tab_places, tab_row_top, tab_slot, tab_spread, tab_width};
pub use editor::text::{MethodSign, Sheet, cursor_column};
use editor::text::{Row, rows_from};
pub use face::Face;
pub use files::tree::{Head, HeadSpot, TreeEdit, TreeMarks, footer_height, row_height};
use glyphs::{draw, draw_slanted, draw_tinted, shape, shape_with};
pub use kit::{
    Area, BarButton, Canvas, ChipLook, Elevation, EmptyItem, FieldSpot, FindButton, Hits, Icon,
    Input, SearchToggle, Size, Target, Tip, WelcomeSpot, Zone, ZoomButton, file_icon,
};
pub(crate) use kit::{Layer, blend, squiggle};
pub use lang::doc::DocBlock;
pub use lang::info::{InfoRow, Link};
pub use search::findbar::FindView;
pub use search::finder::{FileRow, FilesView, GrepRow, GrepView, files_rows, grep_rows};
pub use vcs::branches::{BranchLine, BranchesView, branches_rows};
pub use vcs::names::{Names, name_color};
pub use viewers::archive::{ArchiveSheet, archive_rows};
pub use viewers::image::{ImageView, Zoom, fit_zoom};
pub use viewers::markdown::MarkdownSpot;
pub use viewers::pdf::{PdfPages, PdfStrip};
pub use viewers::viewer::{Notice, ViewBar};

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

const CODE_FONT: &[u8] = include_bytes!("../../assets/JetBrainsMono.ttf");
const UI_FONT: &[u8] = include_bytes!("../../assets/Onest.ttf");
/// Кегль кода при масштабе 1: от него считается масштаб из размера шрифта в настройках.
pub const FONT_SIZE: f32 = 13.0;
/// Высота строки кода при масштабе 1.
const LINE_HEIGHT: f32 = 20.0;
/// Высоты по токенам ДС при масштабе 1: строка дерева, списка и шапки (`size-row`), строка
/// статуса (`size-statusbar`), ряд вкладок и подвал панели (`size-head`).
const ROW: f32 = 24.0;
pub const STATUS: f32 = 24.0;
pub(crate) const HEAD: f32 = 36.0;

/// Подложки поверх фона (доли `text` из 255): под указателем (`fill-hover`), выбранное без
/// фокуса и плашка свёрнутого (`fill-selected`), нажатое и включённое (`fill-active`).
pub const FILL_HOVER: u32 = 0x0d;
pub const FILL_SELECTED: u32 = 0x1c;
pub const FILL_ACTIVE: u32 = 0x29;

/// Подложка на раме: `text` долей `alpha` поверх `chrome`.
pub(crate) fn on_frame(theme: &Theme, alpha: u32) -> u32 {
    blend(theme.chrome, theme.text, alpha)
}

/// Размер `pixels` при масштабе 1 в пикселях при масштабе `scale`, не меньше пикселя.
pub fn size(pixels: f32, scale: f32) -> usize {
    ((pixels * scale).round() as usize).max(1)
}

const TAB_WIDTH: u16 = pepe_core::TAB_WIDTH as u16;
const PARAGRAPH_BREAKS: [char; 7] = ['\n', '\r', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2029}'];

pub const CURSOR_WIDTH: f32 = 2.0;
/// Поле ввода в строку: высота (`size-inline-control`) и поле текста внутри.
pub(crate) const INLINE: f32 = 20.0;
pub(crate) const FIELD_PAD: f32 = 6.0;
/// Отступ подписи строки от её конца, в символах.
const NOTE_GAP: f32 = 4.0;
/// Меньше стольких символов места - подпись строки не рисуется.
pub const NOTE_MIN: f32 = 12.0;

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
    pub(crate) baseline: f32,
    pub width: f32,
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

    /// Цвет волны под именем `path` по худшему замечанию: ошибка - красный, одни
    /// предупреждения - жёлтый; у каталога (`dir`) - по файлам внутри. Без замечаний - `None`.
    fn squiggle_color(&self, path: &std::path::Path, dir: bool) -> Option<u32> {
        let error = flag_of(&self.flagged, path, dir)?;

        Some(if error {
            self.theme.error
        } else {
            self.theme.warning
        })
    }

    /// Ширина символа в пикселях.
    pub fn cell_width(&mut self, scale: f32) -> f32 {
        if self.cell.0 != scale {
            self.cell = (scale, shape(&mut self.fonts, "0", scale).width);
        }

        self.cell.1
    }
}

/// Высота строки кода.
pub fn line_height(scale: f32) -> usize {
    Face::Code.line(scale)
}

/// Худшее замечание под именем `path` среди файлов с замечаниями `flagged` (по порядку путей):
/// `true` - ошибка, `false` - одни предупреждения; у каталога (`dir`) - по файлам внутри.
pub fn flag_of(
    flagged: &[(std::path::PathBuf, bool)],
    path: &std::path::Path,
    dir: bool,
) -> Option<bool> {
    // Пути по порядку: файлы каталога идут подряд сразу за ним.
    let first = flagged.partition_point(|(file, _)| file.as_path() < path);
    let inside = flagged[first..]
        .iter()
        .take_while(|(file, _)| file == path || dir && file.starts_with(path));

    inside.fold(None, |worst: Option<bool>, &(_, error)| {
        Some(worst.unwrap_or(false) || error)
    })
}

#[cfg(test)]
pub(super) mod tests {
    use pepe_core::Buffer;

    use super::*;

    const BACKGROUND: u32 = Theme::DARK.background;
    const WIDTH: usize = 400;

    pub(crate) fn editor(name: &str, content: &str) -> Editor {
        let dir = crate::util::TempDir::new("paint");
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();

        Editor::new(Buffer::open(&path).unwrap())
    }

    /// Область во весь кадр шириной `width`.
    pub(crate) fn whole(pixels: &mut [u32], width: usize) -> Canvas<'_> {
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
