//! Git в окне редактора: чья строка под курсором, ветки и их переключение, окно просмотра
//! ветки и запроса на слияние с его изменёнными файлами и строками. Внешние программы
//! запускаются в фоновых потоках и не живут дольше отведённого срока.

pub(crate) mod branch_review;
pub(crate) mod connections;
pub(crate) mod git;

use crate::app::VcsEvent;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use pepe_core::{Command, Cursor};

use crate::text::{Phrase, Text, t};
use crate::{
    app::{App, Event},
    chrome::status::Work,
    editor::commands::Follow,
    lang::text_analysis::Known,
    search::prompt::{Ask, Hit},
};
use crate::{
    infra::process::{LOCAL, call},
    vcs::branch_review::{NETWORK, Target, prepare},
};

/// Сколько последних по коммиту локальных веток стоит в группе "Недавние".
const RECENT: usize = 3;

impl App {
    /// Спрашивает у git в фоновом потоке, кто менял строки файла вкладки `index`; ответ приходит
    /// событием `Blamed`. Подпись строки под курсором видна всегда, колонка авторов - когда
    /// включена. Файл вне репозитория остаётся без подписей. О тексте с несохранёнными правками
    /// git не спрашивают: он знает только записанный.
    pub(crate) fn blame(&mut self, index: usize) {
        let buffer = self.tabs[index].buffer();
        if !buffer.is_supported() || self.tabs[index].is_dirty() {
            return;
        }
        let path = buffer.path().to_owned();
        self.review.blame_question += 1;
        let (asked, proxy) = (self.review.blame_question, self.proxy.clone());
        let parsed = self.lang.known_entry(path.clone());
        (parsed.blame_asked, parsed.blame_text) = (asked, buffer.revision());
        // Скрытой вкладке авторы строк не нужны: их спросят, когда она покажется.
        if index != self.tabs.active() {
            parsed.blame = None;
            return;
        }
        proxy.spawn(move || {
            let blamed = about(&path, &["blame", "--porcelain", "--"], LOCAL).unwrap_or_default();
            Event::Vcs(VcsEvent::Blamed(path, asked, git::blame(&blamed)))
        });
    }

    /// Показанная вкладка, у которой нет авторов строк, спрашивает их.
    pub(crate) fn blame_shown(&mut self) {
        let shown = self
            .tabs
            .get(self.tabs.active())
            .map(|editor| editor.buffer().path());
        let known = shown
            .and_then(|path| self.lang.known(path))
            .is_some_and(|parsed| parsed.blame.is_some());
        if shown.is_some() && !known {
            self.blame(self.tabs.active());
        }
    }

    /// Ответ git о строках файла `path` на вопрос номер `asked`; ответ на прежний вопрос
    /// отбрасывается, ответ о тексте до правок сдвигается вслед за ними.
    pub(crate) fn blamed(&mut self, path: PathBuf, asked: u64, lines: git::Blames) {
        let Some(index) = self.tabs.index_of(&path) else {
            return;
        };
        let parsed = self.lang.known_entry(path);
        if parsed.blame_asked == asked {
            // Без записанных строк (файл вне репозитория) авторов нет: пустой список проверяется
            // в каждом кадре без прохода по строкам.
            let recorded = lines.iter().any(Option::is_some);
            let fresh = Known {
                blame: Some(Arc::new(if recorded { lines } else { Vec::new() })),
                ..Known::default()
            };
            parsed.blame = (fresh.caught_up(parsed.blame_text, self.tabs[index].buffer())).blame;
            self.redraw();
        }
    }

    /// Ctrl+Alt+A и строка меню: показывает или прячет колонку авторов строк.
    pub(crate) fn toggle_blame(&mut self) {
        self.review.blaming = !self.review.blaming;
        self.blame_shown();
        self.redraw();
    }

    /// Авторы строк показанного файла для колонки авторов: она включена и показан текст файла
    /// из репозитория. Строки, вставленные после записи, без автора.
    pub(crate) fn authors(&self) -> Option<Arc<git::Blames>> {
        if !self.review.blaming {
            return None;
        }
        let editor = self.tabs.shown()?;

        // У файла вне репозитория авторов нет: колонка для него не нужна.
        let blames = self.lang.known(editor.buffer().path())?.blame.as_ref()?;

        (!blames.is_empty()).then(|| blames.clone())
    }

    /// Подпись строки под курсором: кто и когда менял её последним.
    pub(crate) fn note(&self) -> Option<(usize, String)> {
        let editor = self.tabs.shown()?;
        let line = editor.cursor().line;
        let blames = self.lang.known(editor.buffer().path())?.blame.as_ref()?;
        let blame = blames.get(line)?.as_ref()?;
        let date = git::date(blame.time);

        Some((
            line,
            format!("{}, {date} · {}", blame.author, blame.summary),
        ))
    }

    /// Строки показанного файла, изменённые от ревизии просмотра.
    pub(crate) fn changed(&self) -> Arc<Vec<usize>> {
        let editor = self.tabs.shown();
        let parsed = editor.and_then(|editor| self.lang.known(editor.buffer().path()));

        parsed.map_or_else(Arc::default, |parsed| Arc::clone(&parsed.changes))
    }

    /// Пришли текущая ветка и локальные ветки; открытый выбор ветки показывает их.
    pub(crate) fn headed(&mut self, head: String, locals: Vec<String>) {
        (self.review.head, self.review.local_names) = (head, locals);
        let asking = self.find.asking(&[Ask::Checkout]);
        if asking {
            self.refresh();
        }
        self.redraw();
    }

    /// Ветка переключена или нет: файлы под вкладками и деревом сменились вместе с ней.
    pub(crate) fn switched(&mut self, switched: Result<String, String>) {
        self.sync();
        self.heads();
        match switched {
            Ok(name) => self.done(Phrase::BranchIs(&name).to_string()),
            Err(error) => self.fail(error),
        }
    }

    /// Читает в фоновом потоке текущую ветку проекта и его локальные ветки; они приходят
    /// событием `Heads`. У каталога без git ветки нет.
    pub(crate) fn heads(&self) {
        if !self.files.has_project() || self.review.base.is_some() {
            return;
        }
        let (root, proxy) = (self.files.tree().root().to_owned(), self.proxy.clone());
        proxy.spawn(move || {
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
            Event::Vcs(VcsEvent::Heads(head.trim().to_owned(), locals))
        });
    }

    /// Список окошка веток: недавние (последние по коммиту локальные), локальные по алфавиту,
    /// затем ветки origin, которых локально нет; набранный текст отбирает подходящие.
    /// Строка-заголовок группы веткой не является.
    pub(crate) fn offer_branches(&mut self) {
        let typed = self
            .find
            .prompt()
            .map(|prompt| prompt.field.text.clone())
            .unwrap_or_default();
        let fits = |name: &&String| crate::search::fuzzy::find(&typed, name).is_some();
        let recent: Vec<&String> = self
            .review
            .local_names
            .iter()
            .take(RECENT)
            .filter(fits)
            .collect();
        let mut locals: Vec<&String> = self.review.local_names.iter().filter(fits).collect();
        locals.sort();
        let remote = self
            .review
            .branch_names
            .iter()
            .filter(|name| !self.review.local_names.contains(name));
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
                aim: crate::search::prompt::Aim::Title,
                letters: Vec::new(),
            });
            hits.extend(names.into_iter().map(|name| Hit {
                label: name.clone(),
                aim: crate::search::prompt::Aim::Branch {
                    name: name.clone(),
                    remote: far,
                },
                letters: Vec::new(),
            }));
        }
        // Выбор встаёт на первую ветку, а не на заголовок группы.
        let first =
            (hits.iter()).position(|hit| !matches!(hit.aim, crate::search::prompt::Aim::Title));
        self.offer(hits);
        self.find.pick_hit(first.unwrap_or(0));
    }

    /// Переключает проект на ветку `name`; ветка из origin (`remote`) сначала забирается
    /// с сервера и заводится локально. Итог приходит событием `Switched`.
    pub(crate) fn checkout(&mut self, name: String, remote: bool) {
        if !git::is_branch(&name) {
            return self.say(Phrase::BadBranchName(&name).to_string());
        }
        if self.tabs.any_dirty() {
            return self.say(t(Text::SaveBeforeBranch).into());
        }
        let (root, proxy) = (self.files.tree().root().to_owned(), self.proxy.clone());
        self.begin(Work::Switching);
        proxy.spawn(move || {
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
    pub(crate) fn branches(&mut self) {
        if self.busy.has(Work::Branching) {
            return;
        }
        let (root, proxy) = (self.files.tree().root().to_owned(), self.proxy.clone());
        self.begin(Work::Branching);
        crate::infra::guard::spawn("ветки", move || {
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
            let served = git::run(&root, &["ls-remote", "--heads", "origin"], NETWORK).ok();
            let served = served.map(|served| {
                let names = served
                    .lines()
                    .filter_map(|line| line.split_once("\trefs/heads/"));

                names.map(|(_, name)| name.to_owned()).collect()
            });
            let _ = proxy.send_event(Event::Vcs(VcsEvent::Branches(served)));
            // Пустое событие закрывает работу: подпись в строке статуса гаснет.
            let _ = proxy.send_event(Event::Vcs(VcsEvent::Branches(None)));
        });
    }

    /// Список веток origin; `None` - чтение закончено. Выбор в показанном списке остаётся
    /// на той же ветке.
    pub(crate) fn branched(&mut self, names: Option<Vec<String>>) {
        let Some(names) = names else {
            self.busy.set(Work::Branching, false);
            return self.redraw();
        };
        let asking = self.find.asking(&[Ask::Branch, Ask::Checkout]);
        if std::mem::replace(&mut self.review.branch_names, names.clone()) != names && asking {
            let picked = self
                .find
                .hits()
                .get(self.find.hit())
                .map(|hit| hit.label.clone());
            self.refresh();
            let kept = picked
                .and_then(|picked| self.find.hits().iter().position(|hit| hit.label == picked));
            self.find.pick_hit(kept.unwrap_or(0));
            self.settle_hit();
        }
        self.redraw();
    }

    /// Готовит в фоновом потоке отдельный рабочий каталог с веткой или запросом на слияние
    /// и открывает его в новом окне; итог приходит событием `Viewed`.
    pub(crate) fn view(&mut self, target: Target) {
        if let Target::Branch(name) = &target
            && !git::is_branch(name)
        {
            return self.say(Phrase::BadBranchName(&name).to_string());
        }
        let root = self
            .files
            .has_project()
            .then(|| self.files.tree().root().to_owned());
        let proxy = self.proxy.clone();
        self.begin(Work::Viewing);
        self.review.viewing = Some(0);
        crate::infra::guard::spawn("просмотр ветки", move || {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let step = |step| drop(proxy.send_event(Event::Vcs(VcsEvent::Step(step))));
            let prepared = prepare(root.as_deref(), &target, &step);
            let _ = proxy.send_event(Event::Vcs(VcsEvent::Viewed(prepared)));
        });
    }

    /// Окно показывает изменения от ревизии `base`: список изменённых файлов встаёт в панель.
    pub(crate) fn review(&mut self, list: bool) {
        let Some(base) = self.review.base.clone() else {
            return;
        };
        self.review.listing_review = list;
        let (root, proxy) = (self.files.tree().root().to_owned(), self.proxy.clone());
        proxy.spawn(move || {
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
            let hits = git::statuses(&listed).into_iter().map(|(status, file)| {
                Hit::file(format!("{status}  {file}"), root.join(file), None)
            });
            Event::Vcs(VcsEvent::Reviewed(hits.collect()))
        });
    }

    /// Файлы, изменённые от ревизии просмотра: в дереве они и их каталоги помечаются цветом,
    /// а список встаёт в панель, если его просили.
    pub(crate) fn reviewed(&mut self, hits: Vec<Hit>) {
        let root = self.files.tree().root();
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
            (true, true) => self.say(t(Text::NoChangesFromBase).into()),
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
    pub(crate) fn marked(&mut self, path: PathBuf, lines: Vec<usize>) {
        if self.tabs.index_of(&path).is_none() {
            return;
        }
        let first = lines.first().copied();
        let fresh = self.tabs.shown().is_some_and(|editor| {
            editor.buffer().path() == path && editor.cursor() == Cursor { line: 0, column: 0 }
        });
        self.lang.known_entry(path.clone()).changes = Arc::new(lines);
        match first.filter(|_| fresh && self.review.base.is_some()) {
            Some(line) => self.apply_silently(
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
    pub(crate) fn hop(&mut self, step: isize) {
        let (Some(editor), changed) = (self.tabs.shown(), self.changed()) else {
            return;
        };
        let next = next_change(&changed, editor.cursor().line, step);
        match next {
            Some(line) => self.reach(Cursor { line, column: 0 }, None),
            None => self.say(t(Text::NoChangedLines).into()),
        }
    }

    /// Спрашивает у git строки файла вкладки `index`, изменённые от ревизии просмотра; ответ
    /// приходит событием `Changed`.
    pub(crate) fn diff(&self, index: usize) {
        let Some(base) = self.review.base.clone() else {
            return;
        };
        let (path, proxy) = (
            self.tabs[index].buffer().path().to_owned(),
            self.proxy.clone(),
        );
        proxy.spawn(move || {
            // Рабочий каталог просмотра - частичный клон: содержимое файлов git дочитывает с
            // сервера.
            let diff = about(&path, &["diff", "-U0", &base, "HEAD", "--"], NETWORK);
            let diff = diff.unwrap_or_default();
            Event::Vcs(VcsEvent::Changed(path, git::changed(&diff)))
        });
    }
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

/// Запускает `git` с аргументами `arguments` и именем файла `path` в каталоге этого файла,
/// со сроком `limit`.
fn about(path: &Path, arguments: &[&str], limit: Duration) -> Option<String> {
    let (directory, name) = (path.parent()?, path.file_name()?.to_str()?);
    let arguments: Vec<&str> = arguments.iter().copied().chain([name]).collect();

    git::run(directory, &arguments, limit).ok()
}

/// Просмотр ветки и сведения git: ревизия сравнения, файлы просмотра, ветки, авторы строк.
#[derive(Default)]
pub(crate) struct Vcs {
    /// Ревизия, от которой окно показывает изменения: просмотр ветки или запроса на слияние.
    base: Option<String>,
    /// Подпись просматриваемой ветки или запроса на слияние.
    label: Option<String>,
    /// Число файлов, изменённых в просмотре.
    reviewed_files: usize,
    /// Шаг подготовки просмотра, пока она идёт.
    viewing: Option<usize>,
    /// Файлы, изменённые от ревизии просмотра, и каталоги, в которых они лежат.
    reviewed: HashSet<PathBuf>,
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

    /// Файлы, изменённые в просматриваемой ветке.
    pub(crate) fn reviewed(&self) -> &HashSet<PathBuf> {
        &self.reviewed
    }

    /// Шаг подготовки просмотра; `None` - она не идёт.
    pub(crate) fn viewing(&self) -> Option<usize> {
        self.viewing
    }

    /// Подготовка просмотра дошла до шага `step`.
    pub(crate) fn step(&mut self, step: usize) {
        self.viewing = self.viewing.map(|_| step);
    }

    /// Подготовка просмотра кончилась.
    pub(crate) fn viewed(&mut self) {
        self.viewing = None;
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

    #[test]
    fn branches_arriving_later_select_the_first_branch_not_the_title() {
        let (mut app, _events) = crate::app::tests::headless();
        app.open_prompt(crate::search::prompt::Prompt::new(
            Ask::Checkout,
            String::new(),
        ));
        app.refresh();
        assert!(app.find.hits().is_empty());
        app.branched(Some(vec!["main".into(), "dev".into()]));
        assert!(matches!(
            app.find.hits()[0].aim,
            crate::search::prompt::Aim::Title
        ));
        assert_eq!(app.find.hit(), 1);
    }

    #[test]
    fn typed_letters_are_marked_in_branch_names() {
        let (mut app, _events) = crate::app::tests::headless();
        app.open_prompt(crate::search::prompt::Prompt::new(
            Ask::Checkout,
            "8".into(),
        ));
        app.branched(Some(vec!["feature/DP-5820".into(), "main".into()]));
        let names: Vec<_> = (app.find.hits().iter())
            .filter(|hit| !matches!(hit.aim, crate::search::prompt::Aim::Title))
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
