//! Git в окне редактора: чья строка под курсором, ветки и их переключение, окно просмотра
//! ветки и запроса на слияние с его изменёнными файлами и строками. Внешние программы
//! запускаются в фоновых потоках и не живут дольше отведённого срока.

pub(crate) mod branch_review;
pub(crate) mod connections;
pub(crate) mod git;
pub(crate) mod lines;
mod status;

use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Instant};

use pepe_ui::git_status::GitStatuses;

use crate::text::{Phrase, Text, t};
use crate::{
    app::{Effect, Event, Fx, VcsEvent, WindowOp},
    chrome::{
        busy::msg::BusyMsg,
        need::{
            Need,
            msg::{NeedAnswer, NeedMsg, Purpose},
        },
        status::BackgroundWork,
    },
    editor::texts::msg::Held,
    search::prompt::msg::{Hit, PromptKind},
};
use crate::{
    infra::answers::{Key, Shared},
    infra::process::{LOCAL, call},
    vcs::branch_review::{NETWORK, Target, prepare},
    vcs::git::about,
};

/// Сколько последних по коммиту локальных веток стоит в группе "Недавние".
const RECENT: usize = 3;

/// Сообщение компоненту git.
#[derive(Debug)]
pub(crate) enum Git {
    /// Открыт проект с этим корнем (пустой - проекта нет): спрашиваются ветки и состояния.
    Project(PathBuf),
    /// Состояния файлов могли смениться: git спросят через задержку.
    StatusSoon,
    /// Перечитать текущую ветку и локальные ветки.
    Heads,
    /// Перечитать ветки origin для строки выбора ветки.
    Branches,
    /// Переключить проект на ветку; `dirty` - в редакторе есть несохранённые правки.
    Checkout {
        name: String,
        remote: bool,
        dirty: bool,
    },
    /// Открыть ветку или запрос на слияние в окне просмотра.
    View(Target),
    /// Перечитать изменённые от ревизии просмотра файлы; `list` - показать их списком.
    Review { list: bool },
    /// Спросить строки файла, изменённые от ревизии просмотра.
    Diff(PathBuf),
    /// Спросить авторов строк файла с текстом номер `revision`; `shown` - вкладка показана.
    Blame {
        path: PathBuf,
        revision: u64,
        shown: bool,
    },
    /// Ctrl+Alt+A: колонка авторов строк.
    ToggleBlame,
    /// Итог фонового вопроса git.
    Done(VcsEvent),
    /// Ответ `Need` о программе git.
    Answered(crate::app::ask::Ticket, crate::app::Answer),
}

impl crate::app::ask::Message for Git {
    fn answered(ticket: crate::app::ask::Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(Git::Answered(ticket, answer))
    }
}

impl Vcs {
    fn receive(&mut self, message: Git, fx: &mut Fx<Vcs>) {
        match message {
            Git::Project(root) => {
                self.root = root;
                self.heads(fx);
                self.git_status(fx);
            }
            Git::StatusSoon => self.status_soon(),
            Git::Heads => self.heads(fx),
            Git::Branches => self.branches(fx),
            Git::Checkout {
                name,
                remote,
                dirty,
            } => self.checkout(name, remote, dirty, fx),
            Git::View(target) => self.view(target, fx),
            Git::Review { list } => self.review(list, fx),
            Git::Diff(path) => self.diff(path, fx),
            Git::Blame {
                path,
                revision,
                shown,
            } => self.blame(path, revision, shown, fx),
            Git::ToggleBlame => {
                self.blaming = !self.blaming;
                fx.push(Effect::BlameShown);
                fx.redraw();
            }
            Git::Done(event) => self.done(event, fx),
            Git::Answered(ticket, answer) => self.need_answered(ticket, answer, fx),
        }
    }

    /// У проекта есть git: есть ли программа - вопрос `Need`; уже спрошено - ничего.
    fn need_git(&mut self, fx: &mut Fx<Vcs>) {
        if self.needing.asks().next().is_some() {
            return;
        }
        let (ticket, asker) = fx.ask::<Need>();
        self.needing.wait(ticket, ());
        fx.to(NeedMsg::Lacking {
            programs: vec!["git"],
            purpose: Purpose::Git,
            asker,
        });
    }

    /// Ответ `Need` о git: поставлен - ветки перечитываются, всё на диске сверяется заново.
    fn need_answered(
        &mut self,
        ticket: crate::app::ask::Ticket,
        answer: crate::app::Answer,
        fx: &mut Fx<Vcs>,
    ) {
        let installed = matches!(answer, crate::app::Answer::Need(need) if matches!(*need, NeedAnswer::Installed));
        if self.needing.take(ticket).is_some() && installed {
            self.heads(fx);
            fx.push(Effect::Resync);
        }
    }
}

impl Vcs {
    /// Есть открытый проект.
    fn has_project(&self) -> bool {
        !self.root.as_os_str().is_empty()
    }

    /// Итог фонового вопроса git.
    fn done(&mut self, event: VcsEvent, fx: &mut Fx<Vcs>) {
        match event {
            VcsEvent::Branches(names) => self.branched(names, fx),
            VcsEvent::Heads(head, locals, repo) => {
                (self.head, self.local_names, self.repo) = (head, locals, repo);
                if self.repo {
                    self.need_git(fx);
                }
                fx.push(Effect::RefreshPrompt(&[PromptKind::Checkout]));
                fx.redraw();
            }
            VcsEvent::Switched(switched) => {
                // Файлы под вкладками и деревом сменились вместе с веткой.
                fx.push(Effect::Resync);
                match switched {
                    Ok(name) => fx.push(Effect::Done(Phrase::BranchIs(&name).to_string())),
                    Err(error) => fx.push(Effect::Fail(error)),
                }
            }
            VcsEvent::ReviewReady(viewed) => {
                self.viewing = None;
                match viewed {
                    Ok((root, base, label)) => {
                        fx.redraw();
                        fx.window(WindowOp::Launch {
                            root,
                            base,
                            label: Some(label),
                        });
                    }
                    Err(error) => fx.push(Effect::Fail(error)),
                }
            }
            VcsEvent::ReviewStep(step) => {
                self.viewing = self.viewing.map(|_| step);
                fx.redraw();
            }
            VcsEvent::BlameReady(path, asked, lines) => {
                fx.push(Effect::Blamed(path, asked, lines));
            }
            VcsEvent::ReviewChangedLines(path, lines) => {
                let first = self.base.is_some();
                fx.push(Effect::ChangedLines(path, lines, first));
            }
            VcsEvent::ReviewFiles(hits, statuses) => self.reviewed(hits, statuses, fx),
            VcsEvent::Statuses(asked, statuses) => {
                if asked == self.status_question && self.statuses != statuses {
                    self.statuses = statuses;
                    fx.redraw();
                }
            }
        }
    }

    /// Спрашивает у git в фоновом потоке, кто менял строки файла `path`; ответ приходит
    /// событием `BlameReady`. Скрытой вкладке авторы не нужны: их спросят, когда она покажется.
    fn blame(&mut self, path: PathBuf, revision: u64, shown: bool, fx: &mut Fx<Vcs>) {
        self.blame_question += 1;
        let asked = self.blame_question;
        fx.push(Effect::BlameAsked(path.clone(), asked, revision, shown));
        if !shown {
            return;
        }
        let key = Key::file(path.clone(), "blame".into());
        let answers = self.answers.clone();
        fx.spawn("авторы строк", move |proxy| {
            // Файл вне репозитория - пустой ответ: авторов у его строк нет.
            let fetch = || about(&path, &["blame", "--porcelain", "--"], LOCAL);
            answers.answer(
                key,
                || Some(fetch().unwrap_or_default()),
                |blamed| {
                    let blamed = VcsEvent::BlameReady(path.clone(), asked, git::blame(&blamed));
                    // Ошибка отправки означает, что цикл событий уже завершён.
                    let _ = proxy.send_event(Event::Vcs(blamed));
                },
            );
        });
    }

    /// Колонка авторов строк включена.
    pub(crate) fn blaming(&self) -> bool {
        self.blaming
    }

    /// Читает в фоновом потоке текущую ветку проекта и его локальные ветки; они приходят
    /// событием `Heads`. У каталога без git ветки нет.
    fn heads(&self, fx: &mut Fx<Vcs>) {
        if !self.has_project() || self.base.is_some() {
            return;
        }
        let root = self.root.clone();
        fx.legacy_background(move || {
            let head = git::run(&root, &["symbolic-ref", "--short", "-q", "HEAD"], LOCAL)
                .unwrap_or_default();
            let locals = git::run(
                &root,
                &[
                    "for-each-ref",
                    "--sort=-committerdate",
                    "--format=%(refname:short)",
                    "refs/heads",
                ],
                LOCAL,
            );
            let locals = locals
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect();
            let repo = root.join(".git").exists();
            Event::Vcs(VcsEvent::Heads(head.trim().to_owned(), locals, repo))
        });
    }

    /// Список окошка веток для набранного `typed`: недавние (последние по коммиту локальные),
    /// локальные по алфавиту, затем ветки origin, которых локально нет; строка-заголовок
    /// группы веткой не является. Второе - строка, на которую встаёт выбор: первая ветка.
    pub(crate) fn branch_list(&self, typed: &str) -> (Vec<Hit>, usize) {
        let fits = |name: &&String| crate::search::fuzzy::find(typed, name).is_some();
        let recent: Vec<&String> = (self.local_names.iter())
            .take(RECENT)
            .filter(fits)
            .collect();
        let mut locals: Vec<&String> = self.local_names.iter().filter(fits).collect();
        locals.sort();
        let remote = (self.branch_names.iter()).filter(|name| !self.local_names.contains(name));
        let remote: Vec<&String> = remote.filter(fits).collect();
        let mut hits: Vec<Hit> = Vec::new();
        let counts = (locals.len(), remote.len());
        for (title, names, far) in [
            (t(Text::Recent).to_owned(), recent, false),
            (Phrase::Locals(counts.0).to_string(), locals, false),
            (format!("origin · {}", counts.1), remote, true),
        ] {
            if names.is_empty() {
                continue;
            }
            hits.push(Hit {
                label: title,
                aim: crate::search::prompt::msg::RowTarget::Title,
                letters: Vec::new(),
            });
            hits.extend(names.into_iter().map(|name| Hit {
                label: name.clone(),
                aim: crate::search::prompt::msg::RowTarget::Branch {
                    name: name.clone(),
                    remote: far,
                },
                letters: Vec::new(),
            }));
        }
        let first = (hits.iter())
            .position(|hit| !matches!(hit.aim, crate::search::prompt::msg::RowTarget::Title));

        (hits, first.unwrap_or(0))
    }

    /// Переключает проект на ветку `name`; ветка из origin (`remote`) сначала забирается
    /// с сервера и заводится локально. Итог приходит событием `Switched`.
    fn checkout(&mut self, name: String, remote: bool, dirty: bool, fx: &mut Fx<Vcs>) {
        if !git::is_branch(&name) {
            return fx.push(Effect::Notice(Phrase::BadBranchName(&name).to_string()));
        }
        if dirty {
            return fx.push(Effect::Notice(t(Text::SaveBeforeBranch).into()));
        }
        let root = self.root.clone();
        fx.push(Effect::Busy(BusyMsg::Start(BackgroundWork::Switching)));
        fx.legacy_background(move || {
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
                .map_err(|error| Phrase::NotSwitched(&error).to_string());
            Event::Vcs(VcsEvent::Switched(switched))
        });
    }

    /// Читает ветки origin в фоновом потоке: сначала известные локально, затем список с сервера.
    /// Сервер только читается: в репозитории проекта ничего не меняется. Списки приходят
    /// событием `Branches`. Пока идёт прежнее чтение, новое не начинается: строка выбора
    /// показывает уже известные ветки, а список с сервера придёт от прежнего.
    fn branches(&mut self, fx: &mut Fx<Vcs>) {
        if self.branching {
            return;
        }
        self.branching = true;
        let root = self.root.clone();
        // Ветки сервера - о каталоге проекта: правки файлов их не трогают.
        let key = Key::file(root.clone(), "ls-remote".into());
        let answers = self.answers.clone();
        fx.push(Effect::Busy(BusyMsg::Start(BackgroundWork::Branching)));
        fx.spawn("ветки", move |proxy| {
            let known = [
                "for-each-ref",
                "--format=%(refname:short)",
                "refs/remotes/origin",
            ];
            let known = git::run(&root, &known, LOCAL).unwrap_or_default();
            let known = known
                .lines()
                .filter_map(|name| name.strip_prefix("origin/"));
            let known = known
                .filter(|name| *name != "HEAD")
                .map(str::to_owned)
                .collect();
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Vcs(VcsEvent::Branches(Some(known))));
            // Сервер может быть недоступен: тогда остаётся список, известный локально.
            let served = || git::run(&root, &["ls-remote", "--heads", "origin"], NETWORK).ok();
            answers.answer(key, served, |served| {
                let names = served
                    .lines()
                    .filter_map(|line| line.split_once("\trefs/heads/"));
                let names = names.map(|(_, name)| name.to_owned()).collect();
                let _ = proxy.send_event(Event::Vcs(VcsEvent::Branches(Some(names))));
            });
            // Пустое событие закрывает работу: подпись в строке статуса гаснет.
            let _ = proxy.send_event(Event::Vcs(VcsEvent::Branches(None)));
        });
    }

    /// Список веток origin; `None` - чтение закончено. Показанный список веток обновляется.
    fn branched(&mut self, names: Option<Vec<String>>, fx: &mut Fx<Vcs>) {
        let Some(names) = names else {
            self.branching = false;
            fx.push(Effect::Busy(BusyMsg::Set(BackgroundWork::Branching, false)));
            return;
        };
        if std::mem::replace(&mut self.branch_names, names.clone()) != names {
            fx.push(Effect::BranchesChanged);
        }
        fx.redraw();
    }

    /// Готовит в фоновом потоке отдельный рабочий каталог с веткой или запросом на слияние
    /// и открывает его в новом окне; итог приходит событием `ReviewReady`.
    fn view(&mut self, target: Target, fx: &mut Fx<Vcs>) {
        if let Target::Branch(name) = &target
            && !git::is_branch(name)
        {
            return fx.push(Effect::Notice(Phrase::BadBranchName(&name).to_string()));
        }
        let root = self.has_project().then(|| self.root.clone());
        fx.push(Effect::Busy(BusyMsg::Start(BackgroundWork::Viewing)));
        self.viewing = Some(0);
        fx.spawn("просмотр ветки", move |proxy| {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let step = |step| drop(proxy.send_event(Event::Vcs(VcsEvent::ReviewStep(step))));
            let prepared = prepare(root.as_deref(), &target, &step);
            let _ = proxy.send_event(Event::Vcs(VcsEvent::ReviewReady(prepared)));
        });
    }

    /// Окно показывает изменения от ревизии `base`: список изменённых файлов встаёт в панель.
    fn review(&mut self, list: bool, fx: &mut Fx<Vcs>) {
        let Some(base) = self.base.clone() else {
            return;
        };
        self.listing_review = list;
        let root = self.root.clone();
        fx.legacy_background(move || {
            let range = [
                "diff",
                "--relative",
                "--name-status",
                "--no-renames",
                "-z",
                &base,
                "HEAD",
            ];
            let listed = git::run(&root, &range, LOCAL).unwrap_or_default();
            let listed = git::statuses(&listed);
            let hits = (listed.iter()).map(|(status, file)| {
                Hit::file(format!("{status}  {file}"), root.join(file), None)
            });
            let statuses =
                (listed.iter()).map(|(status, file)| (root.join(file), status::of_letter(status)));
            let statuses = GitStatuses::new(&root, statuses);
            Event::Vcs(VcsEvent::ReviewFiles(hits.collect(), Arc::new(statuses)))
        });
    }

    /// Файлы, изменённые от ревизии просмотра, и их состояния: имена окрашиваются по ним, а
    /// список встаёт в панель, если его просили.
    fn reviewed(&mut self, hits: Vec<Hit>, statuses: Arc<GitStatuses>, fx: &mut Fx<Vcs>) {
        self.statuses = statuses;
        self.reviewed_files = hits.len();
        match (std::mem::take(&mut self.listing_review), hits.is_empty()) {
            (true, true) => fx.push(Effect::Notice(t(Text::NoChangesFromBase).into())),
            (true, false) => fx.push(Effect::Listed(hits)),
            (false, _) => fx.redraw(),
        }
    }

    /// Спрашивает у git строки файла `path`, изменённые от ревизии просмотра; ответ
    /// приходит событием `ReviewChangedLines`.
    fn diff(&self, path: PathBuf, fx: &mut Fx<Vcs>) {
        let Some(base) = self.base.clone() else {
            return;
        };
        let key = Key::file(path.clone(), format!("diff {base}"));
        let answers = self.answers.clone();
        fx.spawn("изменённые строки", move |proxy| {
            // Рабочий каталог просмотра - частичный клон: содержимое файлов git дочитывает с
            // сервера.
            let fetch = || about(&path, &["diff", "-U0", &base, "HEAD", "--"], NETWORK);
            answers.answer(
                key,
                || Some(fetch().unwrap_or_default()),
                |diff| {
                    let changed = VcsEvent::ReviewChangedLines(path.clone(), git::changed(&diff));
                    let _ = proxy.send_event(Event::Vcs(changed));
                },
            );
        });
    }
}

/// Просмотр ветки и сведения git: ревизия сравнения, файлы просмотра, ветки, авторы строк.
#[derive(Debug, Default)]
pub(crate) struct Vcs {
    /// Ревизия, от которой окно показывает изменения: просмотр ветки или запроса на слияние.
    base: Option<String>,
    /// Подпись просматриваемой ветки или запроса на слияние.
    label: Option<String>,
    /// Число файлов, изменённых в просмотре.
    reviewed_files: usize,
    /// Шаг подготовки просмотра, пока она идёт.
    viewing: Option<usize>,
    /// Состояния файлов в git: в окне проекта - рабочего каталога, в окне просмотра - от
    /// ревизии просмотра.
    statuses: Arc<GitStatuses>,
    /// Когда спросить состояния файлов у git: изменения подряд сливаются в один вопрос.
    status_due: Option<Instant>,
    /// Номер последнего вопроса о состояниях файлов.
    status_question: u64,
    /// Список изменённых файлов просили показать в панели.
    listing_review: bool,
    /// Колонка авторов строк включена: Ctrl+Alt+A.
    blaming: bool,
    /// Номер последнего вопроса git о строках файлов.
    blame_question: u64,
    /// Ветки origin для строки выбора ветки.
    branch_names: Vec<String>,
    /// Текущая ветка проекта (пустая - её нет) и его локальные ветки.
    head: String,
    local_names: Vec<String>,
    /// Ответы git на долгие вопросы: авторы строк, ветки сервера, изменённые строки, состояния
    /// файлов.
    answers: Shared<String>,
    /// У проекта есть каталог `.git`.
    repo: bool,
    /// Корень открытого проекта; пустой - проекта нет.
    root: PathBuf,
    /// Идёт чтение веток origin.
    branching: bool,
    /// Копии открытых текстов (`Opened`, `Edited`, `Resynced`).
    docs: HashMap<PathBuf, Held>,
    /// Авторы строк и изменённые строки открытых текстов.
    lines: HashMap<PathBuf, lines::Lines>,
    /// Вопрос `Need` о программе git.
    needing: crate::app::ask::Pending<()>,
}

impl Vcs {
    /// Ревизия сравнения окна просмотра ветки; `None` - окно проекта.
    pub(crate) fn base(&self) -> Option<&str> {
        self.base.as_deref()
    }

    /// Что просматривается: ветка или запрос на слияние.
    pub(crate) fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// Окно открыто просмотром `base` с подписью `label`.
    pub(crate) fn start(&mut self, base: Option<String>, label: Option<String>) {
        (self.base, self.label) = (base, label);
    }

    pub(crate) fn reviewed_files(&self) -> usize {
        self.reviewed_files
    }

    /// Состояния файлов в git для цвета имён.
    pub(crate) fn statuses(&self) -> Arc<GitStatuses> {
        Arc::clone(&self.statuses)
    }

    /// Шаг подготовки просмотра; `None` - она не идёт.
    pub(crate) fn viewing(&self) -> Option<usize> {
        self.viewing
    }

    /// Ветки origin для строки выбора ветки.
    pub(crate) fn branch_names(&self) -> &[String] {
        &self.branch_names
    }

    /// Текущая ветка проекта; пустая - её нет.
    pub(crate) fn head(&self) -> &str {
        &self.head
    }

    #[cfg(test)]
    pub(crate) fn set_blaming(&mut self, blaming: bool) {
        self.blaming = blaming;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcs::git::next_change;

    #[test]
    fn branches_arriving_later_select_the_first_branch_not_the_title() {
        let (mut app, _events) = crate::app::tests::headless();
        app.open_prompt(crate::search::prompt::Line::new(
            PromptKind::Checkout,
            String::new(),
        ));
        app.refresh();
        assert!(app.parts.prompt.hits().is_empty());
        app.git(Git::Done(VcsEvent::Branches(Some(vec![
            "main".into(),
            "dev".into(),
        ]))));
        assert!(matches!(
            app.parts.prompt.hits()[0].aim,
            crate::search::prompt::msg::RowTarget::Title
        ));
        assert_eq!(app.parts.prompt.hit(), 1);
    }

    #[test]
    fn typed_letters_are_marked_in_branch_names() {
        let (mut app, _events) = crate::app::tests::headless();
        app.open_prompt(crate::search::prompt::Line::new(
            PromptKind::Checkout,
            "8".into(),
        ));
        app.git(Git::Done(VcsEvent::Branches(Some(vec![
            "feature/DP-5820".into(),
            "main".into(),
        ]))));
        let names: Vec<_> = (app.parts.prompt.hits().iter())
            .filter(|hit| !matches!(hit.aim, crate::search::prompt::msg::RowTarget::Title))
            .map(|hit| (hit.label.as_str(), hit.letters.clone()))
            .collect();
        assert_eq!(names, [("feature/DP-5820", vec![12])]);
    }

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
}
