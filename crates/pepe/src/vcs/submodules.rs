//! Состояние репозитория вместе с подмодулями: у каждого свой git, поэтому состояния его файлов и
//! текущий коммит спрашиваются в нём самом.

use std::path::Path;

use pepe_core::visible_path;
use pepe_lib::{
    infra::process::LOCAL_TIMEOUT,
    vcs::{
        queries,
        status::{RepositoryStatus, StatusEntry},
        submodules::{Checkout, FILE_NAME, Submodule},
    },
};

use crate::system::System;

/// Спрашивает git о проекте `root` и о подмодулях его репозитория; `None` - git не ответил.
pub(super) fn repository_status(system: &dyn System, root: &Path) -> Option<RepositoryStatus> {
    let toplevel = system.ask_git(root, &queries::toplevel(), LOCAL_TIMEOUT);
    let toplevel = toplevel.ok()?;
    let entries = system
        .ask_git(root, &queries::status(), LOCAL_TIMEOUT)
        .ok()?;
    let submodules = submodules_of(system, &toplevel, &entries);

    Some(RepositoryStatus::new(toplevel, entries, submodules))
}

fn exists(system: &dyn System, path: &Path) -> bool {
    system.stamp(path).is_ok_and(|stamp| stamp.is_some())
}

/// Подмодули репозитория `toplevel`, чьи состояния файлов - `entries`, вместе с вложенными.
fn submodules_of(system: &dyn System, toplevel: &Path, entries: &[StatusEntry]) -> Vec<Submodule> {
    if !exists(system, &toplevel.join(FILE_NAME)) {
        return Vec::new();
    }
    let recorded = system.ask_git(toplevel, &queries::recorded_submodules(), LOCAL_TIMEOUT);
    let recorded = recorded.unwrap_or_else(|error| {
        log!(
            "подмодули {} неизвестны: {}",
            visible_path(toplevel),
            error.full_text()
        );

        Vec::new()
    });
    if recorded.is_empty() {
        return Vec::new();
    }
    let settings = system.ask_git(toplevel, &queries::submodule_settings(), LOCAL_TIMEOUT);
    let settings = settings.unwrap_or_default();
    let mut submodules = Vec::new();
    for (path, staged) in recorded {
        let Some(root) = path.on_disk(toplevel) else {
            continue;
        };
        // Коммит в индексе уже может быть сдвинут, а записан тот, что в последнем коммите.
        let entry = entries.iter().find(|entry| entry.path == path);
        let committed = entry.and_then(|entry| entry.commits.as_ref()?.head.clone());
        let checkout = checkout(system, &root);
        let git_dir = match &checkout {
            Checkout::Present { git_dir, .. } | Checkout::Unknown { git_dir } => git_dir.as_deref(),
            Checkout::Missing => None,
        };
        let url = settings.url_of(&path, git_dir);
        let nested = match &checkout {
            Checkout::Present { entries, .. } => submodules_of(system, &root, entries),
            Checkout::Missing | Checkout::Unknown { .. } => Vec::new(),
        };
        submodules.push(Submodule {
            root,
            path,
            url,
            recorded: committed.unwrap_or(staged),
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
    let status = system.ask_git(root, &queries::status_with_commit(), LOCAL_TIMEOUT);
    let git_dir = system
        .ask_git(root, &queries::git_dir(), LOCAL_TIMEOUT)
        .ok();
    match status {
        Ok((commit, entries)) => Checkout::Present {
            commit,
            git_dir,
            entries,
        },
        Err(error) => {
            log!(
                "состояние подмодуля {} неизвестно: {}",
                visible_path(root),
                error.full_text()
            );

            Checkout::Unknown { git_dir }
        }
    }
}
