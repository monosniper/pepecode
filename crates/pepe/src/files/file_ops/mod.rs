//! Действия с файлами дерева (компонент `FileOps`): создание, переименование, корзина, перенос и
//! копирование, буфер файлов дерева, отмена; создание и переименование полем имени - `naming`.

use std::path::PathBuf;

use crate::files::{
    file_moves::Transfer,
    file_undo::{Step, UndoOutcome},
};

pub(crate) mod msg;
pub(crate) mod naming;

pub(crate) use naming::tree_edit;

/// Что сделано с файлом или каталогом на диске.
pub enum FileOpResult {
    /// Создан файл или каталог (`true`); шаги отмены.
    Created(PathBuf, bool, Vec<Step>),
    /// Места назначения переноса или копирования проверены.
    DestinationsChecked(Transfer),
    /// Перенесено или скопировано (`copy`): пары прежнего и нового пути, отказы.
    Transferred {
        copy: bool,
        pairs: Vec<(PathBuf, PathBuf)>,
        failed: Vec<String>,
        undo: Vec<Step>,
    },
    /// Убран в корзину; шаги отмены.
    Trashed(PathBuf, Vec<Step>),
    /// Отмена или повтор сделаны.
    Undone(UndoOutcome),
}

/// Действия с файлами дерева: поле имени нового и переименования, буфер файлов дерева, отмена
/// и повтор.
#[derive(Debug, Default)]
pub(crate) struct FileOps {
    /// Каталог, в котором поле имени создаёт новое, либо путь, который оно переименовывает.
    pub(super) target: PathBuf,
    /// Поле имени создаёт папку.
    pub(super) folder: bool,
    /// Ошибка под полем имени.
    pub(super) error: Option<String>,
    /// Скопированное или вырезанное (`true`) в дереве до вставки.
    pub(super) clip: Option<(Vec<PathBuf>, bool)>,
    /// Отмена и повтор действий с файлами.
    pub(super) history: crate::files::file_undo::History,
}

impl FileOps {
    /// В дереве есть скопированное или вырезанное до вставки.
    pub(crate) fn clipped(&self) -> bool {
        self.clip.is_some()
    }

    /// Строка ввода сменилась: ошибка под полем имени гаснет.
    pub(crate) fn clear_error(&mut self) {
        self.error = None;
    }

    /// Вырезанное до вставки.
    pub(crate) fn cut(&self) -> &[PathBuf] {
        match &self.clip {
            Some((paths, true)) => paths,
            _ => &[],
        }
    }
}

impl crate::app::Component for FileOps {
    const PART: crate::app::Part = crate::app::Part::FileOps;
    type Msg = msg::FileOpsMsg;
    type Answer = msg::FileOpsAnswer;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        match msg {
            msg::FileOpsMsg::Clipped { asker } => {
                fx.answer(asker, msg::FileOpsAnswer::Clipped(self.clipped()));
            }
        }
    }

    fn on_fact(
        &mut self,
        _: &crate::app::Fact,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    fn next_deadline(&self) -> Option<(std::time::Instant, &'static str)> {
        None
    }

    fn on_deadline(
        &mut self,
        _: std::time::Instant,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
    }

    /// Ошибка поля имени забывается; вырезанное и отмена остаются.
    fn reset_after_panic(&mut self) {
        self.error = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use pepe_core::Buffer;
    use pepe_core::Command;
    use pepe_core::Editor;
    use std::fs;
    use std::path::Path;

    /// Окно с проектом `/p`: каталог `src/` и файл `a.rs`.
    pub(super) fn project() -> App {
        let (mut app, _events) = crate::app::tests::headless();
        app.parts.files.open_project(PathBuf::from("/p"));
        let entries = ["src/", "a.rs"].map(|name| pepe_core::Entry {
            name: name.trim_end_matches('/').into(),
            dir: name.ends_with('/'),
        });
        app.parts.files.tree.list(Path::new("/p"), entries.into());

        app
    }

    #[test]
    fn made_file_opens_and_takes_the_keys_from_the_tree() {
        let mut app = project();
        app.parts.panes.set_browsing(true);
        app.file_op_done(FileOpResult::Created(
            PathBuf::from("/p/new.rs"),
            false,
            Vec::new(),
        ));
        assert!(!app.parts.panes.browsing());
    }

    #[test]
    fn moved_directory_takes_its_tabs_along() {
        let (mut app, _events) = crate::app::tests::with_tab("moved.rs", "fn a() {}\n");
        let path = app.parts.panes[0].to_owned();
        let old = path.parent().unwrap().to_owned();
        let new = PathBuf::from("/pepe-renamed");
        app.parts.disk.set_stamp(&path, Some((None, 7)));
        app.parts.parse.know(path.clone());
        app.file_op_done(FileOpResult::Transferred {
            copy: false,
            pairs: vec![(old, new.clone())],
            failed: Vec::new(),
            undo: Vec::new(),
        });
        let moved = new.join(path.file_name().unwrap());
        assert_eq!(crate::app::tests::tab(&app, 0).buffer().path(), moved);
        assert_eq!(app.parts.disk.stamp(&moved), Some((None, 7)));
        assert!(app.parts.disk.stamp(&path).is_none());
        assert!(app.parts.parse.text_facts(&path).is_none());
    }

    #[test]
    fn gone_directory_closes_only_clean_tabs() {
        let (mut app, _events) = crate::app::tests::headless();
        let dir = crate::infra::util::TempDir::new("files");
        let (clean, other) = (dir.join("gone.rs"), dir.join("edited.rs"));
        fs::write(&clean, "a\n").unwrap();
        fs::write(&other, "a\n").unwrap();
        crate::app::tests::add_tab(&mut app, Editor::new(Buffer::open(&clean).unwrap()));
        let mut edited = Editor::new(Buffer::open(&other).unwrap());
        edited.apply(Command::Insert("b".into()));
        assert!(edited.is_dirty());
        crate::app::tests::add_tab(&mut app, edited);
        app.file_op_done(FileOpResult::Trashed(dir.to_path_buf(), Vec::new()));
        assert_eq!(app.parts.panes.len(), 1);
        assert_eq!(crate::app::tests::tab(&app, 0).buffer().path(), other);
    }
}
