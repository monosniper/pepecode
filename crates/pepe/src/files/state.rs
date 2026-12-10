//! Состояние панели файлов: дерево проекта, фокус клавиш, прокрутка, ширина спрятанной панели,
//! протяжка строк и каталоги, ждущие раскрытия.

use crate::app::ask::Never;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::Tree;

use crate::app::PANEL_WIDTH;
use crate::editor::scroll::Scroller;
use crate::files::file_moves::TreeDrag;
use crate::files::save::Stamp;
use crate::platform::Watcher;

/// Действия с файлами: что создаётся или удаляется, отметки диска, вопросы о переменах на диске.
#[derive(Debug, Default)]
pub(crate) struct FileOps {
    /// Каталог, в котором поле имени создаёт новое, либо путь, который оно переименовывает.
    pub(super) target: PathBuf,
    /// Поле имени создаёт папку.
    pub(super) folder: bool,
    /// Ошибка под полем имени.
    pub(super) error: Option<String>,
    /// Отметки диска об открытых файлах: какими редактор их прочёл или записал.
    pub(super) stamps: HashMap<PathBuf, Stamp>,
    /// Файлы, которые редактор начал записывать, и когда: их события диска - свои.
    pub(super) writing: HashMap<PathBuf, std::time::Instant>,
    /// Что случилось на диске с файлами вкладок, о чём ещё не спросили.
    pub(super) disk: HashMap<PathBuf, crate::files::disk_changes::DiskChange>,
    /// Выбранная кнопка вопроса о файле; `None` - основная.
    pub(super) answer_at: Option<usize>,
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

    /// Размер файла `path` по отметке диска.
    pub(crate) fn bytes(&self, path: &Path) -> Option<u64> {
        self.stamps.get(path).map(|(_, bytes)| *bytes)
    }

    /// Строка ввода сменилась: ошибка под полем имени гаснет.
    pub(crate) fn clear_error(&mut self) {
        self.error = None;
    }

    /// Вкладки файла `path` больше нет: отметка диска и неспрошенное о нём забываются.
    pub(crate) fn forget(&mut self, path: &Path) {
        self.disk.remove(path);
        self.stamps.remove(path);
    }

    /// Выбранная кнопка вопроса о файле; `None` - основная.
    pub(crate) fn answer_at(&self) -> Option<usize> {
        self.answer_at
    }

    /// Вырезанное до вставки.
    pub(crate) fn cut(&self) -> &[PathBuf] {
        match &self.clip {
            Some((paths, true)) => paths,
            _ => &[],
        }
    }
}

#[derive(Debug)]
pub(crate) struct Files {
    /// Дерево файлов проекта; с пустым корнем проект не открыт и показан стартовый экран.
    pub(super) tree: Tree,
    /// Клавиши принимает панель файлов, а не редактор.
    pub(super) browsing: bool,
    /// Доезд и инерция прокрутки дерева.
    pub(super) scroller: Scroller,
    /// Ширина, с которой спрятанная панель покажется снова.
    pub(super) restore_width: f32,
    /// Строки дерева, нажатые мышью.
    pub(super) drag: Option<TreeDrag>,
    /// Каталоги, которые раскроются, как только появятся в дереве.
    pub(super) unfold: HashSet<PathBuf>,
    /// Путь, к строке которого дерево прокрутится, как только она появится.
    pub(super) seek: Option<PathBuf>,
    /// Путь, показанный в дереве: его строка видна выбранной и без фокуса панели.
    pub(super) found: Option<PathBuf>,
    /// Слежка за каталогами дерева и вкладок.
    pub(super) watcher: Option<Watcher>,
}

impl Default for Files {
    fn default() -> Self {
        Self {
            tree: Tree::new(PathBuf::new()),
            browsing: false,
            scroller: Scroller::new(Instant::now()),
            restore_width: PANEL_WIDTH,
            drag: None,
            unfold: HashSet::new(),
            seek: None,
            found: None,
            watcher: None,
        }
    }
}

impl Files {
    pub(crate) fn tree(&self) -> &Tree {
        &self.tree
    }

    /// Клавиши принимает панель файлов.
    pub(crate) fn browsing(&self) -> bool {
        self.browsing
    }

    /// Путь, показанный в дереве по просьбе: его строка видна выбранной без фокуса панели.
    pub(crate) fn found(&self) -> Option<&Path> {
        self.found.as_deref()
    }

    /// Открыт проект `root`: дерево - с одним корнем, прокрутка стоит, слежка - только за
    /// корнем и его `.git` (коммит, переключение ветки, индекс).
    pub(crate) fn open_project(&mut self, root: PathBuf) {
        if let Some(watcher) = &mut self.watcher {
            watcher.clear();
            watcher.watch(&root);
            watcher.watch(&root.join(".git"));
        }
        self.tree = Tree::new(root);
        self.scroller.stop();
    }

    /// Слежка за диском запущена: первым она следит за корнем проекта и его `.git`.
    pub(crate) fn start_watching(&mut self, mut watcher: Watcher) {
        watcher.watch(self.tree.root());
        if self.has_project() {
            watcher.watch(&self.tree.root().join(".git"));
        }
        self.watcher = Some(watcher);
    }

    /// Каталоги прошлого сеанса раскроются, как только появятся в дереве.
    pub(crate) fn unfold_later(&mut self, dirs: impl IntoIterator<Item = PathBuf>) {
        self.unfold = dirs.into_iter().collect();
    }

    /// Ширина, с которой спрятанная панель покажется снова.
    #[cfg(test)]
    pub(crate) fn hidden_width(&self) -> f32 {
        self.restore_width
    }

    /// Шаг доезда прокрутки дерева в момент `now`; `true` - доезд ещё идёт.
    pub(crate) fn animate_scroll(&mut self, now: Instant, page: f64) -> bool {
        let tree = &mut self.tree;
        self.scroller.animate(now, |lines| tree.scroll(lines, page))
    }

    /// Ждущие раскрытия каталоги и путь, к которому прокрутится дерево.
    #[cfg(test)]
    pub(crate) fn pending(&self) -> (&HashSet<PathBuf>, Option<&Path>) {
        (&self.unfold, self.seek.as_deref())
    }

    /// Ctrl+A в панели: выделены все строки.
    pub(crate) fn mark_all(&mut self) {
        self.tree.mark_all();
    }

    /// Строка `row` выбирается одна, если она не среди выделенных.
    pub(crate) fn select_for_action(&mut self, row: usize) {
        if !self.tree.is_marked(row) {
            self.tree.select(row);
        }
    }

    pub(crate) fn has_project(&self) -> bool {
        !self.tree().root().as_os_str().is_empty()
    }
    /// Заголовок окна: имя каталога проекта.
    pub(crate) fn title(&self) -> String {
        match self.tree().root().file_name() {
            Some(name) => format!("{} - PepeCode", name.to_string_lossy()),
            None => "PepeCode".into(),
        }
    }
}

impl crate::app::Component for FileOps {
    const PART: crate::app::Part = crate::app::Part::FileOps;
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {
        msg.never()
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

    /// Ошибка поля имени и выбор кнопки вопроса забываются; отметки диска и отмена остаются.
    fn reset_after_panic(&mut self) {
        (self.error, self.answer_at) = (None, None);
    }
}
