//! Окно поиска по проекту: строка запроса с переключателями (при замене - и поле замены с
//! кнопкой), список найденного по файлам (при замене - с флажками файлов и заменой в строках)
//! и предпросмотр файла выбранной строки.

use std::borrow::Cow;

use super::LIST_PAD;
use crate::draw::base::search::switches::switches_width;
use crate::draw::base::{
    Face, Painter, Rect,
    kit::{Area, FOOT},
    size,
};
use crate::text::Phrase;

/// Окно поиска по проекту при масштабе 1: наибольшие ширина и высота, поле от краёв области,
/// шапка, поле запроса и полоса вокруг него, ширина списка, строка списка, шапка
/// предпросмотра, колонка номеров строк.
pub(crate) const GREP_WIDTH: f32 = 1160.0;
pub(crate) const GREP_HEIGHT: f32 = 740.0;
pub(crate) const GREP_MARGIN: f32 = 12.0;
pub(crate) const HEAD: f32 = 36.0;
pub(crate) const FIELD: f32 = 32.0;
pub(crate) const FIELD_BAND: f32 = 44.0;
pub(crate) const LIST_WIDTH: f32 = 464.0;
pub(crate) const ROW: f32 = 24.0;
pub(crate) const PEEK_HEAD: f32 = 32.0;
pub(crate) const NUMBER: f32 = 36.0;

/// Строка списка поиска по проекту.
pub enum GrepRow<'a> {
    /// Файл: путь (по нему цвет имени), имя, каталог, сколько в нём найдено и, при замене,
    /// отмечен ли он к замене.
    File {
        path: &'a std::path::Path,
        name: &'a str,
        dir: &'a str,
        count: usize,
        checked: Option<bool>,
    },
    /// Найденная строка: номер, текст (при замене - с заменой на месте найденного), цвета
    /// подсветки (байты) и найденное или замена (символы).
    Hit {
        line: usize,
        text: Cow<'a, str>,
        colors: Cow<'a, [crate::syntax::Span]>,
        found: (usize, usize),
    },
}

/// Окно поиска по проекту для отрисовки.
pub struct GrepView<'a, 'r> {
    pub input: crate::draw::base::Input<'a>,
    /// Поле замены, если окно открыто заменой; клавиши у него - `on_replace`.
    pub replace: Option<crate::draw::base::Input<'a>>,
    pub on_replace: bool,
    /// Включены ли учёт регистра, целое слово и регулярное выражение.
    pub switches: [bool; 3],
    /// Ошибка в выражении - красным вместо сводки.
    pub bad: bool,
    /// Клавиши у поля запроса, а не у предпросмотра.
    pub focus: bool,
    pub count: usize,
    pub row_at: &'a dyn Fn(usize) -> GrepRow<'r>,
    pub top: f64,
    pub picked: usize,
    /// Сводка справа в поле запроса ("13 совпадений · 7 файлов", "ищу…").
    pub status: &'a str,
    /// Надпись на месте пустого списка и близкое имя, которое можно искать вместо набранного.
    pub empty: &'a str,
    pub guess: Option<&'a str>,
    /// Подвал справа: найдено больше показанного.
    pub more: &'a str,
    /// Файл предпросмотра: каталог, имя и номер строки.
    pub place: Option<(&'a str, &'a str, usize)>,
}

/// Строк списка окошка поиска по проекту в области текста высотой `height`.
pub fn grep_rows(scale: f32, height: usize) -> usize {
    let pad = size(LIST_PAD, scale);

    (grep_body(scale, height).saturating_sub(2 * pad) / size(ROW, scale)).max(1)
}

/// Высота тела окошка поиска по проекту (список и предпросмотр) в области высотой `height`.
pub(crate) fn grep_body(scale: f32, height: usize) -> usize {
    let margin = size(GREP_MARGIN, scale);
    let height = size(GREP_HEIGHT, scale).min(height.saturating_sub(2 * margin));
    let taken = size(HEAD, scale) + size(FIELD_BAND, scale) + size(FOOT, scale);

    height.saturating_sub(taken)
}

/// Место окна поиска по проекту.
pub(super) struct GrepFrame {
    pub(super) rect: Rect,
    pub(super) field: Rect,
    /// Левый край и ширина текста поля.
    pub(super) text: (f32, f32),
    pub(super) list: Rect,
    pub(super) rows: usize,
    peek_head: Rect,
    peek: Rect,
    foot: Rect,
}

impl Painter {
    /// Место окна поиска по проекту в редакторе `area`.
    pub(super) fn grep_frame(&mut self, scale: f32, area: Area) -> GrepFrame {
        let margin = size(GREP_MARGIN, scale);
        let width = (GREP_WIDTH * scale).min(area.width.saturating_sub(2 * margin) as f32);
        let height = size(GREP_HEIGHT, scale).min(area.height.saturating_sub(2 * margin));
        let left = ((area.width as f32 - width) / 2.0).max(0.0);
        let top = ((area.height as i32 - height as i32) / 2).max(0);
        let rect = Rect {
            left,
            top,
            width,
            height,
        };
        let pad = 12.0 * scale;
        let field_top = top + size(HEAD, scale) as i32;
        // Справа от поля - переключатели.
        let field = Rect {
            left: left + pad,
            top: field_top,
            width: width - 2.0 * pad - switches_width(scale) - 8.0 * scale,
            height: size(FIELD, scale),
        };
        let status = self.measure(
            Face::Small,
            Phrase::MatchesInFiles {
                matches: 99_999,
                more: true,
                files: 9_999,
            }
            .to_string(),
            scale,
        );
        let text_left = field.left + 32.0 * scale;
        let text = (
            text_left,
            (field.right() - status - 20.0 * scale - text_left).max(0.0),
        );
        let body = field_top + size(FIELD_BAND, scale) as i32;
        let foot = size(FOOT, scale);
        let bottom = top + height.saturating_sub(foot) as i32;
        let body_height = grep_body(scale, area.height);
        // На узком окне список - две пятых ширины.
        let list_width = (LIST_WIDTH * scale).min(width * 0.4).max(0.0);
        let list = Rect {
            left,
            top: body,
            width: list_width,
            height: body_height,
        };
        let rows = grep_rows(scale, area.height);
        let peek_left = left + list_width;
        let head = size(PEEK_HEAD, scale).min(body_height);
        let peek_head = Rect {
            left: peek_left,
            top: body,
            width: rect.right() - peek_left,
            height: head,
        };
        let peek = Rect {
            top: body + head as i32,
            height: body_height - head,
            ..peek_head
        };

        GrepFrame {
            rect,
            field,
            text,
            list,
            rows,
            peek_head,
            peek,
            foot: Rect {
                top: bottom,
                height: foot,
                ..rect
            },
        }
    }
}
