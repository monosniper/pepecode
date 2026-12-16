//! Действия с файлами дерева (компонент `FileOps`): создание, переименование, корзина, перенос и
//! копирование, буфер файлов дерева, отмена; поле имени нового и переименования - `naming`,
//! работа с диском и её итоги - `work`.

use std::collections::HashMap;
use std::path::PathBuf;

use pepe_ui::keys::Act;

use crate::app::ask::{Pending, Ticket};
use crate::app::{Cx, Fact, Fx, Part};
use crate::chrome::busy::msg::BackgroundWork;
use crate::chrome::notice::msg::NoticeMsg;
use crate::text::Phrase;

pub(crate) mod msg;
pub(crate) mod naming;
pub(crate) mod view;
mod work;

pub(crate) use naming::tree_edit;

use pepe_lib::files::file_moves::Transfer;

/// Что спрошено по билету: строка имени у `Prompt`, окошко у `Popup`.
#[derive(Debug)]
enum Asked {
    /// Имя нового или новое имя.
    Name,
    /// Убрать путь в корзину.
    Trash(PathBuf),
    /// Занятое место переноса или копирования.
    Taken(Transfer),
}

/// Действия с файлами дерева: поле имени нового и переименования, буфер файлов дерева, отмена
/// и повтор.
#[derive(Debug, Default)]
pub(crate) struct FileOps {
    /// Каталог, в котором поле имени создаёт новое, либо путь, который оно переименовывает.
    pub(super) target: PathBuf,
    /// Поле имени создаёт папку.
    pub(super) folder: bool,
    /// Поле имени переименовывает `target`.
    renaming: bool,
    /// Ошибка под полем имени.
    pub(super) error: Option<String>,
    /// Строка имени и окошки корзины и занятого места.
    asked: Pending<Asked>,
    /// Идущий перенос или копирование: работа у `Busy`.
    moving: Option<BackgroundWork>,
    /// Открытые тексты: есть ли в них правки.
    dirty: HashMap<PathBuf, bool>,
    /// Скопированное или вырезанное (`true`) в дереве до вставки.
    pub(super) clip: Option<(Vec<PathBuf>, bool)>,
    /// Отмена и повтор действий с файлами.
    pub(super) history: pepe_lib::files::file_undo::History,
}

impl FileOps {
    /// В дереве есть скопированное или вырезанное до вставки.
    fn clipped(&self) -> bool {
        self.clip.is_some()
    }

    /// Ctrl+C и Ctrl+X (`cut`): пути `paths` запомнены до вставки, подсказка - как вставить.
    fn clip(&mut self, paths: Vec<PathBuf>, cut: bool, cx: &Cx, fx: &mut Fx<Self>) {
        if paths.is_empty() {
            return;
        }
        let count = paths.len();
        self.clip = Some((paths, cut));
        let paste = cx.measure.key(Act::EditPaste);
        let clipped = Phrase::Clipped {
            cut,
            count,
            paste: &paste,
        };
        fx.to(NoticeMsg::Show(clipped.to_string()));
    }

    /// Копия открытых текстов и их правок по факту `fact`.
    fn copy(&mut self, fact: &Fact) {
        match fact {
            Fact::Opened(doc) | Fact::Edited { doc, .. } => {
                self.dirty.insert(doc.path.clone(), doc.dirty);
            }
            Fact::Saved { path, clean, .. } => {
                if let Some(dirty) = self.dirty.get_mut(path) {
                    *dirty = !clean;
                }
            }
            Fact::Closed { path, .. } => _ = self.dirty.remove(path),
            Fact::Moved(old, _) => self.dirty.retain(|path, _| !path.starts_with(old)),
            Fact::Resynced(state) => {
                self.dirty = (state.docs.iter())
                    .map(|doc| (doc.path.clone(), doc.dirty))
                    .collect();
            }
            _ => {}
        }
    }

    /// Билет открытой строки имени.
    fn prompt(&self) -> Option<Ticket> {
        self.asked.find(|asked| matches!(asked, Asked::Name))
    }

    /// Сброшен `part`: вопросы к нему забыты; без строки имени нет и ошибки под ней.
    fn forget(&mut self, part: Part) {
        self.asked.forget(part);
        if self.prompt().is_none() {
            self.error = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::files::file_ops::msg::FileOpsMsg;
    use pepe_lib::files::file_undo::FileOpResult;

    #[test]
    fn made_file_opens_and_takes_the_keys_from_the_tree() {
        let (mut app, _events) = crate::app::tests::headless();
        app.parts.panes.set_browsing(true);
        let made = FileOpResult::Created(PathBuf::from("/p/new.rs"), false, Vec::new());
        app.send(FileOpsMsg::Done(Ok(made)));
        assert!(!app.parts.panes.browsing());
    }

    #[test]
    fn moved_directory_takes_its_tabs_along() {
        let (mut app, _events) = crate::app::tests::with_tab("moved.rs", "fn a() {}\n");
        let path = app.parts.panes[0].to_owned();
        let old = path.parent().unwrap().to_owned();
        let new = PathBuf::from("/pepe-renamed");
        app.parts.disk.set_stamp(&path, Some((None, 7)));
        crate::app::tests::opened(&mut app, 0);
        let revision = crate::app::tests::tab(&app, 0).buffer().revision();
        let parsed = crate::lang::syntax::ParseResult {
            colors: vec![std::sync::Arc::from([]); 2],
            folds: Vec::new(),
            contracts: Vec::new(),
        };
        let highlighted = Ok(parsed);
        app.send(crate::lang::parse::msg::ParseMsg::Highlighted(
            path.clone(),
            revision,
            highlighted,
        ));
        let parse = |app: &crate::app::App| {
            crate::app::component::Has::<crate::lang::parse::Parse>::part(&app.parts)
                .text_facts(&path)
                .is_some()
        };
        assert!(parse(&app));
        let moved = FileOpResult::Transferred {
            copy: false,
            pairs: vec![(old, new.clone())],
            failed: Vec::new(),
            undo: Vec::new(),
        };
        app.send(FileOpsMsg::Done(Ok(moved)));
        let moved = new.join(path.file_name().unwrap());
        assert_eq!(crate::app::tests::tab(&app, 0).buffer().path(), moved);
        assert_eq!(app.parts.disk.stamp(&moved), Some((None, 7)));
        assert!(app.parts.disk.stamp(&path).is_none());
        assert!(!parse(&app));
    }

    #[test]
    fn gone_directory_closes_only_clean_tabs() {
        use pepe_core::{Buffer, Command, Editor};
        let (mut app, _events) = crate::app::tests::headless();
        let dir = crate::infra::util::TempDir::new("files");
        let (clean, other) = (dir.join("gone.rs"), dir.join("edited.rs"));
        std::fs::write(&clean, "a\n").unwrap();
        std::fs::write(&other, "a\n").unwrap();
        crate::app::tests::add_tab(&mut app, Editor::new(Buffer::open(&clean).unwrap()));
        let mut edited = Editor::new(Buffer::open(&other).unwrap());
        edited.apply(Command::Insert("b".into()));
        assert!(edited.is_dirty());
        crate::app::tests::add_tab(&mut app, edited);
        let gone = FileOpResult::Trashed(dir.to_path_buf(), Vec::new());
        app.send(FileOpsMsg::Done(Ok(gone)));
        assert_eq!(app.parts.panes.len(), 1);
        assert_eq!(crate::app::tests::tab(&app, 0).buffer().path(), other);
    }

    /// Файл выбран в дереве, клавиши у дерева.
    fn tree(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")]).tree("a.txt")
    }

    /// `FileOps` упал на итоге переименования: на диске сделано, знак переноса погас, строка
    /// имени закрыта без ответа, копии сошлись.
    #[test]
    fn reset_after_panic_on_done_ends_the_move_and_closes_the_name() {
        let fall = |h: &mut Harness| {
            h.key("Shift+F6");
            h.key("B");
            h.key("Enter");
            h.run(Part::FileOps, "проверка мест");
            h.panic_in(Part::FileOps, Step::Msg("Done"));
            h.run(Part::FileOps, "перенос");
        };
        let h = scenario!(FileOps, scene: tree, steps: fall);
        assert!(h.path("b.txt").exists());
        let moving = crate::chrome::busy::msg::BackgroundWork::Moving;
        assert!(!h.view::<crate::chrome::busy::Busy>().has(moving));
        assert!(h.view::<crate::search::prompt::Prompt>().line().is_none());
        h.copies_agree();
    }

    /// Delete на файле с правками: окошка нет, отказ - в строке статуса.
    #[test]
    fn trash_over_unsaved_edits_is_refused_without_a_question() {
        let scene = |s: Scene| {
            (s.project(&[("a.rs", "a\n")]).open("a.rs"))
                .edited("a.rs", "b\n")
                .tree("a.rs")
        };
        let h = scenario!(FileOps, scene: scene, steps: |h: &mut Harness| h.key("Delete"));
        assert!(h.view::<crate::chrome::popup::Popup>().modal().is_none());
        let refused = "в \"a.rs\" несохранённые правки: сначала сохраните или закройте вкладку";
        assert_eq!(
            h.view::<crate::chrome::notice::Notice>().text(),
            Some(refused)
        );
    }
}
