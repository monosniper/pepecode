//! Данные и размеры панели файлов: строки дерева с полем имени, шапка и подвал. Здесь же худшее
//! замечание под путём и цвет имени по состоянию в git: этот цвет один на вкладки, дерево, поиск
//! файла и поиск по проекту.

use std::path::{Path, PathBuf};

use crate::{
    draw::{InputView, canvas::blend, parts::changes::status_color},
    git_status::{GitStatus, PathStatuses, SubmoduleState},
    text::UiText,
    theme::Theme,
};

/// Высоты по дизайн-системе при масштабе 1: строка дерева, списка и шапки (`size-row`), ряд вкладок
/// и подвал панели (`size-head`).
const ROW: f32 = 24.0;
pub(crate) const HEADER_HEIGHT: f32 = 36.0;

/// Худшее замечание под именем `path` среди файлов с замечаниями `flagged` (по порядку путей):
/// `true` - ошибка, `false` - только предупреждения. У каталога (`is_dir`) учитываются файлы
/// внутри.
pub fn worst_problem_under(
    flagged: &[(std::path::PathBuf, bool)],
    path: &std::path::Path,
    is_dir: bool,
) -> Option<bool> {
    // Пути упорядочены, поэтому файлы каталога идут подряд сразу за ним.
    let start = flagged.partition_point(|(file, _)| file.as_path() < path);
    let files_under = flagged[start..]
        .iter()
        .take_while(|(file, _)| file == path || is_dir && file.starts_with(path));

    files_under.fold(None, |has_error: Option<bool>, &(_, is_error)| {
        Some(has_error.unwrap_or(false) || is_error)
    })
}

/// Сторона значка в строке и промежуток после значка или стрелки.
pub(crate) const ICON: f32 = 16.0;
pub(crate) const GAP: f32 = 6.0;
/// Отступ имени от правого края строки дерева.
pub(crate) const NAME_RIGHT: f32 = 8.0;
/// Место буквы состояния у правого края и наименьшая ширина имени: если с меткой ему остаётся
/// меньше, метки нет.
pub(crate) const LETTER: f32 = 12.0;
pub(crate) const MIN_NAME: f32 = 40.0;
/// Кнопки шапки и подвала панели: высота (`size-control-sm`) и отступ внутри.
pub(crate) const BUTTON: f32 = 24.0;
/// Ширина свёрнутой панели файлов у левого края окна.
pub(in crate::draw) const COLLAPSED_PANEL_WIDTH: f32 = 30.0;

/// Высота строки дерева, списка и шапки панели (`size-row`).
pub fn row_height(scale: f32) -> usize {
    crate::draw::geom::scaled(ROW, scale)
}

/// Чем строка дерева отличается от обычной директории или файла.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeMark {
    Submodule(SubmoduleState),
    /// Вместо содержимого файла на диске лежит указатель Git LFS.
    LfsPointer,
}

/// Какие строки дерева выделены особо.
#[derive(Clone, Copy)]
pub struct TreeMarks<'a> {
    /// Файл показанной вкладки: его строка - на подложке `shown`, когда фокус не у дерева.
    pub shown_path: Option<&'a Path>,
    /// Файл, который показали в дереве по команде: пока он выделен, его строка - на подложке
    /// выбранной, даже без фокуса.
    pub revealed_path: Option<&'a Path>,
    /// У панели фокус: выделенные строки - на подложке выбранной.
    pub focused: bool,
    /// Строка директории, в которую попадёт перетаскиваемое.
    pub drop: Option<usize>,
    /// Вырезанные файлы и директории: до вставки приглушены вместе со всем содержимым.
    pub cut_paths: &'a [PathBuf],
    /// Метка строки с этим путём.
    pub node_mark: &'a dyn Fn(&Path) -> Option<NodeMark>,
}

/// Поле имени в строке дерева: имя нового файла или директории либо новое имя существующего.
#[derive(Clone, Copy)]
pub struct TreeEdit<'a> {
    /// Строка поля среди показанных. При переименовании это строка дерева, а у нового - следующая
    /// за его каталогом (в корне - первая).
    pub at: usize,
    /// Создаётся директория; иначе это переименование.
    pub creates_folder: bool,
    /// Уровень вложенности новой директории.
    pub depth: usize,
    pub input: InputView<'a>,
    /// Ошибка под полем.
    pub error: Option<&'a str>,
}

/// Что стоит в показанной строке дерева с полем имени.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RowContent {
    /// Строка дерева с этим номером.
    Node(usize),
    /// Поле имени новой директории.
    New,
    /// Ошибка под полем.
    Error,
}

impl TreeEdit<'_> {
    /// Сколько строк поле добавляет к дереву: строку нового и строку ошибки.
    pub(crate) fn extra(&self) -> usize {
        usize::from(self.creates_folder) + usize::from(self.error.is_some())
    }

    /// Что стоит в показанной строке `line`.
    pub(crate) fn row_content(&self, line: usize) -> RowContent {
        match line {
            _ if line < self.at => RowContent::Node(line),
            _ if line == self.at && self.creates_folder => RowContent::New,
            _ if line == self.at => RowContent::Node(line),
            _ if line == self.at + 1 && self.error.is_some() => RowContent::Error,
            _ => RowContent::Node(line - self.extra()),
        }
    }
}

/// Поля внутри сегмента переключателя шапки, слева и справа.
pub(crate) const SEGMENT_PAD: f32 = 8.0;
/// Надпись кнопки настроек в подвале панели.
pub(crate) const SETTINGS: UiText = UiText::Settings;

/// Высота подвала панели (`size-head`).
pub fn footer_height(scale: f32) -> usize {
    crate::draw::geom::scaled(HEADER_HEIGHT, scale)
}

/// Шапка панели файлов: переключатель содержимого панели (надписи и счётчики, включён
/// `active_segment`) и, при `add`, кнопка нового файла справа.
#[derive(Clone, Copy)]
pub struct FilesHeader<'a> {
    pub segments: &'a [(String, Option<usize>)],
    pub active_segment: usize,
    pub add: bool,
}

/// На что можно нажать в шапке панели.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesHeaderSpot {
    Segment(usize),
    Add,
    /// Свернуть панель файлов к краю окна.
    Hide,
}

/// По чему красятся имена файлов.
#[derive(Clone, Copy, Debug)]
pub struct NameColors<'a> {
    /// Корень проекта.
    pub root: &'a Path,
    pub statuses: &'a dyn PathStatuses,
    /// Красить ли директории, внутри которых есть изменения.
    pub colors_folders: bool,
}

/// Цвет имени чужого проекту файла вместо обычного цвета `base_color`.
pub(crate) fn foreign_color(theme: &Theme, base_color: u32) -> u32 {
    blend(base_color, theme.foreign, 170)
}

/// Цвет имени `path` (директории, если `is_dir`) вместо обычного цвета `base_color`. Файл с
/// состоянием git, кроме игнорируемого, получает цвет этого состояния, директория с изменениями
/// внутри, даже чужая проекту, - цвет изменённого. Цвет чужого файла смещён к `foreign`, игнорируемый
/// приглушён.
pub fn name_color(
    theme: &Theme,
    NameColors {
        root,
        statuses,
        colors_folders,
    }: NameColors,
    (path, is_dir): (&Path, bool),
    base_color: u32,
) -> u32 {
    match statuses.of(path) {
        Some(status) if status != GitStatus::Ignored => status_color(theme, status),
        None | Some(GitStatus::Ignored)
            if is_dir && colors_folders && statuses.changed_inside(path) =>
        {
            theme.modified
        }
        _ if crate::project_files::is_outside_project(path, root) => {
            foreign_color(theme, base_color)
        }
        Some(_) => theme.dim,
        None => base_color,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git_status::ChangedFile;

    /// Чужой проекту файл, изменённый в git, виден и под свёрнутой директорией.
    #[test]
    fn foreign_folder_with_changes_is_coloured_as_any_other() {
        let (theme, root) = (Theme::DARK, Path::new("/p"));
        let changed_file = Path::new("/p/vendor/a/x.php");
        let statuses = ChangedFile(changed_file, GitStatus::Modified);
        let color = |path: &str, colors_folders| {
            let names = NameColors {
                root,
                statuses: &statuses,
                colors_folders,
            };

            name_color(&theme, names, (Path::new(path), true), theme.text)
        };
        assert_eq!(color("/p/vendor", true), theme.modified);
        let foreign = foreign_color(&theme, theme.text);
        assert_eq!(color("/p/vendor", false), foreign, "папки не красятся");
        assert_eq!(color("/p/vendor/b", true), foreign);
    }

    /// Отслеживаемый файл под игнорируемой директорией удалён из индекса: git называет и её, и его.
    #[test]
    fn ignored_folder_with_changes_is_coloured_as_changed() {
        #[derive(Debug)]
        struct IgnoredFolder;

        impl PathStatuses for IgnoredFolder {
            fn of(&self, path: &Path) -> Option<GitStatus> {
                (path == Path::new("/p/out")).then_some(GitStatus::Ignored)
            }

            fn changed_inside(&self, directory: &Path) -> bool {
                directory == Path::new("/p/out")
            }
        }

        let theme = Theme::DARK;
        let color = |is_dir, colors_folders| {
            let names = NameColors {
                root: Path::new("/p"),
                statuses: &IgnoredFolder,
                colors_folders,
            };

            name_color(&theme, names, (Path::new("/p/out"), is_dir), theme.text)
        };
        assert_eq!(color(true, true), theme.modified);
        assert_eq!(color(true, false), theme.dim, "папки не красятся");
        assert_eq!(color(false, true), theme.dim, "сам файл игнорируется");
    }

    /// Соседний каталог с тем же началом имени в замечания каталога не входит.
    #[test]
    fn problems_of_a_directory_are_those_of_its_files() {
        let flagged = [
            ("src/a.rs", false),
            ("src/deep/b.rs", true),
            ("src2/c.rs", true),
            ("src3/d.rs", false),
        ]
        .map(|(path, is_error)| (PathBuf::from(path), is_error));
        let worst =
            |path: &str, is_dir: bool| worst_problem_under(&flagged, Path::new(path), is_dir);
        assert_eq!(worst("src", true), Some(true));
        assert_eq!(worst("src3", true), Some(false));
        assert_eq!(worst("src/a.rs", false), Some(false));
        assert_eq!(worst("src", false), None);
        assert_eq!(worst("sr", true), None);
    }

    #[test]
    fn field_and_its_error_move_the_rows_below() {
        let rows = |creates_folder: bool, error: Option<&str>| {
            let input = InputView {
                text: "",
                caret: None,
                selection: None,
                preedit: None,
            };
            let edit = TreeEdit {
                at: 1,
                creates_folder,
                depth: 0,
                input,
                error,
            };

            [0, 1, 2, 3].map(|line| match edit.row_content(line) {
                RowContent::Node(index) => index.to_string(),
                RowContent::New => "поле".into(),
                RowContent::Error => "ошибка".into(),
            })
        };
        assert_eq!(rows(false, None), ["0", "1", "2", "3"], "переименование");
        assert_eq!(rows(true, None), ["0", "поле", "1", "2"]);
        assert_eq!(rows(false, Some("занято")), ["0", "1", "ошибка", "2"]);
        assert_eq!(rows(true, Some("занято")), ["0", "поле", "ошибка", "1"]);
    }
}
