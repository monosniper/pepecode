//! Создание и переименование полем имени в строке дерева: проверка имени, ошибка под полем.

use crate::files::Files;
use std::{
    io,
    path::{Path, PathBuf},
};

use crate::files::file_ops::FileOps;
use crate::search::prompt::{Line, msg::PromptKind};
use crate::text::{Phrase, Text, t};

/// Имя из строки ввода: без пустых частей, без `.` и `..`; косая черта внутри имени и в конце
/// допустима, только если `nested`. `None` - имя не годится.
pub(crate) fn name(typed: &str, nested: bool) -> Option<&str> {
    let name = typed.strip_suffix('/').filter(|_| nested).unwrap_or(typed);
    let parts = || name.split('/');
    let plain = parts().all(|part| !part.is_empty() && part != "." && part != "..");

    (plain && (nested || parts().count() == 1)).then_some(name)
}

/// Конец имени без расширения (номер символа); у папки и имени без точки - конец имени.
pub(crate) fn stem(name: &str, dir: bool) -> usize {
    let count = name.chars().count();
    match name.rfind('.').filter(|&dot| dot > 0 && !dir) {
        Some(dot) => name[..dot].chars().count(),
        None => count,
    }
}

/// Поле имени для отрисовки в дереве: открыто ли оно, в какой строке и с какой ошибкой.
pub(crate) fn tree_edit<'a>(
    prompt: Option<&'a Line>,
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
pub(crate) fn refusal(path: &Path, error: &io::Error) -> String {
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
        app.parts.files.tree.select(1);
        app.ask_create(true);
        let edit = tree_edit(
            app.parts.prompt.line(),
            &app.parts.file_ops,
            &app.parts.files.tree,
        )
        .unwrap();
        // Каталог выбранного файла - корень: поле в первой строке, папка.
        assert_eq!((edit.at, edit.new, edit.depth), (0, Some(true), 0));
        assert!(
            app.parts
                .prompt
                .status_prompt(app.parts.chrome.setup_shown())
                .is_none()
        );
        app.parts.prompt.type_in("a.rs");
        app.create();
        assert_eq!(
            app.parts.file_ops.error.as_deref(),
            Some("a.rs уже есть в этой папке")
        );
        assert!(app.parts.prompt.asking(&[PromptKind::Create]));
        let edit = tree_edit(
            app.parts.prompt.line(),
            &app.parts.file_ops,
            &app.parts.files.tree,
        )
        .unwrap();
        assert_eq!(edit.error, Some("a.rs уже есть в этой папке"));
        // Правка имени снимает ошибку.
        app.refresh();
        assert!(app.parts.file_ops.error.is_none());
        app.parts.prompt.type_in("../x");
        app.create();
        assert_eq!(
            app.parts.file_ops.error.as_deref(),
            Some("имя \"../x\" не годится")
        );
        // Отказ диска приходит под открытое поле, без него - в строку статуса.
        app.refused("нет прав на запись в эту папку".into());
        assert_eq!(
            app.parts.file_ops.error.as_deref(),
            Some("нет прав на запись в эту папку")
        );
        app.dismiss();
        app.refused("корзина: отказ".into());
        assert!(app.parts.file_ops.error.as_deref() != Some("корзина: отказ"));
    }

    #[test]
    fn rename_field_takes_the_row_with_the_name_stem_selected() {
        let mut app = project();
        app.parts.files.tree.select(1);
        app.ask_rename();
        let edit = tree_edit(
            app.parts.prompt.line(),
            &app.parts.file_ops,
            &app.parts.files.tree,
        )
        .unwrap();
        assert_eq!((edit.at, edit.new), (1, None));
        assert_eq!(edit.input.selection, Some((0, 1)));
        // Тот же путь - поле просто закрывается; занятое имя - ошибка под полем.
        app.rename();
        assert!(app.parts.prompt.line().is_none());
        app.ask_rename();
        app.parts.prompt.type_in("src");
        app.rename();
        assert_eq!(
            app.parts.file_ops.error.as_deref(),
            Some("src уже есть в этой папке")
        );
        assert_eq!(stem("archive.tar.gz", false), 11);
        assert_eq!((stem(".env", false), stem("a.b", true)), (4, 3));
    }
}
