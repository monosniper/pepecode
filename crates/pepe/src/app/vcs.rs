//! Git в окне редактора: чья строка под курсором, быстрый просмотр ветки и запроса на слияние,
//! отчёт о подключениях. Внешние программы запускаются в фоновых потоках и не живут дольше
//! отведённого срока.

use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, SystemTime},
};

use pepe_core::{Command, Cursor};

use crate::process::{LOCAL, call};

use super::{App, Ask, Event, Follow, Hit, Work};
use crate::git::{self, Review};

/// Шаги подготовки просмотра, по порядку: их номера приходят событием `Step`.
pub(super) const STEPS: [&str; 5] = [
    "нахожу репозиторий",
    "спрашиваю сервер об основной ветке",
    "получаю ветку с сервера",
    "раскладываю файлы в отдельный каталог",
    "считаю изменения",
];

/// Срок на команду git, идущую в сеть.
const NETWORK: Duration = Duration::from_secs(120);
/// Срок на проверку одного подключения в отчёте.
const PROBE: Duration = Duration::from_secs(8);
/// Рабочий каталог просмотра, к которому не обращались дольше этого, удаляется.
const STALE_VIEW: Duration = Duration::from_secs(14 * 24 * 3600);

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
    pub(super) fn blame(&mut self, index: usize) {
        let buffer = self.tabs[index].buffer();
        if !self.review.blaming || !buffer.is_supported() || self.review.base.is_some() {
            return;
        }
        let path = buffer.path().to_owned();
        self.review.blames += 1;
        let (asked, proxy) = (self.review.blames, self.proxy.clone());
        let parsed = self.parsed.entry(path.clone()).or_default();
        parsed.blame_asked = asked;
        // Скрытой вкладке авторы строк не нужны: их спросят, когда она покажется.
        if index != self.active {
            parsed.blame = None;
            return;
        }
        thread::spawn(move || {
            let blamed = about(&path, &["blame", "--porcelain", "--"], LOCAL).unwrap_or_default();
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Blamed(path, asked, git::blame(&blamed)));
        });
    }

    /// Показанная вкладка, у которой нет авторов строк, спрашивает их.
    pub(super) fn blame_shown(&mut self) {
        let shown = self
            .tabs
            .get(self.active)
            .map(|editor| editor.buffer().path());
        let known = shown
            .and_then(|path| self.parsed.get(path))
            .is_some_and(|parsed| parsed.blame.is_some());
        if shown.is_some() && !known {
            self.blame(self.active);
        }
    }

    /// Ответ git о строках файла `path` на вопрос номер `asked`; ответ на прежний вопрос
    /// отбрасывается.
    pub(super) fn blamed(&mut self, path: PathBuf, asked: u64, lines: git::Blames) {
        if self.tab_of(&path).is_none() {
            return;
        }
        let parsed = self.parsed.entry(path).or_default();
        if parsed.blame_asked == asked {
            parsed.blame = Some(Arc::new(lines));
            self.redraw();
        }
    }

    /// Ctrl+Alt+A и строка меню: показывает или прячет колонку авторов строк.
    pub(super) fn toggle_blame(&mut self) {
        self.review.blaming = !self.review.blaming;
        match self.review.blaming {
            true => self.blame_shown(),
            false => self
                .parsed
                .values_mut()
                .for_each(|parsed| parsed.blame = None),
        }
        if self.review.blaming && self.review.base.is_some() {
            self.say("в окне просмотра ветки авторы строк не показываются".into());
        }
        self.redraw();
    }

    /// Авторы строк показанного файла для колонки авторов: она включена и показан текст файла
    /// из репозитория. Их нет у файла с несохранёнными правками: номера строк в нём уже не те,
    /// что знает git.
    pub(super) fn authors(&self) -> Option<Arc<git::Blames>> {
        if !self.review.blaming || self.setup.is_some() {
            return None;
        }
        let editor = (self.tabs.get(self.active)).filter(|editor| !editor.is_dirty())?;

        // У файла вне репозитория авторов нет: колонка для него не нужна.
        let blames = self.parsed.get(editor.buffer().path())?.blame.as_ref()?;

        blames.iter().any(Option::is_some).then(|| blames.clone())
    }

    /// Подпись строки под курсором: кто и когда менял её последним. Её нет у файла
    /// с несохранёнными правками: номера строк в нём уже не те, что знает git.
    pub(super) fn note(&self) -> Option<(usize, String)> {
        let editor = (self.tabs.get(self.active)).filter(|editor| !editor.is_dirty())?;
        let line = editor.cursor().line;
        let blames = self.parsed.get(editor.buffer().path())?.blame.as_ref()?;
        let blame = blames.get(line)?.as_ref()?;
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
        let parsed = editor.and_then(|editor| self.parsed.get(editor.buffer().path()));

        parsed.map_or_else(Arc::default, |parsed| Arc::clone(&parsed.changes))
    }

    /// Пришли текущая ветка и локальные ветки; открытый выбор ветки показывает их.
    pub(super) fn headed(&mut self, head: String, locals: Vec<String>) {
        (self.review.head, self.review.local_names) = (head, locals);
        let asking = (self.find.prompt.as_ref()).is_some_and(|prompt| prompt.ask == Ask::Checkout);
        if asking {
            self.refresh();
        }
        self.redraw();
    }

    /// Ветка переключена или нет: файлы под вкладками и деревом сменились вместе с ней.
    pub(super) fn switched(&mut self, switched: Result<String, String>) {
        self.sync();
        self.heads();
        match switched {
            Ok(name) => self.say(format!("ветка: {name}")),
            Err(error) => self.say(error),
        }
    }

    /// Читает в фоновом потоке текущую ветку проекта и его локальные ветки; они приходят
    /// событием `Heads`. У каталога без git ветки нет.
    pub(super) fn heads(&self) {
        let (root, proxy) = (self.tree.root().to_owned(), self.proxy.clone());
        if !self.has_project() || self.review.base.is_some() {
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
            .find
            .prompt
            .as_ref()
            .map(|prompt| prompt.field.text.clone())
            .unwrap_or_default();
        let fits = |name: &&String| crate::fuzzy::find(&typed, name).is_some();
        let locals: Vec<&String> = self.review.local_names.iter().filter(fits).collect();
        let remote = self
            .review
            .branch_names
            .iter()
            .filter(|name| !self.review.local_names.contains(name));
        let remote: Vec<&String> = remote.filter(fits).collect();
        let mut hits: Vec<Hit> = Vec::new();
        for (title, names, far) in [
            ("Локальные", locals, false),
            ("origin: подтянуть и открыть", remote, true),
        ] {
            if names.is_empty() {
                continue;
            }
            hits.push(Hit {
                label: format!("{title} ({})", names.len()),
                shown: None,
                aim: super::prompt::Aim::Title,
                pieces: Vec::new(),
            });
            hits.extend(names.into_iter().map(|name| {
                let mark = if !far && *name == self.review.head {
                    "●"
                } else {
                    " "
                };
                let aim = super::prompt::Aim::Branch {
                    name: name.clone(),
                    remote: far,
                };

                Hit {
                    label: format!(" {mark} {name}"),
                    shown: None,
                    aim,
                    pieces: Vec::new(),
                }
            }));
        }
        // Выбор встаёт на первую ветку, а не на заголовок группы.
        let first = (hits.iter()).position(|hit| !matches!(hit.aim, super::prompt::Aim::Title));
        self.offer(hits);
        self.find.hit = first.unwrap_or(0);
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
        self.begin(Work::Switching);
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
        self.begin(Work::Branching);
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
            self.busy.work.retain(|&work| work != Work::Branching);
            return self.redraw();
        };
        let asking = (self.find.prompt.as_ref())
            .is_some_and(|prompt| matches!(prompt.ask, Ask::Branch | Ask::Checkout));
        if std::mem::replace(&mut self.review.branch_names, names.clone()) != names && asking {
            let picked = self
                .find
                .hits
                .get(self.find.hit)
                .map(|hit| hit.label.clone());
            self.refresh();
            let kept =
                picked.and_then(|picked| self.find.hits.iter().position(|hit| hit.label == picked));
            self.find.hit = kept.unwrap_or(0);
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
        self.begin(Work::Viewing);
        self.review.viewing = Some(0);
        thread::spawn(move || {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let step = |step| drop(proxy.send_event(Event::Step(step)));
            let prepared = prepare(root.as_deref(), &target, &step);
            let _ = proxy.send_event(Event::Viewed(prepared));
        });
    }

    /// Окно показывает изменения от ревизии `base`: список изменённых файлов встаёт в панель.
    pub(super) fn review(&mut self, list: bool) {
        let Some(base) = self.review.base.clone() else {
            return;
        };
        self.review.listing_review = list;
        let (root, proxy) = (self.tree.root().to_owned(), self.proxy.clone());
        thread::spawn(move || {
            let range = ["diff", "--name-status", "--no-renames", "-z", &base, "HEAD"];
            let listed = git(&root, &range, LOCAL).unwrap_or_default();
            let hits = git::statuses(&listed).into_iter().map(|(status, file)| {
                Hit::file(format!("{status}  {file}"), root.join(file), None)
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
            let above = (hit.path().into_iter())
                .flat_map(Path::ancestors)
                .take_while(|path| *path != root);

            above.map(Path::to_owned).collect::<Vec<_>>()
        };
        self.review.reviewed = hits.iter().flat_map(inside).collect();
        self.review.reviewed_files = hits.len();
        match (
            std::mem::take(&mut self.review.listing_review),
            hits.is_empty(),
        ) {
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
        self.parsed.entry(path.clone()).or_default().changes = Arc::new(lines);
        match first.filter(|_| fresh && self.review.base.is_some()) {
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
        let next = next_change(&changed, editor.cursor().line, step);
        match next {
            Some(line) => self.act(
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
        let Some(base) = self.review.base.clone() else {
            return;
        };
        let (path, proxy) = (
            self.tabs[index].buffer().path().to_owned(),
            self.proxy.clone(),
        );
        thread::spawn(move || {
            // Рабочий каталог просмотра - частичный клон: содержимое файлов git дочитывает с
            // сервера.
            let diff = about(&path, &["diff", "-U0", &base, "HEAD", "--"], NETWORK);
            let diff = diff.unwrap_or_default();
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
            let said: serde_json::Value = serde_json::from_str(&said).ok()?;
            let name = said.get("username")?.as_str()?;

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
/// В репозитории меняется только служебное: ссылки `refs/pepe/*` с забранными головами,
/// `refs/pepe-base/*` с основной веткой сервера на момент каждого просмотра и запись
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
    // Головы и основная ветка кладутся в ссылки просмотра: общие FETCH_HEAD и ссылка основной
    // ветки перезаписывались бы соседним просмотром между `fetch` и `merge-base`.
    let (head, base) = (
        format!("refs/pepe/{}", slug(&name)),
        format!("refs/pepe-base/{}", slug(&name)),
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
    prune(&repository, &place);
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
    // Время обращения - время каталога: по нему `prune` находит забытые.
    if let Ok(folder) = fs::File::open(&place) {
        let _ = folder.set_modified(SystemTime::now());
    }
    step(4);
    let fork = main.and_then(|_| git(&repository, &["merge-base", &head, &base], LOCAL).ok());
    let fork = fork
        .map(|fork| fork.trim().to_owned())
        .filter(|fork| *fork != head);

    Ok((place, fork, label))
}

/// Удаляет рабочие каталоги просмотра репозитория `repository` рядом с `place`, к которым не
/// обращались дольше `STALE_VIEW`, вместе с их ссылками `refs/pepe/*` и `refs/pepe-base/*`.
fn prune(repository: &Path, place: &Path) {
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
        let removed = git(repository, &["worktree", "remove", "--force", &path], LOCAL);
        if removed.is_ok() {
            for space in ["refs/pepe", "refs/pepe-base"] {
                let reference = format!("{space}/{name}");
                let _ = git(repository, &["update-ref", "-d", &reference], LOCAL);
            }
        }
    }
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

/// Начало следующего (`step > 0`) или предыдущего изменённого места от строки `line`, по
/// кругу. Место - подряд идущие строки из отсортированного списка `changed`; переход ведёт
/// к его первой строке.
fn next_change(changed: &[usize], line: usize, step: isize) -> Option<usize> {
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

/// Каталог кэша редактора: `$XDG_CACHE_HOME/pepe`, по умолчанию `~/.cache/pepe`.
pub(super) fn cache() -> Option<PathBuf> {
    let cache = env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let cache = cache.or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".cache")))?;

    Some(cache.join("pepe"))
}

/// Имя каталога или ссылки git из произвольной строки: всё, кроме латинских букв, цифр и
/// дефиса, становится `_`; хвост из хеша строки отличает строки, давшие одно имя.
fn slug(name: &str) -> String {
    let keep = |sign: char| sign.is_ascii_alphanumeric() || sign == '-';
    let plain: String = name
        .chars()
        .map(|sign| if keep(sign) { sign } else { '_' })
        .collect();
    let hash = crate::save::stable_hash(name.as_bytes()) as u32;

    format!("{}-{hash:08x}", plain.trim_matches('_'))
}

/// Запускает `git` в каталоге `directory`, без хуков репозитория: служебные вызовы редактора
/// (просмотр ветки, клон, сверка) не запускают его скрипты. Хуки работают только при
/// переключении ветки пользователем (`App::checkout`).
fn git(directory: &Path, arguments: &[&str], limit: Duration) -> Result<String, String> {
    let arguments: Vec<&str> = ["-c", "core.hooksPath=/dev/null"]
        .into_iter()
        .chain(arguments.iter().copied())
        .collect();
    let said = call("git", &arguments, Some(directory), None, limit);
    let arguments = &arguments[2..];

    said.map_err(|error| format!("git {}: {error}", arguments.first().unwrap_or(&"")))
}

/// Запускает `git` с аргументами `arguments` и именем файла `path` в каталоге этого файла,
/// со сроком `limit`.
fn about(path: &Path, arguments: &[&str], limit: Duration) -> Option<String> {
    let (directory, name) = (path.parent()?, path.file_name()?.to_str()?);
    let arguments: Vec<&str> = arguments.iter().copied().chain([name]).collect();

    git(directory, &arguments, limit).ok()
}

/// Просмотр ветки и сведения git: ревизия сравнения, файлы просмотра, ветки, авторы строк.
#[derive(Default)]
pub(super) struct Vcs {
    /// Ревизия, от которой окно показывает изменения: просмотр ветки или запроса на слияние.
    pub(super) base: Option<String>,
    /// Подпись просматриваемой ветки или запроса на слияние.
    pub(super) label: Option<String>,
    /// Число файлов, изменённых в просмотре.
    pub(super) reviewed_files: usize,
    /// Шаг подготовки просмотра, пока она идёт.
    pub(super) viewing: Option<usize>,
    /// Файлы, изменённые от ревизии просмотра, и каталоги, в которых они лежат.
    pub(super) reviewed: HashSet<PathBuf>,
    /// Список изменённых файлов просили показать в панели.
    pub(super) listing_review: bool,
    /// Колонка авторов строк включена: Ctrl+Alt+A.
    pub(super) blaming: bool,
    /// Номер последнего вопроса git о строках файлов.
    pub(super) blames: u64,
    /// Ветки origin для строки выбора ветки.
    pub(super) branch_names: Vec<String>,
    /// Текущая ветка проекта (пустая - её нет) и его локальные ветки.
    pub(super) head: String,
    pub(super) local_names: Vec<String>,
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

    #[test]
    fn service_git_calls_skip_repository_hooks() {
        let root = std::env::temp_dir().join(format!("pepe-hooks-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let run = |arguments: &[&str]| git(&root, arguments, LOCAL).unwrap();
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
        fs::write(&hook, format!("#!/bin/sh\ntouch {}\n", marker.display())).unwrap();
        let mut permissions = fs::metadata(&hook).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
        fs::set_permissions(&hook, permissions).unwrap();
        run(&["checkout", "-q", "--detach", "HEAD"]);
        assert!(!marker.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn slug_is_a_single_name_and_differs_for_different_sources() {
        assert!(slug("/home/u/code/pepe").starts_with("home_u_code_pepe-"));
        assert!(slug("../../etc").starts_with("etc-") && !slug("../../etc").contains('/'));
        // Строки, дающие одно имя, различает хвост.
        assert_ne!(slug("feature/x"), slug("feature_x"));
        assert_eq!(slug("feature/x"), slug("feature/x"));
        assert!(!slug("ветка").contains('в'));
    }
}
