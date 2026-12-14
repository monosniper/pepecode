//! Команды дерева панели файлов: проект, выбор, раскрытие, прокрутка, протяжка строк, показ
//! строки.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::Tree;

use crate::app::Fx;
use crate::editor::scroll::WheelInput;
use crate::files::file_ops::msg::FileOpsMsg;
use crate::files::{
    Files,
    file_moves::{TreeDrag, droppable},
};

impl Files {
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

    /// Выбрана строка `row`.
    pub(crate) fn select(&mut self, row: usize) {
        self.tree.select(row);
    }

    /// Выделение тянется до строки `row`.
    pub(crate) fn extend(&mut self, row: usize) {
        self.tree.extend(row);
    }

    /// Строка `row` выделяется или снимается.
    pub(crate) fn toggle_mark(&mut self, row: usize) {
        self.tree.toggle_mark(row);
    }

    /// Выбор идёт на `step` строк.
    pub(crate) fn step(&mut self, step: isize) {
        self.tree.step(step);
    }

    /// Каталог строки `row` раскрывается или сворачивается; раскрытый, которого нет в дереве, -
    /// в ответе: его надо прочитать.
    pub(crate) fn fold(&mut self, row: usize) -> Option<PathBuf> {
        self.tree.toggle(row).map(Path::to_owned)
    }

    /// Доезд колеса останавливается.
    pub(crate) fn stop_scroll(&mut self) {
        self.scroller.stop();
    }

    /// Дерево прокручивается на `lines` строк при странице `page`.
    pub(crate) fn scroll_rows(&mut self, lines: f64, page: f64) {
        self.tree.scroll(lines, page);
    }

    /// Выбранная строка видна среди `page` строк, `lead` - доля высоты над ней.
    pub(crate) fn reveal(&mut self, page: f64, lead: f64) {
        self.tree.reveal(page, lead);
    }

    /// Показать в дереве `path`: каталоги `dirs` над ним раскроются, строка выберется и
    /// будет видна, как только появится.
    pub(crate) fn seek(&mut self, path: PathBuf, dirs: Vec<PathBuf>) {
        self.unfold.extend(dirs);
        self.tree.choose(path.clone());
        self.found = Some(path.clone());
        self.seek = Some(path);
    }

    /// Строка, которую показывают в дереве, выбрана: её больше не ждут; `true` - пора
    /// прокрутить к ней.
    pub(crate) fn seek_reached(&mut self) -> bool {
        let row = (self.tree.selected()).and_then(|row| self.tree.nodes().get(row));
        if self.seek.is_none() || row.map(|node| &node.path) != self.seek.as_ref() {
            return false;
        }
        self.seek = None;

        true
    }

    /// Клавиши перешли к панели: путь, показанный по просьбе, больше не выделяется.
    pub(crate) fn forget_found(&mut self) {
        self.found = None;
    }

    /// Колесо над деревом к `now` при странице `page`; `true` - дерево сдвинулось.
    pub(crate) fn wheel(&mut self, wheel: WheelInput, now: Instant, page: f64) -> bool {
        let tree = &mut self.tree;
        (self.scroller).feed(wheel, now, |lines| tree.scroll(lines, page))
    }

    /// Каталог `dir` без открытых текстов больше не отслеживается, если он не корень, не
    /// `.git` корня и не раскрыт в дереве.
    pub(crate) fn unwatch(&mut self, dir: &Path) {
        let root = self.tree.root();
        let shown = dir == root
            || dir == root.join(".git")
            || (self.tree.nodes().iter()).any(|node| node.open && node.path == dir);
        if shown {
            return;
        }
        if let Some(watcher) = &mut self.watcher {
            watcher.unwatch(dir);
        }
    }

    /// Каталог `dir` отслеживается: его изменения сразу попадают в дерево.
    pub(crate) fn watch(&mut self, dir: &Path) {
        if let Some(watcher) = &mut self.watcher {
            watcher.watch(dir);
        }
    }

    /// Путь `old` переехал в `new`: слежка и раскрытые папки - за ним.
    pub(super) fn moved(&mut self, old: &Path, new: &Path) {
        if let Some(watcher) = &mut self.watcher {
            watcher.moved(old, new);
        }
        let opened: Vec<PathBuf> = (self.tree.nodes().iter())
            .filter(|node| node.open)
            .filter_map(|node| crate::infra::util::moved(&node.path, old, new))
            .collect();
        self.unfold.extend(opened);
        self.tree.moved(old, new);
    }

    /// Нажата строка `row` в точке окна `from`: строка выбирается (среди нескольких
    /// выделенных - при отпускании), выделенное можно протянуть.
    pub(crate) fn press_row(&mut self, row: usize, from: (f64, f64)) {
        let keep = self.tree.is_marked(row) && self.tree.marked().len() > 1;
        if !keep {
            self.tree.select(row);
        }
        let paths = (self.tree.marked().iter())
            .map(|node| node.path.clone())
            .collect();
        self.drag = Some(TreeDrag {
            row,
            from,
            keep,
            moving: false,
            paths,
            target: None,
            over: None,
            scrolled: None,
        });
    }

    /// Указатель в точке `at` при нажатых строках: дальше `far` начинается протяжка, папка
    /// броска `dir` (если в неё можно положить, `copy` - копией) и свёрнутая папка строки
    /// `over` под указателем к `now` запоминаются. `None` - строк не нажимали, иначе идёт ли
    /// протяжка и только ли что началась.
    pub(crate) fn pull(
        &mut self,
        (at, far): ((f64, f64), f64),
        (dir, over, copy): (Option<PathBuf>, Option<usize>, bool),
        now: Instant,
    ) -> Option<(bool, bool)> {
        let drag = self.drag.as_mut()?;
        let still = !drag.moving;
        drag.moving |= (at.0 - drag.from.0).hypot(at.1 - drag.from.1) > far;
        if drag.moving {
            let dir = dir.filter(|dir| droppable(&drag.paths, dir, copy));
            let folded = (over.and_then(|row| self.tree.nodes().get(row)))
                .filter(|node| node.dir && !node.open && Some(&node.path) == dir.as_ref());
            drag.over = match (folded, drag.over.take()) {
                (Some(node), Some((path, since))) if node.path == path => Some((path, since)),
                (Some(node), _) => Some((node.path.clone(), now)),
                (None, _) => None,
            };
            drag.target = dir;
        }

        Some((drag.moving, still && drag.moving))
    }

    /// Кнопка отпущена (`copy` - с Ctrl): без протяжки нажатая строка раскрывается или
    /// открывается (среди нескольких выделенных - выбирается), после протяжки выделенное ложится
    /// в папку под указателем.
    pub(super) fn released(&mut self, copy: bool, fx: &mut Fx<Files>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        fx.redraw();
        if drag.moving {
            if let Some(dir) = drag.target {
                let paths = drag.paths;
                fx.to(FileOpsMsg::Transfer { paths, dir, copy });
            }
            return;
        }
        let row = drag.row;
        if row < self.tree.nodes().len() {
            if drag.keep {
                self.tree.select(row);
            }
            // мост: Т17в
            fx.legacy("строка дерева", move |app| app.enter(row));
        }
    }

    /// Протяжка строк отменяется; `true` - она шла.
    pub(crate) fn cancel_drag(&mut self) -> bool {
        self.drag.take().is_some_and(|drag| drag.moving)
    }

    /// Шаг прокрутки у края дерева при протяжке со скоростью `speed` строк в секунду к `now`,
    /// не больше `most` секунд; `true` - нужен следующий кадр.
    pub(crate) fn drag_scroll(
        &mut self,
        speed: f64,
        now: Instant,
        (most, page): (f64, f64),
    ) -> bool {
        let Some(drag) = self.drag.as_mut() else {
            return false;
        };
        if speed == 0.0 {
            drag.scrolled = None;
            return false;
        }
        let Some(before) = drag.scrolled.replace(now) else {
            return true;
        };
        let lines = speed * (now - before).as_secs_f64().min(most);
        self.scroller.stop();
        self.tree.scroll(lines, page);

        true
    }
}

impl Files {
    /// Показанные каталоги дерева (корень и раскрытые), в которых лежат пути `paths`.
    pub(crate) fn shown_parents(&self, paths: &[PathBuf]) -> Vec<PathBuf> {
        let tree = self.tree();
        let shown: std::collections::HashSet<&Path> = std::iter::once(tree.root())
            .chain(
                (tree.nodes().iter())
                    .filter(|node| node.open)
                    .map(|node| node.path.as_path()),
            )
            .collect();
        let dirs: std::collections::BTreeSet<PathBuf> = (paths.iter())
            .filter_map(|path| path.parent())
            .filter(|dir| shown.contains(dir))
            .map(Path::to_owned)
            .collect();

        dirs.into_iter().collect()
    }
}

impl Files {
    /// Каталог, в котором создаётся новое: выбранный в дереве каталог, каталог выбранного файла
    /// либо корень проекта.
    pub(super) fn base(&self) -> PathBuf {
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
}
