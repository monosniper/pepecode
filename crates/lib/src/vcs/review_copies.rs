//! Рабочие копии просмотра: каталоги кэша, где лежат файлы открытых запросов на слияние. На
//! репозиторий хватает одной: следующий запрос переключает её, и git переписывает только файлы,
//! которые различаются. Копия, открытая в другом окне, заперта, и окно берёт соседнюю.

use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

use pepe_core::visible_path;

use super::{
    merge_requests::{
        GIT_NETWORK_TIMEOUT, PreparedRequest, is_orphaned, is_worktree_ready, lost_commit,
        remove_clean_worktree, safe_name,
    },
    review_dependencies::{Dependencies, dependency_links},
};
use crate::{
    infra::{failure::Failure, process::LOCAL_TIMEOUT},
    platform,
    platform::shell::quoted,
    text::{Phrase, UiText, shown},
    vcs::{args::GitArgs, git, queries},
};

/// Сколько копий бывает у репозитория: столько окон одновременно показывают разные запросы.
const MAX_COPIES: usize = 3;
/// Лишняя копия и ссылки запроса, к которым не обращались дольше этого, удаляются.
const MAX_AGE: Duration = Duration::from_secs(14 * 24 * 3600);
/// Каталог с пустыми файлами по именам запросов: время файла - когда запрос скачивали или открывали.
const USED_REQUESTS: &str = "used";
/// Начало расширения у копии, чей репозиторий удалили: в ней могли остаться правки, поэтому она
/// отставлена и хранится, как и всё забытое, до `MAX_AGE`.
const ORPHAN: &str = "orphan-";
/// Содержимое замка копии, пока её переключают.
const SWITCHING: &str = "switching\n";

/// Копия просмотра, занятая этим окном. Замок на её файле держится, пока значение живо, а после
/// сбоя его снимает система.
#[derive(Debug)]
pub struct ReviewCopy {
    pub worktree: PathBuf,
    lock: Mutex<File>,
    /// Ссылки на зависимости сменились, а серверам языка об этом ещё не сказано.
    has_new_dependencies: AtomicBool,
}

impl Drop for ReviewCopy {
    /// Замок снимается сразу: закрытый здесь файл ещё мог бы унаследовать запускаемый процесс, и
    /// запрос, открытый следом, лёг бы в другую копию.
    fn drop(&mut self) {
        let _ = self.lock().unlock();
    }
}

/// Что лежит в копии по записи в её замке.
#[derive(Clone, Debug, Default, PartialEq)]
enum Contents {
    /// Записи нет.
    #[default]
    Unknown,
    /// Переключение оборвалось: правок пользователя в копии нет, а файлы - от двух запросов.
    Switching,
    Request {
        name: String,
        head: String,
    },
}

impl Contents {
    /// Копия стоит на голове запроса `request`.
    fn of(request: &PreparedRequest) -> Self {
        Contents::Request {
            name: request.review_name(),
            head: request.head.clone(),
        }
    }

    fn parse(text: &str) -> Self {
        if text == SWITCHING {
            return Contents::Switching;
        }

        match text.lines().collect::<Vec<_>>()[..] {
            [name, head] => Contents::Request {
                name: name.to_owned(),
                head: head.to_owned(),
            },
            _ => Contents::Unknown,
        }
    }

    fn text(&self) -> String {
        match self {
            Contents::Unknown => String::new(),
            Contents::Switching => SWITCHING.to_owned(),
            Contents::Request { name, head } => format!("{name}\n{head}\n"),
        }
    }

    fn is_of(&self, request: &str) -> bool {
        matches!(self, Contents::Request { name, .. } if name == request)
    }
}

fn read_contents(mut lock: &File) -> Contents {
    let mut text = String::new();
    let result = (lock.rewind()).and_then(|()| lock.read_to_string(&mut text));

    result.map_or(Contents::Unknown, |_| Contents::parse(&text))
}

fn write_contents(mut lock: &File, contents: &Contents) -> Result<(), Failure> {
    let mut write = || {
        lock.set_len(0)?;
        lock.rewind()?;
        lock.write_all(contents.text().as_bytes())?;

        lock.sync_data()
    };

    write().map_err(|error: io::Error| error.into())
}

/// Открывает файл замка `path`, не меняя его.
fn lock_file(path: &Path) -> io::Result<File> {
    let mut options = File::options();

    (options.read(true).write(true).create(true).truncate(false)).open(path)
}

/// Каталог копий просмотра репозитория `repository` в каталоге кэша `cache`.
pub(super) fn copies_directory(cache: &Path, repository: &Path) -> PathBuf {
    (cache.join("worktrees")).join(safe_name(platform::bytes(repository.as_os_str())))
}

/// Замок на выбор копии: пока он держится, другое окно не примет проверяемую копию за занятую.
fn lock_choice(directory: &Path) -> Result<File, Failure> {
    let lock = || {
        fs::create_dir_all(directory)?;
        let file = lock_file(&directory.join("choice.lock"))?;
        file.lock()?;

        Ok(file)
    };

    lock().map_err(|error: io::Error| error.into())
}

/// Свободная копия, запертая для выбора.
struct FreeCopy {
    copy: ReviewCopy,
    exists: bool,
    contents: Contents,
    used_at: SystemTime,
}

/// Копии каталога `directory`, не занятые другими окнами, по порядку номеров; тех, которых ещё нет,
/// - тоже.
fn free_copies(directory: &Path) -> impl Iterator<Item = FreeCopy> {
    (1..=MAX_COPIES).filter_map(move |number| {
        let worktree = directory.join(format!("view-{number}"));
        let lock = lock_file(&worktree.with_extension("lock")).ok()?;
        lock.try_lock().ok()?;
        let used_at = lock.metadata().and_then(|metadata| metadata.modified());

        Some(FreeCopy {
            exists: worktree.exists(),
            contents: read_contents(&lock),
            used_at: used_at.unwrap_or(SystemTime::UNIX_EPOCH),
            copy: ReviewCopy {
                worktree,
                lock: Mutex::new(lock),
                has_new_dependencies: AtomicBool::new(false),
            },
        })
    })
}

/// Копия для запроса `request`: та, где он уже лежит, иначе самая давняя из свободных, иначе новая.
fn choose(directory: &Path, request: &str) -> Result<ReviewCopy, Failure> {
    let _choice = lock_choice(directory)?;
    let chosen = free_copies(directory).min_by_key(|free| {
        let has_request = free.exists && free.contents.is_of(request);

        (!has_request, !free.exists, free.used_at)
    });

    (chosen.map(|free| free.copy)).ok_or(UiText::AllReviewsBusy.into())
}

/// Раскладывает запрос в копии просмотра, возвращает её и убирает забытое прежними просмотрами.
/// `current` - копия, которую это окно уже занимает: если она того же репозитория, переключается
/// она. `project` - проект, из которого запрос открывают: его зависимости видны и в копии.
pub fn lay_out(
    request: &PreparedRequest,
    project: &Path,
    current: Option<Arc<ReviewCopy>>,
) -> Result<Arc<ReviewCopy>, Failure> {
    let cache = crate::platform::cache().ok_or(UiText::NoCacheDir)?;
    let copy = lay_out_in(&cache, (request, project), current)?;
    remove_forgotten(&cache, &request.repository);

    Ok(copy)
}

fn lay_out_in(
    cache: &Path,
    (request, project): (&PreparedRequest, &Path),
    current: Option<Arc<ReviewCopy>>,
) -> Result<Arc<ReviewCopy>, Failure> {
    let directory = copies_directory(cache, &request.repository);
    let is_same_repository = |copy: &Arc<ReviewCopy>| copy.worktree.parent() == Some(&*directory);
    let copy = match current.filter(is_same_repository) {
        Some(copy) => copy,
        None => Arc::new(choose(&directory, &request.review_name())?),
    };
    copy.show(cache, (request, project), false)?;
    mark_used(&directory, &request.review_name());

    Ok(copy)
}

impl ReviewCopy {
    /// Каталог `worktree`, который никто не запирает.
    #[cfg(any(feature = "tests", feature = "measure"))]
    pub fn unlocked(worktree: PathBuf) -> Self {
        ReviewCopy {
            worktree,
            lock: Mutex::new(File::open(crate::platform::NULL_FILE).unwrap()),
            has_new_dependencies: AtomicBool::new(false),
        }
    }

    /// Отмечает, что ссылки на зависимости сменились.
    #[cfg(any(feature = "tests", feature = "measure"))]
    pub fn set_new_dependencies(&self) {
        self.has_new_dependencies.store(true, Ordering::Relaxed);
    }

    /// Сменились ли ссылки на зависимости с прошлого вопроса: сервер языка, запущенный в копии
    /// раньше, прочитал её без них.
    pub fn take_new_dependencies(&self) -> bool {
        self.has_new_dependencies.swap(false, Ordering::Relaxed)
    }

    fn lock(&self) -> MutexGuard<'_, File> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ставит копию на голову запроса, открытого из проекта `project`, и сверяет ссылки на
    /// зависимости. Если `only_same`, копия другого запроса остаётся прежней.
    pub(super) fn show(
        &self,
        cache: &Path,
        (request, project): (&PreparedRequest, &Path),
        only_same: bool,
    ) -> Result<(), Failure> {
        let lock = self.lock();
        let contents = read_contents(&lock);
        let name = request.review_name();
        if only_same && !contents.is_of(&name) {
            return Ok(());
        }

        self.with_dependencies(cache, (request, project), || {
            self.place(&lock, contents, request)
        })
    }

    /// Сверяет ссылки на зависимости запроса `request`, открытого из проекта `project`. Файлы копии
    /// прежние, а копию, где лежит другой запрос или другая его голова, это не трогает.
    pub fn check_dependencies(
        &self,
        request: &PreparedRequest,
        project: &Path,
    ) -> Result<(), Failure> {
        let cache = crate::platform::cache().ok_or(UiText::NoCacheDir)?;
        self.check_dependencies_in(&cache, request, project);

        Ok(())
    }

    fn check_dependencies_in(&self, cache: &Path, request: &PreparedRequest, project: &Path) {
        let lock = self.lock();
        if read_contents(&lock) == Contents::of(request) {
            self.with_dependencies(cache, (request, project), || {});
        }
    }

    /// Исполняет `place`, а после него ставит в копии ссылки на зависимости и замечает, сменились ли
    /// они.
    fn with_dependencies<T>(
        &self,
        cache: &Path,
        (request, project): (&PreparedRequest, &Path),
        place: impl FnOnce() -> T,
    ) -> T {
        let dependencies = Dependencies::of_request(cache, request, project);
        let old_links = (dependencies.as_ref()).map(|it| it.linked(&self.worktree));
        let result = place();
        // Переключение убирает ссылки, поэтому нужны они и после отказа: копия остаётся открытой.
        if let Some(dependencies) = &dependencies {
            let result = dependencies.link(&request.repository, &self.worktree);
            let has_removed = result.unwrap_or_else(|error| {
                log!("зависимости {}: {error}", self.worktree.display());

                false
            });
            if has_removed || old_links != Some(dependencies.linked(&self.worktree)) {
                self.has_new_dependencies.store(true, Ordering::Relaxed);
            }
        }

        result
    }

    /// Раскладывает в копии, где лежит `contents`, файлы запроса.
    fn place(
        &self,
        lock: &File,
        contents: Contents,
        request: &PreparedRequest,
    ) -> Result<(), Failure> {
        let repository = &request.repository;
        if is_orphaned(&self.worktree) {
            set_aside(&self.worktree)?;
        }
        if !is_worktree_ready(repository, &self.worktree) {
            self.create(repository, &request.head)?;
        } else if contents == Contents::Switching {
            force(&self.worktree, &request.head)?;
        } else {
            self.switch(lock, contents, request)?;
        }

        write_contents(lock, &Contents::of(request))
    }

    fn create(&self, repository: &Path, head: &str) -> Result<(), Failure> {
        // Запись о копии, чей каталог удалили в обход git, не мешает (`--force`).
        let add = GitArgs::new("worktree").options(&["add", "--force", "--detach"]);
        let add = add.directory(&self.worktree).word(head);

        git::ask(repository, &add, GIT_NETWORK_TIMEOUT).map(drop)
    }

    /// Переключает готовую копию, в которой лежит `contents`. Чужие правки и коммиты, которые при
    /// этом потерялись бы, - отказ.
    fn switch(
        &self,
        lock: &File,
        contents: Contents,
        request: &PreparedRequest,
    ) -> Result<(), Failure> {
        let worktree = &self.worktree;
        let old_head = git::answer(worktree, &queries::commit("HEAD"), LOCAL_TIMEOUT)?;
        if old_head == request.head {
            return Ok(());
        }
        let is_own_head = matches!(&contents, Contents::Request { head, .. } if *head == old_head);
        if !is_own_head && let Some(commit) = lost_commit(worktree)? {
            let worktree = &quoted(&visible_path(worktree).text);
            let commit = &commit;

            return Err(Phrase::LostCommits {
                commit: shown(commit),
                worktree: shown(worktree),
            }
            .into());
        }
        let checkout = GitArgs::new("checkout").option("--detach");
        let checkout = checkout.revisions(&[&request.head]).without_paths();
        let Some(links) = dependency_links(&request.repository, worktree)? else {
            // Правки в том же запросе git сохраняет сам или отказывается переключать.
            if contents.is_of(&request.review_name()) {
                return git::ask(worktree, &checkout, GIT_NETWORK_TIMEOUT).map(drop);
            }

            return Err(Phrase::EditedReview {
                worktree: shown(quoted(&visible_path(worktree).text)),
            }
            .into());
        };
        write_contents(lock, &Contents::Switching)?;
        for link in links {
            fs::remove_file(link)?;
        }
        let result = git::ask(worktree, &checkout, GIT_NETWORK_TIMEOUT);
        if result.is_err() && force(worktree, &old_head).is_ok() {
            write_contents(lock, &contents)?;
        }

        result.map(drop)
    }
}

/// Отставляет копию `worktree`, чей репозиторий удалили, под свободное имя рядом.
fn set_aside(worktree: &Path) -> io::Result<()> {
    let names = (1..).map(|number| worktree.with_extension(format!("{ORPHAN}{number}")));
    let free_name = names
        .into_iter()
        .find(|path| path.symlink_metadata().is_err())
        .expect("номера не кончаются");
    fs::rename(worktree, &free_name)?;
    log!("репозитория копии больше нет: {}", free_name.display());

    // От этого времени считается срок хранения.
    File::open(&free_name)?.set_modified(SystemTime::now())
}

/// Отставленная ли это копия (`set_aside`).
fn is_set_aside(path: &Path) -> bool {
    (path.extension()).is_some_and(|it| it.as_encoded_bytes().starts_with(ORPHAN.as_bytes()))
}

/// Доводит до ревизии `head` копию, переключение которой оборвалось: правок в ней нет.
fn force(worktree: &Path, head: &str) -> Result<(), Failure> {
    let index_lock = git::answer(worktree, &queries::git_file("index.lock"), LOCAL_TIMEOUT)?;
    // Кроме git, запущенного владельцем замка копии, индекс никто не пишет.
    let _ = fs::remove_file(index_lock);
    let checkout = GitArgs::new("checkout").options(&["--force", "--detach"]);
    git::ask(worktree, &checkout.revisions(&[head]), GIT_NETWORK_TIMEOUT)?;

    git::ask(
        worktree,
        &GitArgs::new("clean").option("-fdq"),
        LOCAL_TIMEOUT,
    )
    .map(drop)
}

/// Отмечает, что запрос `name` скачали или открыли.
pub(super) fn mark_used(directory: &Path, name: &str) {
    let marks = directory.join(USED_REQUESTS);
    let result = fs::create_dir_all(&marks).and_then(|()| File::create(marks.join(name)));
    if let Err(error) = result.and_then(|mark| mark.set_modified(SystemTime::now())) {
        log!("запрос {name} не отмечен: {error}");
    }
}

fn is_old(path: &Path) -> bool {
    let modified = fs::metadata(path).and_then(|metadata| metadata.modified());

    modified.is_ok_and(|time| time.elapsed().is_ok_and(|age| age > MAX_AGE))
}

/// Удаляет чистый каталог просмотра `worktree`; почему он остался, говорит журнал.
fn remove(repository: &Path, worktree: &Path) {
    match remove_clean_worktree(repository, worktree) {
        Ok(true) => {}
        Ok(false) => log!("каталог с правками остаётся: {}", worktree.display()),
        Err(error) => log!("просмотр {} не удалён: {error}", worktree.display()),
    }
}

/// Удаляет каталог, который версии без общих копий завели для одного запроса `name`.
pub(super) fn remove_own_directory(cache: &Path, repository: &Path, name: &str) {
    let worktree = copies_directory(cache, repository).join(name);
    if worktree.exists() {
        remove(repository, &worktree);
    }
}

/// Убирает забытое у репозитория `repository`: лишние копии и ссылки запросов, к которым давно не
/// обращались, и каталоги отдельных запросов `review-*`. Каталоги с правками остаются.
pub(super) fn remove_forgotten(cache: &Path, repository: &Path) {
    let directory = copies_directory(cache, repository);
    for entry in fs::read_dir(&directory).into_iter().flatten().flatten() {
        if entry.file_name().as_encoded_bytes().starts_with(b"review-") {
            remove(repository, &entry.path());
        } else if is_set_aside(&entry.path()) && is_old(&entry.path()) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    if let Ok(_choice) = lock_choice(&directory) {
        for free in free_copies(&directory) {
            if free.exists && is_old(&free.copy.worktree.with_extension("lock")) {
                remove(repository, &free.copy.worktree);
            }
        }
    }
    let names = queries::references("--format=%(refname:lstrip=2)", "refs/pepe/review-*");
    for name in git::answer(repository, &names, LOCAL_TIMEOUT).unwrap_or_default() {
        let mark = directory.join(USED_REQUESTS).join(&name);
        if !mark.exists() {
            mark_used(&directory, &name);
        } else if is_old(&mark) {
            for namespace in ["refs/pepe", "refs/pepe-base"] {
                let delete = GitArgs::new("update-ref").option("-d");
                let delete = delete.word(format!("{namespace}/{name}"));
                let _ = git::ask(repository, &delete, LOCAL_TIMEOUT);
            }
            let _ = fs::remove_file(mark);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, os::unix::fs::MetadataExt};

    use super::*;
    use crate::vcs::test_repository;
    use crate::{
        infra::util::TempDir,
        text::Wording,
        vcs::merge_requests::{self, fetch},
    };

    const FILE_COUNT: usize = 300;

    /// Сервер с основной веткой, проект и каталог кэша. Запрос с номером N меняет `file-N`,
    /// удаляет `gone-N` и добавляет `new-N`.
    struct Bench {
        root: TempDir,
        cache: PathBuf,
        project: PathBuf,
    }

    fn run(directory: &Path, arguments: &[&str]) -> String {
        String::from_utf8(test_repository::git(directory, arguments)).unwrap()
    }

    fn link(repository: &str, number: u64) -> String {
        format!("https://git.x/{repository}/-/merge_requests/{number}")
    }

    fn name_of(number: u64) -> String {
        merge_requests::request_name(number, &link("a/b", number))
    }

    impl Bench {
        fn new(name: &str) -> Self {
            let root = TempDir::new(name);
            let (cache, project) = (root.join("cache"), root.join("project"));
            let server = root.join("server");
            for directory in [&server, &project] {
                fs::create_dir_all(directory).unwrap();
            }
            run(&server, &["init", "-q", "-b", "main"]);
            for index in 0..FILE_COUNT {
                fs::write(server.join(format!("file-{index}")), "прежний\n").unwrap();
            }
            for number in 1..=5 {
                fs::write(server.join(format!("gone-{number}")), "").unwrap();
            }
            fs::write(server.join(".gitignore"), "vendor/\n").unwrap();
            run(&server, &["add", "-A"]);
            run(&server, &["commit", "-q", "-m", "начало"]);
            run(&project, &["init", "-q", "-b", "work"]);
            let address = server.to_string_lossy();
            run(&project, &["remote", "add", "origin", &address]);
            fs::create_dir(project.join("vendor")).unwrap();
            fs::write(project.join(".gitignore"), "vendor/\n").unwrap();
            let bench = Bench {
                root,
                cache,
                project,
            };
            for number in 1..=5 {
                bench.change(number, "новый\n");
            }

            bench
        }

        /// Ставит на сервере запрос `number`, где в файле запроса текст `text`.
        fn change(&self, number: u64, text: &str) {
            let server = self.root.join("server");
            run(&server, &["checkout", "-q", "--detach", "main"]);
            fs::write(server.join(format!("file-{number}")), text).unwrap();
            fs::write(server.join(format!("new-{number}")), text).unwrap();
            fs::remove_file(server.join(format!("gone-{number}"))).unwrap();
            run(&server, &["add", "-A"]);
            run(&server, &["commit", "-q", "-m", "запрос"]);
            let reference = format!("refs/merge-requests/{number}/head");
            run(&server, &["update-ref", &reference, "HEAD"]);
            run(&server, &["checkout", "-q", "main"]);
        }

        fn fetch(&self, number: u64) -> PreparedRequest {
            self.fetch_from("a/b", number)
        }

        /// Скачивает запрос `number` репозитория `repository` на узле.
        fn fetch_from(&self, repository: &str, number: u64) -> PreparedRequest {
            let request = git::parse_merge_request(&link(repository, number)).unwrap();

            fetch(&self.cache, (&self.project, "origin"), &request, None).unwrap()
        }

        fn lay_out(
            &self,
            number: u64,
            current: Option<&Arc<ReviewCopy>>,
        ) -> Result<Arc<ReviewCopy>, Failure> {
            self.open(&self.fetch(number), current)
        }

        /// Открывает скачанный запрос из проекта.
        fn open(
            &self,
            request: &PreparedRequest,
            current: Option<&Arc<ReviewCopy>>,
        ) -> Result<Arc<ReviewCopy>, Failure> {
            lay_out_in(&self.cache, (request, &self.project), current.cloned())
        }

        fn directory(&self) -> PathBuf {
            copies_directory(&self.cache, &self.project)
        }
    }

    fn read(copy: &ReviewCopy, name: &str) -> String {
        fs::read_to_string(copy.worktree.join(name)).unwrap_or_default()
    }

    /// Запрос, файлы которого лежат в копии.
    fn shown(copy: &ReviewCopy) -> Vec<u64> {
        let is_shown = |number: &u64| {
            let changed = read(copy, &format!("file-{number}")) == "новый\n";
            let added = copy.worktree.join(format!("new-{number}")).exists();
            let deleted = !copy.worktree.join(format!("gone-{number}")).exists();
            assert!(changed == added && added == deleted, "{number}");

            changed
        };

        (1..=5).filter(is_shown).collect()
    }

    /// Время изменения и номер каждого файла: переписанный файл получает другие.
    fn stamps(directory: &Path) -> BTreeMap<String, (i64, i64, u64)> {
        let entries = fs::read_dir(directory).unwrap().flatten();
        let files = entries.filter(|entry| entry.path().is_file());

        files
            .map(|entry| {
                let metadata = entry.metadata().unwrap();
                let stamp = (metadata.mtime(), metadata.mtime_nsec(), metadata.ino());

                (entry.file_name().into_string().unwrap(), stamp)
            })
            .collect()
    }

    #[test]
    fn next_request_rewrites_only_the_files_that_differ() {
        let bench = Bench::new("copies-switch");
        let first = bench.lay_out(1, None).unwrap();
        assert_eq!(shown(&first), [1]);
        assert!(first.worktree.join("vendor").is_symlink());
        let before = stamps(&first.worktree);
        let second = bench.lay_out(2, Some(&first)).unwrap();
        assert_eq!(second.worktree, first.worktree);
        assert_eq!(shown(&second), [2]);
        assert!(second.worktree.join("vendor").is_symlink());
        let after = stamps(&second.worktree);
        let rewritten: Vec<&str> = (after.iter())
            .filter(|(name, stamp)| before.get(*name) != Some(stamp))
            .map(|(name, _)| &**name)
            .collect();
        assert_eq!(rewritten, ["file-1", "file-2", "gone-1", "new-2"]);
        assert!(after.len() > FILE_COUNT);
        // Окно закрыли: копию переключает другое.
        drop((first, second));
        let third = bench.lay_out(3, None).unwrap();
        assert_eq!(shown(&third), [3]);
        assert_eq!(stamps(&third.worktree)["file-9"], before["file-9"]);
        assert!(!bench.directory().join("view-2").exists());
    }

    /// Проект удалили и клонировали заново: каталога git прежней копии нет, и запрос раскладывается в
    /// новой, а прежняя с её файлами хранится рядом, пока не состарится.
    #[test]
    fn copy_of_a_removed_repository_is_set_aside() {
        let bench = Bench::new("copies-orphan");
        let copy = bench.lay_out(1, None).unwrap();
        fs::write(copy.worktree.join("правка"), "").unwrap();
        drop(copy);
        fs::remove_dir_all(bench.project.join(".git")).unwrap();
        run(&bench.project, &["init", "-q", "-b", "work"]);
        let address = bench.root.join("server");
        let address = address.to_string_lossy();
        run(&bench.project, &["remote", "add", "origin", &address]);
        let copy = bench.lay_out(2, None).unwrap();
        assert_eq!(shown(&copy), [2]);
        let orphan = copy.worktree.with_extension("orphan-1");
        assert!(orphan.join("правка").exists());
        remove_forgotten(&bench.cache, &bench.project);
        assert!(orphan.exists());
        let old_time = SystemTime::now() - 2 * MAX_AGE;
        (File::open(&orphan).unwrap().set_modified(old_time)).unwrap();
        remove_forgotten(&bench.cache, &bench.project);
        assert!(!orphan.exists());
        assert_eq!(shown(&copy), [2]);
    }

    /// Каждое значение `ReviewCopy` здесь - своё окно: замки разных открытий файла друг другу мешают
    /// и в одном процессе.
    #[test]
    fn request_open_in_another_window_stays_in_its_copy() {
        let bench = Bench::new("copies-windows");
        let first = bench.lay_out(1, None).unwrap();
        let before = stamps(&first.worktree);
        let second = bench.lay_out(2, None).unwrap();
        assert_ne!(second.worktree, first.worktree);
        assert_eq!((shown(&first), shown(&second)), (vec![1], vec![2]));
        assert_eq!(stamps(&first.worktree), before);
        let third = bench.lay_out(3, None).unwrap();
        let refusal = bench.lay_out(4, None).unwrap_err();
        assert_eq!(refusal, UiText::AllReviewsBusy.into());
        assert_eq!(shown(&bench.lay_out(4, Some(&third)).unwrap()), [4]);

        // Из свободных берётся та, где запрос уже лежит, а нет такой - самая давняя.
        let (old, recent) = (second.worktree.clone(), first.worktree.clone());
        drop((first, second));
        for (worktree, age) in [(&old, 60), (&recent, 30)] {
            let lock = lock_file(&worktree.with_extension("lock")).unwrap();
            let time = SystemTime::now() - Duration::from_secs(age);
            lock.set_modified(time).unwrap();
        }
        let again = bench.lay_out(1, None).unwrap();
        assert_eq!(again.worktree, recent);
        drop(again);
        let other = bench.lay_out(5, None).unwrap();
        assert_eq!((&other.worktree, shown(&other)), (&old, vec![5]));
    }

    /// Процесс, который запускают рядом, до своего начала держит и файл замка: копия, которую окно
    /// отпустило, всё равно свободна.
    #[test]
    fn released_copy_is_free_while_a_started_process_holds_its_lock_file() {
        let bench = Bench::new("copies-inherited");
        let copy = bench.lay_out(1, None).unwrap();
        let worktree = copy.worktree.clone();
        let _inherited = copy.lock().try_clone().unwrap();
        drop(copy);
        assert_eq!(bench.lay_out(1, None).unwrap().worktree, worktree);
    }

    #[test]
    fn edits_and_commits_in_the_copy_are_not_lost() {
        let bench = Bench::new("copies-edits");
        let copy = bench.lay_out(1, None).unwrap();
        for file in ["file-7", "своё"] {
            fs::write(copy.worktree.join(file), "правка\n").unwrap();
            let refusal = bench.lay_out(2, Some(&copy)).unwrap_err();
            assert!(refusal.full_text().contains("stash -u"), "{refusal}");
            assert_eq!(
                (shown(&copy), read(&copy, file)),
                (vec![1], "правка\n".into())
            );
            run(&copy.worktree, &["stash", "-u"]);
        }
        // Свежее состояние того же запроса правок в других файлах не трогает.
        fs::write(copy.worktree.join("file-7"), "правка\n").unwrap();
        bench.change(1, "новее\n");
        bench.lay_out(1, Some(&copy)).unwrap();
        assert_eq!(read(&copy, "file-1"), "новее\n");
        assert_eq!(read(&copy, "file-7"), "правка\n");

        run(&copy.worktree, &["commit", "-q", "-a", "-m", "своё"]);
        let commit = run(&copy.worktree, &["rev-parse", "HEAD"]);
        let refusal = bench.lay_out(2, Some(&copy)).unwrap_err();
        assert!(refusal.full_text().contains(commit.trim()), "{refusal}");
        run(&copy.worktree, &["branch", "сохранено"]);
        assert_eq!(shown(&bench.lay_out(2, Some(&copy)).unwrap()), [2]);
    }

    /// Запрос на сервере переписали, и его прежняя голова осталась только в копии: терять в ней
    /// нечего.
    #[test]
    fn replaced_head_of_the_request_is_not_a_commit_of_the_user() {
        let bench = Bench::new("copies-replaced");
        let copy = bench.lay_out(1, None).unwrap();
        bench.change(1, "переписан\n");
        bench.fetch(1);
        assert_eq!(shown(&bench.lay_out(2, Some(&copy)).unwrap()), [2]);
    }

    #[test]
    fn interrupted_switch_is_finished() {
        let bench = Bench::new("copies-interrupted");
        let copy = bench.lay_out(1, None).unwrap();
        fs::write(copy.worktree.join("file-2"), "нов").unwrap();
        fs::write(copy.worktree.join("new-2"), "нов").unwrap();
        fs::write(copy.worktree.join("new-3"), "").unwrap();
        fs::write(bench.project.join(".git/worktrees/view-1/index.lock"), "").unwrap();
        write_contents(&copy.lock(), &Contents::Switching).unwrap();
        assert_eq!(shown(&bench.lay_out(2, Some(&copy)).unwrap()), [2]);
        let status = run(&copy.worktree, &["status", "--porcelain"]);
        assert_eq!(status, "?? vendor\n");
    }

    #[test]
    fn failed_switch_leaves_the_former_request() {
        let bench = Bench::new("copies-failed");
        let copy = bench.lay_out(1, None).unwrap();
        let missing = PreparedRequest {
            head: "1".repeat(40),
            ..bench.fetch(2)
        };
        assert!(
            copy.show(&bench.cache, (&missing, &bench.project), false)
                .is_err()
        );
        assert_eq!(shown(&copy), [1]);
        assert!(read_contents(&copy.lock()).is_of(&name_of(1)));
    }

    /// Запрос с тем же номером из другого репозитория - другой запрос: правки в копии на него не
    /// переезжают, а ссылки просмотра у каждого свои.
    #[test]
    fn same_number_in_another_repository_is_another_request() {
        let bench = Bench::new("copies-same-number");
        let first = bench.fetch(1);
        let copy = bench.open(&first, None).unwrap();
        bench.change(1, "другой\n");
        let second = bench.fetch_from("fork/b", 1);
        assert_ne!(first.head, second.head);
        let kept_head = queries::commit(&format!("refs/pepe/{}", first.review_name()));
        let kept_head = git::answer(&bench.project, &kept_head, LOCAL_TIMEOUT);
        assert_eq!(kept_head, Ok(first.head));
        fs::write(copy.worktree.join("file-9"), "правка\n").unwrap();
        let refusal = bench.open(&second, Some(&copy)).unwrap_err();
        assert!(
            matches!(&refusal.text, Wording::Phrase(Phrase::EditedReview { .. })),
            "{refusal}"
        );
        assert_eq!(read(&copy, "file-1"), "новый\n");
        assert_eq!(read(&copy, "file-9"), "правка\n");
    }

    /// Свежее состояние запроса, который в копии уже сменили, её не трогает.
    #[test]
    fn late_refresh_does_not_bring_the_former_request_back() {
        let bench = Bench::new("copies-late");
        let copy = bench.lay_out(1, None).unwrap();
        bench.lay_out(2, Some(&copy)).unwrap();
        copy.show(&bench.cache, (&bench.fetch(1), &bench.project), true)
            .unwrap();
        assert_eq!(shown(&copy), [2]);
    }

    #[test]
    fn forgotten_copies_and_directories_of_requests_are_removed() {
        let bench = Bench::new("copies-forgotten");
        let directory = bench.directory();
        let copies = [1, 2, 3].map(|number| bench.lay_out(number, None).unwrap());
        // Каталоги, которые версии без общих копий завели каждому запросу.
        let add = |name: &str, head: &str| {
            let path = directory.join(name);
            let path = path.to_string_lossy();
            run(
                &bench.project,
                &["worktree", "add", "-q", "--detach", &path, head],
            );
        };
        let own_name = name_of(4);
        let head = bench.fetch(4).head;
        add(&own_name, &head);
        for name in [
            "review-clean",
            "review-edited",
            "review-staged",
            "review-committed",
        ] {
            add(name, &format!("refs/pepe-base/{own_name}"));
        }
        for name in ["review-edited", "review-staged", "review-committed"] {
            fs::write(directory.join(name).join("file-1"), "правка\n").unwrap();
        }
        run(&directory.join("review-staged"), &["add", "-A"]);
        let commit = ["commit", "-q", "-a", "-m", "своё"];
        run(&directory.join("review-committed"), &commit);
        // Голову этого запроса на сервере заменили: каталог убирает само скачивание.
        bench.change(4, "переписан\n");
        bench.fetch(4);
        assert!(!directory.join(own_name).exists());

        let old_time = SystemTime::now() - 2 * MAX_AGE;
        let make_old = |path: &Path| lock_file(path).unwrap().set_modified(old_time).unwrap();
        for copy in &copies {
            make_old(&copy.worktree.with_extension("lock"));
        }
        let mark = |number| directory.join(USED_REQUESTS).join(name_of(number));
        make_old(&mark(2));
        fs::remove_file(mark(3)).unwrap();
        let [first, second, third] = copies;
        let worktrees = [&first, &second, &third].map(|copy| copy.worktree.clone());
        fs::write(third.worktree.join("file-1"), "правка\n").unwrap();
        drop((second, third));
        remove_forgotten(&bench.cache, &bench.project);
        let left = worktrees.map(|worktree| worktree.exists());
        assert_eq!(left, [true, false, true], "открыта, забыта, с правками");
        assert!(!directory.join("review-clean").exists());
        for name in ["review-edited", "review-staged", "review-committed"] {
            assert!(directory.join(name).exists(), "{name}");
        }
        for namespace in ["refs/pepe", "refs/pepe-base"] {
            let has_reference = |number| {
                let reference = format!("{namespace}/{}", name_of(number));

                git::answer(&bench.project, &queries::commit(&reference), LOCAL_TIMEOUT).is_ok()
            };
            assert_eq!([1, 2, 3, 4].map(has_reference), [true, false, true, true]);
        }
        assert!(mark(3).exists() && !mark(2).exists());
        let refusal = bench.lay_out(5, None).unwrap_err();
        assert!(
            refusal.full_text().contains("view-3"),
            "самая давняя - с правками: {refusal}"
        );
        drop(first);
    }

    /// Стенд, где на сервере есть файлы `app/composer.json` и `front/package.json`, а у проекта -
    /// зависимости `dependencies`.
    fn bench_with_dependencies(name: &str, dependencies: &[&str]) -> Bench {
        let mut bench = Bench::new(name);
        // Путь к корню git отдаёт без символических ссылок.
        bench.project = fs::canonicalize(&bench.project).unwrap();
        let server = bench.root.join("server");
        for (directory, file) in [("app", "composer.json"), ("front", "package.json")] {
            fs::create_dir(server.join(directory)).unwrap();
            fs::write(server.join(directory).join(file), "{}\n").unwrap();
        }
        fs::write(server.join(".gitignore"), "vendor/\nnode_modules/\n").unwrap();
        run(&server, &["add", "-A"]);
        run(&server, &["commit", "-q", "-m", "директории"]);
        for number in 1..=5 {
            bench.change(number, "новый\n");
        }
        fs::remove_dir(bench.project.join("vendor")).unwrap();
        fs::write(bench.project.join(".gitignore"), "vendor/\nnode_modules/\n").unwrap();
        for dependency in dependencies {
            fs::create_dir_all(bench.project.join(dependency)).unwrap();
        }

        bench
    }

    /// Новые файлы копии по ответу git.
    fn untracked(copy: &ReviewCopy) -> Vec<String> {
        let status = ["status", "--porcelain", "--untracked-files=all"];
        let lines = run(&copy.worktree, &status);

        lines.lines().map(str::to_owned).collect()
    }

    /// Проект открыт из корня репозитория или из подкаталога: ссылки в копии стоят на местах самих
    /// зависимостей, и правками копии не считаются.
    #[test]
    fn dependencies_are_linked_at_their_own_paths() {
        let cases: [(&str, &[&str]); 4] = [
            ("", &["vendor"]),
            ("", &["app/vendor", "front/node_modules"]),
            ("app", &["app/vendor", "front/node_modules"]),
            ("app", &["app/vendor", "vendor"]),
        ];
        for (index, (opened, dependencies)) in cases.into_iter().enumerate() {
            let mut bench = bench_with_dependencies(&format!("copies-deps-{index}"), dependencies);
            let top = bench.project.clone();
            if !opened.is_empty() {
                bench.project = top.join(opened);
            }
            let copy = bench.lay_out(1, None).unwrap();
            let check = |copy: &ReviewCopy| {
                for dependency in dependencies {
                    let link = fs::read_link(copy.worktree.join(dependency));
                    assert_eq!(link.ok(), Some(top.join(dependency)), "{index}");
                }
                let expected: Vec<String> = (dependencies.iter())
                    .map(|dependency| format!("?? {dependency}"))
                    .collect();
                assert_eq!(untracked(copy), expected, "{index}");
            };
            check(&copy);
            let copy = bench.lay_out(2, Some(&copy)).unwrap();
            assert_eq!(shown(&copy), [2]);
            check(&copy);
            assert_eq!(
                remove_clean_worktree(&bench.project, &copy.worktree),
                Ok(true)
            );
            for dependency in dependencies {
                assert!(top.join(dependency).is_dir(), "{dependency}");
            }
        }
    }

    /// Прежние версии ставили ссылку по пути от открытого подкаталога: в корень копии.
    #[test]
    fn misplaced_link_of_a_former_version_is_moved() {
        let mut bench = bench_with_dependencies("copies-misplaced", &["app/vendor"]);
        bench.project.push("app");
        let dependency = bench.project.join("vendor");
        let copy = bench.lay_out(1, None).unwrap();
        let (wrong, right) = (
            copy.worktree.join("vendor"),
            copy.worktree.join("app/vendor"),
        );
        let spoil = || {
            fs::remove_file(&right).unwrap();
            crate::platform::symlink(&dependency, &wrong).unwrap();
        };
        let check = || {
            assert!(!wrong.is_symlink());
            assert_eq!(fs::read_link(&right).unwrap(), dependency);
        };
        // Тот же запрос, другой запрос.
        for number in [1, 2] {
            spoil();
            bench.lay_out(number, Some(&copy)).unwrap();
            assert_eq!(shown(&copy), [number]);
            check();
        }
        // Правка и чужие ссылки остаются, а ссылка редактора лечится и рядом с ними.
        spoil();
        fs::write(copy.worktree.join("file-7"), "правка\n").unwrap();
        let outside = bench.root.join("outside");
        fs::create_dir(&outside).unwrap();
        let foreign_links = [("front/vendor", &dependency), ("node_modules", &outside)];
        for (link, target) in foreign_links {
            crate::platform::symlink(target, copy.worktree.join(link)).unwrap();
        }
        bench.lay_out(2, Some(&copy)).unwrap();
        check();
        assert_eq!(read(&copy, "file-7"), "правка\n");
        for (link, target) in foreign_links {
            assert_eq!(&fs::read_link(copy.worktree.join(link)).unwrap(), target);
        }
        let refusal = bench.lay_out(3, Some(&copy)).unwrap_err();
        assert!(refusal.full_text().contains("stash -u"), "{refusal}");
    }

    /// Копия с прежней ссылкой в корне лечится, каким бы путём запрос ни открыли, а окну сказано, что
    /// ссылки сменились.
    #[test]
    fn misplaced_link_is_moved_on_every_way_to_open_a_request() {
        let mut bench = bench_with_dependencies("copies-ways", &["app/vendor"]);
        bench.project.push("app");
        let dependency = bench.project.join("vendor");
        let request = bench.fetch(1);
        // Окно, где открыт другой запрос, держит первую копию.
        let other_window = bench.lay_out(2, None).unwrap();
        let mut copy = bench.open(&request, None).unwrap();
        assert!(copy.take_new_dependencies());
        type Way = fn(&Bench, &PreparedRequest, Arc<ReviewCopy>) -> Arc<ReviewCopy>;
        let ways: [(&str, Way); 5] = [
            ("открыт снова", |bench, request, copy| {
                bench.open(request, Some(&copy)).unwrap()
            }),
            (
                "из кэша при запуске",
                |bench, request, copy| {
                    drop(copy);

                    bench.open(request, None).unwrap()
                },
            ),
            (
                "обновлён без новых коммитов",
                |bench, request, copy| {
                    copy.show(&bench.cache, (request, &bench.project), true)
                        .unwrap();

                    copy
                },
            ),
            (
                "обновлён по новым коммитам",
                |bench, _, copy| {
                    bench.change(1, "новее\n");
                    let request = bench.fetch(1);
                    copy.show(&bench.cache, (&request, &bench.project), true)
                        .unwrap();
                    assert_eq!(read(&copy, "file-1"), "новее\n");

                    copy
                },
            ),
            (
                "после другого запроса",
                |bench, _, copy| bench.lay_out(3, Some(&copy)).unwrap(),
            ),
        ];
        for has_record in [true, false] {
            for (name, open) in &ways {
                let wrong = copy.worktree.join("vendor");
                let right = copy.worktree.join("app/vendor");
                fs::remove_file(&right).unwrap();
                crate::platform::symlink(&dependency, &wrong).unwrap();
                if !has_record {
                    fs::remove_file(copy.worktree.with_extension("dependencies")).unwrap();
                }
                let worktree = copy.worktree.clone();
                copy = open(&bench, &request, copy);
                assert_eq!(copy.worktree, worktree, "{name}");
                assert!(!wrong.is_symlink(), "{name}");
                assert_eq!(fs::read_link(&right).unwrap(), dependency, "{name}");
                assert!(copy.take_new_dependencies(), "{name}");
                bench.open(&request, Some(&copy)).unwrap();
                assert!(!copy.take_new_dependencies(), "{name}: ссылки те же");
            }
        }
        assert_ne!(other_window.worktree, copy.worktree);
        // Зависимости поставили, когда запрос уже открыт.
        fs::create_dir(bench.project.join("node_modules")).unwrap();
        bench.open(&request, Some(&copy)).unwrap();
        assert!(copy.worktree.join("app/node_modules").is_symlink());
        assert!(copy.take_new_dependencies());
    }

    /// Запрос проекта лежит в клоне: его открывали по ссылке из другого проекта, или адреса удалённых
    /// разные. Зависимости берутся из проекта, если в нём есть коммиты запроса.
    #[test]
    fn copy_of_a_clone_gets_dependencies_of_the_project() {
        let mut bench = bench_with_dependencies("copies-clone", &["app/vendor"]);
        let top = bench.project.clone();
        for number in [1, 2] {
            bench.fetch(number);
        }
        let make = |name: &str| {
            let directory = bench.root.join(name);
            fs::create_dir_all(&directory).unwrap();
            run(&directory, &["init", "-q"]);
            let server = bench.root.join("server");
            run(
                &directory,
                &["remote", "add", "origin", &server.to_string_lossy()],
            );

            fs::canonicalize(directory).unwrap()
        };
        let (clone, second, foreign) = (make("cache/repos/b"), make("second"), make("foreign"));
        run(&second, &["fetch", "-q", "origin"]);
        run(&second, &["checkout", "-q", "main"]);
        fs::create_dir_all(second.join("app/vendor")).unwrap();
        fs::create_dir(foreign.join("vendor")).unwrap();
        bench.cache = fs::canonicalize(&bench.cache).unwrap();
        bench.project = clone;
        let requests = [1, 2].map(|number| bench.fetch(number));
        let link = |copy: &ReviewCopy| fs::read_link(copy.worktree.join("app/vendor")).ok();

        bench.project = foreign.clone();
        let copy = bench.open(&requests[0], None).unwrap();
        assert_eq!((link(&copy), copy.take_new_dependencies()), (None, false));
        // Ссылки на другой каталог проекта меняются и не считаются правкой копии.
        for project in [top.join("app"), second, top.clone()] {
            bench.project = project.clone();
            for request in &requests {
                bench.open(request, Some(&copy)).unwrap();
                assert_eq!(shown(&copy), [request.number]);
                let root = project.strip_prefix(&top).map_or(&project, |_| &top);
                assert_eq!(link(&copy), Some(root.join("app/vendor")));
                assert_eq!(untracked(&copy), ["?? app/vendor"]);
                assert_eq!(copy.take_new_dependencies(), request.number == 1);
            }
            // Из чужого проекта ссылки остаются прежними, а у окна без проекта путь пуст.
            for project in [foreign.clone(), PathBuf::new()] {
                bench.project = project;
                bench.open(&requests[1], Some(&copy)).unwrap();
                assert!(link(&copy).is_some() && !copy.take_new_dependencies());
            }
        }
        let record = copy.worktree.with_extension("dependencies");
        assert!(record.exists());
        let removed = remove_clean_worktree(&requests[0].repository, &copy.worktree);
        assert_eq!((removed, record.exists()), (Ok(true), false));
    }

    /// Просьба обновить, когда новых коммитов нет: ссылки сверены, а файлы копии прежние. Копию на
    /// другой голове или с другим запросом она не трогает.
    #[test]
    fn dependencies_are_checked_without_switching_the_copy() {
        let bench = bench_with_dependencies("copies-check-deps", &["app/vendor"]);
        let old = bench.fetch(1);
        let copy = bench.open(&old, None).unwrap();
        let link = copy.worktree.join("app/vendor");
        let check = |request: &PreparedRequest| {
            copy.take_new_dependencies();
            fs::remove_file(&link).unwrap();
            copy.check_dependencies_in(&bench.cache, request, &bench.project);
            let is_linked = link.is_symlink();
            assert_eq!(copy.take_new_dependencies(), is_linked);

            is_linked
        };
        assert!(check(&old));
        bench.change(1, "новее\n");
        let new = bench.fetch(1);
        assert!(!check(&new));
        assert_ne!(read(&copy, "file-1"), "новее\n");
        bench.open(&new, Some(&copy)).unwrap();
        assert!(!check(&old));
        assert_eq!(read(&copy, "file-1"), "новее\n");
        bench.lay_out(2, Some(&copy)).unwrap();
        assert!(!check(&new));
        assert_eq!(shown(&copy), [2]);
    }

    /// Новые коммиты не разложились, и прежний запрос остаётся открытым - с зависимостями.
    #[test]
    fn failed_switch_keeps_the_dependencies() {
        let bench = bench_with_dependencies("copies-failed-deps", &["app/vendor"]);
        let copy = bench.lay_out(1, None).unwrap();
        copy.take_new_dependencies();
        let missing = PreparedRequest {
            head: "1".repeat(40),
            ..bench.fetch(1)
        };
        assert!(bench.open(&missing, Some(&copy)).is_err());
        assert!(copy.worktree.join("app/vendor").is_symlink());
        assert!(!copy.take_new_dependencies());
    }
}
