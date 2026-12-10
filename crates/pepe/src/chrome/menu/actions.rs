//! Меню по правой кнопке: пункты текста, вкладки, дерева и проектов, открытие меню и выбор
//! пункта.

use std::path::Path;

use crate::infra::util;
use crate::text::{Text, t};

/// Действие меню по правой кнопке.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    Blame,
    Cut,
    Copy,
    Paste,
    /// Докблоки файла исходным текстом.
    DocsRaw,
    /// Докблоки файла оформленными.
    DocsRendered,
    /// Слово под курсором или курсор на следующее вхождение выделенного.
    SelectNext,
    /// Курсоры на все вхождения выделенного.
    SelectEvery,
    /// Оставить один курсор.
    SingleCaret,
    /// Переносить строки вкладки.
    Wrap,
    /// Не переносить строки вкладки.
    NoWrap,
}

impl Action {
    pub(crate) const ALL: [Action; 11] = [
        Action::Blame,
        Action::Cut,
        Action::Copy,
        Action::Paste,
        Action::SelectNext,
        Action::SelectEvery,
        Action::SingleCaret,
        Action::DocsRaw,
        Action::DocsRendered,
        Action::Wrap,
        Action::NoWrap,
    ];

    /// Подпись строки и сочетание клавиш того же действия.
    pub(crate) fn label(self) -> (&'static str, &'static str) {
        match self {
            Action::Blame => ("Git Blame", "Ctrl+Alt+A"),
            Action::Cut => (t(Text::Cut), "Ctrl+X"),
            Action::Copy => (t(Text::Copy), "Ctrl+C"),
            Action::Paste => (t(Text::Paste), "Ctrl+V"),
            Action::DocsRaw => (t(Text::DocsAsText), ""),
            Action::DocsRendered => (t(Text::DocsRendered), ""),
            Action::SelectNext => (t(Text::SelectNextOccurrence), "Alt+J"),
            Action::SelectEvery => (t(Text::SelectEveryOccurrence), "Ctrl+Alt+Shift+J"),
            Action::SingleCaret => (t(Text::SingleCaret), "Esc"),
            Action::Wrap => (t(Text::WrapLines), "Alt+Z"),
            Action::NoWrap => (t(Text::NoWrapLines), "Alt+Z"),
        }
    }
}

/// Строка меню вкладки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TabAction {
    Close,
    Others,
    Right,
    All,
    /// Перенести в соседнюю панель редактора.
    Carry,
    /// Копировать путь файла вкладки.
    Path(PathForm),
}

impl TabAction {
    pub(crate) const ALL: [TabAction; 8] = [
        Self::Close,
        Self::Others,
        Self::Right,
        Self::All,
        Self::Carry,
        Self::Path(PathForm::Full),
        Self::Path(PathForm::FromRoot),
        Self::Path(PathForm::Name),
    ];

    /// Подпись и сочетание; `right` - вкладка в правой панели.
    pub(crate) fn label(self, right: bool) -> (&'static str, &'static str) {
        match self {
            Self::Close => (t(Text::CloseItem), "Ctrl+W"),
            Self::Others => (t(Text::CloseOthers), ""),
            Self::Right => (t(Text::CloseRight), ""),
            Self::All => (t(Text::CloseAll), "Ctrl+Shift+W"),
            Self::Carry if right => (t(Text::MoveToOtherPane), "Alt+Shift+←"),
            Self::Carry => (t(Text::MoveToOtherPane), "Alt+Shift+→"),
            Self::Path(form) => (form.label(), ""),
        }
    }

    /// Закрывает ли действие над вкладкой `index` вкладку `other`.
    pub(crate) fn closes(self, index: usize, other: usize) -> bool {
        match self {
            Self::Close => other == index,
            Self::Others => other != index,
            Self::Right => other > index,
            Self::All => true,
            Self::Carry | Self::Path(_) => false,
        }
    }
}

/// Строка меню дерева файлов.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TreeAction {
    /// Открыть файл в соседней панели редактора.
    Aside,
    Create,
    /// Новая папка.
    Folder,
    Rename,
    Cut,
    Copy,
    Paste,
    Delete,
    /// Копировать пути выделенных строк.
    Path(PathForm),
}

/// Пункты копирования пути, в порядке меню.
pub(crate) const PATH_FORMS: [PathForm; 3] = [PathForm::Full, PathForm::FromRoot, PathForm::Name];

/// Вид копируемого пути.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PathForm {
    /// Абсолютный путь.
    Full,
    /// От корня проекта; вне проекта - абсолютный.
    FromRoot,
    /// Имя файла или папки.
    Name,
}

impl PathForm {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Full => t(Text::CopyPath),
            Self::FromRoot => t(Text::CopyPathFromRoot),
            Self::Name => t(Text::CopyName),
        }
    }

    pub(crate) fn of(self, path: &Path, root: &Path) -> String {
        match self {
            Self::Full => path.display().to_string(),
            Self::FromRoot => util::relative(path, root).display().to_string(),
            Self::Name => util::name(path),
        }
    }
}

impl TreeAction {
    pub(crate) fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Aside => (t(Text::OpenInOtherPane), "Shift+Enter"),
            Self::Create => (t(Text::NewFile), "Insert"),
            Self::Folder => (t(Text::NewFolder), ""),
            Self::Rename => (t(Text::Rename), "Shift+F6"),
            Self::Cut => (t(Text::Cut), "Ctrl+X"),
            Self::Copy => (t(Text::Copy), "Ctrl+C"),
            Self::Paste => (t(Text::Paste), "Ctrl+V"),
            Self::Delete => (t(Text::Delete), "Delete"),
            Self::Path(form) => (form.label(), ""),
        }
    }
}

/// Пункт меню и подсказка: убрать проект из недавних.
pub(crate) const FORGET: &str = t(Text::ForgetRecent);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::chrome::menu::Kind;
    use crate::paint;

    #[test]
    fn tab_menu_closes_the_right_tabs() {
        let closed = |action: TabAction| -> Vec<usize> {
            (0..4).filter(|&other| action.closes(1, other)).collect()
        };
        assert_eq!(closed(TabAction::Close), [1]);
        assert_eq!(closed(TabAction::Others), [0, 2, 3]);
        assert_eq!(closed(TabAction::Right), [2, 3]);
        assert_eq!(closed(TabAction::All), [0, 1, 2, 3]);
    }

    /// Строка буфера обмена после пункта `action` меню, открытого `open`.
    fn copied<A: PartialEq>(
        app: &mut App,
        open: fn(&mut App),
        action: A,
        of: fn(&Kind) -> Vec<A>,
    ) -> String {
        let (clipboard, queue) = crate::infra::clipboard::Clipboard::headless();
        app.clipboard = Some(clipboard);
        open(app);
        let kind = &app.chrome.menu().unwrap().kind;
        let row = of(kind).iter().position(|offered| *offered == action);
        app.choose_menu(row, false);
        app.clipboard.take().map(|mut clipboard| clipboard.stop());
        match queue.try_recv() {
            Ok(crate::infra::clipboard::Request::Copy(text)) => text,
            _ => panic!("в буфер ничего не легло"),
        }
    }

    #[test]
    fn tab_and_tree_menus_copy_the_path_its_root_form_and_the_name() {
        use crate::infra::util::TempDir;
        use pepe_core::{Buffer, Editor, Entry};
        let (dir, outside) = (TempDir::new("copy-path"), TempDir::new("copy-outside"));
        std::fs::create_dir(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.rs"), "").unwrap();
        std::fs::write(dir.join("b.rs"), "").unwrap();
        std::fs::write(outside.join("c.rs"), "").unwrap();
        let (mut app, _events) = crate::app::tests::headless();
        app.files.open_project(dir.to_path_buf());
        let entry = |name: &str, dir| Entry {
            name: name.into(),
            dir,
        };
        app.dir_listed(
            dir.to_path_buf(),
            vec![entry("src", true), entry("b.rs", false)],
        );
        for path in [dir.join("src/a.rs"), outside.join("c.rs")] {
            app.tabs.push(Editor::new(Buffer::open(&path).unwrap()));
        }
        let tabs = |kind: &Kind| match kind {
            Kind::Tab(_) => TabAction::ALL.to_vec(),
            _ => Vec::new(),
        };
        let tab = |app: &mut App, index, form| {
            app.mouse.set_hot(paint::Target::Tab(index, false));
            copied(app, App::tab_menu, TabAction::Path(form), tabs)
        };
        let shown = |path: std::path::PathBuf| path.display().to_string();
        assert_eq!(
            tab(&mut app, 0, PathForm::Full),
            shown(dir.join("src/a.rs"))
        );
        assert_eq!(tab(&mut app, 0, PathForm::FromRoot), "src/a.rs");
        assert_eq!(tab(&mut app, 0, PathForm::Name), "a.rs");
        // Файл вне проекта: путь от корня - абсолютный.
        assert_eq!(
            tab(&mut app, 1, PathForm::FromRoot),
            shown(outside.join("c.rs"))
        );
        assert_eq!(tab(&mut app, 1, PathForm::Name), "c.rs");
        let rows = |kind: &Kind| match kind {
            Kind::Tree(actions) => actions.clone(),
            _ => Vec::new(),
        };
        let tree = |app: &mut App, row, form| {
            app.mouse.set_hot(paint::Target::Row(row));
            copied(app, App::tree_menu, TreeAction::Path(form), rows)
        };
        assert_eq!(tree(&mut app, 0, PathForm::Full), shown(dir.join("src")));
        assert_eq!(tree(&mut app, 0, PathForm::FromRoot), "src");
        assert_eq!(tree(&mut app, 0, PathForm::Name), "src");
        assert_eq!(tree(&mut app, 1, PathForm::Full), shown(dir.join("b.rs")));
        assert_eq!(tree(&mut app, 1, PathForm::FromRoot), "b.rs");
        // Строка среди выделенных - пути всех выделенных.
        app.files.mark_all();
        assert_eq!(tree(&mut app, 1, PathForm::FromRoot), "src\nb.rs");
        assert_eq!(app.notice.as_deref(), Some("скопировано: src, b.rs"));
    }
}
