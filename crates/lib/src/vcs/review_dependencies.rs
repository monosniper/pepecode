//! Ссылки на зависимости проекта в копии просмотра запроса на слияние. В репозитории зависимостей
//! нет, а сервер языка читает копию как проект и без них не находит чужих классов.

use std::{
    collections::BTreeSet,
    fs::{self, FileType},
    path::{Path, PathBuf},
};

use pepe_ui::project_files::LIBRARY_DIRS;

use super::{git, merge_requests::PreparedRequest};
use crate::{
    infra::{failure::Failure, process::LOCAL_TIMEOUT},
    platform::{os_str, symlink},
};

/// Глубина, до которой каталоги зависимостей ищутся в проекте.
const MAX_DEPENDENCY_DEPTH: usize = 3;

/// Каталоги зависимостей проекта (`library_dirs` языков).
pub(super) struct Dependencies {
    /// Корень репозитория проекта.
    toplevel: PathBuf,
    /// Пути каталогов от корня.
    paths: BTreeSet<PathBuf>,
}

impl Dependencies {
    /// Зависимости для копии запроса `request`, открытого из проекта `project`; `None` - взять их
    /// неоткуда. Репозиторием запроса бывает и не этот проект: клон в кэше `cache`, где зависимостей
    /// нет, или другой каталог того же проекта. Такой запрос помнится с прошлого раза, а клон нужен
    /// и тогда, когда по адресам удалённых проект не узнать.
    pub(super) fn of_request(
        cache: &Path,
        request: &PreparedRequest,
        project: &Path,
    ) -> Option<Self> {
        let repository = &request.repository;
        let source = if project == repository || has_commit(project, &request.base) {
            project
        } else if repository.starts_with(cache) {
            return None;
        } else {
            repository
        };

        Self::find(source)
            .inspect_err(|error| log!("зависимости {} не найдены: {error}", source.display()))
            .ok()
    }

    /// Зависимости репозитория, в котором лежит `project`: его корень или подкаталог.
    fn find(project: &Path) -> Result<Self, Failure> {
        let (toplevel, prefix) = toplevel_and_prefix(project)?;
        let mut paths = BTreeSet::new();
        // Подкаталог обходится и сам: от корня до его зависимостей глубины может не хватить.
        for start in [Path::new(""), &prefix] {
            find_libraries(&toplevel, start, 0, FileType::is_dir, &mut paths);
        }

        Ok(Dependencies { toplevel, paths })
    }

    /// Зависимости, ссылки на которые стоят в `worktree` на своих местах.
    pub(super) fn linked(&self, worktree: &Path) -> BTreeSet<&Path> {
        let is_linked = |path: &&Path| is_link_to(&self.toplevel, worktree, path);

        self.paths
            .iter()
            .map(PathBuf::as_path)
            .filter(is_linked)
            .collect()
    }

    /// Кладёт в копию просмотра `worktree` репозитория `repository` ссылки на зависимости, которые
    /// git игнорирует и которых в ней нет. Ссылка стоит по тому же пути от корня репозитория, что и
    /// сам каталог; прежние ссылки редактора не на своём месте или на другой проект убираются.
    /// `true` - такие были.
    pub(super) fn link(&self, repository: &Path, worktree: &Path) -> Result<bool, Failure> {
        let mut has_removed = self.remove_misplaced(worktree)?;
        // Вся копия обходится, только когда источник ссылок сменился или ещё не записан.
        if read_source(worktree).as_ref() != Some(&self.toplevel) {
            has_removed |= self.remove_former(repository, worktree)?;
            // Запись раньше самих ссылок: без неё они показались бы правкой пользователя.
            fs::write(
                source_file(worktree),
                self.toplevel.as_os_str().as_encoded_bytes(),
            )?;
        }
        let real_worktree = fs::canonicalize(worktree)?;
        // Ветка может подменить каталог ссылкой наружу: в чужой каталог ничего не кладётся.
        let is_inside = |directory: &Path| {
            directory.is_dir()
                && fs::canonicalize(directory).is_ok_and(|real| real.starts_with(&real_worktree))
        };
        for relative in &self.paths {
            let target = worktree.join(relative);
            if target.exists() || !target.parent().is_some_and(is_inside) {
                continue;
            }
            let path = relative.to_string_lossy();
            let is_ignored = git::run(
                &self.toplevel,
                &["check-ignore", "-q", "--", &path],
                LOCAL_TIMEOUT,
            )
            .is_ok();
            if is_ignored && let Err(error) = symlink(self.toplevel.join(relative), &target) {
                log!("ссылка {} не поставлена: {error}", target.display());
            }
        }

        Ok(has_removed)
    }

    /// Убирает из `worktree` ссылки, которые прежние версии ставили по пути от открытого
    /// подкаталога: такой путь - конец настоящего.
    fn remove_misplaced(&self, worktree: &Path) -> Result<bool, Failure> {
        let mut has_removed = false;
        for relative in &self.paths {
            let source = self.toplevel.join(relative);
            let mut rest = relative.components();
            while rest.next().is_some() && !rest.as_path().as_os_str().is_empty() {
                let link = worktree.join(rest.as_path());
                if fs::read_link(&link).is_ok_and(|target| target == source) {
                    fs::remove_file(link)?;
                    has_removed = true;
                }
            }
        }

        Ok(has_removed)
    }

    /// Убирает из `worktree` ссылки редактора на зависимости другого проекта и прежние не на своём
    /// месте, даже если самих зависимостей уже нет.
    fn remove_former(&self, repository: &Path, worktree: &Path) -> Result<bool, Failure> {
        let roots = own_roots(repository, worktree)?;
        let mut links = BTreeSet::new();
        find_libraries(worktree, Path::new(""), 0, FileType::is_symlink, &mut links);
        let is_former = |link: &PathBuf| {
            is_own_link(&roots, worktree, link) && !is_link_to(&self.toplevel, worktree, link)
        };
        links.retain(is_former);
        for link in &links {
            fs::remove_file(worktree.join(link))?;
        }

        Ok(!links.is_empty())
    }
}

/// Есть ли в проекте `project` коммит `commit`: тогда это тот же репозиторий, что у запроса, как бы
/// ни звались его удалённые.
fn has_commit(project: &Path, commit: &str) -> bool {
    let revision = format!("{commit}^{{commit}}");

    // У окна без проекта путь пуст.
    !project.as_os_str().is_empty()
        && git::run(project, &["cat-file", "-e", &revision], LOCAL_TIMEOUT).is_ok()
}

/// Файл рядом с копией `worktree`: корень репозитория, на зависимости которого ведут её ссылки.
fn source_file(worktree: &Path) -> PathBuf {
    worktree.with_extension("dependencies")
}

fn read_source(worktree: &Path) -> Option<PathBuf> {
    let content = fs::read(source_file(worktree)).ok()?;

    Some(PathBuf::from(os_str(&content)))
}

/// Копии `worktree` больше нет, и её ссылок тоже.
pub(super) fn forget_source(worktree: &Path) {
    _ = fs::remove_file(source_file(worktree));
}

/// Корень репозитория, в котором лежит проект `project`, и путь от корня к проекту. Рабочие
/// каталоги просмотра git раскладывает от корня, где бы ни лежал проект.
fn toplevel_and_prefix(project: &Path) -> Result<(PathBuf, PathBuf), Failure> {
    let ask = |option: &str| {
        let output = git::output(project, &["rev-parse", option], LOCAL_TIMEOUT)?;
        let path = output.strip_suffix(b"\n").unwrap_or(&output);

        Ok::<_, Failure>(PathBuf::from(os_str(path)))
    };
    let prefix = ask("--show-prefix")?;
    // Путь к корню остаётся как есть: git раскрыл бы в нём символические ссылки, и прежние ссылки
    // на зависимости перестали бы узнаваться.
    let toplevel = match prefix.as_os_str().is_empty() {
        true => project.to_owned(),
        false => ask("--show-toplevel")?,
    };

    Ok((toplevel, prefix))
}

/// Собирает пути от `root` к каталогам зависимостей не глубже `MAX_DEPENDENCY_DEPTH` от
/// `relative`; `is_wanted` выбирает сами каталоги или ссылки на них.
fn find_libraries(
    root: &Path,
    relative: &Path,
    depth: usize,
    is_wanted: fn(&FileType) -> bool,
    libraries: &mut BTreeSet<PathBuf>,
) {
    let Ok(entries) = fs::read_dir(root.join(relative)) else {
        return;
    };
    for entry in entries.flatten() {
        let (name, Ok(kind)) = (entry.file_name(), entry.file_type()) else {
            continue;
        };
        let path = relative.join(&name);
        if LIBRARY_DIRS.iter().any(|library| name == *library) {
            if is_wanted(&kind) {
                libraries.insert(path);
            }
        // По ссылкам обход не идёт: зависимости лежат в обычных каталогах.
        } else if kind.is_dir() && name != ".git" && depth + 1 < MAX_DEPENDENCY_DEPTH {
            find_libraries(root, &path, depth + 1, is_wanted, libraries);
        }
    }
}

/// Ссылки на зависимости, которые положил в `worktree` редактор и которых git не игнорирует, вместе
/// с прежними не на своём месте; `None` - в каталоге есть и незакоммиченные правки.
pub(super) fn dependency_links(
    repository: &Path,
    worktree: &Path,
) -> Result<Option<Vec<PathBuf>>, Failure> {
    // Правок внутри подмодулей этот вызов не видит: он в них не заходит. Каталог, где подмодули
    // извлечены, `git worktree remove` без `--force` не удаляет.
    let status_arguments = ["status", "--porcelain", "-z", "--untracked-files=all"];
    let status = git::output(worktree, &status_arguments, LOCAL_TIMEOUT)?;
    let roots = own_roots(repository, worktree)?;
    let link = |entry: &[u8]| {
        let path = Path::new(os_str(entry.strip_prefix(b"?? ")?));

        is_own_link(&roots, worktree, path).then(|| worktree.join(path))
    };
    let entries = status.split(|&byte| byte == 0);

    Ok(entries
        .filter(|entry| !entry.is_empty())
        .map(link)
        .collect())
}

/// Каталоги, от которых редактор ставил ссылки в копию `worktree` репозитория `repository`: корень
/// репозитория, сам открытый каталог (от него считали прежние версии) и записанный источник.
fn own_roots(repository: &Path, worktree: &Path) -> Result<Vec<PathBuf>, Failure> {
    let (toplevel, _) = toplevel_and_prefix(repository)?;
    let mut roots = vec![toplevel, repository.to_owned()];
    roots.extend(read_source(worktree));

    Ok(roots)
}

/// Ведёт ли ссылка `relative` в `worktree` на каталог по тому же пути от `root`.
fn is_link_to(root: &Path, worktree: &Path, relative: &Path) -> bool {
    fs::read_link(worktree.join(relative)).is_ok_and(|target| target == root.join(relative))
}

/// Положил ли ссылку `relative` в `worktree` редактор: она ведёт на зависимость от одного из
/// каталогов `roots`.
fn is_own_link(roots: &[PathBuf], worktree: &Path, relative: &Path) -> bool {
    let is_library = |name: &&str| relative.file_name() == Some(name.as_ref());

    LIBRARY_DIRS.iter().any(is_library)
        && (roots.iter()).any(|root| is_link_to(root, worktree, relative))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::util::TempDir;

    /// Кладёт в `worktree` ссылки на зависимости `project`; `false` - не вышло.
    fn link(project: &Path, worktree: &Path) -> bool {
        let dependencies = Dependencies::find(project).unwrap();

        dependencies.link(project, worktree).is_ok()
    }

    #[test]
    fn ignored_dependencies_are_linked_into_the_review() {
        let root = TempDir::new("review-deps");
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
        assert!(link(&project, &worktree));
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
    fn dependency_link_stays_inside_the_review() {
        let root = TempDir::new("review-outside");
        let (project, worktree) = (root.join("project"), root.join("view"));
        fs::create_dir_all(project.join("frontend/node_modules")).unwrap();
        fs::write(project.join(".gitignore"), "node_modules/\n").unwrap();
        git::run(&project, &["init", "-q"], LOCAL_TIMEOUT).unwrap();
        fs::create_dir_all(&worktree).unwrap();
        fs::create_dir(root.join("outside")).unwrap();
        crate::platform::symlink(root.join("outside"), worktree.join("frontend")).unwrap();
        assert!(link(&project, &worktree));
        assert_eq!(fs::read_dir(root.join("outside")).unwrap().count(), 0);
    }

    /// Проект открыт из подкаталога глубже, чем обходится репозиторий от корня.
    #[test]
    fn dependencies_of_a_deep_project_are_linked() {
        let root = TempDir::new("review-deep");
        let root = fs::canonicalize(&root).unwrap();
        let (top, worktree) = (root.join("project"), root.join("view"));
        let project = top.join("a/b/c");
        fs::create_dir_all(project.join("vendor")).unwrap();
        fs::write(top.join(".gitignore"), "vendor/\n").unwrap();
        git::run(&top, &["init", "-q"], LOCAL_TIMEOUT).unwrap();
        fs::create_dir_all(worktree.join("a/b/c")).unwrap();
        assert!(link(&project, &worktree));
        let link = fs::read_link(worktree.join("a/b/c/vendor"));
        assert_eq!(link.unwrap(), project.join("vendor"));
    }
}
