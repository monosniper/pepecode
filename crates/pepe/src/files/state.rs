//! Состояние панели файлов: дерево проекта, прокрутка, протяжка строк и каталоги, ждущие
//! раскрытия.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::{Entry, Tree};

use crate::app::ask::{PartAnswer, Pending};
use crate::app::{Cx, Fact, Fx, Keep, Reply, WindowOp};
use crate::chrome::{busy::msg::BackgroundWork, busy::msg::BusyMsg, notice::msg::NoticeMsg};
use crate::editor::scroll::Scroller;
use crate::files::file_moves::TreeDrag;
use crate::files::files_panel::SEEK_LEAD;
use crate::files::msg::FilesMsg;
use crate::infra::guard::NOTICE;
use crate::layout::msg::LayoutMsg;
use crate::platform::Watcher;
use pepe_lib::files::file_ops::read;

#[derive(Debug)]
pub(crate) struct Files {
    /// Дерево файлов проекта; с пустым корнем проект не открыт и показан стартовый экран.
    pub(super) tree: Tree,
    /// Доезд и инерция прокрутки дерева.
    pub(super) scroller: Scroller,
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
    /// Открытые файлы: каталог без них, свёрнутый в дереве, больше не отслеживается.
    pub(super) opened: HashSet<PathBuf>,
    /// На месте дерева список строки ввода.
    pub(super) hits_shown: bool,
    /// Шаг доезда прокрутки дерева: следующий кадр.
    glide: Option<Instant>,
    /// Меню строк, ждущие ответа, есть ли что вставить: файл ли строка и точка меню.
    pub(super) asked: Pending<(bool, (f64, f64))>,
    /// Пути отмеченных строк, ждущие записи в буфер обмена: строкой статуса, когда записаны.
    pub(super) copying: Pending<String>,
}

impl Default for Files {
    fn default() -> Self {
        Self {
            tree: Tree::new(PathBuf::new()),
            scroller: Scroller::new(Instant::now()),
            drag: None,
            unfold: HashSet::new(),
            seek: None,
            found: None,
            watcher: None,
            listing: HashMap::new(),
            reads: 0,
            opened: HashSet::new(),
            hits_shown: false,
            glide: None,
            asked: Pending::default(),
            copying: Pending::default(),
        }
    }
}

impl Files {
    /// Слежка за диском запущена: первым она следит за корнем проекта и его `.git`.
    fn start_watching(&mut self, mut watcher: Watcher) {
        watcher.watch(self.tree.root());
        if self.has_project() {
            watcher.watch(&self.tree.root().join(".git"));
        }
        self.watcher = Some(watcher);
    }

    /// Шаг доезда прокрутки дерева в момент `now`; `true` - доезд ещё идёт.
    fn animate_scroll(&mut self, now: Instant, page: f64) -> bool {
        let tree = &mut self.tree;
        self.scroller.animate(now, |lines| tree.scroll(lines, page))
    }
}

/// Задержка над свёрнутой папкой, после которой она раскрывается.
const UNFOLD: Duration = Duration::from_millis(600);
/// Шаг прокрутки дерева у края при протяжке строк и доезда прокрутки.
const EDGE_STEP: Duration = Duration::from_millis(16);
/// Имена сроков в трассе.
const UNFOLD_DEADLINE: &str = "раскрытие папки под протяжкой";
const EDGE_DEADLINE: &str = "прокрутка дерева у края";
const GLIDE_DEADLINE: &str = "доезд дерева";
/// Имена потоков чтения в трассе.
const LIST_THREAD: &str = "чтение каталога";
const LIST_ALL_THREAD: &str = "чтение каталогов";

/// Знак работы чтения каталогов: `on` - чтение пошло, иначе кончилось.
fn listing(on: bool, fx: &mut Fx<Files>) {
    let (work, by) = (BackgroundWork::Listing, fx.by());
    match on {
        true => fx.to(BusyMsg::Begin { work, by }),
        false => fx.to(BusyMsg::End { work, by }),
    }
}

impl Files {
    /// Номер нового чтения каталога `dir`: прежнее его чтение устаревает, его знак работы
    /// гаснет.
    fn read_number(&mut self, dir: PathBuf, loud: bool, fx: &mut Fx<Files>) -> u64 {
        self.reads += 1;
        if let Some((_, true)) = self.listing.insert(dir, (self.reads, loud)) {
            listing(false, fx);
        }

        self.reads
    }

    /// Читает каталог `dir` в фоне, ответ - `Listed`; `quiet` - без знака работы, нечитаемый
    /// каталог - пустой.
    pub(super) fn list(&mut self, dir: PathBuf, quiet: bool, fx: &mut Fx<Files>) {
        let seq = self.read_number(dir.clone(), !quiet, fx);
        if !quiet {
            listing(true, fx);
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
    /// дерево с `page` строк на панель.
    fn listed(
        &mut self,
        dir: PathBuf,
        (seq, loud): (u64, bool),
        entries: Result<Vec<Entry>, String>,
        page: f64,
        fx: &mut Fx<Files>,
    ) {
        // Каталог прочитали заново или чтения сброшены.
        if self.listing.get(&dir).map(|&(at, _)| at) != Some(seq) {
            return;
        }
        self.listing.remove(&dir);
        if loud {
            listing(false, fx);
        }
        match entries {
            Ok(entries) => self.put(&dir, entries, page, fx),
            Err(message) if loud => fx.to(NoticeMsg::Fail(message)),
            Err(_) => {}
        }
    }

    /// Строки прочитанного каталога `dir` встают в дерево с `page` строк на панель; свёрнутый,
    /// пока читался, - ничего.
    fn put(&mut self, dir: &Path, entries: Vec<Entry>, page: f64, fx: &mut Fx<Files>) {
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
        self.tree.scroll(0.0, page);
        // Строка, которую показывают в дереве, появилась: дерево прокручивается к ней.
        if self.seek_reached() {
            self.tree.reveal(page, SEEK_LEAD);
        }
    }

    /// Открыт проект `root`: прежний закрывается, панель файлов показана, корень читается,
    /// заголовок окна - имя проекта.
    fn open(&mut self, root: PathBuf, fx: &mut Fx<Files>) {
        if self.has_project() {
            fx.fact(Fact::ProjectClosing);
        }
        // Чтения каталогов прежнего проекта устарели: их знаки работы гаснут.
        let loud = self.listing.drain().filter(|(_, (_, loud))| *loud);
        loud.for_each(|_| listing(false, fx));
        self.open_project(root.clone());
        fx.to(LayoutMsg::ShowPanel);
        fx.to(FilesMsg::List {
            dir: root.clone(),
            quiet: false,
        });
        fx.window(WindowOp::Title(self.title()));
        fx.fact(Fact::ProjectOpened(root));
    }

    /// Прошлый сеанс: спрятанная в нём панель прячется, каталоги раскроются, как только
    /// появятся в дереве.
    fn resume(&mut self, dirs: Vec<PathBuf>, hidden: bool, cx: &Cx, fx: &mut Fx<Files>) {
        if hidden && cx.split.panel != 0.0 {
            fx.to(LayoutMsg::FlipPanel);
        }
        self.unfold = dirs.into_iter().collect();
        self.unfold(fx);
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
    type Answer = PartAnswer;

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            FilesMsg::List { dir, quiet } => self.list(dir, quiet, fx),
            FilesMsg::Listed {
                dir,
                seq,
                entries,
                loud,
            } => {
                let page = crate::frame::derive::tree_page(&cx.geometry, self.has_project());
                self.listed(dir, (seq, loud), entries, page, fx);
            }
            FilesMsg::OpenProject(root) => self.open(root, fx),
            FilesMsg::Watch(watcher) => self.start_watching(watcher),
            FilesMsg::Keep { asker } => fx.answer(asker, PartAnswer::Part(self.session_part())),
            FilesMsg::Resume { dirs, hidden } => self.resume(dirs, hidden, cx, fx),
            // На месте дерева список: спрятанная панель показывается.
            FilesMsg::Listing(shown) => {
                self.hits_shown = shown;
                if shown {
                    fx.to(LayoutMsg::ShowPanel);
                }
            }
            msg => self.input(msg, cx, fx),
        }
    }

    /// Каталог открытого текста отслеживается: изменения файла на диске сразу доходят до
    /// вкладки; каталог закрытого текста без других открытых - больше нет. Сменилась ветка,
    /// потеряны события диска, окно получило фокус - дерево перечитывается; путь появился или
    /// пропал - его показанный каталог.
    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Reset(part) => {
                self.asked.forget(*part);
                self.copying.forget(*part);
            }
            // Всё на диске могло смениться (ветка, потеря событий, работа вне окна): корень и
            // раскрытые каталоги - заново.
            Fact::Resync | Fact::Focused(true) | Fact::DiskChanged(_, true)
                if self.has_project() =>
            {
                let open = (self.tree.nodes().iter()).filter(|node| node.open);
                let dirs = std::iter::once(self.tree.root().to_owned())
                    .chain(open.map(|node| node.path.clone()))
                    .collect();
                self.list_all(dirs, fx);
            }
            // Путь появился или пропал: показанный каталог с ним - заново.
            Fact::DiskChanged(batch, false) if !batch.foreign.is_empty() => {
                let dirs = self.shown_parents(&batch.moved);
                self.list_all(dirs, fx);
            }
            Fact::Opened(doc) => {
                self.opened.insert(doc.path.clone());
                if let Some(dir) = doc.path.parent() {
                    self.watch(dir);
                }
            }
            Fact::Moved(old, new) => self.moved(old, new),
            Fact::Resynced(state) => {
                self.opened = state.docs.iter().map(|doc| doc.path.clone()).collect();
                for dir in state.docs.iter().filter_map(|doc| doc.path.parent()) {
                    self.watch(dir);
                }
            }
            Fact::Closed {
                path,
                dir_still_open,
                ..
            } => {
                self.opened.remove(path);
                if let Some(dir) = path.parent().filter(|_| !*dir_still_open) {
                    self.unwatch(dir);
                }
            }
            Fact::Frame => {
                let page = crate::frame::derive::tree_page(&cx.geometry, self.has_project());
                let gliding = self.animate_scroll(cx.now, page);
                self.glide = gliding.then(|| cx.now + EDGE_STEP);
            }
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        let moving = self.drag.as_ref().is_some_and(|drag| drag.moving);
        match moving {
            true => crate::app::Layers::default().with(crate::app::Layer::Drag),
            false => crate::app::Layers::default(),
        }
    }

    fn waits_on(&self, part: crate::app::Part) -> bool {
        self.asked.waits_on(part) || self.copying.waits_on(part)
    }

    fn replay(&self, fx: &mut Fx<Self>) {
        if self.has_project() {
            fx.fact(Fact::ProjectOpened(self.tree.root().to_owned()));
        }
    }

    /// Раскрытие свёрнутой папки, над которой простоял указатель с протянутыми строками; шаг
    /// прокрутки у края при протяжке; доезд прокрутки - следующий кадр.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        let glide = self.glide.map(|at| (at, GLIDE_DEADLINE));
        let Some(drag) = self.drag.as_ref().filter(|drag| drag.moving) else {
            return glide;
        };
        let unfold = (drag.over.as_ref()).map(|(_, since)| (*since + UNFOLD, UNFOLD_DEADLINE));
        let edge = (drag.scrolled.filter(|_| drag.edge.is_some()))
            .map(|at| (at + EDGE_STEP, EDGE_DEADLINE));

        [glide, unfold, edge].into_iter().flatten().min()
    }

    fn on_deadline(&mut self, now: Instant, cx: &mut Cx, fx: &mut Fx<Self>) {
        if self.glide.take_if(|at| *at <= now).is_some() {
            fx.redraw();
        }
        self.edge_scrolled(now, cx, fx);
        let due = |drag: &&mut TreeDrag| {
            drag.over
                .as_ref()
                .is_some_and(|(_, at)| *at + UNFOLD <= now)
        };
        let Some((path, _)) = (self.drag.as_mut().filter(due)).and_then(|drag| drag.over.take())
        else {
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
        (self.drag, self.seek, self.glide) = (None, None, None);
        self.listing.clear();
        (self.asked, self.copying) = (Pending::default(), Pending::default());
    }
}

#[cfg(test)]
impl Files {
    /// Номер идущего чтения каталога `dir`.
    pub(crate) fn reading(&self, dir: &Path) -> Option<u64> {
        self.listing.get(dir).map(|&(seq, _)| seq)
    }
}

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::chrome::{busy::Busy, busy::msg::BackgroundWork, notice::Notice};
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
