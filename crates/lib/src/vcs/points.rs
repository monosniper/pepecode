//! Точки: снимки рабочей копии вместе с новыми файлами. Снимок собирается через временный индекс, и
//! ни индекс, ни ветки, ни stash пользователя он не трогает.

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use super::user_command::{call_for_user, ignore_machine_settings};
use crate::{
    infra::{
        failure::Failure,
        process::{self, LOCAL_TIMEOUT, ProcessOutput},
    },
    text::{Phrase, UiText, shown},
};

/// Каталог ссылок, под которыми лежат точки.
pub const POINT_REFERENCES: &str = "refs/pepe/points/";
/// Сколько точка хранится.
pub const POINT_LIFETIME_DAYS: usize = 14;
pub const POINT_LIFETIME: Duration = Duration::from_secs(POINT_LIFETIME_DAYS as u64 * 24 * 60 * 60);
/// Первый снимок большого проекта с новыми файлами длится дольше обычной команды.
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(120);
/// Точка старше не годится вместо новой, даже если файлы с неё не менялись.
const MAX_REUSED_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// Команда, которая перечисляет точки: новые первыми.
pub const POINTS_COMMAND: [&str; 4] = [
    "for-each-ref",
    "--sort=-refname",
    "--format=%(objectname)%00%(refname)%00%(committerdate:unix)%00%(committerdate:format-local:%d.%m.%Y %H:%M)%00%(contents:subject)",
    POINT_REFERENCES,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedPoint {
    pub commit: String,
    pub reference: String,
    /// Секунды от начала эпохи и то же время для человека.
    pub time: u64,
    pub shown_time: String,
    /// Перед чем поставлена.
    pub reason: String,
}

/// Точки из вывода `POINTS_COMMAND`.
pub fn points(output: &str) -> Vec<SavedPoint> {
    let lines = output.lines().filter_map(|line| {
        let mut parts = line.splitn(5, '\0');

        Some(SavedPoint {
            commit: parts.next()?.to_owned(),
            reference: parts.next()?.to_owned(),
            time: parts.next()?.parse().ok()?,
            shown_time: parts.next()?.to_owned(),
            reason: parts.next()?.to_owned(),
        })
    });

    lines.collect()
}

/// Временный индекс; удаляется вместе со значением.
struct TemporaryIndex(PathBuf);

impl TemporaryIndex {
    /// Копия индекса `index`: с ней git перечитывает только изменённые файлы.
    fn copy_of(index: &Path, directory: &Path) -> io::Result<Self> {
        let nanoseconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let name = format!("pepe-index-{}-{nanoseconds}", std::process::id());
        let copy = TemporaryIndex(directory.join(name));
        match fs::copy(index, &copy.0) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }

        Ok(copy)
    }
}

impl Drop for TemporaryIndex {
    fn drop(&mut self) {
        let mut lock = self.0.clone().into_os_string();
        lock.push(".lock");
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_file(lock);
    }
}

/// Вывод команды; `None` - её остановили, потому что она больше не нужна (`is_needed`).
fn call(command: Command, is_needed: &dyn Fn() -> bool) -> Result<Option<String>, Failure> {
    let watch = process::Watch {
        on_error_output: &|_| {},
        is_needed,
    };
    let result = process::run_watched(command, None, SNAPSHOT_TIMEOUT, &watch)?;
    let Some(ProcessOutput {
        success,
        output,
        error_output,
        ..
    }) = result
    else {
        return Ok(None);
    };

    match success {
        true => Ok(Some(output)),
        false => Err(Failure::new(
            Phrase::ProgramFailed(shown("git")),
            error_output.trim(),
        )),
    }
}

/// Записывает дерево всей рабочей копии `toplevel`, как если бы её целиком добавили в индекс, и
/// возвращает его имя. `git_dir` - каталог git этой копии.
pub fn write_working_tree(toplevel: &Path, git_dir: &Path) -> Result<String, Failure> {
    working_tree(toplevel, git_dir, &|| true).map(Option::unwrap_or_default)
}

/// То же, но `None` - остановлено, потому что больше не нужно (`is_needed`).
fn working_tree(
    toplevel: &Path,
    git_dir: &Path,
    is_needed: &dyn Fn() -> bool,
) -> Result<Option<String>, Failure> {
    let index = TemporaryIndex::copy_of(&git_dir.join("index"), git_dir)?;
    let run = |arguments: &[&str]| {
        let mut command = process::command("git");
        command
            .args([
                "-c",
                "core.fsmonitor=false",
                "-c",
                "advice.addEmbeddedRepo=false",
            ])
            .args(arguments)
            .current_dir(toplevel)
            .env("LANGUAGE", "en")
            .env("GIT_INDEX_FILE", &index.0);
        ignore_machine_settings(&mut command);

        call(command, is_needed)
    };
    if run(&["add", "-A", "--", "."])?.is_none() {
        return Ok(None);
    }

    Ok(run(&["write-tree"])?.map(|tree| tree.trim().to_owned()))
}

/// Ставит точку перед тем, что названо в `reason`, и удаляет слишком старые. Если с недавней точки
/// ничего не менялось, новая не нужна. `None` - остановлено раньше, чем снимок собран.
pub fn make(
    toplevel: &Path,
    git_dir: &Path,
    reason: &str,
    is_needed: &dyn Fn() -> bool,
) -> Result<Option<SavedPoint>, Failure> {
    let git = |arguments: &[&str]| {
        call_for_user(toplevel, arguments, LOCAL_TIMEOUT).map(|output| output.trim().to_owned())
    };
    // Быстрый git успевает закончить и после просьбы остановиться.
    let tree = working_tree(toplevel, git_dir, is_needed)?;
    let Some(tree) = tree.filter(|_| is_needed()) else {
        return Ok(None);
    };
    let known_points = points(&git(&POINTS_COMMAND)?);
    if let Some(last) = known_points.first() {
        let last_tree = git(&["rev-parse", &format!("{}^{{tree}}", last.commit)])?;
        let now = u64::try_from(now_in_milliseconds() / 1000).unwrap_or(u64::MAX);
        // Старую удалит одна из следующих, поэтому откату нужна своя, со своим сроком.
        let is_fresh = now.saturating_sub(last.time) < MAX_REUSED_AGE.as_secs();
        if last_tree == tree && is_fresh {
            return Ok(Some(last.clone()));
        }
    }
    // Имя автора в настройках git бывает не задано, а точка нужна всё равно.
    let author = [
        "-c",
        "user.name=PepeCode",
        "-c",
        "user.email=pepe@localhost",
    ];
    let mut commit = [&author[..], &["commit-tree", &tree, "-m", reason]].concat();
    let head = git(&["rev-parse", "-q", "--verify", "HEAD"]).ok();
    if let Some(head) = &head {
        commit.extend(["-p", head]);
    }
    let commit = git(&commit)?;
    let time = git(&["show", "-s", "--format=%ct", &commit])?;
    let time: u64 = time
        .parse()
        .map_err(|_| Failure::new(UiText::PointNotMade, time))?;
    git(&[
        "update-ref",
        &reference(now_in_milliseconds(), &commit),
        &commit,
    ])?;
    for point in outdated(&known_points, time) {
        // Старая точка, которую не удалось удалить, удалится в другой раз.
        let _ = git(&["update-ref", "-d", &point.reference]);
    }
    let current = points(&git(&POINTS_COMMAND)?);

    match current.into_iter().find(|point| point.commit == commit) {
        Some(point) => Ok(Some(point)),
        None => Err(Failure::new(UiText::PointNotMade, commit)),
    }
}

/// Время от начала эпохи. Секунд мало: по ним две точки подряд не упорядочить.
fn now_in_milliseconds() -> u128 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);

    now.map_or(0, |time| time.as_millis())
}

/// Имя ссылки точки, поставленной в `time` (миллисекунды от начала эпохи): по имени точки стоят по
/// порядку.
pub fn reference(time: u128, commit: &str) -> String {
    let hash = &commit[..commit.len().min(8)];

    format!("{POINT_REFERENCES}{time:015}-{hash}")
}

/// Точки старше `POINT_LIFETIME` к моменту `now`.
pub fn outdated(points: &[SavedPoint], now: u64) -> impl Iterator<Item = &SavedPoint> {
    let oldest = now.saturating_sub(POINT_LIFETIME.as_secs());

    points.iter().filter(move |point| point.time < oldest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{infra::util::TempDir, vcs::user_command::call_for_user};

    fn git(directory: &Path, arguments: &[&str]) -> String {
        let output = call_for_user(directory, arguments, SNAPSHOT_TIMEOUT).unwrap();

        output.trim_end().to_owned()
    }

    /// Коммит дерева `tree`, сделанный в `time`.
    fn commit_at(directory: &Path, tree: &str, time: u64) -> String {
        let commit = Command::new("git")
            .args(["commit-tree", tree, "-m", "старая"])
            .current_dir(directory)
            .env("GIT_AUTHOR_NAME", "Тест")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "Тест")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_DATE", format!("{time} +0000"))
            .output()
            .unwrap();

        String::from_utf8(commit.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn snapshot_has_new_files_and_leaves_the_index_alone() {
        let directory = TempDir::new("points");
        let write = |name: &str, text: &str| fs::write(directory.join(name), text).unwrap();
        git(&directory, &["init", "-q"]);
        for (key, value) in [("user.name", "Тест"), ("user.email", "t@example.com")] {
            git(&directory, &["config", key, value]);
        }
        // Коммитов ещё нет, индекса тоже.
        write("a.txt", "1\n");
        let git_dir = directory.join(".git");
        let first = write_working_tree(&directory, &git_dir).unwrap();
        assert_eq!(
            git(&directory, &["ls-tree", "--name-only", &first]),
            "a.txt"
        );
        git(&directory, &["add", "-A"]);
        git(&directory, &["commit", "-q", "-m", "начало"]);
        write("a.txt", "2\n");
        write("новый.txt", "н\n");
        write(".gitignore", "скрыт.txt\n");
        write("скрыт.txt", "с\n");
        let status = git(&directory, &["status", "--porcelain"]);
        let tree = write_working_tree(&directory, &git_dir).unwrap();
        assert_eq!(git(&directory, &["show", &format!("{tree}:a.txt")]), "2");
        assert_eq!(
            git(&directory, &["show", &format!("{tree}:новый.txt")]),
            "н"
        );
        let names = git(&directory, &["ls-tree", "-z", "--name-only", &tree]);
        assert!(!names.contains("скрыт.txt"));
        assert_eq!(git(&directory, &["status", "--porcelain"]), status);
        let leftovers = fs::read_dir(&git_dir).unwrap().filter(|entry| {
            let name = entry.as_ref().unwrap().file_name();

            name.to_string_lossy().starts_with("pepe-index")
        });
        assert_eq!(leftovers.count(), 0, "временный индекс удалён");
    }

    /// Файлы с давней точки не менялись, но сама она скоро исчезнет.
    #[test]
    fn old_point_is_not_used_instead_of_a_new_one() {
        let directory = TempDir::new("points-old");
        git(&directory, &["init", "-q"]);
        let git_dir = directory.join(".git");
        fs::write(directory.join("a.txt"), "1\n").unwrap();
        let tree = write_working_tree(&directory, &git_dir).unwrap();
        let now = u64::try_from(now_in_milliseconds() / 1000).unwrap();
        let time = now - MAX_REUSED_AGE.as_secs();
        let old = commit_at(&directory, &tree, time);
        let old_reference = reference(u128::from(time) * 1000, &old);
        git(&directory, &["update-ref", &old_reference, &old]);
        let point = make(&directory, &git_dir, "перед откатом", &|| true).unwrap();
        assert_ne!(point.unwrap().commit, old);
        assert_eq!(points(&git(&directory, &POINTS_COMMAND)).len(), 2);
    }

    #[test]
    fn point_is_made_once_for_the_same_files() {
        let directory = TempDir::new("points-made");
        git(&directory, &["init", "-q"]);
        let git_dir = directory.join(".git");
        let write = |text: &str| fs::write(directory.join("a.txt"), text).unwrap();
        let point = |reason: &str| {
            make(&directory, &git_dir, reason, &|| true)
                .unwrap()
                .unwrap()
        };
        write("1\n");
        let stopped_point = make(&directory, &git_dir, "зря", &|| false);
        assert_eq!(stopped_point, Ok(None), "остановлено");
        assert_eq!(points(&git(&directory, &POINTS_COMMAND)), []);
        let first = point("вручную");
        assert_eq!(first.reason, "вручную");
        assert_eq!(point("ещё раз"), first);
        write("2\n");
        // Точка, поставленная месяц назад, уходит вместе с появлением новой.
        let month_ago = first.time - 30 * 24 * 60 * 60;
        let tree = format!("{}^{{tree}}", first.commit);
        let old = commit_at(&directory, &tree, month_ago);
        let old_reference = reference(u128::from(month_ago) * 1000, &old);
        git(&directory, &["update-ref", &old_reference, &old]);
        assert_eq!(points(&git(&directory, &POINTS_COMMAND)).len(), 2);
        let second = point("перед откатом");
        assert_ne!(second.commit, first.commit);
        let known_points = points(&git(&directory, &POINTS_COMMAND));
        assert_eq!(known_points, [second, first]);
        assert_eq!(git(&directory, &["stash", "list"]), "");
    }

    #[test]
    fn points_are_read_newest_first_and_grow_old() {
        let day = 24 * 60 * 60;
        let line = |time: u64| {
            format!(
                "abc\0{}\0{time}\001.02.2026 10:00\0перед откатом",
                reference(u128::from(time) * 1000, "abcdef0123")
            )
        };
        let output = [line(20 * day), line(5 * day)].join("\n");
        let saved_points = points(&output);
        assert_eq!(saved_points.len(), 2);
        assert_eq!(
            saved_points[0].reference,
            "refs/pepe/points/000001728000000-abcdef01"
        );
        assert_eq!(saved_points[1].reason, "перед откатом");
        let old: Vec<u64> = outdated(&saved_points, 20 * day)
            .map(|it| it.time)
            .collect();
        assert_eq!(old, [5 * day]);
    }
}
