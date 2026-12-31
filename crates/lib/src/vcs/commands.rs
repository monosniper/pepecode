//! Команды git, о которых просит пользователь: что они меняют и какие пути, ветки и сообщения
//! получают. Исполняет их `user_command`.

use super::{args::GitArgs, path::RepoPath};

/// Добавляет файлы в индекс такими, какие они на диске, вместе с удалёнными.
pub fn stage<'a>(paths: impl IntoIterator<Item = &'a RepoPath>) -> GitArgs {
    GitArgs::new("add").option("-A").paths(paths)
}

/// Убирает файлы из индекса; рабочая копия не меняется.
pub fn unstage<'a>(paths: impl IntoIterator<Item = &'a RepoPath>) -> GitArgs {
    GitArgs::new("reset").option("-q").paths(paths)
}

/// Возвращает файлы и в индексе, и на диске к последнему коммиту.
pub fn restore_committed<'a>(paths: impl IntoIterator<Item = &'a RepoPath>) -> GitArgs {
    GitArgs::new("checkout").revisions(&["HEAD"]).paths(paths)
}

/// Возвращает файлы на диске к коммиту `commit`; индекс не меняется.
pub fn restore_worktree<'a>(
    commit: &str,
    paths: impl IntoIterator<Item = &'a RepoPath>,
) -> GitArgs {
    let args = GitArgs::new("restore").word(format!("--source={commit}"));

    args.option("--worktree").paths(paths)
}

/// Удаляет файлы и из индекса, и с диска.
pub fn remove<'a>(paths: impl IntoIterator<Item = &'a RepoPath>) -> GitArgs {
    GitArgs::new("rm").options(&["-f", "-q"]).paths(paths)
}

/// Как закоммитить то, что лежит в индексе.
#[derive(Clone, Copy, Debug, Default)]
pub struct CommitOptions {
    /// Дополнить последний коммит.
    pub amends: bool,
    pub without_hooks: bool,
}

/// Коммит с сообщением `message`; с пустым остаётся прежнее.
pub fn commit(message: &str, options: CommitOptions) -> GitArgs {
    let mut args = GitArgs::new("commit").option("-q");
    if options.amends {
        args = args.option("--amend");
    }
    if options.without_hooks {
        args = args.option("--no-verify");
    }

    match message.is_empty() {
        true => args.option("--no-edit"),
        false => args.options(&["-F", "-"]).input(message),
    }
}

/// Отменяет последний коммит: его правки остаются в индексе. У первого коммита (`has_parent` -
/// `false`) отменяется сама ветка.
pub fn undo_commit(has_parent: bool) -> GitArgs {
    match has_parent {
        true => GitArgs::new("reset")
            .option("--soft")
            .revisions(&["HEAD~1"]),
        false => GitArgs::new("update-ref").options(&["-d", "HEAD"]),
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, slice};

    use super::*;
    use crate::{
        infra::util::write_program,
        vcs::{
            test_repository::{ODD_NAMES, OddRepository, git, git_line, odd_path, text_of},
            user_command::{Observer, USER_TIMEOUT, UserResult, execute_for_user},
        },
    };

    /// Исполняет команду от лица автора тестов.
    fn run(repository: &OddRepository, args: GitArgs) -> UserResult {
        let args = args.with_settings(&["user.name=t", "user.email=t@t"]);

        execute_for_user(&repository.root, &args, USER_TIMEOUT, &Observer::NONE).unwrap()
    }

    fn done(repository: &OddRepository, args: GitArgs) {
        let result = run(repository, args);
        assert!(matches!(result, UserResult::Done { .. }), "{result:?}");
    }

    /// Пути, которые лежат в индексе не такими, как в последнем коммите.
    fn staged(repository: &OddRepository) -> Vec<RepoPath> {
        let output = git(
            &repository.root,
            &["diff", "--cached", "--name-only", "--no-renames", "-z"],
        );
        let names = output.split(|&byte| byte == 0);

        names
            .filter(|name| !name.is_empty())
            .map(odd_path)
            .collect()
    }

    /// Каждая команда касается только названного файла: ни соседа, который подходит под его имя как
    /// под шаблон, ни файла, чьё имя выглядит так же.
    #[test]
    fn command_touches_only_the_named_file() {
        let repository = OddRepository::new("commands-odd");
        repository.edit_all("правка");
        for name in ODD_NAMES {
            let path = odd_path(name);
            done(&repository, stage([&path]));
            assert_eq!(staged(&repository), slice::from_ref(&path), "{path:?}");
            done(&repository, unstage([&path]));
            assert_eq!(staged(&repository), [], "{path:?}");
        }
        let edited = |name: &[u8]| fs::read(repository.file(name)).unwrap() != text_of(name);
        for (index, name) in ODD_NAMES.iter().enumerate() {
            let restore = match index % 2 {
                0 => restore_committed([&odd_path(name)]),
                _ => restore_worktree("HEAD", [&odd_path(name)]),
            };
            done(&repository, restore);
            let still_edited = ODD_NAMES.iter().filter(|name| edited(name)).count();
            assert_eq!(still_edited, ODD_NAMES.len() - index - 1, "{index}");
            assert!(!edited(name));
        }
        done(&repository, remove([&odd_path(b"*")]));
        assert_eq!(staged(&repository), [odd_path(b"*")]);
        assert!(!repository.file(b"*").exists() && repository.file(b"x.rs").exists());
    }

    /// Хук ищет файлы своим шаблоном: ключ, с которым пути берутся буквально, до него не доходит.
    #[test]
    fn hook_finds_its_files_by_a_mask() {
        let repository = OddRepository::new("commands-hook");
        let hook = "test -z \"$GIT_LITERAL_PATHSPECS\" || exit 1\n\
                    test -n \"$(git diff --cached --name-only -- '*.rs')\"";
        write_program(&repository.root.join(".git/hooks/pre-commit"), hook);
        repository.edit_all("правка");
        done(&repository, stage([&odd_path(b"a.txt")]));
        let commit_args = || commit("правка", CommitOptions::default());
        let refused = run(&repository, commit_args());
        assert!(matches!(refused, UserResult::Refused { .. }), "{refused:?}");
        done(&repository, stage([&odd_path(b"x.rs")]));
        done(&repository, commit_args());
        let subject = git_line(&repository.root, &["log", "-1", "--format=%s"]);
        assert_eq!(subject, "правка");
        assert_eq!(staged(&repository), []);
        done(&repository, undo_commit(true));
        let expected = [b"a.txt", &b"x.rs"[..]].map(odd_path);
        assert_eq!(staged(&repository), expected);
    }
}
