//! Файлы Git LFS: где в раскрытых директориях вместо содержимого лежат указатели и скачивание
//! содержимого через очередь записи.

use pepe_core::visible_path;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_lib::{
    infra::{process::LOCAL_TIMEOUT, util::relative},
    vcs::lfs,
};
use pepe_ui::text::{Phrase, UiText, shown, t};

use super::{
    Vcs,
    msg::{GitWrite, VcsMsg, WriteResult},
    view::{LfsPointers, LfsPull, LfsPullView},
    writes::Purpose,
};
use crate::{
    config::view::ToolCommands,
    exec::{
        ComputeView, Cx, TrackingReader,
        work::{Answer, DependsOn, Query, RequestSlot, WorkQueue},
    },
    files::view::ExpandedFolders,
    status::msg::{ShownOutput, StatusMsg},
    system::{FoundPointers, Observer, System, UserResult},
};

const POINTERS: &str = "lfs-pointers";

/// Указатели по директориям, в которых их искали.
#[derive(Default)]
pub(super) struct FoundLfsPointers {
    by_folder: BTreeMap<PathBuf, Vec<PathBuf>>,
    all: Arc<BTreeSet<PathBuf>>,
}

impl FoundLfsPointers {
    fn set(&mut self, by_folder: BTreeMap<PathBuf, Vec<PathBuf>>) {
        self.all = Arc::new(by_folder.values().flatten().cloned().collect());
        self.by_folder = by_folder;
    }
}

impl ComputeView<LfsPointers> for FoundLfsPointers {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Arc<BTreeSet<PathBuf>> {
        Arc::clone(&self.all)
    }
}

/// Скачивание файла, которое идёт или ждёт очереди.
#[derive(Default)]
pub(super) struct Pull {
    percent: usize,
    remote: String,
}

impl ComputeView<LfsPull> for Pull {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> LfsPullView {
        LfsPullView {
            percent: self.percent,
            remote: self.remote.clone(),
        }
    }
}

/// Команда `git lfs` о файле по его пути в репозитории и программе `git-lfs`.
type ArgumentsFn = fn(&str, &str) -> Vec<String>;

/// Выполняет команду `make_arguments` о файле `path` в его репозитории; `program` - путь `git-lfs`
/// из настроек, пустой - программа из `PATH`.
fn run(
    system: &dyn System,
    make_arguments: ArgumentsFn,
    (path, program): (&Path, &str),
    observer: &Observer,
) -> WriteResult {
    let (Some(directory), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(Phrase::NotRegularFile(shown(visible_path(path))).into());
    };
    let arguments = ["rev-parse", "--show-toplevel", "--show-prefix"];
    let output = system.git(directory, &arguments, LOCAL_TIMEOUT)?;
    let (toplevel, prefix) = output.split_once('\n').unwrap_or((&output, ""));
    let name_in_repository = format!("{}{}", prefix.trim_end(), name.to_string_lossy());
    let arguments = make_arguments(&name_in_repository, program);
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();

    system.git_for_user(Path::new(toplevel), &arguments, None, observer)
}

/// Ставит скачанное содержимое файла `path` на место указателя.
fn replace_pointer(
    system: &dyn System,
    path: &Path,
    program: &str,
    observer: &Observer,
) -> WriteResult {
    let result = run(system, lfs::checkout_arguments, (path, program), observer)?;
    let is_pointer = || {
        let read = system.read(path, None);

        read.is_ok_and(|(buffer, _)| buffer.is_pointer())
    };

    // Без настроенных фильтров `git lfs checkout` пропускает файл, но отказом это не считает.
    Ok(match result {
        UserResult::Done { output, log } if is_pointer() => {
            let log = format!("{}\n\n{output}{log}", t(UiText::LfsStillPointer));

            UserResult::refused(String::new(), log)
        }
        result => result,
    })
}

impl Vcs {
    /// Ищут ли в проекте указатели: без репозитория и в запросе на слияние - нет.
    fn searches_lfs_pointers(&self) -> bool {
        self.has_project() && self.local_branches.has_repo() && self.review().is_none()
    }

    /// Убирает указатели, если искать их больше негде: репозиторий пропал.
    pub(super) fn drop_unsearched_pointers(&mut self, cx: &mut Cx<Self>) {
        if !self.searches_lfs_pointers() {
            self.lfs_pointers.remove(&(), cx);
        }
    }

    /// Ищет указатели в корне проекта и в раскрытых директориях: во всех заново или, с `only_new`,
    /// только в тех, где ещё не искали.
    pub(super) fn ask_lfs_pointers(&mut self, only_new: bool, cx: &mut Cx<Self>) {
        self.drop_unsearched_pointers(cx);
        if !self.searches_lfs_pointers() {
            return;
        }
        let expanded = cx.read::<ExpandedFolders>(&()).into_iter().flatten();
        let folders: BTreeSet<PathBuf> = expanded.chain([&self.root]).cloned().collect();
        let known = self.lfs_pointers.get(&()).map(|found| &found.by_folder);
        if known.is_some_and(|known| known.keys().any(|folder| !folders.contains(folder))) {
            let mut kept = known.cloned().unwrap_or_default();
            kept.retain(|folder, _| folders.contains(folder));
            self.store_pointers(kept, cx);
        }
        let known = self.lfs_pointers.get(&()).map(|found| &found.by_folder);
        let is_known = |folder: &PathBuf| known.is_some_and(|known| known.contains_key(folder));
        for folder in folders
            .iter()
            .filter(|folder| !only_new || !is_known(folder))
        {
            let searched_folder = folder.clone();
            let key = (DependsOn::File(folder.clone()), POINTERS.to_owned());
            let query = Query::revalidating(WorkQueue::Git, key, move |system, known| {
                known.unwrap_or_else(|| FoundPointers(system.lfs_pointers(&searched_folder)))
            });
            let folder = folder.clone();
            let slot = RequestSlot::for_file(POINTERS, &folder);
            cx.query(query.in_slot(slot), move |answer| {
                VcsMsg::LfsPointersFound(folder.clone(), answer)
            });
        }
    }

    fn store_pointers(&mut self, by_folder: BTreeMap<PathBuf, Vec<PathBuf>>, cx: &mut Cx<Self>) {
        let mut found = FoundLfsPointers::default();
        found.set(by_folder);
        self.lfs_pointers.insert((), found, cx);
    }

    pub(super) fn lfs_pointers_found(
        &mut self,
        folder: PathBuf,
        answer: Answer<FoundPointers>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Cached(FoundPointers(paths)) | Answer::Fresh(FoundPointers(paths))) = answer
        else {
            return;
        };
        // Пока указатели искали, репозиторий мог пропасть.
        if !self.searches_lfs_pointers() {
            return;
        }
        let is_shown = folder == self.root
            || (cx.read::<ExpandedFolders>(&())).is_some_and(|folders| folders.contains(&folder));
        let known = self.lfs_pointers.get(&()).map(|found| &found.by_folder);
        if !is_shown || known.and_then(|known| known.get(&folder)) == Some(&paths) {
            return;
        }
        let mut by_folder = known.cloned().unwrap_or_default();
        by_folder.insert(folder, paths);
        self.store_pointers(by_folder, cx);
    }

    /// Ставит скачивание файла `path` в очередь, если его там ещё нет.
    pub(super) fn pull_lfs(&mut self, path: PathBuf, cx: &mut Cx<Self>) {
        if self.lfs_pulls.get(&path).is_some() {
            return;
        }
        let program = cx.read::<ToolCommands>(&());
        let program = program.map_or(String::new(), |tools| tools.git_lfs.clone());
        let (file, fetched_file) = (path.clone(), path.clone());
        let fetch_program = program.clone();
        let write = GitWrite::new(move |system, _, observer| {
            replace_pointer(system, &file, &program, observer)
        });
        let write = write
            .shown_as(UiText::WorkPullingLfs)
            .drawn_as_download()
            .changing_files()
            .after_download(UiText::WorkPullingLfs, move |system, _, observer| {
                let file = (&*fetched_file, &*fetch_program);

                run(system, lfs::fetch_arguments, file, observer)
            });
        let pull = Pull {
            percent: 0,
            remote: self.local_branches.remote().to_owned(),
        };
        self.lfs_pulls.insert(path.clone(), pull, cx);
        self.enqueue(write, Purpose::PullLfs(path), cx);
    }

    /// Останавливает скачивание файла `path` или убирает его из очереди.
    pub(super) fn cancel_lfs_pull(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if self.is_running_pull(path) {
            return self.stop_write(cx);
        }
        self.withdraw_pull(path);
        self.lfs_pulls.remove(path, cx);
    }

    pub(super) fn lfs_pull_progress(&mut self, path: &PathBuf, percent: usize, cx: &mut Cx<Self>) {
        if let Some(pull) = self.lfs_pulls.get_mut(path, cx) {
            pull.percent = percent.min(100);
        }
    }

    pub(super) fn handle_pull_result(
        &mut self,
        path: &PathBuf,
        result: WriteResult,
        cx: &mut Cx<Self>,
    ) {
        self.lfs_pulls.remove(path, cx);
        let log = match result {
            Ok(UserResult::Done { .. }) => {
                let path = visible_path(relative(path, &self.root));

                return cx.tell_done(UiText::WorkPullingLfs, Phrase::LfsPulled(shown(path)));
            }
            Ok(UserResult::Stopped) => {
                return cx.tell(UiText::WorkPullingLfs, UiText::LfsCanceled);
            }
            Ok(UserResult::Refused { output, log, .. }) => format!("{output}{log}"),
            Err(error) => error.raw_text(),
        };
        let output = ShownOutput::new(UiText::LfsMissingTitle, log);
        cx.send(StatusMsg::ShowOutput(output));
    }

    /// Открыт другой проект: скачивания прежнего здесь больше не видны.
    pub(super) fn forget_lfs(&mut self, cx: &mut Cx<Self>) {
        self.lfs_pointers.remove(&(), cx);
        for path in self.lfs_pulls.ids() {
            self.lfs_pulls.remove(&path, cx);
        }
    }
}
