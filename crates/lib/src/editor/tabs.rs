//! Вкладки редактора: ряды вкладок и их прокрутка, пункты меню вкладки, виды копируемого пути,
//! создание файла.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
};

use pepe_ui::{
    draw::parts::{TabStrip, tab_rects},
    keys::KeyAction,
    text::{UiText, t},
};

use super::{caret_tracking::reveal, split_tree::Side};
use crate::{files::untitled::untitled_title, infra::util, platform::shell::copied_path};

/// Сколько рядов занимают вкладки с ширинами `tab_widths` в полосе `strip`.
pub fn tab_row_count(strip: TabStrip, tab_widths: &[f32]) -> usize {
    (tab_rects(strip, tab_widths).iter())
        .map(|&(row, ..)| row + 1)
        .max()
        .unwrap_or(1)
}

/// Верхний видимый ряд после прокрутки на `shift` рядов, когда всего рядов `rows`, а видно
/// `visible_rows`. Прокрутка не уходит за последний ряд и оставляет на экране ряд `shown_row`.
pub fn tab_top(
    top: usize,
    shift: isize,
    rows: usize,
    visible_rows: usize,
    shown_row: Option<usize>,
) -> usize {
    let mut top = top.saturating_add_signed(shift) as f64;
    if let Some(row) = shown_row.map(|row| row as f64) {
        top += reveal(row, row + 1.0, top, visible_rows as f64);
    }

    (top as usize).min(rows - visible_rows)
}

/// Какие вкладки закрывает пункт меню вкладки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabsToClose {
    This,
    Others,
    Right,
    All,
    /// Панель со всеми вкладками; единственная панель не закрывается.
    Pane,
    /// Все вкладки всех панелей.
    AllPanes,
}

impl TabsToClose {
    /// Закрывает ли пункт меню вкладки `index` вкладку `other` той же панели.
    pub fn closes(self, index: usize, other: usize) -> bool {
        match self {
            Self::This => other == index,
            Self::Others => other != index,
            Self::Right => other > index,
            Self::All | Self::Pane | Self::AllPanes => true,
        }
    }
}

/// Вид копируемого пути.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathForm {
    Full,
    /// От корня проекта; вне проекта - абсолютный.
    FromRoot,
    /// Имя файла или директории.
    Name,
}

impl PathForm {
    /// Какой вид пути копирует действие `action`.
    pub fn of_act(action: KeyAction) -> Option<Self> {
        match action {
            KeyAction::PathCopy => Some(Self::Full),
            KeyAction::PathCopyFromRoot => Some(Self::FromRoot),
            KeyAction::PathCopyName => Some(Self::Name),
            _ => None,
        }
    }

    pub fn label(self) -> (&'static str, KeyAction) {
        match self {
            Self::Full => (t(UiText::CopyPath), KeyAction::PathCopy),
            Self::FromRoot => (t(UiText::CopyPathFromRoot), KeyAction::PathCopyFromRoot),
            Self::Name => (t(UiText::CopyName), KeyAction::PathCopyName),
        }
    }

    /// Путь, готовый для вставки: путь не в UTF-8 записан так, как его понимает командная
    /// оболочка.
    pub fn format(self, path: &Path, root: &Path) -> String {
        match self {
            Self::Full => copied_path(path),
            Self::FromRoot => copied_path(util::relative(path, root)),
            Self::Name => match untitled_title(path) {
                Some(title) => title,
                None => copied_path(path.file_name().unwrap_or(path.as_os_str()).as_ref()),
            },
        }
    }
}

/// Строка меню вкладки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabAction {
    Close(TabsToClose),
    /// Перенести в новую панель с этой стороны.
    Split(Side),
    /// Перенести в соседнюю панель с этой стороны.
    Move(Side),
    /// Собрать вкладки всех панелей в активной.
    Merge,
    /// Показать историю файла.
    History,
    Path(PathForm),
}

impl TabAction {
    /// Все пункты меню вкладки по порядку.
    pub fn all() -> impl Iterator<Item = TabAction> {
        let closes = [
            TabsToClose::This,
            TabsToClose::Others,
            TabsToClose::Right,
            TabsToClose::All,
            TabsToClose::Pane,
            TabsToClose::AllPanes,
        ];
        let splits = [Side::Right, Side::Bottom].map(Self::Split);
        let moves = Side::ALL.map(Self::Move);
        let paths = [PathForm::Full, PathForm::FromRoot, PathForm::Name].map(Self::Path);

        (closes.map(Self::Close).into_iter())
            .chain(splits)
            .chain(moves)
            .chain([Self::Merge, Self::History])
            .chain(paths)
    }

    /// Подпись пункта и действие, чьё сочетание показывается рядом.
    pub fn label(self) -> (&'static str, KeyAction) {
        let same_name = |action: KeyAction| (action.name(), action);
        match self {
            Self::Close(TabsToClose::This) => (t(UiText::CloseItem), KeyAction::TabsClose),
            Self::Close(TabsToClose::Others) => {
                (t(UiText::CloseOthers), KeyAction::TabsCloseOthers)
            }
            Self::Close(TabsToClose::Right) => (t(UiText::CloseRight), KeyAction::TabsCloseRight),
            Self::Close(TabsToClose::All) => (t(UiText::CloseAll), KeyAction::TabsClosePane),
            Self::Close(TabsToClose::Pane) => same_name(KeyAction::PaneClose),
            Self::Close(TabsToClose::AllPanes) => same_name(KeyAction::TabsCloseAllPanes),
            Self::Split(side) => same_name(split_action(side)),
            Self::Move(side) => same_name(move_action(side)),
            Self::Merge => same_name(KeyAction::PaneMerge),
            Self::History => same_name(KeyAction::GitFileHistory),
            Self::Path(form) => form.label(),
        }
    }
}

/// Действие, которое переносит вкладку в новую панель со стороны `side`. Разрезают вправо и вниз.
fn split_action(side: Side) -> KeyAction {
    match side {
        Side::Left | Side::Right => KeyAction::TabsSplitRight,
        Side::Top | Side::Bottom => KeyAction::TabsSplitDown,
    }
}

/// Действие, которое переносит вкладку в соседнюю панель со стороны `side`.
fn move_action(side: Side) -> KeyAction {
    match side {
        Side::Left => KeyAction::TabsToLeftPane,
        Side::Right => KeyAction::TabsToRightPane,
        Side::Top => KeyAction::TabsToUpperPane,
        Side::Bottom => KeyAction::TabsToLowerPane,
    }
}

/// Создаёт файл с текстом `text`, если его нет; существующий не трогает.
pub fn create(path: &Path, text: &str) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => file.write_all(text.as_bytes()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_menu_closes_the_right_tabs() {
        let closed_tabs = |action: TabsToClose| -> Vec<usize> {
            (0..4).filter(|&other| action.closes(1, other)).collect()
        };
        assert_eq!(closed_tabs(TabsToClose::This), [1]);
        assert_eq!(closed_tabs(TabsToClose::Others), [0, 2, 3]);
        assert_eq!(closed_tabs(TabsToClose::Right), [2, 3]);
        for action in [TabsToClose::All, TabsToClose::Pane, TabsToClose::AllPanes] {
            assert_eq!(closed_tabs(action), [0, 1, 2, 3]);
        }
    }

    #[test]
    fn tab_rows_scroll_within_their_count_and_keep_the_shown_row_visible() {
        // Всего пять рядов, на экране помещаются три.
        assert_eq!(tab_top(0, 1, 5, 3, None), 1);
        assert_eq!(tab_top(1, 9, 5, 3, None), 2);
        assert_eq!(tab_top(1, -9, 5, 3, None), 0);
        assert_eq!(tab_top(0, 0, 5, 3, Some(4)), 2);
        assert_eq!(tab_top(2, 0, 5, 3, Some(0)), 0);
        assert_eq!(tab_top(1, 0, 5, 3, Some(2)), 1);
        // Рядов стало меньше, чем было прокручено.
        assert_eq!(tab_top(2, 0, 1, 1, None), 0);
    }
}
