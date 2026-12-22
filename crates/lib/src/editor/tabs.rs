//! Вкладки редактора: ряды и их прокрутка, пункты меню вкладки, виды копируемого пути.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
};

use pepe_ui::{
    keys::KeyAction,
    text::{UiText, t},
};

use super::caret_tracking::reveal;
use crate::infra::util;

/// Число рядов вкладок шириной `sizes` в полосе шириной `width` и ряд вкладки `shown` из них.
pub fn tab_row(scale: f32, sizes: &[f32], width: usize, shown: usize) -> (usize, Option<usize>) {
    let placed = pepe_ui::draw::parts::tab_rects(scale, sizes, width);
    let rows = (placed.iter()).map(|&(row, ..)| row + 1).max().unwrap_or(1);

    (rows, placed.get(shown).map(|&(row, ..)| row))
}

/// Верхний видимый ряд вкладок после прокрутки на `shift` рядов, если рядов `rows`, а на экране
/// их `page`: не дальше последнего ряда и так, чтобы ряд `show` был виден.
pub fn tab_top(top: usize, shift: isize, rows: usize, page: usize, show: Option<usize>) -> usize {
    let mut top = top.saturating_add_signed(shift) as f64;
    if let Some(row) = show.map(|row| row as f64) {
        top += reveal(row, row + 1.0, top, page as f64);
    }

    (top as usize).min(rows - page)
}

/// Какие вкладки панели закрывает пункт меню вкладки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabsToClose {
    This,
    Others,
    Right,
    All,
}

impl TabsToClose {
    /// Закрывает ли пункт меню вкладки `index` вкладку `other`.
    pub fn closes(self, index: usize, other: usize) -> bool {
        match self {
            Self::This => other == index,
            Self::Others => other != index,
            Self::Right => other > index,
            Self::All => true,
        }
    }
}

/// Вид копируемого пути.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathForm {
    /// Абсолютный путь.
    Full,
    /// От корня проекта; вне проекта - абсолютный.
    FromRoot,
    /// Имя файла или папки.
    Name,
}

impl PathForm {
    /// Вид пути пункта копирования пути `act`.
    pub fn of_act(act: KeyAction) -> Option<Self> {
        match act {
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

    pub fn format(self, path: &Path, root: &Path) -> String {
        match self {
            Self::Full => path.display().to_string(),
            Self::FromRoot => util::relative(path, root).display().to_string(),
            Self::Name => util::name(path),
        }
    }
}

/// Строка меню вкладки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabAction {
    Close,
    Others,
    Right,
    All,
    /// Перенести в соседнюю панель редактора.
    MoveToOtherPane,
    /// Копировать путь файла вкладки.
    Path(PathForm),
}

impl TabAction {
    pub const ALL: [TabAction; 8] = [
        Self::Close,
        Self::Others,
        Self::Right,
        Self::All,
        Self::MoveToOtherPane,
        Self::Path(PathForm::Full),
        Self::Path(PathForm::FromRoot),
        Self::Path(PathForm::Name),
    ];

    /// Подпись и действие раскладки; `right` - вкладка в правой панели.
    pub fn label(self, right: bool) -> (&'static str, KeyAction) {
        match self {
            Self::Close => (t(UiText::CloseItem), KeyAction::TabsClose),
            Self::Others => (t(UiText::CloseOthers), KeyAction::TabsCloseOthers),
            Self::Right => (t(UiText::CloseRight), KeyAction::TabsCloseRight),
            Self::All => (t(UiText::CloseAll), KeyAction::TabsClosePane),
            Self::MoveToOtherPane if right => {
                (t(UiText::MoveToOtherPane), KeyAction::TabsToLeftPane)
            }
            Self::MoveToOtherPane => (t(UiText::MoveToOtherPane), KeyAction::TabsToRightPane),
            Self::Path(form) => form.label(),
        }
    }

    /// Какие вкладки закрывает действие; не закрывает - `None`.
    pub fn close(self) -> Option<TabsToClose> {
        match self {
            Self::Close => Some(TabsToClose::This),
            Self::Others => Some(TabsToClose::Others),
            Self::Right => Some(TabsToClose::Right),
            Self::All => Some(TabsToClose::All),
            Self::MoveToOtherPane | Self::Path(_) => None,
        }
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
        let closed = |action: TabAction| -> Vec<usize> {
            let close = action.close();
            (0..4)
                .filter(|&other| close.is_some_and(|close| close.closes(1, other)))
                .collect()
        };
        assert_eq!(closed(TabAction::Close), [1]);
        assert_eq!(closed(TabAction::Others), [0, 2, 3]);
        assert_eq!(closed(TabAction::Right), [2, 3]);
        assert_eq!(closed(TabAction::All), [0, 1, 2, 3]);
        assert!(closed(TabAction::MoveToOtherPane).is_empty());
    }

    #[test]
    fn tab_rows_scroll_within_their_count_and_keep_the_shown_row_visible() {
        // Пять рядов, на экране три.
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
