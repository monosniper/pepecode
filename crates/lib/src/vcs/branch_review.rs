//! Просмотр ветки и запроса на слияние без рабочего каталога проекта: забор голов в
//! служебные ссылки, рабочий каталог в кэше редактора, ревизия сравнения; имена на диске.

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

/// Шаги подготовки просмотра, по порядку: их номера приходят событием `ReviewStep`.
pub const STEPS: [&str; 5] = [
    t(UiText::StepRepository),
    t(UiText::StepMainBranch),
    t(UiText::StepFetch),
    t(UiText::StepWorktree),
    t(UiText::StepDiff),
];

/// Срок на команду git, идущую в сеть.
pub const GIT_NETWORK_TIMEOUT: Duration = Duration::from_secs(120);
/// Рабочий каталог просмотра, к которому не обращались дольше этого, удаляется.
const STALE_VIEW: Duration = Duration::from_secs(14 * 24 * 3600);

/// Что показать в отдельном окне, не трогая рабочий каталог проекта.
#[derive(Debug)]
pub enum ReviewTarget {
    /// Ветка из origin.
    Branch(String),
    /// Запрос на слияние по ссылке.
    Review(MergeRequest),
}

/// Готовит рабочий каталог с тем, что просили показать, в каталоге кэша редактора. Возвращает его
/// путь и ревизию, от которой считать изменения: общего предка с основной веткой сервера.
///
/// В репозитории меняется только служебное: ссылки `refs/pepe/*` с забранными головами,
/// `refs/pepe-base/*` с основной веткой сервера на момент каждого просмотра и запись
/// о рабочем каталоге. Ветки, метки, индекс и рабочий каталог проекта остаются как были.
pub fn prepare(
    root: Option<&Path>,
    target: &ReviewTarget,
    step: &dyn Fn(usize),
) -> Result<(PathBuf, Option<String>, String), String> {
    let cache = crate::platform::cache().ok_or(t(UiText::NoCacheDir))?;
    step(0);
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
    step(1);
    // Основная ветка сервера: от неё считаются изменения. Она забирается вместе с головой,
    // иначе общий предок считался бы от устаревшей локальной копии.
    let main = git::run(
        &repository,
        &["ls-remote", "--symref", "origin", "HEAD"],
        GIT_NETWORK_TIMEOUT,
    )?;
    let main = main
        .lines()
        .find_map(|line| line.strip_prefix("ref: ")?.split('\t').next());
    let main = main.filter(|main| main.starts_with("refs/heads/") && git::is_branch(&main[11..]));
    // Головы и основная ветка кладутся в ссылки просмотра: общие FETCH_HEAD и ссылка основной
    // ветки перезаписывались бы соседним просмотром между `fetch` и `merge-base`.
    let (head, base) = (
        format!("refs/pepe/{}", safe_name(&name)),
        format!("refs/pepe-base/{}", safe_name(&name)),
    );
    let mut fetch = vec![
        "fetch".to_owned(),
        "--no-tags".into(),
        "origin".into(),
        format!("+{reference}:{head}"),
    ];
    fetch.extend(main.map(|main| format!("+{main}:{base}")));
    step(2);
    let fetch: Vec<&str> = fetch.iter().map(String::as_str).collect();
    git::run(&repository, &fetch, GIT_NETWORK_TIMEOUT)?;
    let revision =
        |name: &str| git::run(&repository, &["rev-parse", "--verify", name], LOCAL_TIMEOUT);
    let head = revision(&head)?.trim().to_owned();
    step(3);
    let place = cache
        .join("worktrees")
        .join(safe_name(&repository.to_string_lossy()))
        .join(safe_name(&name));
    prune_stale_reviews(&repository, &place);
    if place.join(".git").exists() {
        git::run(
            &place,
            &["checkout", "--detach", &head],
            GIT_NETWORK_TIMEOUT,
        )?;
    } else {
        let parent = place.parent().ok_or(t(UiText::CacheNoParent))?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        git::run(
            &repository,
            &[
                "worktree",
                "add",
                "--detach",
                &place.to_string_lossy(),
                &head,
            ],
            GIT_NETWORK_TIMEOUT,
        )?;
    }
    // Клон в кэше зависимостей не ставил; у проекта они есть - языковому серверу нужны те же.
    if !repository.starts_with(&cache) {
        link_dependencies(&repository, &place);
    }
    // Время обращения - время каталога: по нему `prune_stale_reviews` находит забытые.
    if let Ok(folder) = fs::File::open(&place) {
        let _ = folder.set_modified(SystemTime::now());
    }
    step(4);
    let fork =
        main.and_then(|_| git::run(&repository, &["merge-base", &head, &base], LOCAL_TIMEOUT).ok());
    let fork = fork
        .map(|fork| fork.trim().to_owned())
        .filter(|fork| *fork != head);

    Ok((place, fork, label))
}

/// Каталоги зависимостей, которых нет в git: их ссылки кладутся в рабочий каталог просмотра.
const DEPENDENCIES: [&str; 2] = ["vendor", "node_modules"];
/// Глубина, до которой они ищутся в проекте.
const DEPENDENCY_DEPTH: usize = 3;

/// Кладёт в рабочий каталог просмотра `place` ссылки на каталоги зависимостей проекта
/// `repository` (`vendor`, `node_modules`), которые git игнорирует и которых в `place` нет.
fn link_dependencies(repository: &Path, place: &Path) {
    let mut found = Vec::new();
    find_dependencies(repository, Path::new(""), 0, &mut found);
    for relative in found {
        let (source, target) = (repository.join(&relative), place.join(&relative));
        let relative = relative.to_string_lossy();
        let ignored = git::run(
            repository,
            &["check-ignore", "-q", &relative],
            LOCAL_TIMEOUT,
        )
        .is_ok();
        if ignored && !target.exists() && target.parent().is_some_and(Path::is_dir) {
            let _ = crate::platform::symlink(&source, &target);
        }
    }
}

/// Пути от корня `root` к каталогам зависимостей не глубже `DEPENDENCY_DEPTH`.
fn find_dependencies(root: &Path, relative: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root.join(relative)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let path = relative.join(&name);
        // Ссылки не обходятся: зависимости в проекте - обычные каталоги.
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) || name == ".git" {
            continue;
        }
        match DEPENDENCIES.iter().any(|dependency| name == *dependency) {
            true => found.push(path),
            false if depth + 1 < DEPENDENCY_DEPTH => {
                find_dependencies(root, &path, depth + 1, found)
            }
            false => {}
        }
    }
}

/// Удаляет рабочие каталоги просмотра репозитория `repository` рядом с `place`, к которым не
/// обращались дольше `STALE_VIEW`, вместе с их ссылками `refs/pepe/*` и `refs/pepe-base/*`.
fn prune_stale_reviews(repository: &Path, place: &Path) {
    let Some(folder) = place.parent() else {
        return;
    };
    let old = |entry: &fs::DirEntry| {
        let modified = entry.metadata().and_then(|meta| meta.modified());
        modified.is_ok_and(|time| time.elapsed().is_ok_and(|age| age > STALE_VIEW))
    };
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    for entry in entries.filter(|entry| entry.path() != place && old(entry)) {
        let (path, name) = (entry.path(), entry.file_name());
        let path = path.to_string_lossy();
        let name = name.to_string_lossy();
        let removed = git::run(
            repository,
            &["worktree", "remove", "--force", &path],
            LOCAL_TIMEOUT,
        );
        if removed.is_ok() {
            for space in ["refs/pepe", "refs/pepe-base"] {
                let reference = format!("{space}/{name}");
                let _ = git::run(repository, &["update-ref", "-d", &reference], LOCAL_TIMEOUT);
            }
        }
    }
}

/// Локальный репозиторий запроса на слияние: открытый проект, если его origin - тот же
/// репозиторий, иначе клон в каталоге кэша (без файлов: они подгружаются по надобности).
fn repository(root: Option<&Path>, review: &MergeRequest, cache: &Path) -> Result<PathBuf, String> {
    let host = review.host.split(':').next().unwrap_or_default();
    let same = |root: &&Path| {
        let origin =
            git::run(root, &["remote", "get-url", "origin"], LOCAL_TIMEOUT).unwrap_or_default();

        git::origin(&origin) == Some((host, review.repository.as_str()))
    };
    if let Some(root) = root.filter(same) {
        return Ok(root.to_owned());
    }
    let clone = cache.join("repos").join(host).join(&review.repository);
    if !clone.join(".git").exists() {
        fs::create_dir_all(&clone).map_err(|error| error.to_string())?;
        let place = clone.to_string_lossy();
        let ssh = format!("git@{host}:{}.git", review.repository);
        let https = format!("https://{}/{}.git", review.host, review.repository);
        let cloned = |address: &str| {
            let clone = [
                "clone",
                "--filter=blob:none",
                "--no-checkout",
                "--",
                address,
                &place,
            ];

            git::run(cache, &clone, GIT_NETWORK_TIMEOUT)
        };
        cloned(&ssh).or_else(|_| cloned(&https))?;
    }

    Ok(clone)
}

/// Имя каталога или ссылки git из произвольной строки: всё, кроме латинских букв, цифр и
/// дефиса, становится `_`; хвост из хеша строки отличает строки, давшие одно имя.
fn safe_name(name: &str) -> String {
    let keep = |sign: char| sign.is_ascii_alphanumeric() || sign == '-';
    let plain: String = name
        .chars()
        .map(|sign| if keep(sign) { sign } else { '_' })
        .collect();
    let hash = crate::infra::dirs::stable_hash(name.as_bytes()) as u32;

    format!("{}-{hash:08x}", plain.trim_matches('_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignored_dependencies_are_linked_into_the_review() {
        let root = crate::infra::util::TempDir::new("review-deps");
        let (project, view) = (root.join("project"), root.join("view"));
        for dir in [
            "app/vendor/psr",
            "frontend/node_modules/x",
            "app/src/vendor_like",
            "lib",
        ] {
            fs::create_dir_all(project.join(dir)).unwrap();
        }
        fs::write(project.join(".gitignore"), "vendor/\nnode_modules/\n").unwrap();
        git::run(&project, &["init", "-q"], LOCAL_TIMEOUT).unwrap();
        fs::create_dir_all(view.join("app")).unwrap();
        link_dependencies(&project, &view);
        assert!(view.join("app/vendor/psr").is_dir());
        assert!(
            fs::symlink_metadata(view.join("app/vendor"))
                .unwrap()
                .is_symlink()
        );
        // Родителя `frontend` в просмотре нет - ссылка не кладётся.
        assert!(!view.join("frontend").exists());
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
