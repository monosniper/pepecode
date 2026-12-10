//! Перенос и копирование файлов и папок: один путь для перетаскивания, вырезать/копировать/
//! вставить, пунктов меню и переименования. Занятые имена проверяются и разрешаются окошком,
//! работа с диском - в фоне.

use crate::files::Files;
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use crate::paint::{self, Target, Zone};
use crate::text::{Phrase, Text, t};
use crate::{
    app::App,
    chrome::status::BackgroundWork,
    editor::{layout::layout, layout::scale},
    files::{
        file_ops::FileOpResult,
        file_undo::{Step, mark},
    },
};

/// Сдвиг призрака перетаскиваемых строк от указателя при масштабе 1.
pub(crate) const GHOST_SHIFT: f32 = 12.0;
/// Задержка над свёрнутой папкой, после которой она раскрывается.
const UNFOLD: Duration = Duration::from_millis(600);
/// Наибольший учитываемый шаг прокрутки у края, в секундах.
const SCROLL_STEP: f64 = 0.05;

/// Строки дерева, нажатые мышью: их можно протянуть в папку.
pub(crate) struct TreeDrag {
    /// Нажатая строка и точка окна, где её нажали.
    row: usize,
    from: (f64, f64),
    /// Нажатая строка была среди нескольких выделенных: одна она выбирается при отпускании
    /// без протяжки.
    keep: bool,
    /// Указатель ушёл от точки нажатия дальше порога: идёт протяжка.
    pub(crate) moving: bool,
    paths: Vec<PathBuf>,
    /// Папка, в которую ляжет бросок.
    target: Option<PathBuf>,
    /// Свёрнутая папка под указателем и с какого времени.
    over: Option<(PathBuf, Instant)>,
    /// Время прошлого шага прокрутки у края.
    scrolled: Option<Instant>,
}

/// Что делать с занятым или свободным местом назначения.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum CollisionPolicy {
    /// Место свободно (по проверке).
    Free,
    /// Место занято: спросить.
    Taken,
    /// Лечь под свободным именем копии ("имя копия.ext").
    Copy,
    /// Убрать занявшее в корзину и лечь на его место.
    Replace,
    Skip,
}

/// Один путь: откуда, куда и что делать с местом назначения.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Job {
    pub(crate) from: PathBuf,
    pub(crate) to: PathBuf,
    pub(crate) take: CollisionPolicy,
}

/// Перенос или копирование путей.
#[derive(Debug)]
pub struct Transfer {
    pub(crate) copy: bool,
    pub(crate) jobs: Vec<Job>,
}

impl Transfer {
    /// Первый путь, о занятом месте которого надо спросить.
    pub(crate) fn taken(&self) -> Option<usize> {
        self.jobs
            .iter()
            .position(|job| job.take == CollisionPolicy::Taken)
    }

    /// Сколько занятых мест ещё не решено.
    pub(crate) fn left(&self) -> usize {
        self.jobs
            .iter()
            .filter(|job| job.take == CollisionPolicy::Taken)
            .count()
    }

    /// Ответ `take` о первом занятом месте; с `all` - и обо всех остальных.
    pub(crate) fn answer(&mut self, take: CollisionPolicy, all: bool) {
        let taken = self
            .jobs
            .iter_mut()
            .filter(|job| job.take == CollisionPolicy::Taken);
        for job in taken.take(if all { usize::MAX } else { 1 }) {
            job.take = take;
        }
    }
}

/// Куда лягут `from` при переносе или копировании (`copy`) в папку `dir`. Путь внутри другого
/// из `from` идёт вместе с ним; перенос туда, где путь уже лежит, ничего не делает, копия туда
/// же ложится под именем копии. `Err` - папку несут в неё саму или в её подпапку.
pub(crate) fn plan(from: &[PathBuf], dir: &Path, copy: bool) -> Result<Vec<Job>, &'static str> {
    let tops = from.iter().filter(|path| {
        !from
            .iter()
            .any(|other| other != *path && path.starts_with(other))
    });
    let mut jobs = Vec::new();
    for path in tops {
        if dir.starts_with(path) {
            return Err(match copy {
                true => t(Text::CannotCopyIntoItself),
                false => t(Text::CannotMoveIntoItself),
            });
        }
        let Some(name) = path.file_name() else {
            continue;
        };
        let to = dir.join(name);
        let take = match (to == *path, copy) {
            (true, false) => continue,
            (true, true) => CollisionPolicy::Copy,
            (false, _) => CollisionPolicy::Free,
        };
        jobs.push(Job {
            from: path.clone(),
            to,
            take,
        });
    }

    Ok(jobs)
}

/// Имя `number`-й копии файла или папки `name`: "имя копия.ext", "имя копия 2.ext".
pub(crate) fn copy_name(name: &str, dir: bool, number: usize) -> String {
    let stem = name
        .rfind('.')
        .filter(|&dot| dot > 0 && !dir)
        .unwrap_or(name.len());
    let (stem, ext) = name.split_at(stem);

    Phrase::CopyName { stem, ext, number }.to_string()
}

/// Первое свободное на диске имя копии для `to`.
fn free_copy(to: &Path, dir: bool) -> PathBuf {
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    (1..)
        .map(|number| to.with_file_name(copy_name(&name, dir, number)))
        .find(|path| path.symlink_metadata().is_err())
        .expect("имена копий не кончаются")
}

/// Проверка мест назначения на диске: занятое помечается вопросом.
fn check(mut jobs: Vec<Job>) -> Vec<Job> {
    for job in &mut jobs {
        if job.take == CollisionPolicy::Free && job.to.symlink_metadata().is_ok() {
            job.take = CollisionPolicy::Taken;
        }
    }

    jobs
}

/// Копия `from` в `to` со всем содержимым; ссылка копируется ссылкой.
fn copy_all(from: &Path, to: &Path) -> io::Result<()> {
    let kind = from.symlink_metadata()?.file_type();
    if kind.is_symlink() {
        return crate::platform::symlink(fs::read_link(from)?, to);
    }
    if !kind.is_dir() {
        return fs::copy(from, to).map(|_| ());
    }
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        copy_all(&entry.path(), &to.join(entry.file_name()))?;
    }

    Ok(())
}

/// Переносит `from` в `to`: переименованием, а между файловыми системами - копией и удалением.
pub(crate) fn move_one(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            copy_all(from, to)?;
            match from.symlink_metadata()?.is_dir() {
                true => fs::remove_dir_all(from),
                false => fs::remove_file(from),
            }
        }
        done => done,
    }
}

/// Делает путь `job`; `Ok(None)` - пропущен, иначе - куда он лёг. Шаги отмены сделанного
/// дописываются в `undo` в обратном порядке.
fn transfer_one(job: &Job, copy: bool, undo: &mut Vec<Step>) -> Result<Option<PathBuf>, String> {
    let dir = job.from.is_dir();
    let to = match job.take {
        CollisionPolicy::Skip | CollisionPolicy::Taken => return Ok(None),
        CollisionPolicy::Copy => free_copy(&job.to, dir),
        CollisionPolicy::Replace => {
            if let Some(id) = crate::platform::trash(&job.to)? {
                undo.push(Step::Restore {
                    path: job.to.clone(),
                    id,
                });
            }
            job.to.clone()
        }
        CollisionPolicy::Free => job.to.clone(),
    };
    // Место, занятое после проверки, не затирается.
    if to.symlink_metadata().is_ok() {
        return Err(Phrase::Exists(&crate::infra::util::name(&to)).to_string());
    }
    let done = match copy {
        true => copy_all(&job.from, &to),
        false => move_one(&job.from, &to),
    };
    done.map_err(|error| {
        let name = crate::infra::util::name(&job.from);
        match error.kind() {
            io::ErrorKind::PermissionDenied => Phrase::NoRights(&name).to_string(),
            _ => format!("{name}: {error}"),
        }
    })?;
    undo.push(match copy {
        true => Step::Trash {
            path: to.clone(),
            mark: mark(&to),
        },
        false => Step::Move {
            from: to.clone(),
            to: job.from.clone(),
        },
    });

    Ok(Some(to))
}

/// Папка, в которую ляжет бросок над `hot` в части окна `zone`: папка строки (у файла - его
/// папка), над остальной панелью - корень проекта.
fn drop_dir(tree: &pepe_core::Tree, hot: Target, zone: Zone) -> Option<PathBuf> {
    match hot {
        Target::Row(row) => {
            let node = tree.nodes().get(row)?;
            match node.dir {
                true => Some(node.path.clone()),
                false => node.path.parent().map(Path::to_owned),
            }
        }
        _ if zone == Zone::Panel => Some(tree.root().to_owned()),
        _ => None,
    }
}

/// Бросок `paths` в папку `dir` что-то сделает.
fn droppable(paths: &[PathBuf], dir: &Path, copy: bool) -> bool {
    plan(paths, dir, copy).is_ok_and(|jobs| !jobs.is_empty())
}

impl App {
    /// Нажатие строки `row` без Ctrl и Shift: строка выбирается (среди нескольких выделенных -
    /// при отпускании), выделенное можно протянуть; каталог и файл открываются при отпускании.
    pub(crate) fn press_row(&mut self, row: usize) {
        let keep = self.files.tree.is_marked(row) && self.files.tree.marked().len() > 1;
        if !keep {
            self.files.tree.select(row);
        }
        let paths = (self.files.tree.marked().iter())
            .map(|node| node.path.clone())
            .collect();
        self.files.drag = Some(TreeDrag {
            row,
            from: (self.mouse.window().x, self.mouse.window().y),
            keep,
            moving: false,
            paths,
            target: None,
            over: None,
            scrolled: None,
        });
    }

    /// Нажатые строки идут за указателем: дальше порога начинается протяжка, папка броска
    /// следует за указателем.
    pub(crate) fn pull_tree(&mut self) {
        let Some(mut drag) = self.files.drag.take() else {
            return;
        };
        let at = self.mouse.window();
        let far = self.surface.as_ref().map_or(1.0, |surface| {
            f64::from(scale(surface.window(), self.split)) * crate::editor::panes::TAB_DRAG_START
        });
        let still = !drag.moving;
        drag.moving |= (at.x - drag.from.0).hypot(at.y - drag.from.1) > far;
        if drag.moving {
            let copy = self.mouse.modifiers().control_key();
            let dir = drop_dir(
                &self.files.tree,
                self.mouse.hovered_target(),
                self.mouse.zone(),
            )
            .filter(|_| !self.find.listing())
            .filter(|dir| droppable(&drag.paths, dir, copy));
            let folded = match self.mouse.hovered_target() {
                Target::Row(row) => (self.files.tree.nodes().get(row))
                    .filter(|node| node.dir && !node.open && Some(&node.path) == dir.as_ref()),
                _ => None,
            };
            drag.over = match (folded, drag.over.take()) {
                (Some(node), Some((path, since))) if node.path == path => Some((path, since)),
                (Some(node), _) => Some((node.path.clone(), Instant::now())),
                (None, _) => None,
            };
            drag.target = dir;
            self.redraw();
        }
        let begun = still && drag.moving;
        self.files.drag = Some(drag);
        if begun {
            self.update_cursor_icon();
        }
    }

    /// Отпускание кнопки: без протяжки нажатая строка раскрывается или открывается, после
    /// протяжки выделенное ложится в папку под указателем; с Ctrl - копией.
    pub(crate) fn drop_tree(&mut self) {
        let Some(drag) = self.files.drag.take() else {
            return;
        };
        if !drag.moving {
            if drag.row < self.files.tree.nodes().len() {
                if drag.keep {
                    self.files.tree.select(drag.row);
                }
                self.enter(drag.row);
            }
            return self.redraw();
        }
        self.update_cursor_icon();
        self.redraw();
        if let Some(dir) = drag.target {
            self.transfer(drag.paths, dir, self.mouse.modifiers().control_key());
        }
    }

    /// Esc или уход указателя из окна: протяжка строк отменяется, ничего не переносится.
    pub(crate) fn cancel_tree_drag(&mut self) -> bool {
        let moving = self.files.drag.take().is_some_and(|drag| drag.moving);
        if moving {
            self.update_cursor_icon();
            self.redraw();
        }

        moving
    }

    /// Шаг прокрутки дерева, пока при протяжке строк указатель у верхнего или нижнего края
    /// дерева. Возвращает, нужен ли следующий кадр.
    pub(crate) fn tree_drag_scroll(&mut self, now: Instant) -> bool {
        let Some(surface) = self.surface.as_ref().filter(|_| self.files.tree_dragging()) else {
            return false;
        };
        let window = surface.window();
        let scale = scale(window, self.split);
        let panel = layout(window, self.split).panel;
        let row = f64::from(paint::row_height(scale) as u32);
        let page = self.tree_page();
        let top = (panel.top + self.head_height(scale)) as f64;
        let (x, y) = (self.mouse.window().x, self.mouse.window().y - top);
        let inside = (panel.left as f64..(panel.left + panel.width) as f64).contains(&x);
        let speed = match inside {
            true => crate::editor::pointer::drag_speed(y, row, page * row - row, row),
            false => 0.0,
        };
        let Some(drag) = self.files.drag.as_mut() else {
            return false;
        };
        if speed == 0.0 {
            drag.scrolled = None;
            return false;
        }
        let Some(before) = drag.scrolled.replace(now) else {
            return true;
        };
        let lines = speed * (now - before).as_secs_f64().min(SCROLL_STEP);
        self.files.scroller.stop();
        self.files.tree.scroll(lines, page);

        true
    }

    /// Ctrl+C и Ctrl+X (`cut`) в дереве: выделенное запоминается до вставки.
    pub(crate) fn clip_files(&mut self, cut: bool) {
        let paths: Vec<PathBuf> = (self.files.tree.marked().iter())
            .map(|node| node.path.clone())
            .collect();
        if paths.is_empty() {
            return;
        }
        let count = paths.len();
        self.file_ops.clip = Some((paths, cut));
        let paste = self.painter.key(pepe_ui::keys::Act::EditPaste);
        let clipped = Phrase::Clipped {
            cut,
            count,
            paste: &paste,
        };
        self.show_notice(clipped.to_string());
    }

    /// Ctrl+V в дереве: скопированное ложится копией, вырезанное переносится в выбранную
    /// папку (папку выбранного файла, корень).
    pub(crate) fn paste_files(&mut self) {
        let Some((paths, cut)) = self.file_ops.clip.clone() else {
            let nothing = Phrase::NothingToPaste {
                copy: &self.painter.key(pepe_ui::keys::Act::EditCopy),
                cut: &self.painter.key(pepe_ui::keys::Act::EditCut),
            };
            return self.show_notice(nothing.to_string());
        };
        if cut {
            self.file_ops.clip = None;
        }
        let dir = self.files.base();
        self.transfer(paths, dir, !cut);
    }

    /// Переносит или копирует (`copy`) пути `from` в папку `dir`: перетаскивание, вставка и
    /// пункты меню.
    pub(crate) fn transfer(&mut self, from: Vec<PathBuf>, dir: PathBuf, copy: bool) {
        match plan(&from, &dir, copy) {
            Err(refusal) => self.show_notice(refusal.into()),
            Ok(jobs) if jobs.is_empty() => {}
            Ok(jobs) => self.relocate(Transfer { copy, jobs }),
        }
    }

    /// Проверяет места назначения в фоне; итог приходит событием `FileOpResult::DestinationsChecked`.
    pub(crate) fn relocate(&mut self, transfer: Transfer) {
        let Transfer { copy, jobs } = transfer;
        self.file(move || {
            Ok(FileOpResult::DestinationsChecked(Transfer {
                copy,
                jobs: check(jobs),
            }))
        });
    }

    /// Места проверены или о занятом ответили: следующий вопрос о занятом месте, когда
    /// вопросов нет - работа в фоне.
    pub(crate) fn proceed(&mut self, transfer: Transfer) {
        if transfer.taken().is_some() {
            return self.ask_taken(transfer);
        }
        self.begin(match transfer.copy {
            true => BackgroundWork::Copying,
            false => BackgroundWork::Moving,
        });
        let Transfer { copy, jobs } = transfer;
        self.file(move || {
            let (mut pairs, mut failed, mut undo) = (Vec::new(), Vec::new(), Vec::new());
            for job in &jobs {
                match transfer_one(job, copy, &mut undo) {
                    Ok(Some(to)) => pairs.push((job.from.clone(), to)),
                    Ok(None) => {}
                    Err(error) => failed.push(error),
                }
            }

            undo.reverse();
            Ok(FileOpResult::Transferred {
                copy,
                pairs,
                failed,
                undo,
            })
        });
    }
}

impl Files {
    /// Идёт протяжка строк дерева.
    pub(crate) fn tree_dragging(&self) -> bool {
        self.drag.as_ref().is_some_and(|drag| drag.moving)
    }
    /// Строка папки броска для отрисовки.
    pub(crate) fn drop_row(&self) -> Option<usize> {
        let drag = self.drag.as_ref().filter(|drag| drag.moving)?;
        let target = drag.target.as_ref()?;

        self.tree
            .nodes()
            .iter()
            .position(|node| node.path == *target)
    }
    /// Призрак протяжки: имя первой строки и число строк.
    pub(crate) fn tree_ghost(&self) -> Option<(String, usize)> {
        let drag = self.drag.as_ref().filter(|drag| drag.moving)?;
        let first = drag.paths.first()?;

        Some((crate::infra::util::name(first), drag.paths.len()))
    }
}

impl crate::app::Component for crate::files::Files {
    fn name(&self) -> &'static str {
        "files"
    }

    /// Раскрытие свёрнутой папки, над которой простоял указатель с протянутыми строками.
    fn next_deadline(&self) -> Option<Instant> {
        let drag = self.drag.as_ref().filter(|drag| drag.moving)?;

        drag.over.as_ref().map(|(_, since)| *since + UNFOLD)
    }

    fn on_deadline(&mut self, _: Instant, fx: &mut crate::app::Effects) {
        let Some((path, _)) = (self.drag.as_mut()).and_then(|drag| drag.over.take()) else {
            return;
        };
        let row = (self.tree.nodes().iter()).position(|node| node.path == path);
        if let Some(dir) = row.and_then(|row| self.tree.toggle(row)) {
            fx.push(crate::app::Effect::ListDir(dir.to_owned()));
        }
        fx.redraw();
    }

    /// Протяжка строк отменяется.
    fn reset_after_panic(&mut self, fx: &mut crate::app::Effects) {
        (self.drag, self.seek) = (None, None);
        fx.redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::FileEvent;
    use crate::infra::util::TempDir;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn plan_refuses_a_folder_into_itself_and_skips_what_is_already_there() {
        let into_self = plan(&paths(&["/p/src"]), Path::new("/p/src/app"), false);
        assert_eq!(into_self, Err("папку нельзя перенести в неё саму"));
        assert!(plan(&paths(&["/p/src"]), Path::new("/p/src"), true).is_err());
        // Перенос туда же - ничего, копия туда же - под именем копии.
        assert_eq!(
            plan(&paths(&["/p/a.rs"]), Path::new("/p"), false),
            Ok(vec![])
        );
        let copied = plan(&paths(&["/p/a.rs"]), Path::new("/p"), true).unwrap();
        assert_eq!(copied[0].take, CollisionPolicy::Copy);
        // Путь внутри другого выделенного идёт вместе с ним; похожее имя - не внутри.
        let jobs = plan(
            &paths(&["/p/src", "/p/src/a.rs", "/p/srcx"]),
            Path::new("/q"),
            false,
        );
        let to: Vec<PathBuf> = jobs.unwrap().into_iter().map(|job| job.to).collect();
        assert_eq!(to, paths(&["/q/src", "/q/srcx"]));
    }

    #[test]
    fn copy_names_go_before_the_extension() {
        assert_eq!(copy_name("a.rs", false, 1), "a копия.rs");
        assert_eq!(copy_name("a.tar.gz", false, 2), "a.tar копия 2.gz");
        assert_eq!(copy_name(".env", false, 1), ".env копия");
        assert_eq!(copy_name("v1.2", true, 3), "v1.2 копия 3");
    }

    #[test]
    fn answers_go_to_one_or_all_taken_places() {
        let job = |take| Job {
            from: "/a".into(),
            to: "/b".into(),
            take,
        };
        let mut transfer = Transfer {
            copy: false,
            jobs: vec![
                job(CollisionPolicy::Free),
                job(CollisionPolicy::Taken),
                job(CollisionPolicy::Taken),
            ],
        };
        assert_eq!((transfer.taken(), transfer.left()), (Some(1), 2));
        transfer.answer(CollisionPolicy::Skip, false);
        assert_eq!((transfer.taken(), transfer.left()), (Some(2), 1));
        transfer.answer(CollisionPolicy::Replace, true);
        assert_eq!(transfer.taken(), None);
        assert_eq!(transfer.jobs[2].take, CollisionPolicy::Replace);
    }

    #[test]
    fn disk_work_moves_copies_and_keeps_both() {
        let dir = TempDir::new("moves");
        let (src, dst) = (dir.join("src"), dir.join("dst"));
        fs::create_dir_all(src.join("inner")).unwrap();
        fs::write(src.join("inner/a.rs"), "a").unwrap();
        fs::create_dir(&dst).unwrap();
        fs::write(dst.join("a.rs"), "old").unwrap();
        // Копия папки со всем содержимым.
        let jobs = check(plan(std::slice::from_ref(&src), &dst, true).unwrap());
        assert_eq!(jobs[0].take, CollisionPolicy::Free);
        assert_eq!(
            transfer_one(&jobs[0], true, &mut Vec::new()),
            Ok(Some(dst.join("src")))
        );
        assert_eq!(fs::read_to_string(dst.join("src/inner/a.rs")).unwrap(), "a");
        // Перенос на занятое место - вопрос; "оба оставить" - под именем копии.
        let from = src.join("inner/a.rs");
        let mut jobs = check(plan(std::slice::from_ref(&from), &dst, false).unwrap());
        assert_eq!(jobs[0].take, CollisionPolicy::Taken);
        jobs[0].take = CollisionPolicy::Copy;
        assert_eq!(
            transfer_one(&jobs[0], false, &mut Vec::new()),
            Ok(Some(dst.join("a копия.rs")))
        );
        assert!(!from.exists());
        assert_eq!(fs::read_to_string(dst.join("a.rs")).unwrap(), "old");
        // Копия в ту же папку - следующее свободное имя копии.
        let jobs = check(plan(&[dst.join("a.rs")], &dst, true).unwrap());
        assert_eq!(
            transfer_one(&jobs[0], true, &mut Vec::new()),
            Ok(Some(dst.join("a копия 2.rs")))
        );
        // Пропущенное не трогается.
        jobs.iter()
            .for_each(|job| assert_ne!(job.take, CollisionPolicy::Skip));
        let skipped = Job {
            take: CollisionPolicy::Skip,
            ..jobs[0].clone()
        };
        assert_eq!(transfer_one(&skipped, true, &mut Vec::new()), Ok(None));
    }

    /// Проект во временной папке: папка `box/` и файл `a.rs`, открытый во вкладке с правкой.
    fn project() -> (TempDir, App, std::sync::mpsc::Receiver<crate::app::Event>) {
        use pepe_core::{Buffer, Command, Editor, Entry};
        let dir = TempDir::new("drag");
        fs::create_dir(dir.join("box")).unwrap();
        fs::write(dir.join("a.rs"), "a").unwrap();
        let (mut app, events) = crate::app::tests::headless();
        app.files.open_project(dir.to_path_buf());
        let entries = vec![
            Entry {
                name: "box".into(),
                dir: true,
            },
            Entry {
                name: "a.rs".into(),
                dir: false,
            },
        ];
        app.files.tree.list(&dir, entries);
        let mut editor = Editor::new(Buffer::open(&dir.join("a.rs")).unwrap());
        editor.apply(Command::Insert("x".into()));
        app.tabs.push(editor);

        (dir, app, events)
    }

    /// Принимает события работы с диском, пока не придёт итог переноса.
    fn settle(app: &mut App, events: &std::sync::mpsc::Receiver<crate::app::Event>) {
        let wait = std::time::Duration::from_secs(5);
        while let Ok(event) = events.recv_timeout(wait) {
            if let crate::app::Event::File(FileEvent::FileOp(Ok(result))) = event {
                let last = matches!(result, FileOpResult::Transferred { .. });
                app.file_op_done(result);
                if last {
                    return;
                }
            }
        }
        panic!("итога переноса нет");
    }

    #[test]
    fn dragged_file_lands_in_the_folder_under_the_pointer_and_its_tab_follows() {
        let (dir, mut app, events) = project();
        app.press_row(1);
        app.mouse
            .moved_to(winit::dpi::PhysicalPosition::new(40.0, 40.0));
        // Над своей же строкой бросать некуда: файл уже лежит в этой папке.
        app.mouse.set_hot(Target::Row(1));
        app.pull_tree();
        assert!(app.files.tree_dragging());
        assert_eq!(app.files.drop_row(), None);
        assert_eq!(app.files.tree_ghost(), Some(("a.rs".into(), 1)));
        app.mouse.set_hot(Target::Row(0));
        app.pull_tree();
        assert_eq!(app.files.drop_row(), Some(0));
        app.drop_tree();
        settle(&mut app, &events);
        let moved = dir.join("box/a.rs");
        assert!(moved.exists() && !dir.join("a.rs").exists());
        // Вкладка едет за путём с несохранённой правкой.
        assert_eq!(app.tabs[0].buffer().path(), moved);
        assert!(app.tabs[0].is_dirty());
    }

    #[test]
    fn folder_is_not_dropped_into_itself_and_esc_cancels() {
        let (dir, mut app, _events) = project();
        app.press_row(0);
        app.mouse
            .moved_to(winit::dpi::PhysicalPosition::new(40.0, 40.0));
        app.mouse.set_hot(Target::Row(0));
        app.pull_tree();
        assert_eq!(app.files.drop_row(), None);
        assert!(app.cancel_tree_drag());
        assert!(!app.files.tree_dragging());
        app.drop_tree();
        assert!(dir.join("box").is_dir());
    }

    #[test]
    fn cut_and_copied_rows_paste_into_the_chosen_folder() {
        let (dir, mut app, events) = project();
        app.files.tree.select(1);
        app.clip_files(true);
        assert_eq!(app.file_ops.cut(), [dir.join("a.rs")]);
        app.files.tree.select(0);
        app.paste_files();
        assert!(app.file_ops.clip.is_none());
        settle(&mut app, &events);
        assert!(dir.join("box/a.rs").exists());
        assert_eq!(app.tabs[0].buffer().path(), dir.join("box/a.rs"));
        // Выбранная папка - место вставки: в неё саму папку не вставить.
        app.files.tree.choose(dir.join("box"));
        app.clip_files(false);
        assert!(app.file_ops.cut().is_empty());
        app.paste_files();
        assert_eq!(
            app.notice.as_deref(),
            Some("папку нельзя скопировать в неё саму")
        );
        // Без выбранной строки - в корень, где папка уже лежит: под именем копии.
        app.files.tree.choose(dir.join("нет"));
        app.paste_files();
        settle(&mut app, &events);
        assert!(dir.join("box копия/a.rs").exists());
        // Скопированное вставляется ещё раз.
        app.paste_files();
        settle(&mut app, &events);
        assert!(dir.join("box копия 2").is_dir());
    }

    #[test]
    fn moved_folder_takes_its_tabs_open_folders_and_found_lines_along() {
        use pepe_core::{Buffer, Editor, Entry};
        let (dir, mut app, events) = project();
        let inner = dir.join("box/inner");
        fs::create_dir(&inner).unwrap();
        fs::write(inner.join("b.rs"), "b").unwrap();
        fs::create_dir(dir.join("dest")).unwrap();
        app.tabs
            .push(Editor::new(Buffer::open(&inner.join("b.rs")).unwrap()));
        let folder = |name: &str| Entry {
            name: name.into(),
            dir: true,
        };
        app.files.tree.toggle(0);
        app.files.tree.list(&dir.join("box"), vec![folder("inner")]);
        app.files.tree.toggle(1);
        let found = crate::search::prompt::Hit::file("b.rs".into(), inner.join("b.rs"), None);
        app.find.push_hit(found);
        app.transfer(vec![dir.join("box")], dir.join("dest"), false);
        settle(&mut app, &events);
        let moved = dir.join("dest/box/inner/b.rs");
        assert!(moved.exists());
        assert_eq!(app.tabs[1].buffer().path(), moved);
        // Раскрытые папки раскроются по новому пути, выбор - на перенесённой папке.
        assert!(app.files.unfold.contains(&dir.join("dest/box")));
        assert!(app.files.unfold.contains(&dir.join("dest/box/inner")));
        app.files.tree.list(&dir, vec![folder("dest")]);
        app.files.tree.toggle(0);
        app.files.tree.list(&dir.join("dest"), vec![folder("box")]);
        assert_eq!(app.files.tree.marked()[0].path, dir.join("dest/box"));
        let crate::search::prompt::RowTarget::File { path, .. } = &app.find.hits()[0].aim else {
            panic!("строка не о файле");
        };
        assert_eq!(*path, moved);
    }

    #[test]
    fn row_menu_keeps_the_marked_rows_and_offers_paste_after_a_copy() {
        use crate::chrome::menu::{Kind, TreeAction};
        let (_dir, mut app, _events) = project();
        app.files.tree.select(0);
        app.files.tree.toggle_mark(1);
        app.mouse.set_hot(Target::Row(1));
        let actions = |app: &App| match app.chrome.menu().map(|menu| &menu.kind) {
            Some(Kind::Tree(actions)) => actions.clone(),
            _ => Vec::new(),
        };
        app.tree_menu();
        assert_eq!(app.files.tree.marked().len(), 2);
        let offered = actions(&app);
        assert!(offered.contains(&TreeAction::Cut) && offered.contains(&TreeAction::Copy));
        assert!(!offered.contains(&TreeAction::Paste));
        app.clip_files(false);
        app.tree_menu();
        assert!(actions(&app).contains(&TreeAction::Paste));
    }
}
