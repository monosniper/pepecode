//! Просмотр ветки и запроса на слияние, который не трогает рабочий каталог проекта: ветка
//! забирается с сервера в служебную ссылку и раскладывается в отдельный рабочий каталог в кэше
//! редактора. Здесь же находится ревизия, от которой считать изменения.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use crate::text::{UiText, t};
use crate::{
    infra::process::LOCAL_TIMEOUT,
    vcs::git::{self, MergeRequest},
};

/// Шаги подготовки просмотра по порядку; номер шага приходит событием `ReviewStep`.
pub const STEPS: [&str; 5] = [
    t(UiText::StepRepository),
    t(UiText::StepMainBranch),
    t(UiText::StepFetch),
    t(UiText::StepWorktree),
    t(UiText::StepDiff),
];

/// Срок команды git, которая обращается к сети.
pub const GIT_NETWORK_TIMEOUT: Duration = Duration::from_secs(120);
/// Рабочий каталог просмотра, к которому не обращались дольше этого, удаляется.
const MAX_WORKTREE_AGE: Duration = Duration::from_secs(14 * 24 * 3600);

/// Что показать в отдельном окне, не трогая рабочий каталог проекта.
#[derive(Debug)]
pub enum ReviewTarget {
    /// Ветка из origin.
    Branch(String),
    /// Запрос на слияние по ссылке.
    Review(MergeRequest),
}

/// Готовит в кэше редактора рабочий каталог с тем, что просили показать в `target`. Возвращает его
/// путь, ревизию, от которой считать изменения (общего предка с основной веткой сервера), и
/// название просмотра.
///
/// В репозиторий добавляются только служебные записи: ссылки `refs/pepe/*` на показанные ветки,
/// ссылки `refs/pepe-base/*` на основную ветку сервера на момент просмотра и запись о рабочем
/// каталоге. Ветки, метки, индекс и рабочий каталог проекта не меняются.
pub fn prepare(
    root: Option<&Path>,
    target: &ReviewTarget,
    report_step: &dyn Fn(usize),
) -> Result<(PathBuf, Option<String>, String), String> {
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
    let worktree = cache
        .join("worktrees")
        .join(safe_name(&repository.to_string_lossy()))
        .join(safe_name(&name));
    prune_stale_reviews(&repository, &worktree);
    if worktree.join(".git").exists() {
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
                "worktree",
                "add",
                "--detach",
                &worktree.to_string_lossy(),
                &head_revision,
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
        .ok()
    });
    let merge_base = merge_base
        .map(|merge_base| merge_base.trim().to_owned())
        .filter(|merge_base| *merge_base != head_revision);

    Ok((worktree, merge_base, label))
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
    for relative in dependencies {
        let (source, target) = (repository.join(&relative), worktree.join(&relative));
        let relative = relative.to_string_lossy();
        let is_ignored = git::run(
            repository,
            &["check-ignore", "-q", &relative],
            LOCAL_TIMEOUT,
        )
        .is_ok();
        if is_ignored && !target.exists() && target.parent().is_some_and(Path::is_dir) {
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
/// которым не обращались дольше `MAX_WORKTREE_AGE`, вместе с их ссылками `refs/pepe/*` и
/// `refs/pepe-base/*`.
fn prune_stale_reviews(repository: &Path, current_worktree: &Path) {
    let Some(worktrees_directory) = current_worktree.parent() else {
        return;
    };
    let is_stale = |entry: &fs::DirEntry| {
        let modified = entry.metadata().and_then(|metadata| metadata.modified());
        modified.is_ok_and(|time| time.elapsed().is_ok_and(|age| age > MAX_WORKTREE_AGE))
    };
    let entries = fs::read_dir(worktrees_directory)
        .into_iter()
        .flatten()
        .flatten();
    for entry in entries.filter(|entry| entry.path() != current_worktree && is_stale(entry)) {
        let (path, name) = (entry.path(), entry.file_name());
        let path = path.to_string_lossy();
        let name = name.to_string_lossy();
        let removal = git::run(
            repository,
            &["worktree", "remove", "--force", &path],
            LOCAL_TIMEOUT,
        );
        if removal.is_ok() {
            for namespace in ["refs/pepe", "refs/pepe-base"] {
                let reference = format!("{namespace}/{name}");
                let _ = git::run(repository, &["update-ref", "-d", &reference], LOCAL_TIMEOUT);
            }
        }
    }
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
    if !clone_directory.join(".git").exists() {
        fs::create_dir_all(&clone_directory).map_err(|error| error.to_string())?;
        let clone_path = clone_directory.to_string_lossy();
        let ssh = format!("git@{host}:{}.git", review.repository);
        let https = format!("https://{}/{}.git", review.host, review.repository);
        let clone_from = |address: &str| {
            let arguments = [
                "clone",
                "--filter=blob:none",
                "--no-checkout",
                "--",
                address,
                &clone_path,
            ];

            git::run(cache, &arguments, GIT_NETWORK_TIMEOUT)
        };
        clone_from(&ssh).or_else(|_| clone_from(&https))?;
    }

    Ok(clone_directory)
}

/// Делает из произвольной строки имя каталога или ссылки git: всё, кроме латинских букв, цифр и
/// дефиса, заменяется на `_`. Хеш в конце различает строки, из которых иначе вышло бы одно имя.
fn safe_name(name: &str) -> String {
    let is_allowed = |sign: char| sign.is_ascii_alphanumeric() || sign == '-';
    let readable_name: String = name
        .chars()
        .map(|sign| if is_allowed(sign) { sign } else { '_' })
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
            "lib",
        ] {
            fs::create_dir_all(project.join(directory)).unwrap();
        }
        fs::write(project.join(".gitignore"), "vendor/\nnode_modules/\n").unwrap();
        git::run(&project, &["init", "-q"], LOCAL_TIMEOUT).unwrap();
        fs::create_dir_all(worktree.join("app")).unwrap();
        link_dependencies(&project, &worktree);
        assert!(worktree.join("app/vendor/psr").is_dir());
        assert!(
            fs::symlink_metadata(worktree.join("app/vendor"))
                .unwrap()
                .is_symlink()
        );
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
}
