//! Всплывающие списки в редакторе: меню по правой кнопке и выбор из нескольких мест.

use std::path::PathBuf;

use pepe_core::{Command, Cursor};
use winit::keyboard::{Key, NamedKey};

use super::{App, Follow, complete::Completing, pane, scale};
use crate::paint;

/// Строки меню по правой кнопке: подпись и сочетание клавиш того же действия.
const BLAME: &str = "Git Blame";
const CUT: &str = "Вырезать";
const COPY: &str = "Копировать";
const PASTE: &str = "Вставить";
const ITEMS: [(&str, &str); 4] = [
    (BLAME, "Ctrl+Alt+A"),
    (CUT, "Ctrl+X"),
    (COPY, "Ctrl+C"),
    (PASTE, "Ctrl+V"),
];
/// Сколько строк всплывающего списка видно сразу: длинный список листается.
pub(super) const FEW: usize = 15;

/// Номера символов `text`, совпавших с буквами `filter`, идущими по порядку, без учёта
/// регистра; `None` - не все буквы нашлись.
fn letters(text: &str, filter: &str) -> Option<Vec<usize>> {
    let lower = |sign: char| sign.to_lowercase().next().unwrap_or(sign);
    let mut wanted = filter.chars().map(lower).peekable();
    let mut marks = Vec::new();
    for (index, sign) in text.chars().enumerate() {
        if wanted.peek() == Some(&lower(sign)) {
            marks.push(index);
            wanted.next();
        }
    }

    wanted.peek().is_none().then_some(marks)
}

/// Всплывающий список у точки редактора.
pub(super) struct Menu {
    pub(super) at: (f64, f64),
    pub(super) picked: usize,
    /// Подпись строки и пояснение справа.
    pub(super) rows: Vec<(String, String)>,
    /// Места, к которым ведут строки; у меню по правой кнопке их нет.
    pub(super) places: Vec<(PathBuf, Cursor)>,
    /// Проекты, которые открывают строки; за ними идёт строка выбора папки.
    pub(super) projects: Vec<PathBuf>,
    /// Это список проектов.
    pub(super) chooser: bool,
    /// Это список дополнения.
    pub(super) completing: Option<Completing>,
    /// Первая видимая строка длинного списка.
    pub(super) top: usize,
    /// Набранное для быстрого поиска по строкам, все строки до него, номер каждой строки
    /// `rows` среди них и совпавшие буквы каждой строки `rows`.
    pub(super) filter: String,
    pub(super) all: Vec<(String, String)>,
    pub(super) origin: Vec<usize>,
    pub(super) marks: Vec<Vec<usize>>,
}

impl Menu {
    /// Список строк `rows` у точки `at`: места, проекты или пункты меню.
    fn list(
        at: (f64, f64),
        rows: Vec<(String, String)>,
        places: Vec<(PathBuf, Cursor)>,
        projects: Vec<PathBuf>,
        chooser: bool,
    ) -> Self {
        Self {
            at,
            picked: 0,
            origin: (0..rows.len()).collect(),
            marks: vec![Vec::new(); rows.len()],
            all: rows.clone(),
            rows,
            places,
            projects,
            chooser,
            completing: None,
            top: 0,
            filter: String::new(),
        }
    }

    /// Набранное для быстрого поиска изменилось: остаются строки, в подписи которых буквы
    /// набранного идут по порядку (без учёта регистра); совпавшие буквы запоминаются.
    fn refilter(&mut self) {
        (self.rows, self.origin, self.marks) = (Vec::new(), Vec::new(), Vec::new());
        for (index, row) in self.all.iter().enumerate() {
            if let Some(marks) = letters(&row.0, &self.filter) {
                self.rows.push(row.clone());
                self.origin.push(index);
                self.marks.push(marks);
            }
        }
        (self.picked, self.top) = (0, 0);
    }

    /// Номер строки `row` видимого списка среди всех строк.
    fn original(&self, row: usize) -> usize {
        self.origin.get(row).copied().unwrap_or(row)
    }

    /// Совпавшие буквы видимых строк.
    pub(super) fn shown_marks(&self) -> &[Vec<usize>] {
        let end = (self.top + FEW).min(self.marks.len());

        self.marks.get(self.top..end).unwrap_or_default()
    }

    /// Видимые строки списка: подпись и пояснение.
    pub(super) fn shown(&self) -> Vec<(&str, &str)> {
        (self.rows.iter().skip(self.top).take(FEW))
            .map(|(label, hint)| (label.as_str(), hint.as_str()))
            .collect()
    }

    /// Листает длинный список на `rows` строк, не дальше его краёв.
    pub(super) fn roll(&mut self, rows: isize) {
        let last = self.rows.len().saturating_sub(FEW);
        self.top = (self.top as isize + rows).clamp(0, last as isize) as usize;
    }
}

impl App {
    /// Правая кнопка в редакторе: меню у указателя. Без выделения курсор встаёт под указатель,
    /// чтобы действия меню относились к этому месту.
    pub(super) fn open_menu(&mut self) {
        let text = |editor: &&pepe_core::Editor| editor.buffer().is_supported();
        let Some(editor) = self.tabs.get(self.active).filter(text) else {
            return;
        };
        if let (None, Some(cursor)) = (editor.selection(), self.pointed(self.pointer.y)) {
            self.act(
                Command::Place {
                    cursor,
                    select: false,
                },
                Follow::Stay,
            );
        }
        self.focus(false);
        // Без выделения вырезать и копировать нечего: этих строк в меню нет.
        let selected = self
            .tabs
            .get(self.active)
            .is_some_and(|editor| editor.selection().is_some());
        let rows = ITEMS
            .iter()
            .filter(|(label, _)| selected || ![CUT, COPY].contains(label));
        let rows: Vec<_> = rows
            .map(|(label, hint)| ((*label).to_owned(), (*hint).to_owned()))
            .collect();
        self.menu = Some(Menu::list(
            (self.pointer.x, self.pointer.y),
            rows,
            Vec::new(),
            Vec::new(),
            false,
        ));
        self.redraw();
    }

    /// Щелчок по имени проекта над деревом: недавние проекты (открываются в этом окне) и выбор
    /// папки (она открывается в новом окне).
    pub(super) fn project_menu(&mut self) {
        let root = self.tree.root();
        let recent = self
            .recent
            .iter()
            .filter(|(path, _)| path != root)
            .take(FEW);
        let (mut rows, projects): (Vec<_>, Vec<_>) = recent
            .map(|(path, label)| ((label.clone(), "в этом окне".to_owned()), path.clone()))
            .unzip();
        rows.push(("Открыть папку…".into(), "в новом окне · Ctrl+O".into()));
        self.menu = Some(Menu::list((0.0, 0.0), rows, Vec::new(), projects, true));
        self.redraw();
    }

    /// Указатель двинулся над открытым списком: строка под ним становится выбранной.
    pub(super) fn menu_hover(&mut self) {
        let (Some(menu), Some(surface)) = (&mut self.menu, &self.surface) else {
            return;
        };
        let window = surface.window();
        let (area, scale) = (pane(window, self.split), scale(window, self.split));
        let rows = menu.shown();
        let point = (self.pointer.x, self.pointer.y);
        let row = (self.painter)
            .popup_row(point, menu.at, scale, &rows, area, !menu.places.is_empty())
            .map(|row| menu.top + row);
        if let Some(row) = row
            && std::mem::replace(&mut menu.picked, row) != row
        {
            self.redraw();
        }
    }

    /// Несколько мест определения: список под курсором, выбранное открывается.
    pub(super) fn choose_place(&mut self, places: Vec<(String, PathBuf, Cursor)>) {
        let Some(cursor) = self.tabs.get(self.active).map(pepe_core::Editor::cursor) else {
            return;
        };
        let Some((x, y)) = self.spot(cursor) else {
            return;
        };
        let (rows, places) = places
            .into_iter()
            .map(|(label, file, place)| ((label, String::new()), (file, place)))
            .unzip();
        // Список, открытый щелчком по знаку в колонке номеров, встаёт у знака.
        let (x, y) = self.menu_at.take().unwrap_or((x, y));
        self.menu = Some(Menu::list(
            (x.max(0.0), y.max(0.0)),
            rows,
            places,
            Vec::new(),
            false,
        ));
        self.redraw();
    }

    /// Точка редактора под местом `cursor` показанного файла: там встаёт всплывающий список.
    pub(super) fn spot(&mut self, cursor: Cursor) -> Option<(f64, f64)> {
        let (surface, editor) = (self.surface.as_ref()?, self.tabs.get(self.active)?);
        // Ширина колонки номеров строк считается так же, как при отрисовке.
        let scale = scale(surface.window(), self.split);
        let digits = editor.buffer().line_count().ilog10() as f64 + 1.0;
        // Колонка номеров строк: пробел, цифры и место знаков.
        let column = digits + 6.0 + cursor.column as f64 - editor.left();
        let x = column * f64::from(self.painter.cell_width(scale));
        let y = (editor.row_of(cursor.line) as f64 - editor.top() + 1.0)
            * paint::line_height(scale) as f64;

        Some((x, y))
    }

    /// Клавиша при открытом списке: стрелки выбирают строку, Enter выполняет, остальные закрывают.
    pub(super) fn menu_key(&mut self, key: &Key, text: Option<&str>) {
        let Some(mut menu) = self.menu.take() else {
            return;
        };
        let held = self.modifiers.control_key() || self.modifiers.alt_key();
        // Набранное, пока список открыт, - быстрый поиск по его строкам.
        match (key, text) {
            (Key::Named(NamedKey::Backspace), _) if !menu.filter.is_empty() => {
                menu.filter.pop();
                menu.refilter();
                self.menu = Some(menu);
                return self.redraw();
            }
            (Key::Named(NamedKey::Escape), _) => return self.redraw(),
            (_, Some(text)) if !held && !text.chars().any(char::is_control) => {
                menu.filter.push_str(text);
                menu.refilter();
                self.menu = Some(menu);
                return self.redraw();
            }
            _ => {}
        }
        let count = menu.rows.len();
        if count == 0 && !matches!(key, Key::Named(NamedKey::Enter)) {
            self.menu = Some(menu);
            return self.redraw();
        }
        match key {
            Key::Named(NamedKey::ArrowDown) => menu.picked = (menu.picked + 1) % count,
            Key::Named(NamedKey::ArrowUp) => menu.picked = (menu.picked + count - 1) % count,
            Key::Named(NamedKey::PageDown) => menu.picked = (menu.picked + FEW).min(count - 1),
            Key::Named(NamedKey::PageUp) => menu.picked = menu.picked.saturating_sub(FEW),
            Key::Named(NamedKey::Enter) if count > 0 => return self.choose_item(menu, None),
            Key::Named(NamedKey::Enter) => {
                self.menu = Some(menu);
                return self.redraw();
            }
            _ => return self.redraw(),
        }
        // Выбранная строка остаётся видимой.
        menu.top = menu
            .top
            .clamp(menu.picked.saturating_sub(FEW - 1), menu.picked);
        self.menu = Some(menu);
        self.redraw();
    }

    /// Нажатие левой кнопки при открытом списке: строка под указателем выполняется, список
    /// закрывается. `false` - нажатие мимо списка: оно достаётся тому, что под указателем.
    pub(super) fn menu_click(&mut self) -> bool {
        let (Some(menu), Some(surface)) = (self.menu.take(), &self.surface) else {
            return false;
        };
        let window = surface.window();
        let (area, scale) = (pane(window, self.split), scale(window, self.split));
        let rows = menu.shown();
        let point = (self.pointer.x, self.pointer.y);
        let row = (self.painter)
            .popup_row(point, menu.at, scale, &rows, area, !menu.places.is_empty())
            .map(|row| menu.top + row);
        self.redraw();
        if row.is_some() {
            self.choose_item(menu, row);
        }

        row.is_some()
    }

    /// Выполняет строку `row` списка, а без неё - выбранную клавишами.
    fn choose_item(&mut self, mut menu: Menu, row: Option<usize>) {
        if menu.completing.is_some() {
            return self.insert_completion(menu, row);
        }
        let item = menu.original(row.unwrap_or(menu.picked));
        self.redraw();
        if menu.chooser {
            return match menu.projects.get(item) {
                Some(root) => self.switch_project(root.clone()),
                None => self.choose(),
            };
        }
        if item < menu.places.len() {
            let (file, place) = menu.places.swap_remove(item);

            return self.go(file, Some(place));
        }
        match menu.all.get(item).map(|(label, _)| label.as_str()) {
            Some(BLAME) => self.toggle_blame(),
            Some(CUT) => self.exchange('x'),
            Some(COPY) => self.exchange('c'),
            Some(PASTE) => self.exchange('v'),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_letters_filter_rows_and_mark_matches() {
        assert_eq!(letters("Broadcasting.php:12", "bcp"), Some(vec![0, 5, 13]));
        assert_eq!(letters("abc", "ABC"), Some(vec![0, 1, 2]));
        assert_eq!(letters("abc", "abd"), None);
        let rows = vec![
            ("a/Foo.php:1".to_owned(), String::new()),
            ("b/Bar.php:2".to_owned(), String::new()),
        ];
        let mut menu = Menu::list((0.0, 0.0), rows, Vec::new(), Vec::new(), false);
        menu.filter = "bar".into();
        menu.refilter();
        assert_eq!(menu.rows.len(), 1);
        assert_eq!(menu.original(0), 1);
    }
}
