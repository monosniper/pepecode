//! Команды компонентов файлов: дерево панели (выбор, раскрытие, прокрутка, протяжка строк,
//! показ строки) и действия с файлами (отметки диска, вопросы, имя нового, вырезанное,
//! история отмены).

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Instant,
};

use crate::editor::scroll::WheelInput;
use crate::files::{
    FileOps, Files,
    disk_changes::DiskChange,
    file_moves::{TreeDrag, droppable},
    file_undo::{Record, Step},
    save::Stamp,
};

/// Отпущенные строки дерева.
pub(crate) enum Dropped {
    /// Без протяжки: нажатая строка; `keep` - она была среди нескольких выделенных.
    Click { row: usize, keep: bool },
    /// После протяжки: пути и папка под указателем.
    Moved {
        paths: Vec<PathBuf>,
        target: Option<PathBuf>,
    },
}

/// Что даёт Ctrl+Z в дереве.
pub(crate) enum Undo {
    /// Отмена или повтор уже идут.
    Busy,
    /// Нечего отменять или повторять.
    Empty,
    /// Шаг уносит в корзину папку с несохранёнными правками в файле с этим именем.
    Dirty(PathBuf),
    /// Запись, которую делать.
    Run(Record),
}

impl Files {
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

    /// Ширина, которую панель вернёт при показе.
    pub(crate) fn restore_width(&self) -> f32 {
        self.restore_width
    }

    /// Панель прячется с шириной `width`.
    pub(crate) fn keep_width(&mut self, width: f32) {
        self.restore_width = width;
    }

    /// Показать в дереве `path`: каталоги `dirs` над ним раскроются, строка выберется и
    /// будет видна, как только появится.
    pub(crate) fn seek(&mut self, path: PathBuf, dirs: Vec<PathBuf>) {
        self.unfold.extend(dirs);
        self.tree.choose(path.clone());
        self.found = Some(path.clone());
        self.seek = Some(path);
    }

    /// Строки свёрнутых каталогов, ждущих раскрытия; они больше не ждут.
    pub(crate) fn take_unfolded(&mut self) -> Vec<usize> {
        let nodes = self.tree.nodes();
        let unfold = &mut self.unfold;
        (0..nodes.len())
            .filter(|&row| {
                let node = &nodes[row];
                node.dir && !node.open && unfold.remove(&node.path)
            })
            .collect()
    }

    /// Каталог `dir` прочитан: его строки встают в дерево; `None` - его свернули, иначе
    /// каталоги, которые надо прочитать.
    pub(crate) fn listed(
        &mut self,
        dir: &Path,
        entries: Vec<pepe_core::Entry>,
    ) -> Option<Vec<PathBuf>> {
        self.tree.list(dir, entries)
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

    /// Клавиши переходят к панели (`browsing`) или к редактору; `true` - сменилось.
    pub(crate) fn set_browsing(&mut self, browsing: bool) -> bool {
        if browsing {
            self.found = None;
        }

        std::mem::replace(&mut self.browsing, browsing) != browsing
    }

    /// Колесо над деревом к `now` при странице `page`; `true` - дерево сдвинулось.
    pub(crate) fn wheel(&mut self, wheel: WheelInput, now: Instant, page: f64) -> bool {
        let tree = &mut self.tree;
        (self.scroller).feed(wheel, now, |lines| tree.scroll(lines, page))
    }

    /// Каталог `dir` больше не отслеживается.
    pub(crate) fn unwatch(&mut self, dir: &Path) {
        if let Some(watcher) = &mut self.watcher {
            watcher.unwatch(dir);
        }
    }

    /// Путь `old` переехал в `new`: слежка и раскрытые папки - за ним.
    pub(crate) fn moved(
        &mut self,
        old: &Path,
        new: &Path,
        renamed: impl Fn(&Path) -> Option<PathBuf>,
    ) {
        if let Some(watcher) = &mut self.watcher {
            watcher.moved(old, new);
        }
        let opened: Vec<PathBuf> = (self.tree.nodes().iter())
            .filter(|node| node.open)
            .filter_map(|node| renamed(&node.path))
            .collect();
        self.unfold.extend(opened);
        self.tree.moved(old, new);
    }

    /// Путь `path` выбирается в дереве, когда появится.
    pub(crate) fn choose(&mut self, path: PathBuf) {
        self.tree.choose(path);
    }

    /// Пути `paths` выбираются в дереве, когда появятся.
    pub(crate) fn choose_all(&mut self, paths: Vec<PathBuf>) {
        self.tree.choose_all(paths);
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

    /// Кнопка отпущена над нажатыми строками.
    pub(crate) fn drop_rows(&mut self) -> Option<Dropped> {
        let drag = self.drag.take()?;

        Some(match drag.moving {
            false => Dropped::Click {
                row: drag.row,
                keep: drag.keep,
            },
            true => Dropped::Moved {
                paths: drag.paths,
                target: drag.target,
            },
        })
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

impl FileOps {
    /// Вопрос о перемене файла `path` на диске снят.
    pub(crate) fn forget_disk(&mut self, path: &Path) {
        self.disk.remove(path);
    }

    /// Файл `path` изменился на диске: `change`.
    pub(crate) fn disk_changed(&mut self, path: PathBuf, change: DiskChange) {
        self.disk.insert(path, change);
    }

    /// Перемена файла `path` на диске, о которой ещё не ответили.
    pub(crate) fn disk(&self, path: &Path) -> Option<DiskChange> {
        self.disk.get(path).copied()
    }

    /// Отметка диска файла `path`.
    pub(crate) fn stamp(&self, path: &Path) -> Option<Stamp> {
        self.stamps.get(path).copied()
    }

    /// Отметка диска файла `path`; `None` - забыть.
    pub(crate) fn set_stamp(&mut self, path: &Path, stamp: Option<Stamp>) {
        match stamp {
            Some(stamp) => self.stamps.insert(path.to_owned(), stamp),
            None => self.stamps.remove(path),
        };
    }

    /// Отметка файла `old` переезжает к `new`.
    pub(crate) fn move_stamp(&mut self, old: &Path, new: PathBuf) {
        if let Some(stamp) = self.stamps.remove(old) {
            self.stamps.insert(new, stamp);
        }
    }

    /// Файл `path` пишется с `now`: его перемену на диске слежка не принимает за чужую.
    pub(crate) fn writing(&mut self, path: PathBuf, now: Instant) {
        self.writing.insert(path, now);
    }

    /// Файлы, записанные редактором меньше `own` назад к `now`.
    pub(crate) fn own_writes(
        &mut self,
        now: Instant,
        own: std::time::Duration,
    ) -> HashSet<PathBuf> {
        self.writing
            .retain(|_, &mut at| now.duration_since(at) < own);

        self.writing.keys().cloned().collect()
    }

    /// Выбрана кнопка вопроса о перемене на диске.
    pub(crate) fn answer_on(&mut self, button: Option<usize>) {
        self.answer_at = button;
    }

    /// Новый файл или папка (`folder`) в каталоге `base` либо переименование пути `base`.
    pub(crate) fn name_in(&mut self, base: PathBuf, folder: bool) {
        (self.target, self.folder, self.error) = (base, folder, None);
    }

    /// Каталог нового или путь переименования и папка ли это.
    pub(crate) fn naming(&self) -> (&Path, bool) {
        (&self.target, self.folder)
    }

    /// Ошибка имени под полем.
    pub(crate) fn name_error(&mut self, error: Option<String>) {
        self.error = error;
    }

    /// Ctrl+C и Ctrl+X (`cut`) в дереве: пути запомнены до вставки.
    pub(crate) fn clip(&mut self, paths: Vec<PathBuf>, cut: bool) {
        self.clip = Some((paths, cut));
    }

    /// Ctrl+V: запомненное; вырезанное забывается.
    pub(crate) fn take_clip(&mut self) -> Option<(Vec<PathBuf>, bool)> {
        let (paths, cut) = self.clip.clone()?;
        if cut {
            self.clip = None;
        }

        Some((paths, cut))
    }

    /// Сделано действие `what` с шагами отмены `undo`.
    pub(crate) fn record(&mut self, what: String, undo: Vec<Step>) {
        self.history.record(what, undo);
    }

    /// Ctrl+Z (`back`) и Ctrl+Shift+Z: запись, которую делать; `dirty` - есть ли под путём
    /// несохранённые правки.
    pub(crate) fn pick_undo(&mut self, back: bool, dirty: impl Fn(&Path) -> bool) -> Undo {
        let history = &mut self.history;
        if history.busy {
            return Undo::Busy;
        }
        let stack = match back {
            true => &mut history.undo,
            false => &mut history.redo,
        };
        let Some(record) = stack.pop() else {
            return Undo::Empty;
        };
        let found = record.steps.iter().find_map(|step| match step {
            Step::Trash { path, .. } if dirty(path) => Some(path.clone()),
            _ => None,
        });
        if let Some(path) = found {
            stack.push(record);
            return Undo::Dirty(path);
        }
        history.busy = true;

        Undo::Run(record)
    }

    /// Отмена (`back`) или повтор действия `what` сделаны: несделанные шаги `left` остаются,
    /// обратные `inverse` ложатся в другую историю.
    pub(crate) fn undone(
        &mut self,
        what: &str,
        back: bool,
        (left, inverse): (Vec<Step>, Vec<Step>),
    ) {
        let history = &mut self.history;
        history.busy = false;
        let (same, other) = match back {
            true => (&mut history.undo, &mut history.redo),
            false => (&mut history.redo, &mut history.undo),
        };
        if !left.is_empty() {
            same.push(Record {
                what: what.to_owned(),
                steps: left,
            });
        }
        if !inverse.is_empty() {
            other.push(Record {
                what: what.to_owned(),
                steps: inverse,
            });
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_files_are_pasted_once_and_copied_ones_again() {
        let mut ops = FileOps::default();
        ops.clip(vec![PathBuf::from("/a")], true);
        assert!(ops.take_clip().is_some());
        assert!(ops.take_clip().is_none());
        ops.clip(vec![PathBuf::from("/b")], false);
        assert!(ops.take_clip().is_some());
        assert!(ops.take_clip().is_some());
    }

    #[test]
    fn empty_history_has_nothing_to_undo_or_redo() {
        let mut ops = FileOps::default();
        assert!(matches!(ops.pick_undo(true, |_| false), Undo::Empty));
        assert!(matches!(ops.pick_undo(false, |_| false), Undo::Empty));
    }
}
