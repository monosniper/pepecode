//! Команды git, о которых просит пользователь: что они меняют и какие пути, ветки и сообщения
//! получают. Исполняет их `user_command`.

use super::{args::GitArgs, path::RepoPath, remotes::RemoteBranch, repository::Operation};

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

/// Возвращает файлы и в индексе, и на диске к коммиту `commit`.
pub fn restore_at<'a>(commit: &str, paths: impl IntoIterator<Item = &'a RepoPath>) -> GitArgs {
    let args = GitArgs::new("restore").word(format!("--source={commit}"));

    args.options(&["--staged", "--worktree"]).paths(paths)
}

/// Записывает в индекс файлы такими, какие они на диске; удалённые из него пропадают.
pub fn index_as_on_disk<'a>(paths: impl IntoIterator<Item = &'a RepoPath>) -> GitArgs {
    let args = GitArgs::new("update-index").options(&["--add", "--remove", "--replace"]);

    args.names_in_input(paths)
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

/// Отправляет ветку в одноимённую на сервере и делает её парой. С `expected` заменяет ту, если она
/// всё ещё на этом коммите.
pub fn push(target: &RemoteBranch, expected: Option<&str>) -> GitArgs {
    let RemoteBranch { remote, name } = target;
    let args = GitArgs::new("push").options(&["--progress", "-u"]);
    let args = match expected {
        Some(commit) => args.word(format!("--force-with-lease=refs/heads/{name}:{commit}")),
        None => args,
    };

    args.word(remote)
        .word(format!("refs/heads/{name}:refs/heads/{name}"))
}

/// Загружает ветки удалённого `remote`.
pub fn fetch(remote: &str) -> GitArgs {
    fetch_args().word(remote)
}

/// Загружает ветки удалённого `remote` и забывает удалённые на нём.
pub fn fetch_with_deletions(remote: &str) -> GitArgs {
    fetch_args().option("--prune").word(remote)
}

/// Загружает одну ветку сервера вместе с метками её коммитов или без них.
pub fn fetch_branch(branch: &RemoteBranch, has_tags: bool) -> GitArgs {
    let args = match has_tags {
        true => fetch_args(),
        false => fetch_args().option("--no-tags"),
    };

    args.word(&branch.remote).word(branch.refspec())
}

fn fetch_args() -> GitArgs {
    GitArgs::new("fetch").option("--progress")
}

/// Сливает `revision` в текущую ветку; без `message` сообщение пишет сам git.
pub fn merge(revision: &str, message: Option<&str>) -> GitArgs {
    let args = GitArgs::new("merge").option("--no-edit");
    let args = match message {
        Some(message) => args.option("-m").word(message),
        None => args,
    };

    args.revisions(&[revision])
}

/// Перематывает текущую ветку на `revision`.
pub fn fast_forward(revision: &str) -> GitArgs {
    let args = GitArgs::new("merge").options(&["--ff-only", "-q"]);

    args.revisions(&[revision])
}

/// Повторяет коммит `commit` в текущей ветке, даже если он пуст.
pub fn cherry_pick(commit: &str) -> GitArgs {
    let args = GitArgs::new("cherry-pick").option("--allow-empty");

    args.revisions(&[commit])
}

/// Отменяет коммит `commit` новым коммитом.
pub fn revert(commit: &str) -> GitArgs {
    let args = GitArgs::new("revert").option("--no-edit");

    args.revisions(&[commit])
}

/// Пропускает коммит, на котором остановилось действие `operation`.
pub fn skip(operation: Operation) -> GitArgs {
    GitArgs::new(operation.subcommand()).option("--skip")
}

/// Прерывает действие `operation` и возвращает всё как было.
pub fn abort(operation: Operation) -> GitArgs {
    GitArgs::new(operation.subcommand()).option("--abort")
}

/// Откладывает правки рабочей копии вместе с новыми файлами под подписью `message`.
pub fn stash(message: &str) -> GitArgs {
    let options = ["push", "-q", "--include-untracked", "-m"];

    GitArgs::new("stash").options(&options).word(message)
}

/// Возвращает отложенные правки `stash`, а без имени - последние.
pub fn return_stash(stash: Option<&str>) -> GitArgs {
    let args = GitArgs::new("stash").options(&["pop", "-q", "--index"]);

    stash.into_iter().fold(args, GitArgs::word)
}

/// Делает из отложенных правок `stash` с родителями `parents` такой же коммит с сообщением `title`;
/// его хеш git печатает.
pub fn copy_stash(stash: &str, parents: &[String], title: &str) -> GitArgs {
    // Имя автора в настройках git бывает не задано, и сам `git stash` обходится без него.
    let args = GitArgs::new("commit-tree").setting("user.name=PepeCode");
    let args = args.setting("user.email=pepe@localhost");
    let args = args.word(format!("{stash}^{{tree}}"));
    let args = args.option("-m").word(title);

    (parents.iter()).fold(args, |args, parent| args.option("-p").word(parent))
}

/// Записывает коммит `commit` с отложенными правками в `git stash` под заголовком `title`.
pub fn store_stash(commit: &str, title: &str) -> GitArgs {
    let args = GitArgs::new("stash").options(&["store", "-q", "-m"]);

    args.word(title).word(commit)
}

/// Убирает запись `stash` из `git stash`.
pub fn drop_stash(stash: &str) -> GitArgs {
    GitArgs::new("stash").options(&["drop", "-q"]).word(stash)
}

/// Заводит ветку `name` на коммите `start`; с `switches` переходит на неё.
pub fn create_branch(name: &str, start: &str, switches: bool) -> GitArgs {
    match switches {
        true => GitArgs::new("checkout")
            .options(&["-q", "--no-track", "-b"])
            .word(name)
            .revisions(&[start]),
        false => GitArgs::new("branch")
            .option("--no-track")
            .revisions(&[name, start]),
    }
}

/// Переходит на свою ветку `name`.
pub fn switch_branch(name: &str) -> GitArgs {
    // Без `--` имя удалённой ветки, которое совпало с файлом, вернуло бы файл из индекса.
    GitArgs::new("checkout").revisions(&[name]).without_paths()
}

/// Заводит свою ветку, которая следит за веткой сервера `branch`, и переходит на неё.
pub fn track_branch(branch: &RemoteBranch) -> GitArgs {
    let args = GitArgs::new("checkout").options(&["--track", "-b"]);

    args.word(&branch.name).revisions(&[&branch.to_string()])
}

pub fn rename_branch(old_name: &str, name: &str) -> GitArgs {
    let args = GitArgs::new("branch").option("-m");

    args.revisions(&[old_name, name])
}

/// Удаляет ветку, даже если её коммитов нет в других.
pub fn delete_branch(name: &str) -> GitArgs {
    let args = GitArgs::new("branch").options(&["-q", "-D"]);

    args.revisions(&[name])
}

#[cfg(test)]
mod tests {
    use std::{fs, slice};

    use super::*;
    use crate::{
        infra::{process::LOCAL_TIMEOUT, util::write_program},
        vcs::{
            git as git_program, queries,
            test_repository::{
                ODD_NAMES, OddRepository, git, git_line, odd_path, odd_paths, text_of,
            },
            user_command::{Observer, USER_TIMEOUT, UserResult, run_for_user},
        },
    };

    /// Исполняет команду от лица автора тестов.
    fn run(repository: &OddRepository, args: GitArgs) -> UserResult {
        let args = args.with_settings(&["user.name=t", "user.email=t@t"]);

        run_for_user(&repository.root, &args, USER_TIMEOUT, &Observer::NONE).unwrap()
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

    /// Ветку с именем на `-` git не заводит, но она бывает на сервере и остаётся после чужих
    /// программ: ни одна команда и ни один вопрос не принимают её за ключ.
    #[test]
    fn branch_named_like_an_option_is_a_branch() {
        let repository = OddRepository::new("commands-branch");
        let root = &repository.root;
        let line = |arguments: &[&str]| git_line(root, arguments);
        let first = line(&["rev-parse", "HEAD"]);
        repository.edit_all("правка");
        let second = repository.commit("второй");
        for reference in ["refs/heads/-x", "refs/remotes/origin/-x"] {
            line(&["update-ref", reference, &first]);
        }
        let branch = RemoteBranch::new("origin", "-x");
        let ask = |query| git_program::answer(root, &query, LOCAL_TIMEOUT).unwrap();
        for name in ["-x", &branch.to_string(), &branch.reference()] {
            assert_eq!(ask(queries::commit(name)), first, "{name}");
            assert_eq!(ask(queries::merge_base("HEAD", name)), first, "{name}");
            let distance = git_program::answer(root, &queries::distance(name), LOCAL_TIMEOUT);
            assert_eq!(distance, Ok((1, 0)), "{name}");
        }
        let commits = queries::last_commits("-x", 5);
        let commits = git_program::answer(root, &commits, LOCAL_TIMEOUT).unwrap();
        assert_eq!(commits[0].hash, first);

        done(&repository, create_branch("y", "-x", false));
        done(&repository, create_branch("z", "refs/heads/-x", true));
        assert_eq!(line(&["rev-parse", "HEAD"]), first);
        done(&repository, create_branch("w", &second, false));
        done(&repository, switch_branch("main"));
        done(&repository, merge("-x", None));
        done(&repository, fast_forward("origin/-x"));
        done(&repository, rename_branch("-x", "x"));
        done(&repository, delete_branch("x"));
        let left = git_program::answer(root, &queries::local_branches(), LOCAL_TIMEOUT).unwrap();
        let mut left: Vec<String> = left.into_iter().map(|branch| branch.name).collect();
        left.sort();
        assert_eq!(left, ["main", "w", "y", "z"]);
    }

    /// Прерванная перемотка: в индекс уходят только названные файлы, а не похожие на их имена.
    #[test]
    fn interrupted_update_is_finished_by_the_named_files() {
        let repository = OddRepository::new("commands-update");
        let first = git_line(&repository.root, &["rev-parse", "HEAD"]);
        repository.edit_all("правка");
        let second = repository.commit("второй");
        let changes = queries::tree_changes(&first, &second);
        let changes = git_program::answer(&repository.root, &changes, LOCAL_TIMEOUT).unwrap();
        assert_eq!(changes.into_keys().collect::<Vec<_>>(), odd_paths());
        git(&repository.root, &["reset", "-q", "--hard", &first]);
        let names = [&b"*.rs"[..], b"-n", b"a\nb.txt", b"\xff\xfe/\xd1\x84.txt"];
        let mut paths = names.map(odd_path);
        paths.sort();
        done(&repository, restore_at(&second, &paths));
        assert_eq!(staged(&repository), paths);
        git(&repository.root, &["reset", "-q"]);
        done(&repository, index_as_on_disk(&paths));
        assert_eq!(staged(&repository), paths);
    }
}
