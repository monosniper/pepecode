//! Состояние репозитория вместе с подмодулями: у каждого свой git, поэтому состояния его файлов и
//! текущий коммит спрашиваются в нём самом.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_lib::{
    infra::process::LOCAL_TIMEOUT,
    vcs::{
        status::{RepositoryStatus, STATUS_COMMAND, StatusEntry, entries, name_statuses},
        submodules::{
            Checkout, FILE_NAME, INDEX_COMMAND, LIST_COMMAND, Submodule, current_commit, listed,
            recorded_commits,
        },
    },
};
use pepe_ui::git_status::GitStatuses;

use crate::system::System;

/// Спрашивает git о проекте `root` и о подмодулях его репозитория; `None` - git не ответил.
pub(super) fn repository_status(system: &dyn System, root: &Path) -> Option<RepositoryStatus> {
    let toplevel = system.git(root, &["rev-parse", "--show-toplevel"], LOCAL_TIMEOUT);
    let toplevel = PathBuf::from(toplevel.ok()?.trim_end());
    let output = system.git(root, &STATUS_COMMAND, LOCAL_TIMEOUT).ok()?;
    let entries = entries(&output);
    let submodules = submodules_of(system, &toplevel, &entries);

    Some(RepositoryStatus {
        toplevel,
        entries: Arc::new(entries),
        submodules: Arc::new(submodules),
    })
}

fn exists(system: &dyn System, path: &Path) -> bool {
    system.stamp(path).is_ok_and(|stamp| stamp.is_some())
}

/// Подмодули репозитория `toplevel`, чьи состояния файлов - `entries`, вместе с вложенными.
fn submodules_of(system: &dyn System, toplevel: &Path, entries: &[StatusEntry]) -> Vec<Submodule> {
    if !exists(system, &toplevel.join(FILE_NAME)) {
        return Vec::new();
    }
    let git = |arguments: &[&str]| {
        let output = system.git(toplevel, arguments, LOCAL_TIMEOUT);

        output.unwrap_or_default()
    };
    let listed = listed(&git(&LIST_COMMAND));
    if listed.is_empty() {
        return Vec::new();
    }
    let paths: Vec<&str> = listed.iter().map(|(path, _)| path.as_str()).collect();
    let index = git(&[&INDEX_COMMAND[..], &paths].concat());
    let recorded_commits = recorded_commits(&index);
    let mut submodules = Vec::new();
    for (path, url) in &listed {
        let Some((_, staged)) = recorded_commits.iter().find(|(it, _)| it == path) else {
            continue;
        };
        // Коммит в индексе уже может быть сдвинут, а записан тот, что в последнем коммите.
        let entry = entries.iter().find(|entry| entry.path == *path);
        let committed = entry.and_then(|entry| entry.commits.as_ref()?.head.clone());
        let root = toplevel.join(path);
        let checkout = checkout(system, &root);
        let nested = match &checkout {
            Checkout::Present { entries, .. } => submodules_of(system, &root, entries),
            Checkout::Missing => Vec::new(),
        };
        submodules.push(Submodule {
            root,
            path: path.clone(),
            url: url.clone(),
            recorded: committed.unwrap_or_else(|| (*staged).to_owned()),
            checkout,
        });
        submodules.extend(nested);
    }

    submodules
}

fn checkout(system: &dyn System, root: &Path) -> Checkout {
    // В директории без `.git` ответил бы основной репозиторий.
    if !exists(system, &root.join(".git")) {
        return Checkout::Missing;
    }
    let status_command = [&STATUS_COMMAND[..], &["--branch"]].concat();
    let output = system.git(root, &status_command, LOCAL_TIMEOUT);
    let output = output.unwrap_or_default();
    let git_dir = system.git(root, &["rev-parse", "--absolute-git-dir"], LOCAL_TIMEOUT);

    Checkout::Present {
        commit: current_commit(&output).map(str::to_owned),
        git_dir: git_dir.ok().map(|dir| dir.trim_end().into()),
        entries: entries(&output),
    }
}

/// Состояния для цвета имён в проекте `root`: у файлов подмодуля - из его репозитория.
pub(super) fn colored_names(root: &Path, status: &RepositoryStatus) -> GitStatuses {
    let own = name_statuses(&status.toplevel, &status.entries);
    let inner = (status.submodules.iter())
        .flat_map(|submodule| name_statuses(&submodule.root, submodule.entries()));
    let submodule_roots: HashSet<_> = (status.submodules.iter())
        .map(|submodule| submodule.root.clone())
        .collect();

    GitStatuses::new(root, own.chain(inner), submodule_roots)
}
