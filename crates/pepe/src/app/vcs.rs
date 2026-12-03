//! Git в окне редактора: чья строка под курсором, быстрый просмотр ветки и запроса на слияние,
//! отчёт о подключениях. Внешние программы запускаются в фоновых потоках и не живут дольше
//! отведённого срока.

use std::{
    collections::hash_map::DefaultHasher,
    env, fs,
    hash::{Hash, Hasher},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command as Process, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use pepe_core::{Command, Cursor};

use super::{App, Ask, BRANCHING, Event, Follow, Hit, SWITCHING, VIEWING};
use crate::git::{self, Blame, Review};

/// Шаги подготовки просмотра, по порядку: их номера приходят событием `Step`.
pub(super) const STEPS: [&str; 5] = [
    "нахожу репозиторий",
    "спрашиваю сервер об основной ветке",
    "получаю ветку с сервера",
    "раскладываю файлы в отдельный каталог",
    "считаю изменения",
];

/// Срок на команду git, читающую локальный репозиторий, и на команду, идущую в сеть.
const LOCAL: Duration = Duration::from_secs(20);
const NETWORK: Duration = Duration::from_secs(120);
/// Срок на проверку одного подключения в отчёте.
const PROBE: Duration = Duration::from_secs(8);

/// Что показать в отдельном окне, не трогая рабочий каталог проекта.
pub enum Target {
    /// Ветка из origin.
    Branch(String),
    /// Запрос на слияние по ссылке.
    Review(Review),
}

impl App {
    /// Спрашивает у git в фоновом потоке, кто менял строки файла вкладки `index`; ответ приходит
    /// событием `Blamed`. Файл вне репозитория остаётся без подписей. В окне просмотра ветки
    /// подписей нет: репозиторий в кэше склонирован без файлов, и git тянул бы с сервера каждую
    /// прежнюю версию файла.
    pub(super) fn blame(&self, index: usize) {
        let buffer = self.tabs[index].buffer();
        if !self.blaming || !buffer.is_supported() || self.base.is_some() {
            return;
        }
        let (path, proxy) = (buffer.path().to_owned(), self.proxy.clone());
        thread::spawn(move || {
            let blamed = about(&path, &["blame", "--porcelain", "--"]).unwrap_or_default();
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Blamed(path, git::blame(&blamed)));
        });
    }

    /// Ответ git о строках файла `path`.
    pub(super) fn blamed(&mut self, path: PathBuf, lines: Vec<Option<Blame>>) {
        if self.tab_of(&path).is_some() {
            self.blames.insert(path, Arc::new(lines));
            self.redraw();
        }
    }

    /// Ctrl+Alt+A и строка меню: показывает или прячет колонку авторов строк.
    pub(super) fn toggle_blame(&mut self) {
        self.blaming = !self.blaming;
        match self.blaming {
            true => (0..self.tabs.len()).for_each(|index| self.blame(index)),
            false => self.blames.clear(),
        }
        if self.blaming && self.base.is_some() {
            self.say("в окне просмотра ветки авторы строк не показываются".into());
        }
        self.redraw();
    }

    /// Авторы строк показанного файла. Их нет у файла с несохранёнными правками: номера строк
    /// в нём уже не те, что знает git.
    pub(super) fn authors(&self) -> Option<Arc<Vec<Option<Blame>>>> {
        let editor = (self.tabs.get(self.active)).filter(|editor| !editor.is_dirty())?;

        // У файла вне репозитория авторов нет: колонка для него не нужна.
        let blames = self.blames.get(editor.buffer().path())?;

        blames.iter().any(Option::is_some).then(|| blames.clone())
    }

    /// Подпись строки под курсором: кто и когда менял её последним. Её нет у файла
    /// с несохранёнными правками: номера строк в нём уже не те, что знает git.
    pub(super) fn note(&self) -> Option<(usize, String)> {
        let editor = (self.tabs.get(self.active)).filter(|editor| !editor.is_dirty())?;
        let line = editor.cursor().line;
        let blame = (self.blames.get(editor.buffer().path())?.get(line)?).as_ref()?;
        let date = git::date(blame.time);

        Some((
            line,
            format!("{}, {date} · {}", blame.author, blame.summary),
        ))
    }

    /// Строки показанного файла, изменённые от ревизии просмотра. У файла с несохранёнными
    /// правками их нет: номера строк уже не те.
    pub(super) fn changed(&self) -> Arc<Vec<usize>> {
        let editor = (self.tabs.get(self.active)).filter(|editor| !editor.is_dirty());
        let changed = editor.and_then(|editor| self.changes.get(editor.buffer().path()));

        changed.cloned().unwrap_or_default()
    }

    /// Читает в фоновом потоке текущую ветку проекта и его локальные ветки; они приходят
    /// событием `Heads`. У каталога без git ветки нет.
    pub(super) fn heads(&self) {
        let (root, proxy) = (self.tree.root().to_owned(), self.proxy.clone());
        if !self.has_project() || self.base.is_some() {
            return;
        }
        thread::spawn(move || {
            let head =
                git(&root, &["symbolic-ref", "--short", "-q", "HEAD"], LOCAL).unwrap_or_default();
            let locals = git(
                &root,
                &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
                LOCAL,
            );
            let locals = locals
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect();
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Heads(head.trim().to_owned(), locals));
        });
    }

    /// Список веток под строкой ввода: сначала локальные, затем ветки origin, которых локально
    /// нет; набранный текст отбирает подходящие. Строка-заголовок группы веткой не является.
    pub(super) fn offer_branches(&mut self) {
        let typed = self
            .prompt
            .as_ref()
            .map(|prompt| prompt.text.clone())
            .unwrap_or_default();
        let fits = |name: &&String| {
            typed.is_empty() || name.to_lowercase().contains(&typed.to_lowercase())
        };
        let locals: Vec<&String> = self.local_names.iter().filter(fits).collect();
        let remote = self
            .branch_names
            .iter()
            .filter(|name| !self.local_names.contains(name));
        let remote: Vec<&String> = remote.filter(fits).collect();
        let mut rows: Vec<(String, Option<(String, bool)>)> = Vec::new();
        for (title, names, far) in [
            ("Локальные", locals, false),
            ("origin: подтянуть и открыть", remote, true),
        ] {
            if names.is_empty() {
                continue;
            }
            rows.push((format!("{title} ({})", names.len()), None));
            rows.extend(names.into_iter().map(|name| {
                let mark = if !far && *name == self.head {
                    "●"
                } else {
                    " "
                };

                (format!(" {mark} {name}"), Some((name.clone(), far)))
            }));
        }
        let hits = rows.iter().map(|(label, _)| Hit {
            path: PathBuf::new(),
            place: None,
            label: label.clone(),
        });
        let hits = hits.collect();
        self.switching = rows.into_iter().map(|(_, row)| row).collect();
        self.offer(hits);
        // Выбор встаёт на первую ветку, а не на заголовок группы.
        self.hit = self.switching.iter().position(Option::is_some).unwrap_or(0);
    }

    /// Переключает проект на ветку `name`; ветка из origin (`remote`) сначала забирается
    /// с сервера и заводится локально. Итог приходит событием `Switched`.
    pub(super) fn checkout(&mut self, name: String, remote: bool) {
        if !git::is_branch(&name) {
            return self.say(format!("\"{name}\" не годится как имя ветки"));
        }
        if self.is_dirty() {
            return self
                .say("есть несохранённые файлы: сохраните их (Ctrl+S) перед сменой ветки".into());
        }
        let (root, proxy) = (self.tree.root().to_owned(), self.proxy.clone());
        self.begin(SWITCHING);
        thread::spawn(move || {
            // Хуки проекта при переключении работают как в терминале: это свой репозиторий.
            let run = |arguments: &[&str], limit| call("git", arguments, Some(&root), None, limit);
            let tracked = format!("origin/{name}");
            let switched = match remote {
                true => {
                    let reference = format!("+refs/heads/{name}:refs/remotes/origin/{name}");

                    run(&["fetch", "--no-tags", "origin", &reference], NETWORK)
                        .and_then(|_| run(&["checkout", "-b", &name, "--track", &tracked], NETWORK))
                }
                false => run(&["checkout", &name], NETWORK),
            };
            let switched = switched
                .map(|_| name)
                .map_err(|error| format!("ветка не переключена: {error}"));
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Switched(switched));
        });
    }

    /// Читает ветки origin в фоновом потоке: сначала известные локально, затем список с сервера.
    /// Сервер только читается: в репозитории проекта ничего не меняется. Списки приходят
    /// событием `Branches`.
    pub(super) fn branches(&mut self) {
        let (root, proxy) = (self.tree.root().to_owned(), self.proxy.clone());
        self.begin(BRANCHING);
        thread::spawn(move || {
            let known = [
                "for-each-ref",
                "--format=%(refname:short)",
                "refs/remotes/origin",
            ];
            let known = git(&root, &known, LOCAL).unwrap_or_default();
            let known = known
                .lines()
                .filter_map(|name| name.strip_prefix("origin/"));
            let known = known
                .filter(|name| *name != "HEAD")
                .map(str::to_owned)
                .collect();
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Branches(Some(known)));
            // Сервер может быть недоступен: тогда остаётся список, известный локально.
            let served = git(&root, &["ls-remote", "--heads", "origin"], NETWORK).ok();
            let served = served.map(|served| {
                let names = served
                    .lines()
                    .filter_map(|line| line.split_once("\trefs/heads/"));

                names.map(|(_, name)| name.to_owned()).collect()
            });
            let _ = proxy.send_event(Event::Branches(served));
            // Пустое событие закрывает работу: подпись в строке статуса гаснет.
            let _ = proxy.send_event(Event::Branches(None));
        });
    }

    /// Список веток origin; `None` - чтение закончено. Выбор в показанном списке остаётся
    /// на той же ветке.
    pub(super) fn branched(&mut self, names: Option<Vec<String>>) {
        let Some(names) = names else {
            self.busy.retain(|&work| work != BRANCHING);
            return self.redraw();
        };
        let asking = (self.prompt.as_ref())
            .is_some_and(|prompt| matches!(prompt.ask, Ask::Branch | Ask::Checkout));
        if std::mem::replace(&mut self.branch_names, names.clone()) != names && asking {
            let picked = self.hits.get(self.hit).map(|hit| hit.label.clone());
            self.refresh();
            let kept =
                picked.and_then(|picked| self.hits.iter().position(|hit| hit.label == picked));
            self.hit = kept.unwrap_or(0);
            self.step(0);
        }
        self.redraw();
    }

    /// Готовит в фоновом потоке отдельный рабочий каталог с веткой или запросом на слияние
    /// и открывает его в новом окне; итог приходит событием `Viewed`.
    pub(super) fn view(&mut self, target: Target) {
        if let Target::Branch(name) = &target
            && !git::is_branch(name)
        {
            return self.say(format!("\"{name}\" не годится как имя ветки"));
        }
        let root = self.has_project().then(|| self.tree.root().to_owned());
        let proxy = self.proxy.clone();
        self.begin(VIEWING);
        self.viewing = Some(0);
        thread::spawn(move || {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let step = |step| drop(proxy.send_event(Event::Step(step)));
            let prepared = prepare(root.as_deref(), &target, &step);
            let _ = proxy.send_event(Event::Viewed(prepared));
        });
    }

    /// Окно показывает изменения от ревизии `base`: список изменённых файлов встаёт в панель.
    pub(super) fn review(&mut self, list: bool) {
        let Some(base) = self.base.clone() else {
            return;
        };
        self.listing_review = list;
        let (root, proxy) = (self.tree.root().to_owned(), self.proxy.clone());
        thread::spawn(move || {
            let range = ["diff", "--name-status", "--no-renames", "-z", &base, "HEAD"];
            let listed = git(&root, &range, NETWORK).unwrap_or_default();
            let hits = git::statuses(&listed)
                .into_iter()
                .map(|(status, file)| Hit {
                    path: root.join(file),
                    place: None,
                    label: format!("{status}  {file}"),
                });
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Reviewed(hits.collect()));
        });
    }

    /// Файлы, изменённые от ревизии просмотра: в дереве они и их каталоги помечаются цветом,
    /// а список встаёт в панель, если его просили.
    pub(super) fn reviewed(&mut self, hits: Vec<Hit>) {
        let root = self.tree.root();
        let inside = |hit: &Hit| {
            let above = hit.path.ancestors().take_while(|path| *path != root);

            above.map(Path::to_owned).collect::<Vec<_>>()
        };
        self.reviewed = hits.iter().flat_map(inside).collect();
        self.reviewed_files = hits.len();
        match (std::mem::take(&mut self.listing_review), hits.is_empty()) {
            (true, true) => self.say("от ревизии просмотра изменений нет".into()),
            (true, false) => {
                self.offer(hits);
                self.focus(true);
                self.redraw();
            }
            (false, _) => self.redraw(),
        }
    }

    /// Изменённые строки файла `path`. В окне просмотра курсор только что открытого файла
    /// встаёт на первую из них.
    pub(super) fn marked(&mut self, path: PathBuf, lines: Vec<usize>) {
        let first = lines.first().copied();
        let fresh = self.tabs.get(self.active).is_some_and(|editor| {
            editor.buffer().path() == path && editor.cursor() == Cursor { line: 0, column: 0 }
        });
        self.changes.insert(path, Arc::new(lines));
        match first.filter(|_| fresh && self.base.is_some()) {
            Some(line) => self.act(
                Command::Place {
                    cursor: Cursor { line, column: 0 },
                    select: false,
                },
                Follow::Reveal,
            ),
            None => self.redraw(),
        }
    }

    /// F7 и Shift+F7: курсор к началу следующего (`step` 1) или предыдущего (-1) изменённого
    /// места показанного файла, по кругу.
    pub(super) fn hop(&mut self, step: isize) {
        let (Some(editor), changed) = (self.tabs.get(self.active), self.changed()) else {
            return;
        };
        // Место - подряд идущие изменённые строки; переход ведёт к его первой строке.
        let starts = changed
            .iter()
            .filter(|&&line| line == 0 || !changed.contains(&(line - 1)));
        let starts: Vec<usize> = starts.copied().collect();
        let line = editor.cursor().line;
        let next = match step > 0 {
            true => starts
                .iter()
                .find(|&&start| start > line)
                .or(starts.first()),
            false => starts
                .iter()
                .rev()
                .find(|&&start| start < line)
                .or(starts.last()),
        };
        match next {
            Some(&line) => self.act(
                Command::Place {
                    cursor: Cursor { line, column: 0 },
                    select: false,
                },
                Follow::Reveal,
            ),
            None => self.say("в этом файле нет изменённых строк".into()),
        }
    }

    /// Спрашивает у git строки файла вкладки `index`, изменённые от ревизии просмотра; ответ
    /// приходит событием `Changed`.
    pub(super) fn diff(&self, index: usize) {
        let Some(base) = self.base.clone() else {
            return;
        };
        let (path, proxy) = (
            self.tabs[index].buffer().path().to_owned(),
            self.proxy.clone(),
        );
        thread::spawn(move || {
            let diff = about(&path, &["diff", "-U0", &base, "HEAD", "--"]).unwrap_or_default();
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Changed(path, git::changed(&diff)));
        });
    }
}

/// Отчёт о подключениях: git, GitHub, GitLab, ключи SSH. Спрашивает программы и серверы, поэтому
/// вызывается из фонового потока. Значения токенов и пароль из адреса origin в отчёт не попадают;
/// токен GitLab уходит только на узел `gitlab` из настроек.
pub(super) fn connectors(root: Option<&Path>, gitlab: &str) -> String {
    let told = |program: &str, arguments: &[&str]| call(program, arguments, None, None, PROBE).ok();
    let or = |answer: Option<String>, none: &str| {
        let answer = answer.map(|said| said.trim().to_owned());

        answer
            .filter(|said| !said.is_empty())
            .unwrap_or(none.into())
    };
    let ssh = |host: &str| {
        let target = format!("git@{host}");
        let said = call(
            "ssh",
            &[
                "-T",
                "-o",
                "BatchMode=yes",
                "-o",
                "ConnectTimeout=5",
                &target,
            ],
            None,
            None,
            PROBE,
        );
        // Узел отвечает приветствием и кодом отказа: оболочки он не даёт.
        let said = said.unwrap_or_else(|error| error);

        or(said.lines().last().map(str::to_owned), "не отвечает")
    };
    let origin = root.and_then(|root| git(root, &["remote", "get-url", "origin"], LOCAL).ok());
    let origin = origin.as_deref().and_then(git::origin);
    let origin = origin.map_or("нет".into(), |(host, path)| format!("{host}: {path}"));
    let mut report = vec![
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
        format!("  origin проекта: {origin}"),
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
    if gitlab.is_empty() {
        report.push("GitLab: узел не задан".into());
    } else {
        let token = env::var("GITLAB_TOKEN")
            .ok()
            .filter(|token| !token.is_empty());
        let user = token.as_ref().and_then(|token| {
            // Заголовок с токеном идёт через stdin: в списке процессов его не видно.
            let header = format!("PRIVATE-TOKEN: {token}");
            let address = format!("https://{gitlab}/api/v4/user");
            let asked = ["-s", "--max-time", "5", "--header", "@-", &address];
            let said = call("curl", &asked, None, Some(&header), PROBE).ok()?;
            let name = said.split_once("\"username\":\"")?.1.split('"').next()?;

            Some(format!("пользователь {name}"))
        });
        report.extend([
            format!("GitLab ({gitlab})"),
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
                user.unwrap_or("не отвечает или токен не принят".into())
            ),
            format!("  SSH: {}", ssh(gitlab)),
        ]);
    }
    let keys =
        env::var_os("HOME").and_then(|home| fs::read_dir(PathBuf::from(home).join(".ssh")).ok());
    let keys = keys.into_iter().flatten().flatten();
    let keys = keys.map(|entry| entry.file_name().to_string_lossy().into_owned());
    let mut keys: Vec<_> = keys.filter(|name| name.ends_with(".pub")).collect();
    keys.sort();
    let keys = if keys.is_empty() {
        "нет".into()
    } else {
        keys.join(", ")
    };
    report.extend([String::new(), format!("Ключи SSH: {keys}")]);

    report.join("\n") + "\n"
}

/// Готовит рабочий каталог с тем, что просили показать, в каталоге кэша редактора. Возвращает его
/// путь и ревизию, от которой считать изменения: общего предка с основной веткой сервера.
///
/// В репозитории меняется только служебное: ссылки `refs/pepe/*` с забранными головами и запись
/// о рабочем каталоге. Ветки, метки, индекс и рабочий каталог проекта остаются как были.
fn prepare(
    root: Option<&Path>,
    target: &Target,
    step: &dyn Fn(usize),
) -> Result<(PathBuf, Option<String>, String), String> {
    let cache = cache().ok_or("не найден каталог кэша: не задан HOME")?;
    step(0);
    let (repository, reference, name) = match target {
        Target::Branch(branch) => {
            let root = root.ok_or("ветку показывает открытый проект")?;

            (
                root.to_owned(),
                format!("refs/heads/{branch}"),
                format!("branch-{branch}"),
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
    let label = match target {
        Target::Branch(branch) => branch.clone(),
        Target::Review(review) => format!("{} №{}", review.repository, review.number),
    };
    step(1);
    // Основная ветка сервера: от неё считаются изменения. Она забирается вместе с головой,
    // иначе общий предок считался бы от устаревшей локальной копии.
    let main = git(
        &repository,
        &["ls-remote", "--symref", "origin", "HEAD"],
        NETWORK,
    )?;
    let main = main
        .lines()
        .find_map(|line| line.strip_prefix("ref: ")?.split('\t').next());
    let main = main.filter(|main| main.starts_with("refs/heads/") && git::is_branch(&main[11..]));
    // Головы кладутся в свои ссылки: общий FETCH_HEAD перезаписал бы соседний просмотр.
    let (head, base) = (
        format!("refs/pepe/{}", slug(&name)),
        "refs/pepe/base".to_owned(),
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
    git(&repository, &fetch, NETWORK)?;
    let revision = |name: &str| git(&repository, &["rev-parse", "--verify", name], LOCAL);
    let head = revision(&head)?.trim().to_owned();
    step(3);
    let place = cache
        .join("worktrees")
        .join(slug(&repository.to_string_lossy()))
        .join(slug(&name));
    if place.join(".git").exists() {
        git(&place, &["checkout", "--detach", &head], NETWORK)?;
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
            NETWORK,
        )?;
    }
    step(4);
    let fork = main.and_then(|_| git(&repository, &["merge-base", &head, &base], LOCAL).ok());
    let fork = fork
        .map(|fork| fork.trim().to_owned())
        .filter(|fork| *fork != head);

    Ok((place, fork, label))
}

/// Локальный репозиторий запроса на слияние: открытый проект, если его origin - тот же
/// репозиторий, иначе клон в каталоге кэша (без файлов: они подгружаются по надобности).
fn repository(root: Option<&Path>, review: &Review, cache: &Path) -> Result<PathBuf, String> {
    let host = review.host.split(':').next().unwrap_or_default();
    let same = |root: &&Path| {
        let origin = git(root, &["remote", "get-url", "origin"], LOCAL).unwrap_or_default();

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

            git(cache, &clone, NETWORK)
        };
        cloned(&ssh).or_else(|_| cloned(&https))?;
    }

    Ok(clone)
}

/// Каталог кэша редактора: `$XDG_CACHE_HOME/pepe`, по умолчанию `~/.cache/pepe`.
pub(super) fn cache() -> Option<PathBuf> {
    let cache = env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let cache = cache.or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".cache")))?;

    Some(cache.join("pepe"))
}

/// Имя каталога или ссылки git из произвольной строки: всё, кроме латинских букв, цифр, точки
/// и дефиса, становится `_`; хвост из хеша строки отличает строки, давшие одно имя.
fn slug(name: &str) -> String {
    let keep = |sign: char| sign.is_ascii_alphanumeric() || sign == '-';
    let plain: String = name
        .chars()
        .map(|sign| if keep(sign) { sign } else { '_' })
        .collect();
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);

    format!("{}-{:08x}", plain.trim_matches('_'), hasher.finish() as u32)
}

/// Запускает `git` в каталоге `directory`.
fn git(directory: &Path, arguments: &[&str], limit: Duration) -> Result<String, String> {
    let said = call("git", arguments, Some(directory), None, limit);

    said.map_err(|error| format!("git {}: {error}", arguments.first().unwrap_or(&"")))
}

/// Запускает `git` с аргументами `arguments` и именем файла `path` в каталоге этого файла.
fn about(path: &Path, arguments: &[&str]) -> Option<String> {
    let (directory, name) = (path.parent()?, path.file_name()?.to_str()?);
    let arguments: Vec<&str> = arguments.iter().copied().chain([name]).collect();

    git(directory, &arguments, NETWORK).ok()
}

/// Запускает программу и ждёт её не дольше `limit`: дольше - программа убивается. Ввода с экрана
/// она не ждёт: пароль не спрашивается ни в терминале, ни окном. `input` уходит в её stdin.
/// Возвращает её вывод; при отказе - её сообщение об ошибке.
fn call(
    program: &str,
    arguments: &[&str],
    directory: Option<&Path>,
    input: Option<&str>,
    limit: Duration,
) -> Result<String, String> {
    let mut command = Process::new(program);
    command
        .args(arguments)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .env("SSH_ASKPASS_REQUIRE", "never");
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("не удалось запустить {program}: {error}"))?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // Программа, закрывшая ввод раньше, сообщит об ошибке сама.
        let _ = stdin.write_all(input.as_bytes());
    }
    // Вывод читают отдельные потоки: заполненный канал остановил бы программу.
    let read = |mut pipe: Box<dyn Read + Send>| {
        thread::spawn(move || {
            let mut said = Vec::new();
            let _ = pipe.read_to_end(&mut said);

            String::from_utf8_lossy(&said).into_owned()
        })
    };
    let said = child.stdout.take().map(|pipe| read(Box::new(pipe)));
    let failed = child.stderr.take().map(|pipe| read(Box::new(pipe)));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < limit => thread::sleep(Duration::from_millis(20)),
            _ => {
                // Срок вышел: программа убивается, её потомки закрывают каналы следом.
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let join = |reader: Option<thread::JoinHandle<String>>| {
        reader
            .and_then(|reader| reader.join().ok())
            .unwrap_or_default()
    };
    let (said, failed) = (join(said), join(failed));
    match status {
        Some(status) if status.success() => Ok(said),
        Some(_) => Err(if failed.trim().is_empty() {
            said
        } else {
            failed
        }
        .trim()
        .to_owned()),
        None => Err(format!("нет ответа за {} с", limit.as_secs())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_is_a_single_name_and_differs_for_different_sources() {
        assert!(slug("/home/u/code/pepe").starts_with("home_u_code_pepe-"));
        assert!(slug("../../etc").starts_with("etc-") && !slug("../../etc").contains('/'));
        // Строки, дающие одно имя, различает хвост.
        assert_ne!(slug("feature/x"), slug("feature_x"));
        assert_eq!(slug("feature/x"), slug("feature/x"));
        assert!(!slug("ветка").contains('в'));
    }

    #[test]
    fn call_returns_the_output_the_error_or_gives_up_in_time() {
        assert_eq!(
            call("printf", &["привет"], None, None, PROBE),
            Ok("привет".into())
        );
        assert_eq!(
            call("cat", &[], None, Some("ввод"), PROBE),
            Ok("ввод".into())
        );
        assert_eq!(
            call("sh", &["-c", "echo плохо >&2; exit 3"], None, None, PROBE),
            Err("плохо".into())
        );
        assert!(call("нет-такой-программы", &[], None, None, PROBE).is_err());
        let started = Instant::now();
        let slow = call("sleep", &["30"], None, None, Duration::from_millis(200));
        assert_eq!(slow, Err("нет ответа за 0 с".into()));
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
