//! Меню по правой кнопке: пункты текста, вкладки, дерева и проектов, открытие меню и выбор
//! пункта.

use std::path::{Path, PathBuf};

use pepe_core::Command;
use pepe_ui::keys::Act;

use super::{FEW, Item, Kind, Menu};
use crate::infra::util;
use crate::paint;
use crate::text::{Phrase, Text, t};
use crate::{
    app::App,
    editor::{commands::ScrollAfter, layout::layout},
};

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
    const ALL: [Action; 11] = [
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
    fn label(self) -> (&'static str, Act) {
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
    const ALL: [TabAction; 8] = [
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
    fn label(self, right: bool) -> (&'static str, Act) {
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
const PATH_FORMS: [PathForm; 3] = [PathForm::Full, PathForm::FromRoot, PathForm::Name];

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
    fn label(self) -> (&'static str, Act) {
        match self {
            Self::Full => (t(Text::CopyPath), Act::PathCopy),
            Self::FromRoot => (t(Text::CopyPathFromRoot), Act::PathCopyFromRoot),
            Self::Name => (t(Text::CopyName), Act::PathCopyName),
        }
    }

    fn of(self, path: &Path, root: &Path) -> String {
        match self {
            Self::Full => path.display().to_string(),
            Self::FromRoot => util::relative(path, root).display().to_string(),
            Self::Name => util::name(path),
        }
    }
}

impl TreeAction {
    fn label(self) -> (&'static str, Act) {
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

/// Пункт меню и подсказка: убрать проект из недавних.
const FORGET: &str = t(Text::ForgetRecent);

impl App {
    /// Правая кнопка в редакторе: меню у указателя. Без выделения у единственного курсора он
    /// встаёт под указатель, чтобы действия меню относились к этому месту.
    pub(crate) fn open_menu(&mut self) {
        // Под вопросом о файле меню с правкой текста не открывается.
        if self.question().is_some() {
            return;
        }
        let text = |editor: &&pepe_core::Editor| editor.buffer().is_supported();
        let Some(editor) = self.tabs.shown().filter(text) else {
            return;
        };
        let lone = !editor.has_selection() && editor.caret_count() == 1;
        if let (true, Some(cursor)) = (lone, self.pointed(self.mouse.at().y)) {
            self.apply_silently(
                Command::Place {
                    cursor,
                    select: false,
                },
                ScrollAfter::Stay,
            );
        }
        self.focus(false);
        // Без выделения вырезать и копировать нечего, в неправимой вкладке нечего вырезать
        // и некуда вставить: этих строк в меню нет.
        let shown = self.tabs.get(self.tabs.active());
        let selected = shown.is_some_and(|editor| editor.has_selection());
        let many = shown.is_some_and(|editor| editor.caret_count() > 1);
        let editable = self.editable();
        let docs = self.docs_shown_raw();
        let wraps = self.shown_wraps();
        let actions: Vec<Action> = (Action::ALL.into_iter())
            .filter(|action| match action {
                Action::DocsRaw => docs == Some(false),
                Action::DocsRendered => docs == Some(true),
                Action::SingleCaret => many,
                Action::Wrap => !wraps,
                Action::NoWrap => wraps,
                _ => true,
            })
            .filter(|action| selected || ![Action::Cut, Action::Copy].contains(action))
            .filter(|action| editable || ![Action::Cut, Action::Paste].contains(action))
            .collect();
        let rows = (actions.iter())
            .map(|action| {
                let (label, act) = action.label();
                Item::plain(label, self.painter.key(act))
            })
            .collect();
        let at = (self.mouse.at().x, self.mouse.at().y);
        self.show_menu(Menu::new(at, rows, Kind::Actions(actions)));
    }

    /// Щелчок по кнопке проекта в заголовке: недавние проекты (открываются в этом окне) и выбор
    /// папки (она открывается в новом окне).
    pub(crate) fn project_menu(&mut self) {
        let (rows, projects) = self.project_rows();
        // Список встаёт под заголовком, у точки нажатия.
        let Some(surface) = &self.surface else {
            return;
        };
        let top = layout(surface.window(), self.split).title.height;
        let at = (self.mouse.window().x, top as f64);
        let mut menu = Menu::new(at, rows, Kind::Projects(projects)).over_window();
        menu.tall = true;
        self.show_menu(menu);
    }

    /// Строки меню проекта: недавние проекты, кроме текущего, и выбор папки.
    pub(crate) fn project_rows(&self) -> (Vec<Item>, Vec<PathBuf>) {
        let root = self.files.tree().root();
        let recent = self
            .session
            .recent()
            .iter()
            .filter(|(path, _)| path != root)
            .take(FEW);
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
            ..Item::plain(t(Text::OpenFolderDots), self.painter.key(Act::ProjectOpen))
        });

        (rows, projects)
    }

    /// Открытое меню проекта вслед за списком недавних.
    pub(crate) fn reload_project_menu(&mut self) {
        if !(self.chrome.menu.as_ref()).is_some_and(|menu| matches!(menu.kind, Kind::Projects(_))) {
            return;
        }
        let (rows, projects) = self.project_rows();
        if let Some(menu) = &mut self.chrome.menu {
            menu.reload(rows, Kind::Projects(projects));
        }
    }

    /// Правая кнопка на недавнем проекте стартового экрана: строка выбирается, меню
    /// у указателя.
    pub(crate) fn recent_menu(&mut self) {
        let index = match self.mouse.hovered_target() {
            paint::Target::Welcome(
                paint::WelcomeSpot::Recent(index) | paint::WelcomeSpot::Forget(index),
            ) => index,
            _ => return,
        };
        let Some((root, _)) = self.session.recent().get(index) else {
            return;
        };
        let kind = Kind::Recent(root.clone());
        self.session.pick(index + 1);
        let rows = vec![Item::plain(FORGET, self.painter.key(Act::RecentForget))];
        let at = (self.mouse.window().x, self.mouse.window().y);
        self.show_menu(Menu::new(at, rows, kind).over_window());
    }

    /// Убирает из недавних проект строки `row` видимого меню проекта; у других строк и
    /// других списков ничего не делает.
    pub(crate) fn forget_menu_row(&mut self, row: usize) {
        let Some(menu) = &self.chrome.menu else {
            return;
        };
        let root = match &menu.kind {
            Kind::Projects(projects) => menu.original(row).and_then(|item| projects.get(item)),
            _ => None,
        };
        if let Some(root) = root.cloned() {
            self.forget_recent(root);
        }
    }

    /// Правая кнопка на вкладке: меню закрытия у указателя.
    pub(crate) fn tab_menu(&mut self) {
        let Some(index) = self.mouse.tab_under() else {
            return;
        };
        self.focus(false);
        let right = self.tabs.panes().right(index);
        let rows = (TabAction::ALL.iter())
            .map(|action| {
                let (label, act) = action.label(right);
                Item::plain(label, self.painter.key(act))
            })
            .collect();
        let at = (self.mouse.window().x, self.mouse.window().y);
        self.show_menu(Menu::new(at, rows, Kind::Tab(index)).over_window());
    }

    /// Правая кнопка на строке дерева файлов: строка выбирается, меню у указателя.
    pub(crate) fn tree_menu(&mut self) {
        let paint::Target::Row(row) = self.mouse.hovered_target() else {
            return;
        };
        let Some(node) = self
            .files
            .tree()
            .nodes()
            .get(row)
            .filter(|_| !self.find.listing())
        else {
            return;
        };
        let file = !node.dir;
        // Строка среди выделенных оставляет выделение: пункты - о нём.
        self.files.select_for_action(row);
        self.focus(true);
        let clip = self.file_ops.clipped();
        let actions: Vec<TreeAction> = [
            TreeAction::Aside,
            TreeAction::Create,
            TreeAction::Folder,
            TreeAction::Rename,
            TreeAction::Cut,
            TreeAction::Copy,
            TreeAction::Paste,
            TreeAction::Delete,
        ]
        .into_iter()
        .chain(PATH_FORMS.map(TreeAction::Path))
        .filter(|action| file || *action != TreeAction::Aside)
        .filter(|action| clip || *action != TreeAction::Paste)
        .collect();
        let rows = (actions.iter())
            .map(|action| {
                let (label, act) = action.label();
                Item::plain(label, self.painter.key(act))
            })
            .collect();
        let at = (self.mouse.window().x, self.mouse.window().y);
        self.show_menu(Menu::new(at, rows, Kind::Tree(actions)).over_window());
    }

    /// Кнопка "+" в шапке панели файлов: меню "Новый файл / Новая папка" под ней.
    pub(crate) fn add_menu(&mut self) {
        let Some(button) = (self.painter.hits())
            .find(paint::Target::Head(paint::HeadSpot::Add))
            .map(|hit| hit.rect)
        else {
            return;
        };
        let actions = vec![TreeAction::Create, TreeAction::Folder];
        let rows = (actions.iter())
            .map(|action| {
                let (label, act) = action.label();
                Item::plain(label, self.painter.key(act))
            })
            .collect();
        let at = (
            f64::from(button.left),
            f64::from(button.top) + button.height as f64,
        );
        self.show_menu(Menu::new(at, rows, Kind::Tree(actions)).over_window());
    }

    /// Пути `paths` в виде `form` - в буфер обмена, по строке на путь.
    pub(crate) fn copy_paths(&mut self, paths: &[PathBuf], form: PathForm) {
        let (Some(clipboard), false) = (&self.clipboard, paths.is_empty()) else {
            return;
        };
        let root = self.files.tree().root();
        let lines: Vec<String> = paths.iter().map(|path| form.of(path, root)).collect();
        clipboard.copy(lines.join("\n"));
        self.done(Phrase::CopiedText(&lines.join(", ")).to_string());
    }

    /// Выполняет строку `row` списка, а без неё - выбранную клавишами; место из списка мест
    /// с `aside` открывается в соседней панели.
    pub(super) fn choose_item(&mut self, menu: Menu, row: Option<usize>, aside: bool) {
        let Some(item) = menu.original(row.unwrap_or(menu.picked)) else {
            return;
        };
        self.redraw();
        match menu.kind {
            Kind::Completion(_) => self.insert_completion(menu, row),
            Kind::Projects(projects) => match projects.get(item) {
                Some(root) => self.switch_project(root.clone()),
                None => self.project(crate::project::welcome::Project::Choose),
            },
            Kind::Recent(root) => self.forget_recent(root),
            Kind::Places { mut places, .. } if item < places.len() => {
                let (file, place) = places.swap_remove(item);
                match aside {
                    true => self.go_aside(file, Some(place), true),
                    false => self.go_served(file, place),
                }
            }
            Kind::Places { .. } => {}
            Kind::Tab(index) => match TabAction::ALL.get(item) {
                Some(TabAction::Carry) => self.move_tab_to_other_pane(index, None),
                Some(&TabAction::Path(form)) => {
                    let path = self
                        .tabs
                        .get(index)
                        .map(|tab| tab.buffer().path().to_owned());
                    self.copy_paths(path.as_slice(), form);
                }
                // Вкладки закрываются в панели той, что под меню.
                Some(&action) => {
                    let pane = self.tabs.panes().own(index, self.tabs.len());
                    self.close_tabs(|other| pane.contains(&other) && action.closes(index, other));
                }
                None => {}
            },
            Kind::Tree(actions) => match actions.get(item) {
                Some(TreeAction::Aside) => self.open_aside_picked(),
                Some(TreeAction::Create) => self.ask_create(false),
                Some(TreeAction::Folder) => self.ask_create(true),
                Some(TreeAction::Rename) => self.ask_rename(),
                Some(TreeAction::Cut) => self.clip_files(true),
                Some(TreeAction::Copy) => self.clip_files(false),
                Some(TreeAction::Paste) => self.paste_files(),
                Some(TreeAction::Delete) => self.trash(),
                Some(&TreeAction::Path(form)) => {
                    let marked = self.files.tree().marked();
                    let paths: Vec<PathBuf> = marked.iter().map(|node| node.path.clone()).collect();
                    self.copy_paths(&paths, form);
                }
                None => {}
            },
            Kind::Encoding(path) => self.encodings_menu(path, item == 0),
            Kind::Encodings { path, reread, list } => match (list.get(item), reread) {
                (Some(&encoding), true) => self.reread_in(path, encoding),
                (Some(&encoding), false) => self.save_in(path, encoding),
                (None, _) => {}
            },
            Kind::Fixes(asking, mut list) if item < list.len() => {
                self.fix(asking, list.swap_remove(item));
            }
            Kind::Fixes(..) => {}
            Kind::Actions(actions) => match actions.get(item) {
                Some(Action::Blame) => self.git(crate::vcs::Git::ToggleBlame),
                Some(Action::Cut) => self.exchange('x'),
                Some(Action::Copy) => self.exchange('c'),
                Some(Action::Paste) => self.exchange('v'),
                Some(Action::DocsRaw) => self.show_docs_raw(true),
                Some(Action::DocsRendered) => self.show_docs_raw(false),
                Some(Action::SelectNext) => {
                    self.apply_silently(Command::SelectNext, ScrollAfter::Reveal);
                }
                Some(Action::SelectEvery) => {
                    self.apply_silently(Command::SelectEvery, ScrollAfter::Reveal);
                }
                Some(Action::SingleCaret) => {
                    self.apply_silently(Command::SingleCaret, ScrollAfter::Reveal);
                }
                Some(Action::Wrap | Action::NoWrap) => self.toggle_wrap(),
                None => {}
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
