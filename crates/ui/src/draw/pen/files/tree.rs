//! Размеры и данные панели файлов: строки дерева с полем имени, шапка (переключатель и кнопки)
//! и подвал, худшее замечание под путём. Цвет имени файла или папки по пути - один на вкладки,
//! дерево, поиск файла и поиск по проекту: состояние в git, папка с изменениями внутри, чужой
//! проекту файл.

use std::path::{Path, PathBuf};

use crate::{
    draw::{Input, canvas::blend},
    git_status::{GitStatus, GitStatuses},
    text::{Text, t},
    theme::Theme,
};

/// Высоты по токенам ДС при масштабе 1: строка дерева, списка и шапки (`size-row`), ряд вкладок
/// и подвал панели (`size-head`).
const ROW: f32 = 24.0;
pub(crate) const HEAD: f32 = 36.0;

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

/// Место значка в строке и промежуток после значка или стрелки.
pub(crate) const ICON: f32 = 16.0;
pub(crate) const GAP: f32 = 6.0;
/// Отступ имени от правого края строки дерева.
pub(crate) const NAME_RIGHT: f32 = 8.0;
/// Кнопки шапки и подвала панели: высота (`size-control-sm`) и отступ внутри.
pub(crate) const BUTTON: f32 = 24.0;
/// Полоска спрятанной панели файлов у левого края окна.
pub(in crate::draw) const RAIL: f32 = 30.0;
/// Волосяная черта на раме (`line-hair`): доля `text` из 255.
pub(crate) const HAIR: u32 = 0x17;

/// Высота строки дерева, списка и шапки панели (`size-row`).
pub fn row_height(scale: f32) -> usize {
    crate::draw::geom::size(ROW, scale)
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

/// Поле сегмента переключателя шапки.
pub(crate) const SEGMENT_PAD: f32 = 8.0;
/// Надпись кнопки настроек в подвале панели.
pub(crate) const SETTINGS: &str = t(Text::Settings);

/// Высота подвала панели (`size-head`).
pub fn footer_height(scale: f32) -> usize {
    crate::draw::geom::size(HEAD, scale)
}

/// Шапка панели файлов: переключатель того, что в панели (надписи и счётчики, включённый
/// `on`), и кнопка нового файла справа.
#[derive(Clone, Copy)]
pub struct Head<'a> {
    pub segments: &'a [(String, Option<usize>)],
    pub on: usize,
    pub add: bool,
}

/// Нажимаемое место шапки панели.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadSpot {
    Segment(usize),
    Add,
    /// Спрятать панель файлов в полоску у края окна.
    Hide,
}

/// Корень проекта, состояния его файлов и красить ли папки с изменениями внутри.
pub type Names<'a> = (&'a Path, &'a GitStatuses, bool);

/// Цвет имени `path` (папки, если `dir`) поверх цвета `base` места; `root` - корень проекта,
/// `folders` - красить ли папки с изменениями внутри. Состояние git, кроме игнорируемого, -
/// своим цветом темы; чужой проекту файл - смещён к тёплому цвету чужих; игнорируемый -
/// приглушён; папка с изменениями внутри - цветом изменённого.
pub fn name_color(
    theme: &Theme,
    (root, statuses, folders): Names,
    (path, dir): (&Path, bool),
    base: u32,
) -> u32 {
    match statuses.of(path) {
        Some(GitStatus::Modified | GitStatus::Renamed) => theme.modified,
        Some(GitStatus::Added) => theme.added,
        Some(GitStatus::Untracked) => theme.untracked,
        Some(GitStatus::Deleted) => theme.deleted,
        Some(GitStatus::Conflict) => theme.conflict,
        _ if pepe_core::is_outside_project(path, root) => blend(base, theme.foreign, 170),
        Some(GitStatus::Ignored) => theme.dim,
        None if dir && folders && statuses.changed_inside(path) => theme.modified,
        None => base,
    }
}
