//! Состояние панели файлов: дерево проекта, фокус клавиш, прокрутка, ширина спрятанной панели,
//! протяжка строк и каталоги, ждущие раскрытия.

use crate::app::ask::Never;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::{Entry, Tree};

use crate::app::{Fx, Keep, PANEL_WIDTH, Reply};
use crate::chrome::{busy::msg::BusyMsg, notice::msg::NoticeMsg, status::BackgroundWork};
use crate::editor::scroll::Scroller;
use crate::files::file_moves::TreeDrag;
use crate::files::files_panel::read;
use crate::files::msg::FilesMsg;
use crate::files::save::Stamp;
use crate::infra::guard::NOTICE;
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
    /// Кодировки вкладок прошлого сеанса: файл читается в ней.
    // Т1ж: кодировки чтения - `Disk`.
    pub(super) encodings: HashMap<PathBuf, pepe_core::Encoding>,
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

    /// Кодировка, в которой открывается файл `path` вкладки прошлого сеанса; забывается.
    pub(crate) fn resumed_encoding(&mut self, path: &Path) -> Option<pepe_core::Encoding> {
        self.encodings.remove(path)
    }

    /// Кодировки вкладок прошлого сеанса.
    pub(crate) fn resume_encodings(&mut self, encodings: HashMap<PathBuf, pepe_core::Encoding>) {
        self.encodings = encodings;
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
    /// Каталоги, которые читаются: номер чтения и начинало ли оно знак работы.
    listing: HashMap<PathBuf, (u64, bool)>,
    /// Номер последнего чтения каталога.
    reads: u64,
}

impl Default for Files {
    fn default() -> Self {
        Self {
            tree: Tree::new(PathBuf::new()),
            scroller: Scroller::new(Instant::now()),
            restore_width: PANEL_WIDTH,
            drag: None,
            unfold: HashSet::new(),
            seek: None,
            found: None,
            watcher: None,
            listing: HashMap::new(),
            reads: 0,
        }
    }
}

impl Files {
    pub(crate) fn tree(&self) -> &Tree {
        &self.tree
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

/// Задержка над свёрнутой папкой, после которой она раскрывается.
const UNFOLD: Duration = Duration::from_millis(600);
/// Имя срока в трассе.
const UNFOLD_DEADLINE: &str = "раскрытие папки под протяжкой";
/// Имена потоков чтения в трассе.
const LIST_THREAD: &str = "чтение каталога";
const LIST_ALL_THREAD: &str = "чтение каталогов";

impl Files {
    /// Номер нового чтения каталога `dir`: прежнее его чтение устаревает, его знак работы
    /// гаснет.
    fn read_number(&mut self, dir: PathBuf, loud: bool, fx: &mut Fx<Files>) -> u64 {
        self.reads += 1;
        if let Some((_, true)) = self.listing.insert(dir, (self.reads, loud)) {
            let by = fx.by();
            fx.to(BusyMsg::End {
                work: BackgroundWork::Listing,
                by,
            });
        }

        self.reads
    }

    /// Читает каталог `dir` в фоне, ответ - `Listed`; `quiet` - без знака работы, нечитаемый
    /// каталог - пустой.
    fn list(&mut self, dir: PathBuf, quiet: bool, fx: &mut Fx<Files>) {
        let seq = self.read_number(dir.clone(), !quiet, fx);
        if !quiet {
            let by = fx.by();
            fx.to(BusyMsg::Begin {
                work: BackgroundWork::Listing,
                by,
            });
        }
        let lost = FilesMsg::Listed {
            dir: dir.clone(),
            seq,
            entries: Err(NOTICE.to_owned()),
            loud: !quiet,
        };
        let job = move || {
            let entries = match read(&dir) {
                Err(_) if quiet => Ok(Vec::new()),
                read => read.map_err(|error| format!("{}: {error}", dir.display())),
            };
            FilesMsg::Listed {
                dir,
                seq,
                entries,
                loud: !quiet,
            }
        };
        fx.background(LIST_THREAD, job, lost);
    }

    /// Перечитывает каталоги `dirs` одним потоком, молча: каждый приходит своим `Listed`.
    pub(crate) fn list_all(&mut self, dirs: Vec<PathBuf>, fx: &mut Fx<Files>) {
        let reads: Vec<(PathBuf, u64)> = (dirs.into_iter())
            .map(|dir| (dir.clone(), self.read_number(dir, false, fx)))
            .collect();
        let Some((dir, seq)) = reads.first().cloned() else {
            return;
        };
        // ponytail: упавший поток гасит только первое чтение, остальные ждут следующего.
        let lost = FilesMsg::Listed {
            dir,
            seq,
            entries: Err(NOTICE.to_owned()),
            loud: false,
        };
        let job = move |reply: Reply<Files>| {
            let mut reads = reads.into_iter().peekable();
            while let Some((dir, seq)) = reads.next() {
                let entries = Ok(read(&dir).unwrap_or_default());
                let listed = FilesMsg::Listed {
                    dir,
                    seq,
                    entries,
                    loud: false,
                };
                if reads.peek().is_none() {
                    return reply.last(listed);
                }
                reply.send(listed);
            }
        };
        fx.stream(LIST_ALL_THREAD, job, lost, Keep::Detach);
    }

    /// Ответ потока чтения: устаревший отбрасывается, ошибка - в строку статуса, строки - в
    /// дерево.
    fn listed(
        &mut self,
        dir: PathBuf,
        seq: u64,
        entries: Result<Vec<Entry>, String>,
        loud: bool,
        fx: &mut Fx<Files>,
    ) {
        // Каталог прочитали заново или чтения сброшены.
        if self.listing.get(&dir).map(|&(at, _)| at) != Some(seq) {
            return;
        }
        self.listing.remove(&dir);
        if loud {
            let by = fx.by();
            fx.to(BusyMsg::End {
                work: BackgroundWork::Listing,
                by,
            });
        }
        match entries {
            Ok(entries) => self.put(&dir, entries, fx),
            Err(message) if loud => fx.to(NoticeMsg::Fail(message)),
            Err(_) => {}
        }
    }

    /// Строки прочитанного каталога `dir` встают в дерево; свёрнутый, пока читался, - ничего.
    fn put(&mut self, dir: &Path, entries: Vec<Entry>, fx: &mut Fx<Files>) {
        let Some(unread) = self.tree.list(dir, entries) else {
            return;
        };
        for dir in unread {
            self.list(dir, true, fx);
        }
        // Показанный каталог отслеживается: его изменения сразу попадают в дерево.
        self.watch(dir);
        self.unfold(fx);
        // Строк могло стать меньше, чем над областью просмотра дерева.
        self.scroller.stop();
        // мост: Т17а
        fx.legacy("страница дерева", |app| {
            let page = app.tree_page();
            app.parts.files.scroll_rows(0.0, page);
            app.seek_in_tree();
        });
    }

    /// Каталог `dir` прочитан со строками `entries`, как ответ потока.
    #[cfg(test)]
    pub(crate) fn listed_now(&mut self, dir: &Path, entries: Vec<Entry>, fx: &mut Fx<Files>) {
        self.put(dir, entries, fx);
    }

    /// Каталоги, ждущие раскрытия, которые уже есть в дереве, раскрываются и читаются молча.
    pub(crate) fn unfold(&mut self, fx: &mut Fx<Files>) {
        let nodes = self.tree.nodes();
        let unfold = &mut self.unfold;
        let rows: Vec<usize> = (0..nodes.len())
            .filter(|&row| {
                let node = &nodes[row];
                node.dir && !node.open && unfold.remove(&node.path)
            })
            .collect();
        for row in rows {
            if let Some(dir) = self.tree.toggle(row).map(Path::to_owned) {
                self.list(dir, true, fx);
            }
        }
    }
}

impl crate::app::Component for Files {
    const PART: crate::app::Part = crate::app::Part::Files;
    type Msg = FilesMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, fx: &mut Fx<Self>) {
        match msg {
            FilesMsg::List { dir, quiet } => self.list(dir, quiet, fx),
            FilesMsg::Listed {
                dir,
                seq,
                entries,
                loud,
            } => self.listed(dir, seq, entries, loud, fx),
        }
    }

    fn on_fact(&mut self, _: &crate::app::Fact, _: &mut crate::app::Cx, _: &mut Fx<Self>) {}

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    /// Раскрытие свёрнутой папки, над которой простоял указатель с протянутыми строками.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        let drag = self.drag.as_ref().filter(|drag| drag.moving)?;

        (drag.over.as_ref()).map(|(_, since)| (*since + UNFOLD, UNFOLD_DEADLINE))
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, fx: &mut Fx<Self>) {
        let Some((path, _)) = (self.drag.as_mut()).and_then(|drag| drag.over.take()) else {
            return;
        };
        let row = (self.tree.nodes().iter()).position(|node| node.path == path);
        if let Some(dir) = row.and_then(|row| self.tree.toggle(row).map(Path::to_owned)) {
            self.list(dir, false, fx);
        }
        fx.redraw();
    }

    /// Протяжка строк и чтения каталогов отменяются; корень и дерево остаются.
    fn reset_after_panic(&mut self) {
        (self.drag, self.seek) = (None, None);
        self.listing.clear();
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

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::chrome::{busy::Busy, notice::Notice, status::BackgroundWork};
    use crate::files::Files;

    /// Проект со свёрнутым каталогом; клавиши у дерева, каталог раскрыт, его чтение ждёт.
    fn reading(steps: impl Fn(&mut Harness)) -> Harness {
        scenario!(
            Files,
            scene: |s: Scene| s.project(&[("src/a.txt", "а"), ("b.txt", "б")]),
            steps: |h| {
                h.key("Alt+1");
                h.key("Down");
                h.key("Right");
                steps(h);
            },
        )
    }

    #[test]
    fn reset_after_panic_drops_reads_and_their_work() {
        let h = reading(|h| {
            h.panic_in(Part::Files, Step::Msg("Listed"));
            h.run(Part::Files, super::LIST_THREAD);
        });
        assert!(!h.view::<Busy>().has(BackgroundWork::Listing));
        // Корень и дерево целы; каталог раскрыт без строк.
        let files: &Files = h.view();
        assert_eq!(files.tree().nodes().len(), 2);
        assert!(files.listing.is_empty());
        h.copies_agree();
    }

    #[test]
    fn lost_read_fails_into_the_status_and_ends_its_work() {
        let h = reading(|h| h.lose(Part::Files, super::LIST_THREAD));
        assert!(!h.view::<Busy>().has(BackgroundWork::Listing));
        let notice = h.view::<Notice>().text();
        assert_eq!(notice, Some(crate::infra::guard::NOTICE));
        assert!(h.view::<Files>().listing.is_empty());
    }
}
