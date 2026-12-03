//! Всплывающие списки в редакторе: меню по правой кнопке и выбор из нескольких мест.

use std::path::PathBuf;

use pepe_core::{Command, Cursor};
use winit::keyboard::{Key, NamedKey};

use super::{App, Follow, complete::Completing, pane, scale};
use crate::paint;

/// Действие меню по правой кнопке.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Blame,
    Cut,
    Copy,
    Paste,
}

impl Action {
    const ALL: [Action; 4] = [Action::Blame, Action::Cut, Action::Copy, Action::Paste];

    /// Подпись строки и сочетание клавиш того же действия.
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Action::Blame => ("Git Blame", "Ctrl+Alt+A"),
            Action::Cut => ("Вырезать", "Ctrl+X"),
            Action::Copy => ("Копировать", "Ctrl+C"),
            Action::Paste => ("Вставить", "Ctrl+V"),
        }
    }
}

/// Что за список и к чему ведут его строки (по номеру среди всех строк).
pub(super) enum Kind {
    /// Меню по правой кнопке.
    Actions(Vec<Action>),
    /// Места в файлах.
    Places(Vec<(PathBuf, Cursor)>),
    /// Недавние проекты; строка за ними - выбор папки.
    Projects(Vec<PathBuf>),
    /// Варианты дополнения.
    Completion(Completing),
}
/// Сколько строк всплывающего списка видно сразу: длинный список листается.
pub(super) const FEW: usize = crate::paint::POPUP_ROWS;

/// Номера символов `text`, совпавших с набранным `filter` (общий нечёткий поиск);
/// `None` - не подходит.
fn letters(text: &str, filter: &str) -> Option<Vec<usize>> {
    let found = crate::fuzzy::find(filter, text)?;

    Some(
        found
            .marks
            .into_iter()
            .flat_map(|(from, to)| from..to)
            .collect(),
    )
}

/// Всплывающий список у точки редактора.
pub(super) struct Menu {
    pub(super) at: (f64, f64),
    pub(super) picked: usize,
    /// Подпись строки и пояснение справа.
    pub(super) rows: Vec<(String, String)>,
    /// Что за список.
    pub(super) kind: Kind,
    /// Прокрутка длинного списка.
    pub(super) scroll: crate::scroll::List,
    /// Набранное для быстрого поиска по строкам, все строки до него, номер каждой строки
    /// `rows` среди них и совпавшие буквы каждой строки `rows`.
    pub(super) filter: String,
    pub(super) all: Vec<(String, String)>,
    pub(super) origin: Vec<usize>,
    pub(super) marks: Vec<Vec<usize>>,
    /// Ширина списка в знаках по строкам `rows`.
    pub(super) widest: usize,
}

impl Menu {
    /// Список вида `kind` со строками `rows` у точки `at`.
    pub(super) fn new(at: (f64, f64), rows: Vec<(String, String)>, kind: Kind) -> Self {
        Self {
            at,
            picked: 0,
            origin: (0..rows.len()).collect(),
            marks: vec![Vec::new(); rows.len()],
            widest: paint::widest(&rows),
            all: rows.clone(),
            rows,
            kind,
            scroll: crate::scroll::List::default(),
            filter: String::new(),
        }
    }

    /// Строки списка - места в файлах: у них значки типа файла.
    pub(super) fn files(&self) -> bool {
        matches!(self.kind, Kind::Places(_))
    }

    pub(super) fn completing(&self) -> bool {
        matches!(self.kind, Kind::Completion(_))
    }

    /// Набранное для быстрого поиска изменилось: остаются подходящие строки (общий нечёткий
    /// поиск), их порядок прежний; совпавшие буквы запоминаются.
    fn refilter(&mut self) {
        (self.rows, self.origin, self.marks) = (Vec::new(), Vec::new(), Vec::new());
        for (index, row) in self.all.iter().enumerate() {
            if let Some(marks) = letters(&row.0, &self.filter) {
                self.rows.push(row.clone());
                self.origin.push(index);
                self.marks.push(marks);
            }
        }
        self.widest = paint::widest(&self.rows);
        self.picked = 0;
        self.scroll.reset();
    }

    /// Номер строки `row` видимого списка среди всех строк.
    fn original(&self, row: usize) -> usize {
        self.origin.get(row).copied().unwrap_or(row)
    }

    /// Число строк и ширина списка: по ним считается его место.
    pub(super) fn size(&self) -> (usize, usize) {
        (self.rows.len(), self.widest)
    }
}

impl App {
    /// Правая кнопка в редакторе: меню у указателя. Без выделения курсор встаёт под указатель,
    /// чтобы действия меню относились к этому месту.
    pub(super) fn open_menu(&mut self) {
        // Под вопросом о файле меню с правкой текста не открывается.
        if self.question().is_some() {
            return;
        }
        let text = |editor: &&pepe_core::Editor| editor.buffer().is_supported();
        let Some(editor) = self.tabs.get(self.active).filter(text) else {
            return;
        };
        if let (None, Some(cursor)) = (editor.selection(), self.pointed(self.mouse.at.y)) {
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
        let actions: Vec<Action> = (Action::ALL.into_iter())
            .filter(|action| selected || ![Action::Cut, Action::Copy].contains(action))
            .collect();
        let rows = (actions.iter())
            .map(|action| {
                let (label, hint) = action.label();
                (label.to_owned(), hint.to_owned())
            })
            .collect();
        let at = (self.mouse.at.x, self.mouse.at.y);
        self.menu = Some(Menu::new(at, rows, Kind::Actions(actions)));
        self.redraw();
    }

    /// Щелчок по имени проекта над деревом: недавние проекты (открываются в этом окне) и выбор
    /// папки (она открывается в новом окне).
    pub(super) fn project_menu(&mut self) {
        let root = self.tree.root();
        let recent = self
            .session
            .recent
            .iter()
            .filter(|(path, _)| path != root)
            .take(FEW);
        let (mut rows, projects): (Vec<_>, Vec<_>) = recent
            .map(|(path, label)| ((label.clone(), "в этом окне".to_owned()), path.clone()))
            .unzip();
        rows.push(("Открыть папку…".into(), "в новом окне · Ctrl+O".into()));
        self.menu = Some(Menu::new((0.0, 0.0), rows, Kind::Projects(projects)));
        self.redraw();
    }

    /// Указатель над строкой открытого списка.
    pub(super) fn over_menu(&mut self) -> bool {
        let (Some(menu), Some(surface)) = (&self.menu, &self.surface) else {
            return false;
        };
        let window = surface.window();
        let (area, scale) = (pane(window, self.split), scale(window, self.split));
        let point = (self.mouse.at.x, self.mouse.at.y);
        let row = (self.painter).popup_row(
            point,
            (menu.at, menu.scroll.top()),
            scale,
            menu.size(),
            area,
            menu.files(),
        );

        row.is_some()
    }

    /// Указатель двинулся над открытым списком: строка под ним становится выбранной.
    pub(super) fn menu_hover(&mut self) {
        let (Some(menu), Some(surface)) = (&mut self.menu, &self.surface) else {
            return;
        };
        let window = surface.window();
        let (area, scale) = (pane(window, self.split), scale(window, self.split));
        let point = (self.mouse.at.x, self.mouse.at.y);
        let row = (self.painter).popup_row(
            point,
            (menu.at, menu.scroll.top()),
            scale,
            menu.size(),
            area,
            menu.files(),
        );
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
        let (x, y) = self.defs.menu_at.take().unwrap_or((x, y));
        self.menu = Some(Menu::new(
            (x.max(0.0), y.max(0.0)),
            rows,
            Kind::Places(places),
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
        let held = self.mouse.modifiers.control_key() || self.mouse.modifiers.alt_key();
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
        menu.scroll.show(menu.picked, FEW);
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
        let point = (self.mouse.at.x, self.mouse.at.y);
        let row = (self.painter).popup_row(
            point,
            (menu.at, menu.scroll.top()),
            scale,
            menu.size(),
            area,
            menu.files(),
        );
        self.redraw();
        if row.is_some() {
            self.choose_item(menu, row);
        }

        row.is_some()
    }

    /// Выполняет строку `row` списка, а без неё - выбранную клавишами.
    fn choose_item(&mut self, menu: Menu, row: Option<usize>) {
        let item = menu.original(row.unwrap_or(menu.picked));
        self.redraw();
        match menu.kind {
            Kind::Completion(_) => self.insert_completion(menu, row),
            Kind::Projects(projects) => match projects.get(item) {
                Some(root) => self.switch_project(root.clone()),
                None => self.choose(),
            },
            Kind::Places(mut places) if item < places.len() => {
                let (file, place) = places.swap_remove(item);
                self.go(file, Some(place));
            }
            Kind::Places(_) => {}
            Kind::Actions(actions) => match actions.get(item) {
                Some(Action::Blame) => self.toggle_blame(),
                Some(Action::Cut) => self.exchange('x'),
                Some(Action::Copy) => self.exchange('c'),
                Some(Action::Paste) => self.exchange('v'),
                None => {}
            },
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
        let mut menu = Menu::new((0.0, 0.0), rows, Kind::Places(Vec::new()));
        menu.filter = "bar".into();
        menu.refilter();
        assert_eq!(menu.rows.len(), 1);
        assert_eq!(menu.original(0), 1);
    }
}
