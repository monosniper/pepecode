//! Отрисовщик окна: шрифты и кэши разложенного, кадр редактора, общие константы. Шейпинг и
//! рисование глифов - `glyphs`, общие элементы - `kit`, текст редактора - `text`, экраны -
//! остальные модули.

use std::sync::Arc;

use cosmic_text::{FontSystem, LayoutGlyph, fontdb};
use pepe_core::{Cursor, Editor};

use crate::theme::Theme;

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
use editor::text::rows_from;
pub use editor::text::{MethodSign, cursor_column};
pub use face::Face;
pub use files::tree::{Head, HeadSpot, TreeEdit, TreeMarks, footer_height, row_height};

pub(crate) use kit::blend;
pub use kit::{
    Area, BarButton, Canvas, ChipLook, Elevation, EmptyItem, FieldSpot, FindButton, Icon, Input,
    SearchToggle, Size, Target, WelcomeSpot, Zone, ZoomButton, file_icon,
};
pub use lang::doc::DocBlock;
pub use lang::info::InfoRow;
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

    use super::*;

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
}
