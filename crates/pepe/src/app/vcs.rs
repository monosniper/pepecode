//! Git в окне редактора: чья строка под курсором, быстрый просмотр ветки и запроса на слияние.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command as Process,
    sync::Arc,
    thread,
    time::SystemTime,
};

use super::{App, BRANCHING, CONNECTING, Event, Hit, VIEWING};
use crate::git::{self, Blame, Review};

/// Что показать в отдельном окне, не трогая рабочий каталог проекта.
pub enum Target {
    /// Ветка из origin.
    Branch(String),
    /// Запрос на слияние по ссылке.
    Review(Review),
}

impl App {
    /// Спрашивает у git в фоновом потоке, кто менял строки файла вкладки `index`; ответ приходит
    /// событием `Blamed`. Файл вне репозитория остаётся без подписей.
    pub(super) fn blame(&self, index: usize) {
        let buffer = self.tabs[index].buffer();
        if !self.blaming || !buffer.is_supported() {
            return;
        }
        let (path, proxy) = (buffer.path().to_owned(), self.proxy.clone());
        thread::spawn(move || {
            let blamed = run(&path, &["blame", "--porcelain", "--"]).unwrap_or_default();
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Blamed(path, git::blame(&blamed)));
        });
    }

    /// Ответ git о строках файла `path`.
    pub(super) fn blamed(&mut self, path: std::path::PathBuf, lines: Vec<Option<Blame>>) {
        if self.tab_of(&path).is_some() {
            self.blames.insert(path, Arc::new(lines));
            self.redraw();
        }
    }

    /// Подпись строки под курсором: кто и когда менял её последним. Её нет у файла
    /// с несохранёнными правками: номера строк в нём уже не те, что знает git.
    pub(super) fn note(&self) -> Option<(usize, String)> {
        let editor = self
            .tabs
            .get(self.active)
            .filter(|editor| !editor.is_dirty())?;
        let line = editor.cursor().line;
        let blame = self
            .blames
            .get(editor.buffer().path())?
            .get(line)?
            .as_ref()?;
        let ago = git::ago(blame.time, SystemTime::now());

        Some((line, format!("{}, {ago} · {}", blame.author, blame.summary)))
    }

    /// Читает ветки origin в фоновом потоке: сначала известные локально, затем после обновления
    /// с сервера. Список приходит событием `Branches`.
    pub(super) fn branches(&mut self) {
        let (root, proxy) = (self.tree.root().to_owned(), self.proxy.clone());
        self.begin(BRANCHING);
        thread::spawn(move || {
            let listed = |last: bool| {
                let refs = [
                    "for-each-ref",
                    "--format=%(refname:short)",
                    "refs/remotes/origin",
                ];
                let names = git(&root, &refs).unwrap_or_default();
                let names = names
                    .lines()
                    .filter_map(|name| name.strip_prefix("origin/"));
                let names = names
                    .filter(|name| *name != "HEAD")
                    .map(str::to_owned)
                    .collect();
                // Ошибка отправки означает, что цикл событий уже завершён.
                let _ = proxy.send_event(Event::Branches(names, last));
            };
            listed(false);
            // Сервер может быть недоступен: тогда остаётся список, известный локально.
            let _ = git(&root, &["fetch", "--prune", "origin"]);
            listed(true);
        });
    }

    /// Список веток origin; `last` - после обновления с сервера.
    pub(super) fn branched(&mut self, names: Vec<String>, last: bool) {
        if last && let Some(at) = self.busy.iter().position(|&work| work == BRANCHING) {
            self.busy.remove(at);
        }
        let changed = self.branch_names != names;
        self.branch_names = names;
        if changed && (self.prompt.as_ref()).is_some_and(|prompt| prompt.ask == super::Ask::Branch)
        {
            self.refresh();
        }
        self.redraw();
    }

    /// Ctrl+Shift+запятая: собирает в фоновом потоке отчёт о подключениях (git, GitHub, GitLab,
    /// ключи SSH) и открывает его вкладкой.
    pub(super) fn connectors(&mut self) {
        let Some(report) = crate::log::state().map(|state| state.join("connectors.txt")) else {
            return self.say("не найден каталог состояния: не задан HOME".into());
        };
        let root = self.has_project().then(|| self.tree.root().to_owned());
        let proxy = self.proxy.clone();
        self.begin(CONNECTING);
        thread::spawn(move || {
            let written = (report.parent().map_or(Ok(()), fs::create_dir_all))
                .and_then(|()| fs::write(&report, connectors(root.as_deref())))
                .map(|()| report.clone())
                .map_err(|error| format!("{}: {error}", report.display()));
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Connected(written));
        });
    }

    /// Готовит в фоновом потоке отдельный рабочий каталог с веткой или запросом на слияние
    /// и открывает его в новом окне; итог приходит событием `Viewed`.
    pub(super) fn view(&mut self, target: Target) {
        let root = self.has_project().then(|| self.tree.root().to_owned());
        let proxy = self.proxy.clone();
        self.begin(VIEWING);
        thread::spawn(move || {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Viewed(prepare(root.as_deref(), &target)));
        });
    }

    /// Окно показывает изменения от ревизии `base`: список изменённых файлов встаёт в панель.
    pub(super) fn review(&mut self) {
        let (Some(base), root, proxy) = (
            self.base.clone(),
            self.tree.root().to_owned(),
            self.proxy.clone(),
        ) else {
            return;
        };
        thread::spawn(move || {
            let listed = git(
                &root,
                &["diff", "--name-status", "--no-renames", &base, "HEAD"],
            );
            let listed = listed.unwrap_or_default();
            let hits = listed.lines().filter_map(|line| {
                let (status, file) = line.split_once('\t')?;

                Some(Hit {
                    path: root.join(file),
                    place: None,
                    label: format!("{status}  {file}"),
                })
            });
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Reviewed(hits.collect()));
        });
    }

    /// Спрашивает у git строки файла вкладки `index`, изменённые от ревизии просмотра; ответ
    /// приходит событием `Changed`.
    pub(super) fn diff(&self, index: usize) {
        let (Some(base), path, proxy) = (
            self.base.clone(),
            self.tabs[index].buffer().path().to_owned(),
            self.proxy.clone(),
        ) else {
            return;
        };
        thread::spawn(move || {
            let diff = run(&path, &["diff", "-U0", &base, "HEAD", "--"]).unwrap_or_default();
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Changed(path, git::changed(&diff)));
        });
    }
}

/// Отчёт о подключениях: git, GitHub, GitLab, ключи SSH. Спрашивает программы и серверы, поэтому
/// вызывается из фонового потока; значения токенов в отчёт не попадают.
fn connectors(root: Option<&Path>) -> String {
    let told = |program: &str, arguments: &[&str]| {
        let output = Process::new(program).args(arguments).output().ok()?;
        let said = [output.stdout, output.stderr].concat();

        Some(String::from_utf8_lossy(&said).trim().to_owned())
    };
    let or = |answer: Option<String>, none: &str| {
        answer
            .filter(|said| !said.is_empty())
            .unwrap_or(none.into())
    };
    let ssh = |host: &str| {
        let target = format!("git@{host}");
        let said = told(
            "ssh",
            &[
                "-T",
                "-o",
                "BatchMode=yes",
                "-o",
                "ConnectTimeout=5",
                &target,
            ],
        );

        or(
            said.map(|said| said.lines().last().unwrap_or_default().to_owned()),
            "не отвечает",
        )
    };
    let origin = root.and_then(|root| git(root, &["remote", "get-url", "origin"]).ok());
    let origin = origin.map(|origin| origin.trim().to_owned());
    // Узел из адреса origin: `git@узел:путь` или `https://узел/путь`.
    let host = origin.as_deref().and_then(|origin| {
        let rest = origin
            .split_once('@')
            .or_else(|| origin.split_once("://"))?
            .1;

        rest.split([':', '/']).next().map(str::to_owned)
    });
    let mut report = vec![
        "Подключения PepeCode. Файл собран заново при открытии; правки в нём ни на что не влияют."
            .to_owned(),
        String::new(),
        format!("git: {}", or(told("git", &["--version"]), "не установлен")),
        format!(
            "  имя: {}",
            or(
                told("git", &["config", "--global", "user.name"]),
                "не задано"
            )
        ),
        format!(
            "  почта: {}",
            or(
                told("git", &["config", "--global", "user.email"]),
                "не задана"
            )
        ),
        format!("  origin проекта: {}", origin.as_deref().unwrap_or("нет")),
        String::new(),
        "GitHub".to_owned(),
        format!(
            "  gh: {}",
            or(
                told("gh", &["api", "user", "--jq", ".login"]),
                "не установлен или не вошёл"
            )
        ),
        format!("  SSH: {}", ssh("github.com")),
        String::new(),
    ];
    match host.filter(|host| host != "github.com") {
        Some(host) => {
            let token = env::var("GITLAB_TOKEN")
                .ok()
                .filter(|token| !token.is_empty());
            let user = token.as_ref().and_then(|token| {
                let header = format!("PRIVATE-TOKEN: {token}");
                let address = format!("https://{host}/api/v4/user");
                let said = told(
                    "curl",
                    &["-s", "--max-time", "5", "--header", &header, &address],
                )?;
                let name = said.split_once("\"username\":\"")?.1.split('"').next()?;

                Some(name.to_owned())
            });
            report.extend([
                format!("GitLab ({host})"),
                format!(
                    "  токен GITLAB_TOKEN: {}",
                    if token.is_some() {
                        "задан"
                    } else {
                        "не задан"
                    }
                ),
                format!(
                    "  API: {}",
                    user.map_or(
                        "не отвечает или токен не принят".into(),
                        |user| format!("пользователь {user}")
                    )
                ),
                format!("  SSH: {}", ssh(&host)),
            ]);
        }
        None => report.push(
            "GitLab: узел берётся из origin открытого проекта; у этого проекта он не GitLab."
                .into(),
        ),
    }
    let keys =
        env::var_os("HOME").and_then(|home| fs::read_dir(PathBuf::from(home).join(".ssh")).ok());
    let keys = keys
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned());
    let mut keys: Vec<_> = keys.filter(|name| name.ends_with(".pub")).collect();
    keys.sort();
    report.extend([
        String::new(),
        format!(
            "Ключи SSH: {}",
            if keys.is_empty() {
                "нет".into()
            } else {
                keys.join(", ")
            }
        ),
    ]);

    report.join("\n") + "\n"
}

/// Готовит рабочий каталог с тем, что просили показать, в каталоге кэша редактора. Возвращает его
/// путь и ревизию, от которой считать изменения: общего предка с основной веткой.
fn prepare(root: Option<&Path>, target: &Target) -> Result<(PathBuf, Option<String>), String> {
    let cache = cache().ok_or("не найден каталог кэша: не задан HOME")?;
    let (repository, reference, name) = match target {
        Target::Branch(branch) => {
            let root = root.ok_or("ветку показывает открытый проект")?;

            (
                root.to_owned(),
                format!("refs/heads/{branch}"),
                branch.clone(),
            )
        }
        Target::Review(review) => {
            let name = format!("review-{}", review.number);

            (
                repository(root, review, &cache)?,
                review.reference.clone(),
                name,
            )
        }
    };
    git(&repository, &["fetch", "origin", &reference])?;
    let head = git(&repository, &["rev-parse", "FETCH_HEAD"])?
        .trim()
        .to_owned();
    let place = cache
        .join("worktrees")
        .join(slug(&repository.to_string_lossy()))
        .join(slug(&name));
    if place.join(".git").exists() {
        git(&place, &["checkout", "--detach", &head])?;
    } else {
        let parent = place.parent().ok_or("у каталога кэша нет родителя")?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        git(
            &repository,
            &[
                "worktree",
                "add",
                "--detach",
                &place.to_string_lossy(),
                &head,
            ],
        )?;
    }
    // Основная ветка сервера; у клона без неё пробуются привычные имена.
    let main = git(
        &repository,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    );
    let mains = main
        .iter()
        .map(|main| main.trim())
        .chain(["origin/main", "origin/master"]);
    let fork = mains
        .filter_map(|main| git(&repository, &["merge-base", &head, main]).ok())
        .next();
    let base = fork
        .map(|base| base.trim().to_owned())
        .filter(|base| *base != head);

    Ok((place, base))
}

/// Локальный репозиторий запроса на слияние: открытый проект, если его origin - тот же
/// репозиторий, иначе клон в каталоге кэша (без файлов: они подгружаются по надобности).
fn repository(root: Option<&Path>, review: &Review, cache: &Path) -> Result<PathBuf, String> {
    let same = |root: &&Path| {
        let origin = git(root, &["remote", "get-url", "origin"]).unwrap_or_default();
        let origin = origin.trim().trim_end_matches(".git");

        origin.contains(&review.host) && origin.ends_with(&review.repository)
    };
    if let Some(root) = root.filter(same) {
        return Ok(root.to_owned());
    }
    let clone = cache
        .join("repos")
        .join(&review.host)
        .join(&review.repository);
    if !clone.join(".git").exists() {
        fs::create_dir_all(&clone).map_err(|error| error.to_string())?;
        let place = clone.to_string_lossy();
        let ssh = format!("git@{}:{}.git", review.host, review.repository);
        let https = format!("https://{}/{}.git", review.host, review.repository);
        let cloned = |address: &str| {
            git(
                cache,
                &[
                    "clone",
                    "--filter=blob:none",
                    "--no-checkout",
                    address,
                    &place,
                ],
            )
        };
        cloned(&ssh).or_else(|_| cloned(&https))?;
    }

    Ok(clone)
}

/// Каталог кэша редактора: `$XDG_CACHE_HOME/pepe`, по умолчанию `~/.cache/pepe`.
fn cache() -> Option<PathBuf> {
    let cache = env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let cache = cache.or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".cache")))?;

    Some(cache.join("pepe"))
}

/// Имя каталога из произвольной строки: всё, кроме букв, цифр, точки и дефиса, становится `_`.
fn slug(name: &str) -> String {
    let keep = |sign: char| sign.is_alphanumeric() || matches!(sign, '.' | '-');

    name.trim_matches('/')
        .chars()
        .map(|sign| if keep(sign) { sign } else { '_' })
        .collect()
}

/// Запускает `git` в каталоге `directory`. Сетевые команды не ждут ввода и недоступного сервера:
/// пароль не спрашивается, соединение по SSH обрывается через 10 секунд.
fn git(directory: &Path, arguments: &[&str]) -> Result<String, String> {
    let output = Process::new("git")
        .arg("-C")
        .arg(directory)
        .args(arguments)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o ConnectTimeout=10",
        )
        .output()
        .map_err(|error| format!("не удалось запустить git: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let reason = String::from_utf8_lossy(&output.stderr);

        Err(format!(
            "git {}: {}",
            arguments.first().unwrap_or(&""),
            reason.trim()
        ))
    }
}

/// Запускает `git` с аргументами `arguments` и именем файла `path` в каталоге этого файла.
/// `None` - git не запустился или отказал: файл вне репозитория, git не установлен.
fn run(path: &Path, arguments: &[&str]) -> Option<String> {
    let (directory, name) = (path.parent()?, path.file_name()?);
    let output = Process::new("git")
        .arg("-C")
        .arg(directory)
        .args(arguments)
        .arg(name)
        .output();
    let output = output.ok().filter(|output| output.status.success())?;

    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_is_a_single_directory_name() {
        assert_eq!(slug("/home/u/code/pepe"), "home_u_code_pepe");
        assert_eq!(slug("feature/DP-12 fix"), "feature_DP-12_fix");
        assert_eq!(slug("../../etc"), ".._.._etc");
        assert_eq!(slug("ветка.1"), "ветка.1");
    }
}
