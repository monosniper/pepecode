//! Создание и переименование полем имени в строке дерева: поле и ошибка под ним.

use crate::files::file_ops::view::TreeView;
use crate::search::prompt::{Line, msg::PromptKind};

/// Поле имени для отрисовки в дереве: открыто ли оно, в какой строке и с какой ошибкой.
pub(crate) fn tree_edit<'a>(
    prompt: Option<&'a Line>,
    ops: &'a TreeView,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::component::Has;
    use crate::app::tests::files_done as settle;
    use crate::app::tests::press;
    use crate::app::{App, Event};
    use crate::files::file_ops::FileOps;
    use crate::files::file_ops::msg::FileOpsMsg;
    use crate::files::msg::FilesMsg;
    use crate::infra::util::TempDir;
    use pepe_lib::files::file_ops::stem;
    use pepe_ui::keys::Act;
    use std::fs;
    use std::sync::mpsc::Receiver;

    /// Проект во временной папке: каталог `src/` и файл `a.rs`, корень прочитан в дерево.
    fn project() -> (TempDir, App, Receiver<Event>) {
        let dir = TempDir::new("naming");
        fs::create_dir(dir.join("src")).unwrap();
        fs::write(dir.join("a.rs"), "a").unwrap();
        let (mut app, events) = crate::app::tests::headless();
        crate::app::tests::open_project(&mut app, dir.to_path_buf());
        let entries = ["src/", "a.rs"].map(|name| pepe_core::Entry {
            name: name.trim_end_matches('/').into(),
            dir: name.ends_with('/'),
        });
        crate::app::tests::listed(&mut app, &dir, entries.into());

        (dir, app, events)
    }

    /// Поле имени в дереве: строка, новое ли (папка ли), глубина, выделение, ошибка.
    struct Edit {
        at: usize,
        new: Option<bool>,
        depth: usize,
        selection: Option<(usize, usize)>,
        error: Option<String>,
    }

    fn edit(app: &App) -> Option<Edit> {
        let view = Has::<FileOps>::part(&app.parts).tree_view();
        let edit = tree_edit(
            app.parts.prompt.line(),
            &view,
            crate::app::tests::files(app).tree(),
        )?;

        Some(Edit {
            at: edit.at,
            new: edit.new,
            depth: edit.depth,
            selection: edit.input.selection,
            error: edit.error.map(str::to_owned),
        })
    }

    #[test]
    fn new_name_field_stands_in_the_tree_and_shows_refusals_under_itself() {
        let (dir, mut app, events) = project();
        app.send(FilesMsg::Choose(vec![dir.join("a.rs")]));
        app.send(FilesMsg::Step(Act::TreeNewFolder));
        // Каталог выбранного файла - корень: поле в первой строке, папка.
        let at = edit(&app).map(|edit| (edit.at, edit.new, edit.depth));
        assert_eq!(at, Some((0, Some(true), 0)));
        assert!(
            app.parts
                .prompt
                .status_prompt(crate::frame::derive::setup_shown(&app.parts))
                .is_none()
        );
        // Занятое имя - отказ потока под полем, поле остаётся.
        app.parts.prompt.type_in("a.rs");
        press(&mut app, "Enter");
        settle(&mut app, &events);
        let taken = Some("a.rs уже есть в этой папке");
        assert_eq!(edit(&app).and_then(|edit| edit.error).as_deref(), taken);
        assert!(app.parts.prompt.asking(&[PromptKind::Create]));
        // Набор снимает ошибку; негодное имя - сразу под полем.
        press(&mut app, "B");
        assert_eq!(edit(&app).and_then(|edit| edit.error).as_deref(), None);
        app.parts.prompt.type_in("../x");
        press(&mut app, "Enter");
        let bad = Some("имя \"../x\" не годится");
        assert_eq!(edit(&app).and_then(|edit| edit.error).as_deref(), bad);
        // Отказ диска приходит под открытое поле, без него - в строку статуса.
        app.send(FileOpsMsg::Done(Err(
            "нет прав на запись в эту папку".into()
        )));
        let denied = Some("нет прав на запись в эту папку");
        assert_eq!(edit(&app).and_then(|edit| edit.error).as_deref(), denied);
        press(&mut app, "Esc");
        assert!(app.parts.prompt.line().is_none());
        app.send(FileOpsMsg::Done(Err("корзина: отказ".into())));
        assert!(edit(&app).is_none() && Has::<FileOps>::part(&app.parts).error.is_none());
    }

    #[test]
    fn rename_field_takes_the_row_with_the_name_stem_selected() {
        let (dir, mut app, events) = project();
        app.send(FilesMsg::Choose(vec![dir.join("a.rs")]));
        app.send(FilesMsg::Step(Act::TreeRename));
        let at = edit(&app).map(|edit| (edit.at, edit.new, edit.selection));
        assert_eq!(at, Some((1, None, Some((0, 1)))));
        // Тот же путь - поле просто закрывается; занятое имя - ошибка под полем.
        press(&mut app, "Enter");
        assert!(app.parts.prompt.line().is_none());
        app.send(FilesMsg::Step(Act::TreeRename));
        app.parts.prompt.type_in("src");
        press(&mut app, "Enter");
        settle(&mut app, &events);
        let taken = Some("src уже есть в этой папке");
        assert_eq!(edit(&app).and_then(|edit| edit.error).as_deref(), taken);
        assert!(dir.join("a.rs").exists());
        assert_eq!(stem("archive.tar.gz", false), 11);
        assert_eq!((stem(".env", false), stem("a.b", true)), (4, 3));
    }
}
