//! Меню по правой кнопке: пункты текста, вкладки, дерева и проектов, открытие меню и выбор
//! пункта.

use std::path::{Path, PathBuf};

use pepe_ui::keys::Act;

use super::{FEW, Item};
use crate::editor::panes::msg::CloseAction;
use crate::infra::util;
use crate::paint;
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

    /// Подпись строки и действие раскладки, сочетание которого подписано справа.
    pub(crate) fn label(self) -> (&'static str, Act) {
        match self {
            Action::Blame => ("Git Blame", Act::GitBlame),
            Action::Cut => (t(Text::Cut), Act::EditCut),
            Action::Copy => (t(Text::Copy), Act::EditCopy),
            Action::Paste => (t(Text::Paste), Act::EditPaste),
            Action::DocsRaw => (t(Text::DocsAsText), Act::DocsRaw),
            Action::DocsRendered => (t(Text::DocsRendered), Act::DocsRendered),
            Action::SelectNext => (t(Text::SelectNextOccurrence), Act::CaretSelectNext),
            Action::SelectEvery => (t(Text::SelectEveryOccurrence), Act::CaretSelectEvery),
            Action::SingleCaret => (t(Text::SingleCaret), Act::CommonCancel),
            Action::Wrap => (t(Text::WrapLines), Act::ViewWrap),
            Action::NoWrap => (t(Text::NoWrapLines), Act::ViewWrap),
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

    /// Подпись и действие раскладки; `right` - вкладка в правой панели.
    pub(crate) fn label(self, right: bool) -> (&'static str, Act) {
        match self {
            Self::Close => (t(Text::CloseItem), Act::TabsClose),
            Self::Others => (t(Text::CloseOthers), Act::TabsCloseOthers),
            Self::Right => (t(Text::CloseRight), Act::TabsCloseRight),
            Self::All => (t(Text::CloseAll), Act::TabsClosePane),
            Self::Carry if right => (t(Text::MoveToOtherPane), Act::TabsToLeftPane),
            Self::Carry => (t(Text::MoveToOtherPane), Act::TabsToRightPane),
            Self::Path(form) => form.label(),
        }
    }

    /// Какие вкладки закрывает действие; не закрывает - `None`.
    pub(crate) fn close(self) -> Option<CloseAction> {
        match self {
            Self::Close => Some(CloseAction::This),
            Self::Others => Some(CloseAction::Others),
            Self::Right => Some(CloseAction::Right),
            Self::All => Some(CloseAction::All),
            Self::Carry | Self::Path(_) => None,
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
    pub(crate) fn label(self) -> (&'static str, Act) {
        match self {
            Self::Full => (t(Text::CopyPath), Act::PathCopy),
            Self::FromRoot => (t(Text::CopyPathFromRoot), Act::PathCopyFromRoot),
            Self::Name => (t(Text::CopyName), Act::PathCopyName),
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
    pub(crate) fn label(self) -> (&'static str, Act) {
        match self {
            Self::Aside => (t(Text::OpenInOtherPane), Act::ListOpenAside),
            Self::Create => (t(Text::NewFile), Act::TreeNewFile),
            Self::Folder => (t(Text::NewFolder), Act::TreeNewFolder),
            Self::Rename => (t(Text::Rename), Act::TreeRename),
            Self::Cut => (t(Text::Cut), Act::EditCut),
            Self::Copy => (t(Text::Copy), Act::EditCopy),
            Self::Paste => (t(Text::Paste), Act::EditPaste),
            Self::Delete => (t(Text::Delete), Act::TreeDelete),
            Self::Path(form) => form.label(),
        }
    }
}

/// Строки меню проекта: недавние проекты `recent`, кроме открытого `root`, и выбор папки
/// с клавишей `open`; пути недавних по порядку строк.
pub(crate) fn project_rows(
    recent: &[(PathBuf, String)],
    root: &Path,
    open: &str,
) -> (Vec<Item>, Vec<PathBuf>) {
    let recent = (recent.iter()).filter(|(path, _)| path != root).take(FEW);
    let (mut rows, projects): (Vec<_>, Vec<_>) = recent
        .map(|(path, label)| {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());
            let item = Item {
                text: name.unwrap_or_else(|| label.clone()),
                sub: label.clone(),
                sign: Some(paint::Sign::Icon(paint::Icon::Folder)),
                forget: true,
                ..Item::default()
            };

            (item, path.clone())
        })
        .unzip();
    rows.push(Item {
        sub: t(Text::InNewWindow).into(),
        sign: Some(paint::Sign::Icon(paint::Icon::FolderOpen)),
        ..Item::plain(t(Text::OpenFolderDots), open)
    });

    (rows, projects)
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
            let close = action.close();
            (0..4)
                .filter(|&other| close.is_some_and(|close| close.closes(1, other)))
                .collect()
        };
        assert_eq!(closed(TabAction::Close), [1]);
        assert_eq!(closed(TabAction::Others), [0, 2, 3]);
        assert_eq!(closed(TabAction::Right), [2, 3]);
        assert_eq!(closed(TabAction::All), [0, 1, 2, 3]);
        assert!(closed(TabAction::Carry).is_empty());
    }

    /// Строка буфера обмена после пункта `action` меню, открытого `open`.
    fn copied<A: PartialEq>(
        app: &mut App,
        open: fn(&mut App),
        action: A,
        of: fn(&Kind) -> Vec<A>,
    ) -> String {
        let (clipboard, queue) = crate::infra::clipboard::Clipboard::headless();
        app.parts.board.attach(clipboard);
        open(app);
        let kind = &app.parts.chrome.menu().unwrap().kind;
        let row = of(kind).iter().position(|offered| *offered == action);
        app.choose_menu(row, false);
        app.parts.board.stop();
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
        app.parts.files.open_project(dir.to_path_buf());
        let entry = |name: &str, dir| Entry {
            name: name.into(),
            dir,
        };
        let entries = vec![entry("src", true), entry("b.rs", false)];
        crate::app::tests::listed(&mut app, &dir, entries);
        for path in [dir.join("src/a.rs"), outside.join("c.rs")] {
            crate::app::tests::add_tab(&mut app, Editor::new(Buffer::open(&path).unwrap()));
        }
        let tabs = |kind: &Kind| match kind {
            Kind::Tab(_) => TabAction::ALL.to_vec(),
            _ => Vec::new(),
        };
        let tab = |app: &mut App, index, form| {
            app.parts.mouse.set_hot(paint::Target::Tab(index, false));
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
            app.parts.mouse.set_hot(paint::Target::Row(row));
            copied(app, App::tree_menu, TreeAction::Path(form), rows)
        };
        assert_eq!(tree(&mut app, 0, PathForm::Full), shown(dir.join("src")));
        assert_eq!(tree(&mut app, 0, PathForm::FromRoot), "src");
        assert_eq!(tree(&mut app, 0, PathForm::Name), "src");
        assert_eq!(tree(&mut app, 1, PathForm::Full), shown(dir.join("b.rs")));
        assert_eq!(tree(&mut app, 1, PathForm::FromRoot), "b.rs");
        // Строка среди выделенных - пути всех выделенных.
        app.parts.files.mark_all();
        assert_eq!(tree(&mut app, 1, PathForm::FromRoot), "src\nb.rs");
        assert_eq!(app.parts.notice.text(), Some("скопировано: src, b.rs"));
    }
}
