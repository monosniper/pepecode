//! Пункты меню вкладки и виды копируемого пути.

use std::path::Path;

use pepe_ui::keys::Act;

use crate::editor::panes::msg::CloseAction;
use crate::infra::util;
use crate::text::{Text, t};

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

    /// Строка буфера обмена после строки `row` меню, открытого правой кнопкой по `target`.
    fn copied(
        app: &mut App,
        (zone, target): (paint::Zone, paint::Target),
        row: impl Fn(&Kind) -> Option<usize>,
    ) -> String {
        let (clipboard, queue) = crate::infra::clipboard::Clipboard::headless();
        app.parts.board.attach(clipboard);
        crate::app::tests::right_click(app, zone, target);
        let row = row(&app.parts.popup.menu().unwrap().kind);
        crate::app::tests::choose_row(app, row);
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
        let tab = |app: &mut App, index, form| {
            let at = (paint::Zone::Tabs, paint::Target::Tab(index, false));
            let row = TabAction::ALL
                .iter()
                .position(|row| *row == TabAction::Path(form));
            copied(app, at, |_| row)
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
        let tree = |app: &mut App, row, form: PathForm| {
            let at = (paint::Zone::Panel, paint::Target::Row(row));
            let act = form.label().1;
            copied(app, at, |kind| match kind {
                Kind::Acts { acts, .. } => acts.iter().position(|offered| *offered == act),
                _ => None,
            })
        };
        assert_eq!(tree(&mut app, 0, PathForm::Full), shown(dir.join("src")));
        assert_eq!(tree(&mut app, 0, PathForm::FromRoot), "src");
        assert_eq!(tree(&mut app, 0, PathForm::Name), "src");
        assert_eq!(tree(&mut app, 1, PathForm::Full), shown(dir.join("b.rs")));
        assert_eq!(tree(&mut app, 1, PathForm::FromRoot), "b.rs");
        // Строка среди выделенных - пути всех выделенных.
        app.parts.files.mark_all();
        assert_eq!(tree(&mut app, 1, PathForm::FromRoot), "src\nb.rs");
        assert_eq!(
            crate::app::tests::notice(&app),
            Some("скопировано: src, b.rs")
        );
    }
}
