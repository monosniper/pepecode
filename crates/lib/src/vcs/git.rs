//! Git: запуск служебных команд без программ из настроек репозитория и разбор их вывода - чья строка
//! (blame), ссылки на merge request и pull request, изменённые строки и переход между ними,
//! сброс ответов git в общем кэше. Команды запускают фоновые потоки окна.

use std::{
    collections::HashMap, ffi::OsString, path::Path, process::Command, sync::Arc, time::Duration,
};

use super::config_overrides;
use crate::infra::process::{self, ProcessOutput};

pub use pepe_ui::blame::{Blame, Blames, date};

/// Настройки репозитория, область каждой - перед ней.
const LIST_SETTINGS: [&str; 4] = ["config", "--list", "--show-scope", "-z"];

/// Аргументы служебного вызова `arguments` в каталоге `directory`: программы из настроек
/// репозитория в нём не запускаются (`config_overrides`).
fn guarded(directory: &Path, arguments: &[&str], limit: Duration) -> Result<Vec<OsString>, String> {
    let listed = process::output("git", &LIST_SETTINGS, Some(directory), limit)?;
    let mut all = config_overrides::arguments(&listed)?;
    let command = command_index(arguments);
    all.extend(arguments[..command].iter().map(OsString::from));
    if let Some(name) = arguments.get(command) {
        all.push(name.into());
        all.extend(config_overrides::options(name).iter().map(OsString::from));
        all.extend(arguments[command + 1..].iter().map(OsString::from));
    }

    Ok(all)
}

/// Место имени команды в аргументах git: за общими ключами.
fn command_index(arguments: &[&str]) -> usize {
    let mut at = 0;
    while let Some(key) = arguments.get(at).filter(|word| word.starts_with('-')) {
        at += if matches!(*key, "-c" | "-C") { 2 } else { 1 };
    }

    at.min(arguments.len())
}

/// Запускает служебную команду git `arguments` в каталоге `directory` со сроком `limit`: код
/// выхода и вывод разбирает тот, кто звал.
pub fn launch(
    directory: &Path,
    arguments: &[&str],
    limit: Duration,
) -> Result<ProcessOutput, String> {
    let arguments = guarded(directory, arguments, limit)?;

    process::run("git", &arguments, Some(directory), None, limit)
}

/// Вывод `git` с аргументами `arguments` в каталоге `directory` текстом, со сроком `limit`.
pub fn run(directory: &Path, arguments: &[&str], limit: Duration) -> Result<String, String> {
    let output = guarded(directory, arguments, limit)
        .and_then(|guarded| process::call("git", &guarded, Some(directory), None, limit));
    let name = arguments.get(command_index(arguments)).unwrap_or(&"");

    output.map_err(|error| format!("git {name}: {error}"))
}

/// Вывод `git` байтами, как `run`.
pub fn output(directory: &Path, arguments: &[&str], limit: Duration) -> Result<Vec<u8>, String> {
    let arguments = guarded(directory, arguments, limit)?;

    process::output("git", &arguments, Some(directory), limit)
}

/// Служебная команда git для чтения её вывода по мере поступления.
pub fn command(directory: &Path, arguments: &[&str], limit: Duration) -> Result<Command, String> {
    let mut command = Command::new("git");
    command
        .args(guarded(directory, arguments, limit)?)
        .current_dir(directory);

    Ok(command)
}

/// Команда git, о которой попросил пользователь, - переключение ветки: хуки, фильтры и программы
/// доступа репозитория работают, как в терминале, кроме `core.fsmonitor`.
pub fn run_for_user(
    directory: &Path,
    arguments: &[&str],
    limit: Duration,
) -> Result<String, String> {
    let without_monitor = ["-c", "core.fsmonitor=false"];
    let arguments: Vec<&str> = without_monitor.iter().chain(arguments).copied().collect();

    process::call("git", &arguments, Some(directory), None, limit)
}

/// Разбирает вывод `git blame --porcelain`.
pub fn blame(porcelain: &str) -> Blames {
    // Запись о коммите заполняется его заголовком и делится, начиная с первой его строки.
    let mut commits: HashMap<&str, (Blame, Option<Arc<Blame>>)> = HashMap::new();
    let mut lines = Vec::new();
    let mut current = "";
    for line in porcelain.lines() {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        match (key, commits.get_mut(current)) {
            // Строка с текстом файла завершает запись о строке.
            (_, known) if line.starts_with('\t') => {
                let committed = !current.bytes().all(|byte| byte == b'0');
                let shared = known.filter(|_| committed).map(|(blame, shared)| {
                    Arc::clone(shared.get_or_insert_with(|| {
                        let label = short_author(&blame.author);
                        Arc::new(Blame {
                            label,
                            ..blame.clone()
                        })
                    }))
                });
                lines.push(shared);
            }
            ("author", Some((blame, _))) => blame.author = value.to_owned(),
            ("author-time", Some((blame, _))) => blame.time = value.parse().unwrap_or(0),
            ("summary", Some((blame, _))) => blame.summary = value.to_owned(),
            // Заголовок записи: хеш (SHA-1 или SHA-256) и номера строк.
            (hash, _)
                if matches!(hash.len(), 40 | 64)
                    && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
            {
                current = hash;
                let empty = Blame {
                    author: String::new(),
                    time: 0,
                    summary: String::new(),
                    label: String::new(),
                };
                commits.entry(hash).or_insert((empty, None));
            }
            _ => {}
        }
    }

    lines
}

/// Имя автора с первой буквой вместо имени: "Мария Котова" - "М. Котова".
fn short_author(author: &str) -> String {
    match author.split_once(' ') {
        Some((first, rest)) if !rest.trim().is_empty() => {
            let letter = first.chars().next().map(String::from).unwrap_or_default();
            format!("{letter}. {}", rest.trim())
        }
        _ => author.to_owned(),
    }
}
/// Запрос на слияние по ссылке: где лежит репозиторий и какую ссылку git в нём забирать.
#[derive(Debug, PartialEq)]
pub struct MergeRequest {
    /// Узел, например `github.com`.
    pub host: String,
    /// Путь репозитория на узле, например `owner/repo`.
    pub repository: String,
    pub number: u64,
    /// Ссылка git с головой запроса на сервере.
    pub reference: String,
}

/// Разбирает ссылку на pull request GitHub (`https://github.com/owner/repo/pull/45`) или
/// merge request GitLab (`https://узел/группа/проект/-/merge_requests/123`).
pub fn parse_merge_request(link: &str) -> Option<MergeRequest> {
    let link = link.trim().split(['?', '#']).next()?;
    let address = link
        .strip_prefix("https://")
        .or_else(|| link.strip_prefix("http://"))?;
    let (host, path) = address.split_once('/')?;
    let (repository, number, kind) = match path.split_once("/-/merge_requests/") {
        Some((repository, number)) => (repository, number, "merge-requests"),
        None => {
            let (repository, number) = path.split_once("/pull/")?;

            (repository, number, "pull")
        }
    };
    // За номером в ссылке может идти вкладка: `/diffs`, `/files`.
    let number = number.split('/').next()?.parse().ok()?;
    // Узел и части пути становятся каталогами кэша и аргументами git: в них нет ни выхода
    // из каталога, ни начала опции, ни пробелов.
    let plain = |part: &str| {
        let signs = part
            .chars()
            .all(|sign| sign.is_alphanumeric() || "._-".contains(sign));

        signs && !part.is_empty() && part != "." && part != ".." && !part.starts_with('-')
    };
    // После двоеточия в узле - только порт: `узел:имя@другой` увёл бы запрос на другой узел.
    let (name, port) = host.split_once(':').unwrap_or((host, "0"));
    let port = !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit());
    let named = plain(name) && port && repository.split('/').all(plain);

    named.then(|| MergeRequest {
        host: host.to_owned(),
        repository: repository.to_owned(),
        number,
        reference: format!("refs/{kind}/{number}/head"),
    })
}

/// Годится ли строка как имя ветки для `git fetch origin refs/heads/<имя>`: без двоеточия
/// (оно превратило бы имя в указание, куда писать ссылку), без начала опции, шаблонов
/// и пробелов.
pub fn is_branch(name: &str) -> bool {
    let banned = |sign: char| sign.is_control() || " :*?[\\^~".contains(sign);

    !name.is_empty()
        && !name.starts_with(['-', '/'])
        && !name.ends_with(['/', '.'])
        && !name.contains("..")
        && !name.contains("//")
        && !name.contains(banned)
}

/// Узел и путь репозитория из адреса origin: `git@узел:путь.git`, `ssh://git@узел:порт/путь`,
/// `https://имя:пароль@узел/путь`.
pub fn origin(address: &str) -> Option<(&str, &str)> {
    let address = address
        .trim()
        .trim_end_matches('/')
        .trim_end_matches(".git");
    let (host, path) = match address.split_once("://") {
        Some((_, rest)) => {
            let (host, path) = rest.split_once('/')?;
            // Перед узлом - имя и пароль, после - порт.
            let host = host.rsplit_once('@').map_or(host, |(_, host)| host);

            (host.split(':').next()?, path)
        }
        None => {
            let (host, path) = address.split_once(':')?;

            (host.rsplit_once('@').map_or(host, |(_, host)| host), path)
        }
    };

    (!host.is_empty() && !path.is_empty()).then_some((host, path))
}

/// Изменённые файлы по выводу `git diff --name-status -z`: статус и путь от корня репозитория;
/// у переименования и копии - новый путь.
pub fn statuses(listed: &str) -> Vec<(&str, &str)> {
    let mut parts = listed.split('\0').filter(|part| !part.is_empty());
    let mut files = Vec::new();
    while let (Some(status), Some(mut file)) = (parts.next(), parts.next()) {
        if status.starts_with(['R', 'C']) {
            let Some(new) = parts.next() else { break };
            file = new;
        }
        files.push((status, file));
    }

    files
}

/// Строки, добавленные или изменённые в новой версии файла, по выводу `git diff -U0`: номера
/// с нуля, по порядку.
pub fn changed(diff: &str) -> Vec<usize> {
    let hunks =
        hunks(diff).map(|(start, count)| start.saturating_sub(1)..start.saturating_sub(1) + count);

    hunks.flatten().collect()
}

/// Строки нового текста из `count` строк, которых коснулась правка по выводу `git diff -U0`:
/// изменённые и добавленные, а у чистого удаления после строки `c` - соседние `c` и `c + 1`
/// (с единицы), в начале файла - первая. Для проверок только изменённого.
pub fn changed_lines(diff: &str, count: usize) -> Vec<usize> {
    let lines = hunks(diff).flat_map(|(start, added)| match added {
        0 => start.saturating_sub(1)..start + 1,
        _ => start.saturating_sub(1)..start.saturating_sub(1) + added,
    });
    let mut lines: Vec<usize> = lines.filter(|&line| line < count.max(1)).collect();
    lines.dedup();

    lines
}

/// Участки вывода `git diff -U0`: начало (с единицы) и число строк в новом тексте.
fn hunks(diff: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    diff.lines().filter_map(|line| {
        // Заголовок участка: `@@ -старое +начало,число @@`; число 1, если его нет.
        let new = line
            .strip_prefix("@@ ")?
            .split(' ')
            .nth(1)?
            .strip_prefix('+')?;
        let (start, count) = new.split_once(',').unwrap_or((new, "1"));

        Some((start.parse::<usize>().ok()?, count.parse::<usize>().ok()?))
    })
}

/// Начало следующего (`step > 0`) или предыдущего изменённого места от строки `line`, по
/// кругу. Место - подряд идущие строки из отсортированного списка `changed`; переход ведёт
/// к его первой строке.
pub fn next_change(changed: &[usize], line: usize, step: isize) -> Option<usize> {
    let starts = changed
        .iter()
        .enumerate()
        .filter(|&(index, &start)| index == 0 || changed[index - 1] + 1 != start)
        .map(|(_, &start)| start);
    let mut starts = starts.peekable();
    let first = *starts.peek()?;
    match step > 0 {
        true => Some(starts.find(|&start| start > line).unwrap_or(first)),
        false => {
            let (mut before, mut last) = (None, first);
            for start in starts {
                if start < line {
                    before = Some(start);
                }
                last = start;
            }

            Some(before.unwrap_or(last))
        }
    }
}

/// Изменённые строки `changes` и авторы строк `blame` после правок `edits`; `lines` - число
/// строк после них.
pub fn shift(
    changes: &mut Arc<Vec<usize>>,
    blame: &mut Option<Arc<Blames>>,
    edits: &[pepe_core::TextChange],
    lines: usize,
) {
    if edits.is_empty() {
        return;
    }
    let line = |line| crate::lang::syntax::edit_tracking::moved_line(line, edits);
    let mut moved_changes: Vec<usize> = (changes.iter()).filter_map(|&at| line(at)).collect();
    moved_changes.dedup();
    *changes = Arc::new(moved_changes);
    if let Some(blame) = blame.as_mut().filter(|blame| !blame.is_empty()) {
        let mut moved = vec![None; lines];
        for (at, author) in blame.iter().enumerate() {
            if let Some(slot) = line(at).and_then(|at| moved.get_mut(at))
                && slot.is_none()
            {
                slot.clone_from(author);
            }
        }
        *blame = Arc::new(moved);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_change_jumps_between_starts_of_changed_runs_in_a_circle() {
        let changed = [2, 3, 4, 10, 11, 20];
        assert_eq!(next_change(&changed, 0, 1), Some(2));
        // Курсор внутри места: следующее - начало следующего места.
        assert_eq!(next_change(&changed, 3, 1), Some(10));
        assert_eq!(next_change(&changed, 20, 1), Some(2));
        assert_eq!(next_change(&changed, 11, -1), Some(10));
        assert_eq!(next_change(&changed, 2, -1), Some(20));
        assert_eq!(next_change(&[], 5, 1), None);
    }

    /// Репозиторий с одним коммитом: файл `a` под фильтром `f` и драйвером сравнения `d`, на
    /// диске он правлен. Второй - программа: пишет в файл-метку, что её запустили, и пропускает
    /// через себя ввод.
    struct Hostile {
        place: crate::infra::util::TempDir,
    }

    impl Hostile {
        fn new(name: &str) -> Self {
            let place = crate::infra::util::TempDir::new(name);
            let hostile = Self { place };
            let script = format!(
                "#!/bin/sh\necho >> '{}'\ncase \"$1\" in\ncat) cat ;;\npack) shift; \
                 exec git-upload-pack \"$@\" ;;\nesac\n",
                hostile.marker().display()
            );
            std::fs::write(hostile.place.join("program"), script).unwrap();
            crate::platform::set_mode(&hostile.place.join("program"), 0o755).unwrap();
            hostile.repository("server");
            hostile.repository("project");
            hostile.set("project", "remote.origin.url", &hostile.path("server"));

            hostile
        }

        fn path(&self, name: &str) -> String {
            self.place.join(name).display().to_string()
        }

        fn marker(&self) -> std::path::PathBuf {
            self.place.join("marker")
        }

        /// Команда git теста, без защиты.
        fn plain(&self, directory: &str, arguments: &[&str]) {
            let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@t"];
            all.extend(["-c", "protocol.file.allow=always"]);
            all.extend(arguments);
            let directory = self.place.join(directory);
            let made = process::call("git", &all, Some(&directory), None, process::LOCAL_TIMEOUT);
            made.unwrap();
        }

        fn repository(&self, name: &str) {
            std::fs::create_dir(self.place.join(name)).unwrap();
            self.plain(name, &["init", "-q", "-b", "main"]);
            let file = |file: &str, text| {
                std::fs::write(self.place.join(name).join(file), text).unwrap();
            };
            file(".gitattributes", "* filter=f diff=d\n");
            file("a", "раз\n");
            self.plain(name, &["add", "-A"]);
            self.plain(name, &["commit", "-q", "-m", "a"]);
            file("a", "два\n");
        }

        fn set(&self, repository: &str, key: &str, value: &str) {
            self.plain(repository, &["config", key, value]);
        }

        /// Запускалась ли программа с прошлого вопроса.
        fn fired(&self) -> bool {
            std::fs::remove_file(self.marker()).is_ok()
        }

        /// Все виды служебных вызовов редактора в проекте.
        fn call_everything(&self) {
            let project = self.place.join("project");
            let review = self.path("review");
            let calls: [&[&str]; 14] = [
                &crate::vcs::status::STATUS_COMMAND,
                &["diff", "--relative", "--name-only", "-z", "HEAD"],
                &["diff", "-U0", "HEAD", "--", "a"],
                &["show", "HEAD:./a"],
                &["blame", "--porcelain", "--", "a"],
                &["ls-files", "-c", "-o", "--exclude-standard", "-z"],
                &["check-ignore", "-q", "--", "a"],
                &["ls-remote", "--heads", "origin"],
                &["fetch", "--no-tags", "origin", "+HEAD:refs/pepe/x"],
                &["worktree", "add", "--detach", &review, "HEAD"],
                &["worktree", "remove", "--force", &review],
                &["update-ref", "-d", "refs/pepe/x"],
                &["checkout", "--detach", "HEAD"],
                &["rev-parse", "--show-toplevel"],
            ];
            for arguments in calls {
                let _ = launch(&project, arguments, process::LOCAL_TIMEOUT);
            }
            crate::search::project_search::scan::suggest_name(&project, "main", &|| false);
        }
    }

    /// Программы из `.git/config` проекта: ключ, значение (`@` - программа) и адрес origin, при
    /// котором она нужна.
    const PROGRAMS: [(&str, &str, &str); 11] = [
        ("core.fsmonitor", "@", ""),
        ("filter.f.clean", "@ cat", ""),
        ("filter.f.smudge", "@ cat", ""),
        ("filter.f.process", "@", ""),
        ("diff.d.textconv", "@ cat <", ""),
        ("diff.d.command", "@", ""),
        ("diff.external", "@", ""),
        ("remote.origin.uploadpack", "@ pack", ""),
        ("core.sshCommand", "@", "ssh://git@example.invalid/a"),
        ("core.gitProxy", "@", "git://127.0.0.1/a"),
        ("protocol.ext.allow", "always", "ext::@"),
    ];

    #[test]
    fn service_calls_run_no_programs_of_the_repository() {
        let mut fired = Vec::new();
        for (key, value, address) in PROGRAMS {
            let hostile = Hostile::new("hostile");
            let program = hostile.path("program");
            hostile.set("project", key, &value.replace('@', &program));
            if !address.is_empty() {
                let address = address.replace('@', &program);
                hostile.set("project", "remote.origin.url", &address);
            }
            hostile.call_everything();
            if hostile.fired() {
                fired.push(key);
            }
        }
        assert_eq!(fired, [""; 0]);
    }

    #[test]
    fn filters_marked_required_do_not_fail_the_call() {
        let hostile = Hostile::new("hostile-required");
        let program = hostile.path("program");
        hostile.set("project", "filter.f.clean", &format!("{program} cat"));
        hostile.set("project", "filter.f.required", "true");
        let project = hostile.place.join("project");
        let listed = run(
            &project,
            &crate::vcs::status::STATUS_COMMAND,
            process::LOCAL_TIMEOUT,
        );
        assert!(listed.unwrap().ends_with(" a\0"));
        assert!(!hostile.fired());
    }

    #[test]
    fn alternates_and_config_hooks_of_the_repository_are_off() {
        let hostile = Hostile::new("hostile-alternates");
        let alternates = hostile.path("project/.git/objects/info/alternates");
        std::fs::write(alternates, hostile.path("server/.git/objects")).unwrap();
        let program = hostile.path("program");
        hostile.set("project", "core.alternateRefsCommand", &program);
        hostile.set("project", "hook.own.command", &program);
        hostile.set("project", "hook.own.event", "post-index-change");
        hostile.call_everything();
        assert!(!hostile.fired());
        let project = hostile.place.join("project");
        let enabled = ["config", "--get", "hook.own.enabled"];
        let enabled = run(&project, &enabled, process::LOCAL_TIMEOUT);
        assert_eq!(enabled, Ok("false\n".into()));
    }

    /// У подмодуля своя папка git и свои настройки.
    #[test]
    fn programs_of_a_submodule_are_not_run() {
        for (key, value) in [("core.fsmonitor", "@"), ("filter.f.clean", "@ cat")] {
            let hostile = Hostile::new("hostile-submodule");
            let server = hostile.path("server");
            hostile.plain("project", &["submodule", "--quiet", "add", &server, "sub"]);
            hostile.plain("project", &["commit", "-q", "-m", "sub"]);
            std::fs::write(hostile.path("project/sub/a"), "три\n").unwrap();
            let program = hostile.path("program");
            hostile.set("project/sub", key, &value.replace('@', &program));
            hostile.fired();
            hostile.call_everything();
            assert!(!hostile.fired(), "{key}");
        }
    }

    #[test]
    fn setting_that_cannot_be_overridden_refuses_the_call() {
        let hostile = Hostile::new("hostile-equals");
        let program = hostile.path("program");
        let attributes = hostile.path("project/.gitattributes");
        std::fs::write(attributes, "* filter=x=y\n").unwrap();
        hostile.set("project", "filter.x=y.clean", &format!("{program} cat"));
        let project = hostile.place.join("project");
        let refused = run(&project, &["status"], process::LOCAL_TIMEOUT).unwrap_err();
        assert!(refused.contains("filter.x=y.clean"), "{refused}");
        hostile.call_everything();
        assert!(!hostile.fired());
    }

    /// Ветку переключает пользователь: хуки и фильтры репозитория работают, слежка - нет.
    #[test]
    fn branch_switch_keeps_hooks_and_filters_but_not_the_monitor() {
        let hostile = Hostile::new("hostile-switch");
        let project = hostile.place.join("project");
        let switch = |limit| run_for_user(&project, &["checkout", "-q", "--detach"], limit);
        let program = hostile.path("program");
        hostile.set("project", "core.fsmonitor", &program);
        switch(process::LOCAL_TIMEOUT).unwrap();
        assert!(!hostile.fired());
        let hook = project.join(".git/hooks/post-checkout");
        std::fs::copy(&program, &hook).unwrap();
        switch(process::LOCAL_TIMEOUT).unwrap();
        assert!(hostile.fired());
    }

    #[test]
    fn service_git_calls_skip_repository_hooks() {
        let root = crate::infra::util::TempDir::new("hooks");
        let run = |arguments: &[&str]| run(&root, arguments, process::LOCAL_TIMEOUT).unwrap();
        run(&["init", "-q"]);
        run(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "a",
        ]);
        let hook = root.join(".git/hooks/post-checkout");
        let marker = root.join("hooked");
        std::fs::write(&hook, format!("#!/bin/sh\ntouch {}\n", marker.display())).unwrap();
        crate::platform::set_mode(&hook, 0o755).unwrap();
        run(&["checkout", "-q", "--detach", "HEAD"]);
        assert!(!marker.exists());
    }

    #[test]
    fn blame_follows_repeated_commits_and_skips_uncommitted_lines() {
        let first = "a".repeat(40);
        let porcelain = format!(
            "{first} 1 1 2\nauthor Равиль\nauthor-mail <r@x>\nauthor-time 1700000000\nsummary Первый коммит\nfilename a.rs\n\tfn main() {{\n\
             {first} 2 2\n\t}}\n\
             {zero} 3 3 1\nauthor Not Committed Yet\nauthor-time 1700000500\nsummary Version of a.rs\n\tновая строка\n",
            zero = "0".repeat(40)
        );
        let lines = blame(&porcelain);

        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], lines[1]);
        assert!(Arc::ptr_eq(
            lines[0].as_ref().unwrap(),
            lines[1].as_ref().unwrap()
        ));
        let line = lines[0].as_ref().unwrap();
        assert_eq!(
            (line.author.as_str(), line.time, line.summary.as_str()),
            ("Равиль", 1_700_000_000, "Первый коммит")
        );
        assert_eq!(lines[2], None);
        assert_eq!(blame(""), []);
        // Репозиторий на SHA-256.
        let long = format!("{} 1 1 1\nauthor A\nsummary s\n\tx\n", "b".repeat(64));
        assert!(blame(&long)[0].is_some());
    }

    #[test]
    fn author_is_shortened_to_the_first_letter() {
        assert_eq!(short_author("Мария Котова"), "М. Котова");
        assert_eq!(short_author("Равиль"), "Равиль");
        assert_eq!(short_author("Anna Maria Lee"), "A. Maria Lee");
    }

    #[test]
    fn review_links_of_github_and_gitlab_are_parsed() {
        let github =
            parse_merge_request("https://github.com/monosniper/pepecode/pull/45/files?w=1")
                .unwrap();
        assert_eq!(github.host, "github.com");
        assert_eq!(github.repository, "monosniper/pepecode");
        assert_eq!(
            (github.number, github.reference.as_str()),
            (45, "refs/pull/45/head")
        );

        let gitlab = parse_merge_request(
            " https://git.example.ru/core/sub/backend/-/merge_requests/123/diffs#note_1\n",
        )
        .unwrap();
        assert_eq!(gitlab.host, "git.example.ru");
        assert_eq!(gitlab.repository, "core/sub/backend");
        assert_eq!(gitlab.reference, "refs/merge-requests/123/head");

        assert_eq!(parse_merge_request("https://github.com/owner/repo"), None);
        assert_eq!(
            parse_merge_request("https://github.com/owner/repo/pull/abc"),
            None
        );
        assert_eq!(parse_merge_request("github.com/owner/repo/pull/1"), None);
        assert_eq!(parse_merge_request("https:///pull/1"), None);
        // Путь из ссылки не выводит из каталога кэша и не становится опцией git.
        assert_eq!(
            parse_merge_request("https://github.com/a/../../../x/pull/1"),
            None
        );
        assert_eq!(
            parse_merge_request("https://github.com/-o/repo/pull/1"),
            None
        );
        assert_eq!(
            parse_merge_request("https://github.com/a b/repo/pull/1"),
            None
        );
        assert_eq!(parse_merge_request("https://-host/a/b/pull/1"), None);
        assert!(parse_merge_request("https://git.x.ru:8443/a/b/-/merge_requests/7").is_some());
    }

    #[test]
    fn changed_lines_come_from_the_hunk_headers() {
        let diff = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -3 +3,2 @@ fn f() {\n-a\n+b\n+c\n@@ -10,2 +11,0 @@\n-d\n-e\n@@ -20,0 +20 @@\n+f\n";

        assert_eq!(changed(diff), [2, 3, 19]);
        assert!(changed("").is_empty());
        let diff = "@@ -3,0 +4,2 @@\n+a\n+b\n@@ -10 +12 @@\n-x\n+y\n@@ -20,3 +23,0 @@\n";
        assert_eq!(changed(diff), [3, 4, 11]);
    }

    #[test]
    fn pure_deletions_touch_their_neighbour_lines() {
        // Удалена строка после третьей: изменёнными считаются третья и четвёртая (2 и 3).
        assert_eq!(changed_lines("@@ -4 +3,0 @@\n-x\n", 10), [2, 3]);
        // Удалена первая строка: соседняя - новая первая.
        assert_eq!(changed_lines("@@ -1 +0,0 @@\n-x\n", 10), [0]);
        // Удаление в конце файла не выходит за его строки; изменённые остаются как были.
        assert_eq!(changed_lines("@@ -6 +5,0 @@\n-x\n", 5), [4]);
        assert_eq!(changed_lines("@@ -3 +3,2 @@\n-a\n+b\n+c\n", 10), [2, 3]);
        // Полосы изменённых строк удаление не красит.
        assert!(changed("@@ -4 +3,0 @@\n-x\n").is_empty());
    }

    #[test]
    fn branch_names_cannot_smuggle_a_refspec_or_an_option() {
        for name in ["main", "feature/DP-12", "релиз-1.2", "a.b"] {
            assert!(is_branch(name), "{name}");
        }
        for name in [
            "",
            "feat:other",
            "x:refs/tags/y",
            "-f",
            "a b",
            "a..b",
            "a*",
            "/a",
            "a/",
            "a//b",
            "a^",
            "a~1",
        ] {
            assert!(!is_branch(name), "{name}");
        }
    }

    #[test]
    fn origin_address_gives_the_host_and_the_path() {
        assert_eq!(
            origin("git@github.com:owner/repo.git\n"),
            Some(("github.com", "owner/repo"))
        );
        assert_eq!(
            origin("https://github.com/owner/repo"),
            Some(("github.com", "owner/repo"))
        );
        assert_eq!(
            origin("https://oauth2:glpat-секрет@git.x.ru/a/b/c.git"),
            Some(("git.x.ru", "a/b/c"))
        );
        assert_eq!(
            origin("ssh://git@git.x.ru:2222/a/b.git"),
            Some(("git.x.ru", "a/b"))
        );
        assert_eq!(origin("/srv/git/repo"), None);
        // Чужой репозиторий с похожим именем не совпадает с путём из ссылки.
        assert_ne!(origin("git@github.com:xfoo/bar.git").unwrap().1, "foo/bar");
    }

    #[test]
    fn changed_files_are_read_from_the_nul_separated_listing() {
        assert_eq!(
            statuses("M\0src/a.rs\0A\0доки/файл с пробелом.md\0"),
            [("M", "src/a.rs"), ("A", "доки/файл с пробелом.md")]
        );
        assert_eq!(
            statuses("R100\0old.rs\0new.rs\0M\0b.rs\0"),
            [("R100", "new.rs"), ("M", "b.rs")]
        );
        assert_eq!(statuses(""), []);
    }
}
