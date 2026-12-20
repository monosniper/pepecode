//! Панель файлов: дерево с полем имени, список, полоска спрятанной панели; шапка и подвал -
//! `head`.

use std::path::{Path, PathBuf};

use crate::draw::base::kit::Input;

pub(crate) mod head;

pub use head::{Head, HeadSpot, footer_height};

/// Место значка в строке и промежуток после значка или стрелки.
pub(crate) const ICON: f32 = 16.0;
pub(crate) const GAP: f32 = 6.0;
/// Отступ имени от правого края строки дерева.
pub(crate) const NAME_RIGHT: f32 = 8.0;
/// Кнопки шапки и подвала панели: высота (`size-control-sm`) и отступ внутри.
pub(crate) const BUTTON: f32 = 24.0;
/// Полоска спрятанной панели файлов у левого края окна.
pub(in crate::draw::base) const RAIL: f32 = 30.0;
/// Волосяная черта на раме (`line-hair`): доля `text` из 255.
pub(crate) const HAIR: u32 = 0x17;

/// Высота строки дерева, списка и шапки панели (`size-row`).
pub fn row_height(scale: f32) -> usize {
    crate::draw::base::size(crate::draw::base::ROW, scale)
}

/// Отметки строк дерева.
#[derive(Clone, Copy)]
pub struct TreeMarks<'a> {
    /// Файл показанной вкладки: подложка `shown` без фокуса.
    pub shown: Option<&'a Path>,
    /// Показанное в дереве (`show_in_tree`): подложкой выбранной, пока выделено, и без фокуса.
    pub found: Option<&'a Path>,
    /// Клавиши у панели: выделенные строки - подложкой выбранной.
    pub focused: bool,
    /// Строка папки, в которую ляжет перетаскиваемое.
    pub drop: Option<usize>,
    /// Вырезанные до вставки: приглушённо, со всем содержимым.
    pub cut: &'a [PathBuf],
}

/// Поле имени в строке дерева: новое под каталогом или новое имя строки.
#[derive(Clone, Copy)]
pub struct TreeEdit<'a> {
    /// Строка поля среди показанных: у переименования - строка дерева, у нового - следующая
    /// за его каталогом (у корня - первая).
    pub at: usize,
    /// Новое: папка ли (`Some(true)`); `None` - переименование.
    pub new: Option<bool>,
    /// Уровень вложенности нового.
    pub depth: usize,
    pub input: Input<'a>,
    /// Ошибка под полем.
    pub error: Option<&'a str>,
}

/// Что в показанной строке дерева с полем имени.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RowContent {
    /// Строка дерева с этим номером.
    Node(usize),
    /// Строка нового.
    New,
    /// Ошибка под полем.
    Error,
}

impl TreeEdit<'_> {
    /// Сколько строк поле добавляет к дереву: строку нового и строку ошибки.
    pub(crate) fn extra(&self) -> usize {
        usize::from(self.new.is_some()) + usize::from(self.error.is_some())
    }

    /// Что в показанной строке `line`.
    pub(crate) fn slot(&self, line: usize) -> RowContent {
        match line {
            _ if line < self.at => RowContent::Node(line),
            _ if line == self.at && self.new.is_some() => RowContent::New,
            _ if line == self.at => RowContent::Node(line),
            _ if line == self.at + 1 && self.error.is_some() => RowContent::Error,
            _ => RowContent::Node(line - self.extra()),
        }
    }
}
