//! Просмотр ветки и запроса на слияние, который не трогает рабочий каталог проекта: ветка
//! забирается с сервера в служебную ссылку и раскладывается в отдельный рабочий каталог в кэше
//! редактора. Здесь же находится ревизия, от которой считать изменения.

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use crate::text::{Phrase, UiText, t};
use crate::{
    infra::process::LOCAL_TIMEOUT,
    vcs::git::{self, MergeRequest},
};

/// Шаги подготовки просмотра по порядку; номер шага приходит событием `ReviewStep`.
pub const STEPS: [UiText; 5] = [
    UiText::StepRepository,
    UiText::StepMainBranch,
    UiText::StepFetch,
    UiText::StepWorktree,
    UiText::StepDiff,
];

/// Срок команды git, которая обращается к сети.
pub const GIT_NETWORK_TIMEOUT: Duration = Duration::from_secs(120);
/// Рабочий каталог просмотра, к которому не обращались и в котором ничего не менялось дольше этого,
/// удаляется.
const MAX_WORKTREE_AGE: Duration = Duration::from_secs(14 * 24 * 3600);

/// Что показать в отдельном окне, не трогая рабочий каталог проекта.
#[derive(Debug)]
pub enum ReviewTarget {
    /// Ветка из origin.
    Branch(String),
    /// Запрос на слияние по ссылке.
    Review(MergeRequest),
}

/// Готовый просмотр.
#[derive(Clone, Debug)]
pub struct Review {
    /// Рабочий каталог с показываемым.
    pub worktree: PathBuf,
    /// Ревизия, от которой считать изменения: общий предок с основной веткой сервера.
    pub base: Option<String>,
    pub label: String,
    /// Старые рабочие каталоги, которые не удалены: в них есть незакоммиченные правки.
    pub kept_worktrees: Vec<PathBuf>,
}

/// Готовит в кэше редактора рабочий каталог с тем, что просили показать в `target`.
///
/// В репозиторий добавляются только служебные записи: ссылки `refs/pepe/*` на показанные ветки,
/// ссылки `refs/pepe-base/*` на основную ветку сервера на момент просмотра и запись о рабочем
/// каталоге. Ветки, метки, индекс и рабочий каталог проекта не меняются.
pub fn prepare(
    root: Option<&Path>,
    target: &ReviewTarget,
    report_step: &dyn Fn(usize),
) -> Result<Review, String> {
    let cache = crate::platform::cache().ok_or(t(UiText::NoCacheDir))?;
    report_step(0);
    let (repository, reference, name) = match target {
        ReviewTarget::Branch(branch) => {
            let root = root.ok_or(t(UiText::BranchNeedsProject))?;

            (
                root.to_owned(),
                format!("refs/heads/{branch}"),
                format!("branch-{branch}"),
            )
        }
        ReviewTarget::Review(review) => {
            let name = format!("review-{}", review.number);

            (
                repository(root, review, &cache)?,
                review.reference.clone(),
                name,
            )
        }
    };
    let label = match target {
        ReviewTarget::Branch(branch) => branch.clone(),
        ReviewTarget::Review(review) => format!("{} №{}", review.repository, review.number),
    };
    report_step(1);
    let worktree = cache
        .join("worktrees")
        .join(safe_name(&repository.to_string_lossy()))
        .join(safe_name(&name));
    // Проверяется до `fetch`: он двигает ссылку просмотра, и её прежняя голова стала бы ничьей.
    let is_worktree_ready = is_worktree_ready(&repository, &worktree);
    if is_worktree_ready && let Some(commit) = lost_commit(&worktree)? {
        let worktree = &crate::infra::process::quoted(&worktree.to_string_lossy());

        return Err(Phrase::LostCommits {
            commit: &commit,
            worktree,
        }
        .to_string());
    }
    // Изменения считаются от основной ветки сервера. Она забирается вместе с показываемой,
    // иначе общий предок считался бы от устаревшей локальной копии.
    let remote_head = git::run(
        &repository,
        &["ls-remote", "--symref", "origin", "HEAD"],
        GIT_NETWORK_TIMEOUT,
    )?;
    let main_branch = remote_head
        .lines()
        .find_map(|line| line.strip_prefix("ref: ")?.split('\t').next());
    let main_branch = main_branch.filter(|main_branch| {
        main_branch.starts_with("refs/heads/") && git::is_branch(&main_branch[11..])
    });
    // Головы и основная ветка кладутся в ссылки просмотра: общие FETCH_HEAD и ссылка основной
    // ветки перезаписывались бы соседним просмотром между `fetch_arguments` и `merge-base`.
    let (head_reference, base_reference) = (
        format!("refs/pepe/{}", safe_name(&name)),
        format!("refs/pepe-base/{}", safe_name(&name)),
    );
    let mut fetch_arguments = vec![
        "fetch".to_owned(),
        "--no-tags".into(),
        "origin".into(),
        format!("+{reference}:{head_reference}"),
    ];
    fetch_arguments
        .extend(main_branch.map(|main_branch| format!("+{main_branch}:{base_reference}")));
    report_step(2);
    let fetch_arguments: Vec<&str> = fetch_arguments.iter().map(String::as_str).collect();
    git::run(&repository, &fetch_arguments, GIT_NETWORK_TIMEOUT)?;
    let resolve_revision =
        |name: &str| git::run(&repository, &["rev-parse", "--verify", name], LOCAL_TIMEOUT);
    let head_revision = resolve_revision(&head_reference)?.trim().to_owned();
    report_step(3);
    let kept_worktrees = prune_stale_reviews(&repository, &worktree);
    if is_worktree_ready {
        git::run(
            &worktree,
            &["checkout", "--detach", &head_revision],
            GIT_NETWORK_TIMEOUT,
        )?;
    } else {
        let parent = worktree.parent().ok_or(t(UiText::CacheNoParent))?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        git::run(
            &repository,
            &[
                OsStr::new("worktree"),
                OsStr::new("add"),
                OsStr::new("--detach"),
                worktree.as_os_str(),
                OsStr::new(&head_revision),
            ],
            GIT_NETWORK_TIMEOUT,
        )?;
    }
    // Языковому серверу нужны зависимости. У проекта они установлены, а у клона в кэше их нет.
    if !repository.starts_with(&cache) {
        link_dependencies(&repository, &worktree);
    }
    // Время изменения каталога служит временем обращения: по нему `prune_stale_reviews` находит
    // забытые.
    if let Ok(worktree_file) = fs::File::open(&worktree) {
        let _ = worktree_file.set_modified(SystemTime::now());
    }
    report_step(4);
    let merge_base = main_branch.and_then(|_| {
        git::run(
            &repository,
            &["merge-base", &head_revision, &base_reference],
            LOCAL_TIMEOUT,
        )
        .inspect_err(|error| {
            crate::log!("merge-base {head_revision} {base_reference}: {error}");
        })
        .ok()
    });
    let merge_base = merge_base
        .map(|merge_base| merge_base.trim().to_owned())
        .filter(|merge_base| *merge_base != head_revision);

    Ok(Review {
        worktree,
        base: merge_base,
        label,
        kept_worktrees,
    })
}

/// Каталоги зависимостей, которых нет в git: их ссылки кладутся в рабочий каталог просмотра.
const DEPENDENCY_DIRECTORIES: [&str; 2] = ["vendor", "node_modules"];
/// Глубина, до которой каталоги зависимостей ищутся в проекте.
const MAX_DEPENDENCY_DEPTH: usize = 3;

/// Кладёт в рабочий каталог просмотра `worktree` ссылки на каталоги зависимостей проекта
/// `repository` (`vendor`, `node_modules`), которые git игнорирует и которых в `worktree` нет.
fn link_dependencies(repository: &Path, worktree: &Path) {
    let mut dependencies = Vec::new();
    find_dependencies(repository, Path::new(""), 0, &mut dependencies);
    let Ok(real_worktree) = fs::canonicalize(worktree) else {
        return;
    };
    // Ветка может подменить каталог ссылкой наружу: в чужой каталог ничего не кладётся.
    let is_inside = |directory: &Path| {
        directory.is_dir()
            && fs::canonicalize(directory).is_ok_and(|real| real.starts_with(&real_worktree))
    };
    for relative in dependencies {
        let (source, target) = (repository.join(&relative), worktree.join(&relative));
        let relative = relative.to_string_lossy();
        let is_ignored = git::run(
            repository,
            &["check-ignore", "-q", "--", &relative],
            LOCAL_TIMEOUT,
        )
        .is_ok();
        if is_ignored && !target.exists() && target.parent().is_some_and(is_inside) {
            let _ = crate::platform::symlink(&source, &target);
        }
    }
}

/// Пути от корня `root` к каталогам зависимостей не глубже `MAX_DEPENDENCY_DEPTH`.
fn find_dependencies(root: &Path, relative: &Path, depth: usize, dependencies: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root.join(relative)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let path = relative.join(&name);
        // По ссылкам обход не идёт: зависимости лежат в обычных каталогах.
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) || name == ".git" {
            continue;
        }
        match DEPENDENCY_DIRECTORIES
            .iter()
            .any(|dependency| name == *dependency)
        {
            true => dependencies.push(path),
            false if depth + 1 < MAX_DEPENDENCY_DEPTH => {
                find_dependencies(root, &path, depth + 1, dependencies)
            }
            false => {}
        }
    }
}

/// Удаляет рабочие каталоги просмотра репозитория `repository` рядом с `current_worktree`, к
/// которым не обращались и в которых ничего не менялось дольше `MAX_WORKTREE_AGE`, вместе с их
/// ссылками `refs/pepe/*` и `refs/pepe-base/*`. Каталоги с правками не удаляются и возвращаются.
fn prune_stale_reviews(repository: &Path, current_worktree: &Path) -> Vec<PathBuf> {
    let (Some(worktrees_directory), Some(oldest_time)) = (
        current_worktree.parent(),
        SystemTime::now().checked_sub(MAX_WORKTREE_AGE),
    ) else {
        return Vec::new();
    };
    let entries = fs::read_dir(worktrees_directory)
        .into_iter()
        .flatten()
        .flatten();
    let mut kept_worktrees = Vec::new();
    for entry in entries {
        let worktree = entry.path();
        if worktree == current_worktree || has_changed_since(&worktree, oldest_time) {
            continue;
        }
        match remove_clean_worktree(repository, &worktree) {
            Ok(true) => {}
            Ok(false) => {
                kept_worktrees.push(worktree);
                continue;
            }
            Err(error) => {
                crate::log!("просмотр {} не удалён: {error}", worktree.display());
                continue;
            }
        }
        let name = entry.file_name();
        for namespace in ["refs/pepe", "refs/pepe-base"] {
            let reference = format!("{namespace}/{}", name.to_string_lossy());
            let _ = git::run(repository, &["update-ref", "-d", &reference], LOCAL_TIMEOUT);
        }
    }

    kept_worktrees
}

/// Менялось ли в каталоге `path` что-нибудь после `time`. По ссылкам не ходит. Если прочитать не
/// удалось, считается, что менялось.
fn has_changed_since(path: &Path, time: SystemTime) -> bool {
    let Ok(metadata) = path.symlink_metadata() else {
        return true;
    };
    if metadata.modified().map_or(true, |modified| modified > time) {
        return true;
    }
    if !metadata.is_dir() {
        return false;
    }
    let Ok(mut entries) = fs::read_dir(path) else {
        return true;
    };

    entries.any(|entry| entry.map_or(true, |entry| has_changed_since(&entry.path(), time)))
}

/// Удаляет рабочий каталог просмотра `worktree`; `false` - в нём есть незакоммиченные правки или
/// коммиты, которых нет ни в одной ветке, и он остаётся.
fn remove_clean_worktree(repository: &Path, worktree: &Path) -> Result<bool, String> {
    // Правок внутри подмодулей этот вызов не видит: он в них не заходит. Каталог, где подмодули
    // извлечены, `git worktree remove` без `--force` не удаляет.
    let status_arguments = ["status", "--porcelain", "-z", "--untracked-files=all"];
    let status = git::output(worktree, &status_arguments, LOCAL_TIMEOUT)?;
    let mut dependency_links = Vec::new();
    for entry in (status.split(|&byte| byte == 0)).filter(|entry| !entry.is_empty()) {
        // Ссылки на зависимости проекта - не правки: их положил сюда редактор.
        let link = entry
            .strip_prefix(b"?? ")
            .map(|path| Path::new(crate::platform::os_str(path)))
            .filter(|path| is_dependency_link(repository, worktree, path));
        match link {
            Some(link) => dependency_links.push(worktree.join(link)),
            None => return Ok(false),
        }
    }
    if lost_commit(worktree)?.is_some() {
        return Ok(false);
    }
    for link in dependency_links {
        fs::remove_file(link).map_err(|error| error.to_string())?;
    }
    // Без `--force` git сам откажет, если правки появились после проверки.
    let arguments = [
        OsStr::new("worktree"),
        OsStr::new("remove"),
        worktree.as_os_str(),
    ];
    git::run(repository, &arguments, LOCAL_TIMEOUT)?;

    Ok(true)
}

/// Коммит рабочего каталога `worktree`, до которого не дойти ни от одной ссылки репозитория: его
/// сделали в просмотре, и после перехода на другую голову он потерялся бы.
fn lost_commit(worktree: &Path) -> Result<Option<String>, String> {
    let arguments = ["rev-list", "-n", "1", "HEAD", "--not", "--glob=refs/*"];
    let commit = git::run(worktree, &arguments, LOCAL_TIMEOUT)?;

    Ok(Some(commit.trim().to_owned()).filter(|commit| !commit.is_empty()))
}

/// Готов ли рабочий каталог `worktree`. Пока git его раскладывает, он держит на нём замок; если
/// раскладку оборвали, замок остаётся, а каталог удаляется. Если git не ответил, каталог не
/// трогается: в нём могут быть правки.
fn is_worktree_ready(repository: &Path, worktree: &Path) -> bool {
    if !worktree.join(".git").exists() {
        return false;
    }
    let arguments = ["rev-parse", "--path-format=absolute", "--git-dir"];
    let is_unfinished = git::run(worktree, &arguments, LOCAL_TIMEOUT).is_ok_and(|git_dir| {
        let git_dir = Path::new(git_dir.trim_end_matches('\n'));

        // Причину замка git пишет на языке системы, а индекс появляется, когда файлы разложены.
        fs::read(git_dir.join("locked")).is_ok_and(|reason| {
            reason.trim_ascii_end() == INITIALIZING || !git_dir.join("index").exists()
        })
    });
    if is_unfinished {
        let _ = fs::remove_dir_all(worktree);
        let path = worktree.to_string_lossy();
        // Дважды `--force`: иначе git не удалит запись запертого каталога.
        let arguments = ["worktree", "remove", "--force", "--force", &path];
        let _ = git::run(repository, &arguments, LOCAL_TIMEOUT);
    }

    !is_unfinished
}

/// Содержимое замка, который git держит на рабочем каталоге, пока его раскладывает.
const INITIALIZING: &[u8] = b"initializing";

/// Положена ли ссылка `relative` в просмотр `worktree` функцией `link_dependencies`.
fn is_dependency_link(repository: &Path, worktree: &Path, relative: &Path) -> bool {
    fs::read_link(worktree.join(relative)).is_ok_and(|target| target == repository.join(relative))
        && DEPENDENCY_DIRECTORIES
            .iter()
            .any(|name| relative.file_name() == Some(name.as_ref()))
}

/// Локальный репозиторий запроса на слияние: открытый проект, если его origin - тот же репозиторий,
/// иначе клон в каталоге кэша. Клон делается без содержимого файлов: git загрузит его, когда оно
/// понадобится.
fn repository(root: Option<&Path>, review: &MergeRequest, cache: &Path) -> Result<PathBuf, String> {
    let host = review.host.split(':').next().unwrap_or_default();
    let has_same_origin = |root: &&Path| {
        let origin =
            git::run(root, &["remote", "get-url", "origin"], LOCAL_TIMEOUT).unwrap_or_default();

        git::origin(&origin) == Some((host, review.repository.as_str()))
    };
    if let Some(root) = root.filter(has_same_origin) {
        return Ok(root.to_owned());
    }
    let clone_directory = cache.join("repos").join(host).join(&review.repository);
    if !is_clone_finished(&clone_directory) {
        let ssh = format!("git@{host}:{}.git", review.repository);
        let https = format!("https://{}/{}.git", review.host, review.repository);
        clone(&clone_directory, &[&ssh, &https], GIT_NETWORK_TIMEOUT)?;
    }

    Ok(clone_directory)
}

/// Кончился ли клон `directory`: ссылки git пишет последними, когда всё загружено. Если git не
/// ответил, клон считается готовым, иначе вместе с ним удалился бы и целый.
fn is_clone_finished(directory: &Path) -> bool {
    let arguments = ["for-each-ref", "--count=1"];

    // Без своего `HEAD` ответил бы репозиторий, внутри которого лежит каталог.
    directory.join(".git/HEAD").exists()
        && git::run(directory, &arguments, LOCAL_TIMEOUT).map_or(true, |refs| !refs.is_empty())
}

/// Клонирует репозиторий в `directory` с первого ответившего из адресов `addresses`. Клон делается
/// в соседнем каталоге и переименовывается готовым: прерванный по сроку за готовый не сойдёт.
fn clone(directory: &Path, addresses: &[&str], limit: Duration) -> Result<(), String> {
    let error_text = |error: std::io::Error| error.to_string();
    let parent = directory.parent().ok_or(t(UiText::CacheNoParent))?;
    fs::create_dir_all(parent).map_err(error_text)?;
    let unfinished =
        crate::infra::util::unfinished_dir(directory, ".pepe-clone").map_err(error_text)?;
    let clone_path = unfinished.to_string_lossy();
    let mut result = Err(String::new());
    for address in addresses {
        let _ = fs::remove_dir_all(&unfinished);
        let arguments = [
            "clone",
            "--filter=blob:none",
            "--no-checkout",
            "--",
            address,
            &clone_path,
        ];
        result = git::run(parent, &arguments, limit);
        if result.is_ok() {
            break;
        }
    }
    let result = result.and_then(|_| {
        // Такой же клон мог тем временем сделать другой процесс.
        if is_clone_finished(directory) {
            return Ok(());
        }
        if directory.exists() {
            fs::remove_dir_all(directory).map_err(error_text)?;
        }

        fs::rename(&unfinished, directory).map_err(error_text)
    });
    let _ = fs::remove_dir_all(&unfinished);

    result
}

/// Сколько знаков исходной строки остаётся в имени: имя файла длиннее 255 байт система не создаёт.
const MAX_READABLE_NAME_LENGTH: usize = 100;

/// Делает из произвольной строки имя каталога или ссылки git: всё, кроме латинских букв, цифр и
/// дефиса, заменяется на `_`. Хеш в конце различает строки, из которых иначе вышло бы одно имя.
fn safe_name(name: &str) -> String {
    let is_allowed = |sign: char| sign.is_ascii_alphanumeric() || sign == '-';
    let readable_name: String = name
        .chars()
        .map(|sign| if is_allowed(sign) { sign } else { '_' })
        .take(MAX_READABLE_NAME_LENGTH)
        .collect();
    let hash = crate::infra::dirs::stable_hash(name.as_bytes()) as u32;

    format!("{}-{hash:08x}", readable_name.trim_matches('_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignored_dependencies_are_linked_into_the_review() {
        let root = crate::infra::util::TempDir::new("review-deps");
        let (project, worktree) = (root.join("project"), root.join("view"));
        for directory in [
            "app/vendor/psr",
            "frontend/node_modules/x",
            "app/src/vendor_like",
            "-x/vendor",
            "lib",
        ] {
            fs::create_dir_all(project.join(directory)).unwrap();
        }
        fs::write(project.join(".gitignore"), "vendor/\nnode_modules/\n").unwrap();
        git::run(&project, &["init", "-q"], LOCAL_TIMEOUT).unwrap();
        for directory in ["app", "-x"] {
            fs::create_dir_all(worktree.join(directory)).unwrap();
        }
        link_dependencies(&project, &worktree);
        assert!(worktree.join("app/vendor/psr").is_dir());
        for link in ["app/vendor", "-x/vendor"] {
            let metadata = fs::symlink_metadata(worktree.join(link));
            assert!(
                metadata.is_ok_and(|metadata| metadata.is_symlink()),
                "{link}"
            );
        }
        // Родителя `frontend` в просмотре нет - ссылка не кладётся.
        assert!(!worktree.join("frontend").exists());
    }

    #[test]
    fn slug_is_a_single_name_and_differs_for_different_sources() {
        assert!(safe_name("/home/u/code/pepe").starts_with("home_u_code_pepe-"));
        assert!(
            safe_name("../../etc").starts_with("etc-") && !safe_name("../../etc").contains('/')
        );
        // Строки, дающие одно имя, различает хвост.
        assert_ne!(safe_name("feature/x"), safe_name("feature_x"));
        assert_eq!(safe_name("feature/x"), safe_name("feature/x"));
        assert!(!safe_name("ветка").contains('в'));
    }

    #[test]
    fn dependency_link_stays_inside_the_review() {
        let root = crate::infra::util::TempDir::new("review-outside");
        let (project, worktree) = (root.join("project"), root.join("view"));
        fs::create_dir_all(project.join("frontend/node_modules")).unwrap();
        fs::write(project.join(".gitignore"), "node_modules/\n").unwrap();
        git::run(&project, &["init", "-q"], LOCAL_TIMEOUT).unwrap();
        fs::create_dir_all(&worktree).unwrap();
        fs::create_dir(root.join("outside")).unwrap();
        crate::platform::symlink(root.join("outside"), worktree.join("frontend")).unwrap();
        link_dependencies(&project, &worktree);
        assert_eq!(fs::read_dir(root.join("outside")).unwrap().count(), 0);
    }

    #[test]
    fn long_branch_gets_a_name_the_file_system_takes() {
        let branch = "a/".repeat(200);
        let root = crate::infra::util::TempDir::new("review-long");
        fs::create_dir(root.join(safe_name(&branch))).unwrap();
        assert_ne!(safe_name(&branch), safe_name(&format!("{branch}b")));
    }

    /// Делает всё в каталоге `path` старше срока просмотра.
    fn make_old(path: &Path) {
        if path.is_symlink() {
            // Время самой ссылки меняет только `touch -h`.
            let is_set = std::process::Command::new("touch")
                .args(["-h", "-d", "2001-01-01"])
                .arg(path)
                .status();
            return assert!(is_set.unwrap().success());
        }
        if path.is_dir() {
            fs::read_dir(path)
                .unwrap()
                .for_each(|entry| make_old(&entry.unwrap().path()));
        }
        let old_time = SystemTime::now() - 2 * MAX_WORKTREE_AGE;
        fs::File::open(path)
            .unwrap()
            .set_modified(old_time)
            .unwrap();
    }

    #[test]
    fn stale_review_is_removed_only_without_edits() {
        let root = crate::infra::util::TempDir::new("review-stale");
        let project = root.join("project");
        fs::create_dir_all(project.join("app/src")).unwrap();
        fs::create_dir(project.join("vendor")).unwrap();
        fs::write(project.join("app/src/x.php"), "<?php\n").unwrap();
        fs::write(project.join(".gitignore"), "vendor/\n").unwrap();
        let run = |directory: &Path, arguments: &[&str]| {
            let identity = ["-c", "user.name=t", "-c", "user.email=t@t"];
            git::run(directory, &[&identity, arguments].concat(), LOCAL_TIMEOUT).unwrap()
        };
        run(&project, &["init", "-q"]);
        run(&project, &["add", "-A"]);
        run(&project, &["commit", "-q", "-m", "a"]);
        let views = root.join("views");
        let names = ["changed", "clean", "committed", "fresh", "new", "staged"];
        for name in names {
            let (view, reference) = (views.join(name), format!("refs/pepe/{name}"));
            run(&project, &["update-ref", &reference, "HEAD"]);
            let path = view.to_string_lossy();
            run(&project, &["worktree", "add", "-q", "--detach", &path]);
            link_dependencies(&project, &view);
            assert!(view.join("vendor").is_symlink());
        }
        let edit = |name: &str, file: &str| {
            let file = views.join(name).join("app/src").join(file);
            fs::write(file, "<?php\n1;\n").unwrap();
        };
        for name in ["changed", "committed", "fresh", "staged"] {
            edit(name, "x.php");
        }
        edit("new", "y.php");
        run(&views.join("staged"), &["add", "app"]);
        run(&views.join("committed"), &["commit", "-q", "-a", "-m", "b"]);
        make_old(&views);
        // Времени корня правка внутри не меняет.
        edit("fresh", "x.php");
        let mut kept = prune_stale_reviews(&project, &views.join("current"));
        kept.sort();
        let kept_names = ["changed", "committed", "new", "staged"];
        assert_eq!(kept, kept_names.map(|name| views.join(name)));
        for name in names {
            assert_eq!(views.join(name).exists(), name != "clean", "{name}");
            let reference = format!("refs/pepe/{name}");
            let arguments = ["rev-parse", "--verify", "-q", &reference];
            let has_reference = git::run(&project, &arguments, LOCAL_TIMEOUT).is_ok();
            assert_eq!(has_reference, name != "clean", "{name}");
        }
    }

    /// Репозиторий `origin` с одним коммитом и функция, которая запускает в каталоге git.
    fn repository_with_a_commit(path: &Path) -> impl Fn(&Path, &[&str]) -> String {
        let run = |directory: &Path, arguments: &[&str]| {
            let identity = ["-c", "user.name=t", "-c", "user.email=t@t"];
            git::run(directory, &[&identity, arguments].concat(), LOCAL_TIMEOUT).unwrap()
        };
        fs::create_dir_all(path).unwrap();
        fs::write(path.join("a"), "a").unwrap();
        run(path, &["init", "-q"]);
        run(path, &["add", "-A"]);
        run(path, &["commit", "-q", "-m", "a"]);

        run
    }

    #[test]
    fn worktree_outside_utf8_is_made_and_removed_in_its_place() {
        let root = crate::infra::util::TempDir::new("review-bytes");
        let (origin, name) = (
            root.join("origin"),
            crate::platform::os_string(b"\xffview".into()),
        );
        let view = root.join(name);
        let _ = repository_with_a_commit(&origin);
        let add = ["worktree", "add", "-q", "--detach"].map(OsStr::new);
        let arguments = [&add[..], &[view.as_os_str()]].concat();
        git::run(&origin, &arguments, LOCAL_TIMEOUT).unwrap();
        assert!(view.join("a").is_file());
        assert_eq!(remove_clean_worktree(&origin, &view), Ok(true));
        assert!(!view.exists());
    }

    /// Первый адрес не отвечает в срок, а от прежней попытки остался недоделанный клон.
    #[test]
    fn interrupted_clone_is_not_taken_for_a_finished_one() {
        let root = crate::infra::util::TempDir::new("review-clone");
        let origin = root.join("origin");
        let run = repository_with_a_commit(&origin);
        let clone_directory = root.join("repos/клон");
        fs::create_dir_all(&clone_directory).unwrap();
        run(&clone_directory, &["init", "-q"]);
        assert!(!is_clone_finished(&clone_directory));
        // Соединение установится, а ответа не будет.
        let silent_server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let hanging = format!("git://{}/x", silent_server.local_addr().unwrap());
        let origin = format!("file://{}", origin.display());
        let limit = Duration::from_secs(2);
        let error = clone(&clone_directory, &[&hanging], limit).unwrap_err();
        assert!(error.contains("нет ответа за 2 с"), "{error}");
        assert!(!is_clone_finished(&clone_directory));
        // По этому адресу отказывают сразу, поэтому срок здесь может быть большим.
        drop(silent_server);
        clone(&clone_directory, &[&hanging, &origin], LOCAL_TIMEOUT).unwrap();
        assert!(is_clone_finished(&clone_directory));
        let entries = fs::read_dir(root.join("repos")).unwrap().count();
        assert_eq!(entries, 1, "остатков нет");
    }

    #[test]
    fn worktree_whose_checkout_was_interrupted_is_made_again() {
        let root = crate::infra::util::TempDir::new("review-worktree");
        let (origin, view) = (root.join("origin"), root.join("view"));
        let run = repository_with_a_commit(&origin);
        let path = view.to_string_lossy().into_owned();
        let add = ["worktree", "add", "-q", "--detach", &path];
        run(&origin, &add);
        assert!(is_worktree_ready(&origin, &view));
        let lock = origin.join(".git/worktrees/view/locked");
        fs::write(&lock, "нужен").unwrap();
        assert!(is_worktree_ready(&origin, &view), "запер человек");
        fs::write(&lock, "initializing\n").unwrap();
        assert!(!is_worktree_ready(&origin, &view));
        assert!(!view.exists());
        run(&origin, &add);
        assert!(view.join("a").exists());
        fs::write(&lock, "подготовка\n").unwrap();
        fs::remove_file(lock.with_file_name("index")).unwrap();
        assert!(!is_worktree_ready(&origin, &view));
        run(&origin, &add);
        fs::write(view.join(".git"), "битый").unwrap();
        assert!(is_worktree_ready(&origin, &view), "git не ответил");
        assert!(view.join("a").exists());
    }

    #[test]
    fn commit_made_in_the_review_is_noticed() {
        let root = crate::infra::util::TempDir::new("review-commit");
        let (origin, view) = (root.join("origin"), root.join("view"));
        let run = repository_with_a_commit(&origin);
        run(
            &origin,
            &["worktree", "add", "-q", "--detach", &view.to_string_lossy()],
        );
        assert_eq!(lost_commit(&view), Ok(None));
        fs::write(view.join("a"), "b").unwrap();
        run(&view, &["commit", "-q", "-a", "-m", "b"]);
        let commit = run(&view, &["rev-parse", "HEAD"]).trim().to_owned();
        assert_eq!(lost_commit(&view), Ok(Some(commit)));
        run(&view, &["branch", "сохранено"]);
        assert_eq!(lost_commit(&view), Ok(None));
    }
}
