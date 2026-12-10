//! Создание и переименование полем имени в строке дерева: проверка имени, ошибка под полем.

use crate::files::Files;
use std::{
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
};

use super::FileOpResult;
use crate::files::FileOps;
use crate::text::{Phrase, Text, t};
use crate::{
    app::App,
    files::{
        file_moves::{CollisionPolicy, Job, Transfer},
        file_undo::{Step, mark},
    },
    search::prompt::{Prompt, PromptKind},
};

impl App {
    /// Новый файл или папка (`folder`): поле имени в строке дерева под выбранным каталогом
    /// (каталогом выбранного файла, корнем); свёрнутый каталог раскрывается.
    pub(crate) fn ask_create(&mut self, folder: bool) {
        if !self.files.has_project() {
            return;
        }
        self.dismiss();
        let base = self.files.base();
        let row = self
            .files
            .tree
            .nodes()
            .iter()
            .position(|node| node.path == base);
        match row {
            Some(row) => {
                if !self.files.tree.nodes()[row].open
                    && let Some(dir) = self.files.tree.toggle(row).map(Path::to_owned)
                {
                    self.list(dir, false);
                }
                self.files.tree.select(row);
                // Под каталогом - строки поля и ошибки.
                self.files.tree.reveal(self.tree_page() - 2.0, 0.0);
            }
            None => {
                self.files
                    .tree
                    .scroll(-self.files.tree.top(), self.tree_page());
            }
        }
        (self.file_ops.target, self.file_ops.folder) = (base, folder);
        self.file_ops.error = None;
        self.hide_listing();
        self.open_prompt(Prompt::new(PromptKind::Create, String::new()));
        self.redraw();
    }

    /// Shift+F6 в панели файлов: поле нового имени в строке выбранного, имя без расширения
    /// выделено.
    pub(crate) fn ask_rename(&mut self) {
        let node = self
            .files
            .tree
            .selected()
            .and_then(|row| self.files.tree.nodes().get(row));
        let Some((path, name, dir)) =
            node.map(|node| (node.path.clone(), node.name().into_owned(), node.dir))
        else {
            return;
        };
        self.dismiss();
        self.file_ops.target = path;
        self.file_ops.error = None;
        let mut prompt = Prompt::new(PromptKind::Rename, name);
        prompt.field.anchor = Some(0);
        prompt.field.caret = stem(&prompt.field.text, dir);
        self.open_prompt(prompt);
        self.redraw();
    }

    /// Enter в поле имени: создаёт файл или папку в фоне; имя с косой чертой в конце - папка,
    /// косая черта внутри - вложенные папки. Занятое имя и негодное - ошибкой под полем.
    pub(crate) fn create(&mut self) {
        let Some(typed) = self.find.prompt().map(|prompt| prompt.field.text.clone()) else {
            return;
        };
        let Some(name) = name(&typed, true) else {
            return self.refuse(&typed);
        };
        let (path, dir) = (
            self.file_ops.target.join(name),
            self.file_ops.folder || typed.ends_with('/'),
        );
        if self.files.in_tree(&path) {
            return self.refuse_taken(&path);
        }
        self.file(move || {
            let top = (path.ancestors())
                .take_while(|path| path.symlink_metadata().is_err())
                .last()
                .unwrap_or(&path)
                .to_owned();
            let made = if dir {
                fs::create_dir_all(&path)
            } else {
                (path.parent().map_or(Ok(()), fs::create_dir_all))
                    .and_then(|()| OpenOptions::new().write(true).create_new(true).open(&path))
                    .map(|_| ())
            };

            made.map(|()| {
                let mark = mark(&top);
                FileOpResult::Created(path.clone(), dir, vec![Step::Trash { path: top, mark }])
            })
            .map_err(|error| refusal(&path, &error))
        });
    }

    /// Enter в поле нового имени: переименование - перенос в ту же папку под новым именем.
    pub(crate) fn rename(&mut self) {
        let Some(typed) = self.find.prompt().map(|prompt| prompt.field.text.clone()) else {
            return;
        };
        let Some(name) = name(&typed, false) else {
            return self.refuse(&typed);
        };
        let old = self.file_ops.target.clone();
        let new = old.with_file_name(name);
        if new == old {
            return self.dismiss();
        }
        if self.files.in_tree(&new) {
            return self.refuse_taken(&new);
        }
        let jobs = vec![Job {
            from: old,
            to: new,
            take: CollisionPolicy::Free,
        }];
        self.relocate(Transfer { copy: false, jobs });
    }

    /// Сделанное полем имени готово: поле закрывается, если оно ещё открыто.
    pub(super) fn close_name(&mut self) {
        if self.find.asking(&[PromptKind::Create, PromptKind::Rename]) {
            self.dismiss();
        }
    }

    /// Негодное имя `typed`: ошибка под полем.
    fn refuse(&mut self, typed: &str) {
        self.file_ops.error = Some(match typed.is_empty() {
            true => t(Text::NeedName).into(),
            false => Phrase::BadName(&typed).to_string(),
        });
        self.redraw();
    }

    fn refuse_taken(&mut self, path: &Path) {
        let error = io::Error::from(io::ErrorKind::AlreadyExists);
        self.file_ops.error = Some(refusal(path, &error));
        self.redraw();
    }

    /// Отказ создать или переименовать: под полем имени, если оно ещё открыто, иначе - в
    /// строке статуса.
    pub(crate) fn refused(&mut self, error: String) {
        if !self.find.asking(&[PromptKind::Create, PromptKind::Rename]) {
            return self.fail(error);
        }
        self.file_ops.error = Some(error);
        self.redraw();
    }
}

/// Имя из строки ввода: без пустых частей, без `.` и `..`; косая черта внутри имени и в конце
/// допустима, только если `nested`. `None` - имя не годится.
pub(super) fn name(typed: &str, nested: bool) -> Option<&str> {
    let name = typed.strip_suffix('/').filter(|_| nested).unwrap_or(typed);
    let parts = || name.split('/');
    let plain = parts().all(|part| !part.is_empty() && part != "." && part != "..");

    (plain && (nested || parts().count() == 1)).then_some(name)
}

/// Конец имени без расширения (номер символа); у папки и имени без точки - конец имени.
pub(super) fn stem(name: &str, dir: bool) -> usize {
    let count = name.chars().count();
    match name.rfind('.').filter(|&dot| dot > 0 && !dir) {
        Some(dot) => name[..dot].chars().count(),
        None => count,
    }
}

/// Поле имени для отрисовки в дереве: открыто ли оно, в какой строке и с какой ошибкой.
pub(crate) fn tree_edit<'a>(
    prompt: Option<&'a Prompt>,
    ops: &'a FileOps,
    tree: &pepe_core::Tree,
) -> Option<crate::paint::TreeEdit<'a>> {
    let prompt =
        prompt.filter(|prompt| matches!(prompt.ask, PromptKind::Create | PromptKind::Rename))?;
    let row = tree.nodes().iter().position(|node| node.path == ops.target);
    let (at, new, depth) = match prompt.ask {
        PromptKind::Rename => (row?, None, tree.nodes()[row?].depth),
        _ => match row {
            Some(row) => (row + 1, Some(ops.folder), tree.nodes()[row].depth + 1),
            None => (0, Some(ops.folder), 0),
        },
    };

    Some(crate::paint::TreeEdit {
        at,
        new,
        depth,
        input: prompt.field.input(),
        error: ops.error.as_deref(),
    })
}

/// Отказ создать или переименовать в `path` для строки под полем имени.
fn refusal(path: &Path, error: &io::Error) -> String {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into());
    match error.kind() {
        io::ErrorKind::AlreadyExists => Phrase::Exists(&name).to_string(),
        io::ErrorKind::PermissionDenied => t(Text::NoWriteRights).into(),
        _ => error.to_string(),
    }
}

impl Files {
    /// Каталог, в котором создаётся новое: выбранный в дереве каталог, каталог выбранного файла
    /// либо корень проекта.
    pub(crate) fn base(&self) -> PathBuf {
        let node = self
            .tree
            .selected()
            .and_then(|row| self.tree.nodes().get(row));
        match node {
            Some(node) if node.dir => node.path.clone(),
            Some(node) => node.path.parent().unwrap_or(self.tree.root()).to_owned(),
            None => self.tree.root().to_owned(),
        }
    }
    /// Путь уже есть в дереве.
    pub(crate) fn in_tree(&self, path: &Path) -> bool {
        self.tree.nodes().iter().any(|node| node.path == path)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::project;
    use super::*;

    #[test]
    fn typed_name_stays_inside_its_directory() {
        assert_eq!(name("a.rs", false), Some("a.rs"));
        assert_eq!(name("dir/a.rs", true), Some("dir/a.rs"));
        assert_eq!(name("dir/", true), Some("dir"));
        assert_eq!(name("dir/a.rs", false), None);
        assert_eq!(name("dir/", false), None);
        assert_eq!(name("", true), None);
        assert_eq!(name("/", true), None);
        assert_eq!(name("../a", true), None);
        assert_eq!(name("a//b", true), None);
        assert_eq!(name("/etc/passwd", true), None);
        assert_eq!(name(".", false), None);
    }

    #[test]
    fn new_name_field_stands_in_the_tree_and_shows_refusals_under_itself() {
        let mut app = project();
        app.files.tree.select(1);
        app.ask_create(true);
        let edit = tree_edit(app.find.prompt(), &app.file_ops, &app.files.tree).unwrap();
        // Каталог выбранного файла - корень: поле в первой строке, папка.
        assert_eq!((edit.at, edit.new, edit.depth), (0, Some(true), 0));
        assert!(app.status_prompt().is_none());
        app.find.prompt_mut().unwrap().field.set("a.rs".into());
        app.create();
        assert_eq!(
            app.file_ops.error.as_deref(),
            Some("a.rs уже есть в этой папке")
        );
        assert!(app.find.asking(&[PromptKind::Create]));
        let edit = tree_edit(app.find.prompt(), &app.file_ops, &app.files.tree).unwrap();
        assert_eq!(edit.error, Some("a.rs уже есть в этой папке"));
        // Правка имени снимает ошибку.
        app.refresh();
        assert!(app.file_ops.error.is_none());
        app.find.prompt_mut().unwrap().field.set("../x".into());
        app.create();
        assert_eq!(
            app.file_ops.error.as_deref(),
            Some("имя \"../x\" не годится")
        );
        // Отказ диска приходит под открытое поле, без него - в строку статуса.
        app.refused("нет прав на запись в эту папку".into());
        assert_eq!(
            app.file_ops.error.as_deref(),
            Some("нет прав на запись в эту папку")
        );
        app.dismiss();
        app.refused("корзина: отказ".into());
        assert!(app.file_ops.error.as_deref() != Some("корзина: отказ"));
    }

    #[test]
    fn rename_field_takes_the_row_with_the_name_stem_selected() {
        let mut app = project();
        app.files.tree.select(1);
        app.ask_rename();
        let edit = tree_edit(app.find.prompt(), &app.file_ops, &app.files.tree).unwrap();
        assert_eq!((edit.at, edit.new), (1, None));
        assert_eq!(edit.input.selection, Some((0, 1)));
        // Тот же путь - поле просто закрывается; занятое имя - ошибка под полем.
        app.rename();
        assert!(app.find.prompt().is_none());
        app.ask_rename();
        app.find.prompt_mut().unwrap().field.set("src".into());
        app.rename();
        assert_eq!(
            app.file_ops.error.as_deref(),
            Some("src уже есть в этой папке")
        );
        assert_eq!(stem("archive.tar.gz", false), 11);
        assert_eq!((stem(".env", false), stem("a.b", true)), (4, 3));
    }
}
