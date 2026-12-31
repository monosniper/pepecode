//! Сценарии Git: ветка в заголовке, цвета имён по состоянию файлов, авторы строк, окно просмотра
//! ветки, вопрос о программе git.

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};

use std::ffi::OsStr;

use pepe_core::visible_path;

use crate::system::ObjectRef;

use pepe_lib::{
    infra::failure::Failure,
    vcs::{
        args::GitArgs,
        merge_requests::RequestInfo,
        objects::Objects,
        output::GitOutput,
        user_command::{execute_for_user, run_for_user},
    },
};
use pepe_ui::{
    draw::{DEFAULT_STYLE, Item, parts::Tone},
    text::{Phrase, UiText, t},
};

use super::{
    harness::{HEIGHT, Harness, WIDTH, in_both_orders},
    probes::ObserverProbeMsg,
    resets::open_and_hold,
};
use crate::{
    exec::{
        ComponentId,
        input::{Button, CursorIcon, HitSpot},
        place_of,
        view::{AreaId, AreaKey, Point, PointerTarget},
    },
    files::view::{PANEL, TREE, panel_list_area},
    layout::view::WINDOW_BACKGROUND,
    system::{
        InfoRefusal, MergeRequest, Object, Observer, PreparedRequest, RequestHead, ReviewCopy,
        UserResult,
    },
    texts::{
        msg::{OpenParams, TextsMsg},
        view::{Caret, Decorations},
    },
    vcs::view::{AUTHORS_MIN, AUTHORS_WIDTH, DIVIDER_GRAB_WIDTH, STATUS_DELAY},
};

/// Срок команд git в сценариях.
const GIT_LIMIT: Duration = Duration::from_secs(20);

/// Git поддельной системы. Команды исполняет настоящая программа в каталоге сценария, а просмотр
/// веток и запуск окон только записываются.
pub struct Git {
    /// Исполненные команды по порядку.
    pub calls: Vec<String>,
    /// Слово команды git, которая отказывает, как при вышедшем сроке.
    pub failing: Option<&'static str>,
    pub prepared: Option<Result<PreparedRequest, Failure>>,
    /// Каталог копии просмотра или отказ разложить в ней запрос.
    pub review: Result<PathBuf, Failure>,
    /// Ответ GitLab о запросе; `Ok(None)` - токена нет.
    pub info: Result<Option<RequestInfo>, InfoRefusal>,
    pub dependencies: Dependencies,
    /// Репозиторий, для которого запрос в последний раз обновляли.
    pub refreshed_in: Option<PathBuf>,
    /// Запрос на сервере закрыт или слит.
    pub is_request_closed: bool,
    /// Проекты запущенных окон.
    pub launches: Vec<PathBuf>,
    /// Почему с установленным git редактор не работает.
    pub refusal: Option<Failure>,
    pub lfs: Lfs,
    objects: Objects,
}

/// Поддельная программа `git lfs`: `fetch` сообщает ход или отказывает, `checkout` меняет файл.
#[derive(Default)]
pub struct Lfs {
    /// Что она запишет на место указателя; `None` - ничего.
    pub content: Option<Vec<u8>>,
    /// Отказ сервера; пустой - его нет.
    pub refusal: &'static str,
    /// Ход, о котором она сообщит, в процентах.
    pub percents: Vec<usize>,
}

/// Отказ git, который сказал `message`.
pub(super) fn git_failure(message: &str) -> Failure {
    Failure::new(Phrase::ProgramFailed("git".into()), message)
}

impl Lfs {
    fn fetch(&self, observer: &Observer) -> UserResult {
        for &percent in &self.percents {
            (observer.on_percent)(percent);
        }
        let (output, log) = (String::new(), self.refusal.to_owned());
        if !(observer.is_needed)() {
            return UserResult::Stopped;
        }
        if !self.refusal.is_empty() {
            return UserResult::refused(output, log);
        }

        UserResult::Done { output, log }
    }

    fn checkout(&self, dir: &Path, path: &Path) -> UserResult {
        if let Some(content) = &self.content {
            std::fs::write(dir.join(path), content).unwrap();
        }

        UserResult::Done {
            output: String::new(),
            log: String::new(),
        }
    }
}

impl Git {
    fn is_failing(&self, arguments: &[&str]) -> bool {
        self.failing.is_some_and(|word| arguments.contains(&word))
    }

    pub fn run(
        &mut self,
        is_missing: bool,
        dir: &Path,
        arguments: &[&str],
        limit: Duration,
    ) -> Result<String, Failure> {
        self.calls.push(arguments.join(" "));
        if is_missing {
            return Err(git_failure("git: нет такой программы"));
        }
        if let Some(refusal) = &self.refusal {
            return Err(refusal.clone());
        }
        if self.is_failing(arguments) {
            return Err(git_failure("нет ответа"));
        }

        pepe_lib::vcs::git::run(dir, arguments, limit)
    }

    pub fn ask(
        &mut self,
        is_missing: bool,
        dir: &Path,
        args: &GitArgs,
        limit: Duration,
    ) -> Result<GitOutput, Failure> {
        self.note(args);
        if is_missing {
            return Err(git_failure("git: нет такой программы"));
        }
        if let Some(refusal) = &self.refusal {
            return Err(refusal.clone());
        }
        if self.is_failing_at(args) {
            return Err(git_failure("нет ответа"));
        }

        pepe_lib::vcs::git::ask(dir, args, limit)
    }

    /// Записывает команду словами через пробел; пути - так, как их показывают.
    fn note(&mut self, args: &GitArgs) {
        let words = args.arguments().map(|word| visible_path(word).into_text());

        self.calls.push(words.collect::<Vec<_>>().join(" "));
    }

    fn is_failing_at(&self, args: &GitArgs) -> bool {
        let is_failing = |word: &str| args.arguments().any(|argument| argument == word);

        self.failing.is_some_and(is_failing)
    }

    /// То же, что `run_for_user`, для собранной команды.
    pub fn execute_for_user(
        &mut self,
        dir: &Path,
        args: &GitArgs,
        observer: &Observer,
    ) -> Result<UserResult, Failure> {
        self.note(args);
        if self.is_failing_at(args) {
            return Err(git_failure("нет ответа"));
        }
        let words: Vec<&OsStr> = args
            .own_arguments()
            .iter()
            .map(|it| it.as_os_str())
            .collect();
        match (args.subcommand(), &words[..]) {
            ("lfs" | "chosen-lfs", [command, _]) if *command == "fetch" => {
                return Ok(self.lfs.fetch(observer));
            }
            ("lfs" | "chosen-lfs", [.., path]) => {
                return Ok(self.lfs.checkout(dir, Path::new(path)));
            }
            _ => {}
        }
        let author = ["user.name=Мария Котова", "user.email=m@k"];

        execute_for_user(
            dir,
            &args.clone().with_settings(&author),
            GIT_LIMIT,
            observer,
        )
    }

    pub fn object_ref(&self, dir: &Path, object: &ObjectRef) -> Result<Object, Failure> {
        if self.is_failing(&["cat-file"]) {
            return Err(git_failure("git не ответил"));
        }

        self.objects.read_object(dir, object, GIT_LIMIT)
    }

    /// Команда пользователя: настоящая, с автором сценария вместо настроек машины.
    pub fn run_for_user(
        &mut self,
        dir: &Path,
        arguments: &[&str],
        input: Option<&str>,
        observer: &Observer,
    ) -> Result<UserResult, Failure> {
        self.calls.push(arguments.join(" "));
        if self.is_failing(arguments) {
            return Err(git_failure("нет ответа"));
        }
        let author = ["-c", "user.name=Мария Котова", "-c", "user.email=m@k"];
        let arguments = [&author[..], arguments].concat();

        run_for_user(dir, &arguments, input, GIT_LIMIT, observer)
    }

    pub fn object(&self, dir: &Path, name: &str) -> Result<Object, Failure> {
        if self.is_failing(&["cat-file"]) {
            return Err(git_failure("git не ответил"));
        }

        self.objects.read(dir, name, GIT_LIMIT)
    }

    pub fn checkout(
        &mut self,
        root: &Path,
        name: &str,
        remote: Option<&str>,
    ) -> Result<(), Failure> {
        let from = remote.map_or(String::new(), |remote| format!(" from {remote}"));
        self.calls.push(format!("checkout {name}{from}"));
        let arguments = ["checkout", name, "--"];
        let result = pepe_lib::vcs::user_command::call_for_user(root, &arguments, GIT_LIMIT);

        result.map(drop)
    }

    pub fn info(&mut self, request: &MergeRequest) -> Result<Option<RequestInfo>, InfoRefusal> {
        self.calls.push(format!("info {}", request.number));

        self.info.clone()
    }

    /// Закрыт ли запрос; связь и токен - те же, что у сведений `info`.
    pub fn is_closed(&mut self, request: &MergeRequest) -> Result<Option<bool>, InfoRefusal> {
        self.calls.push(format!("state {}", request.number));
        let info = self.info.clone()?;

        Ok(info.map(|_| self.is_request_closed))
    }

    /// Голова запроса `prepared` и сведения `info`; без `prepared` связи нет.
    pub fn head(&mut self, request: &MergeRequest) -> Result<RequestHead, InfoRefusal> {
        self.calls.push(format!("head {}", request.number));
        let info = self.info.clone()?;
        let Some(Ok(prepared)) = &self.prepared else {
            return Err(InfoRefusal::NoConnection);
        };

        Ok(RequestHead {
            commit: prepared.head.clone(),
            info,
        })
    }

    /// Скачивает запрос и ставит копию на его голову, если она сменилась.
    pub fn refresh(
        &mut self,
        opened_repository: &Path,
        (request, info): (&MergeRequest, Option<RequestInfo>),
        copy: &ReviewCopy,
    ) -> Result<PreparedRequest, Failure> {
        self.refreshed_in = Some(opened_repository.to_owned());
        self.dependencies.link(copy);
        let prepared = self.prepare(request, info)?;
        let arguments = ["rev-parse", "HEAD"];
        let old_head = pepe_lib::vcs::git::run(&copy.worktree, &arguments, GIT_LIMIT)?;
        if old_head.trim() != prepared.head {
            let arguments = ["checkout", "-q", "--detach", &prepared.head];
            pepe_lib::vcs::user_command::call_for_user(&copy.worktree, &arguments, GIT_LIMIT)?;
        }

        Ok(prepared)
    }

    /// Скачанный запрос `prepared` со сведениями `info`.
    pub fn prepare(
        &mut self,
        request: &MergeRequest,
        info: Option<RequestInfo>,
    ) -> Result<PreparedRequest, Failure> {
        self.calls.push(format!("prepare {}", request.number));
        let mut prepared = self
            .prepared
            .clone()
            .unwrap_or(Err(git_failure("просмотра нет")))?;
        prepared.info = info.unwrap_or(RequestInfo {
            target: prepared.info.target,
            ..RequestInfo::default()
        });

        Ok(prepared)
    }

    /// Ставит каталог `review` на голову запроса, как настоящая копия просмотра.
    pub fn lay_out(
        &mut self,
        request: &PreparedRequest,
        project: &Path,
    ) -> Result<Arc<ReviewCopy>, Failure> {
        self.calls.push(format!("lay out {}", request.number));
        self.dependencies.projects.push(project.to_owned());
        let worktree = self.review.clone()?;
        let arguments = ["checkout", "-q", "--detach", &request.head];
        pepe_lib::vcs::user_command::call_for_user(&worktree, &arguments, GIT_LIMIT)?;

        let copy = ReviewCopy::unlocked(worktree);
        self.dependencies.link(&copy);

        Ok(Arc::new(copy))
    }

    /// Запущен сервер языка для каталога `root`.
    pub fn server_started(&mut self, root: &Path) {
        let has_link = |name: &str| root.join(name).is_symlink();
        let served = self.dependencies.link.map(has_link);
        self.dependencies.served.extend(served);
    }
}

/// Ссылка на зависимости в копии просмотра.
#[derive(Default)]
pub struct Dependencies {
    /// Имя ссылки, которой в копии не хватает: её ставит следующая раскладка или обновление.
    pub link: Option<&'static str>,
    /// Стояла ли ссылка при каждом запуске сервера языка.
    pub served: Vec<bool>,
    /// Из какого проекта брались зависимости при каждой раскладке.
    pub projects: Vec<PathBuf>,
}

impl Dependencies {
    fn link(&self, copy: &ReviewCopy) {
        let link = self.link.map(|name| copy.worktree.join(name));
        if let Some(link) = link.filter(|link| !link.is_symlink()) {
            std::os::unix::fs::symlink("/", link).unwrap();
            copy.set_new_dependencies();
        }
    }
}

impl Default for Git {
    fn default() -> Self {
        Git {
            calls: Vec::new(),
            failing: None,
            prepared: None,
            review: Err(git_failure("копии нет")),
            info: Ok(None),
            is_request_closed: false,
            launches: Vec::new(),
            refusal: None,
            dependencies: Dependencies::default(),
            refreshed_in: None,
            lfs: Lfs::default(),
            objects: Objects::default(),
        }
    }
}

/// Команда git в каталоге `directory` с одними и теми же автором и временем.
pub fn git_command(directory: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .args(arguments)
        .current_dir(directory)
        // Настройки машины (подпись коммитов, свои хуки) сценарию мешают.
        .env("GIT_CONFIG_GLOBAL", pepe_lib::platform::NULL_FILE)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Мария Котова")
        .env("GIT_AUTHOR_EMAIL", "m@k")
        .env("GIT_COMMITTER_NAME", "Мария Котова")
        .env("GIT_COMMITTER_EMAIL", "m@k")
        .env("GIT_AUTHOR_DATE", "1700000000 +0000")
        .env("GIT_COMMITTER_DATE", "1700000000 +0000");
    // Их ставит git, который запустил тесты из своего хука: команды ушли бы в его репозиторий.
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        command.env_remove(name);
    }

    command
}

/// Исполняет команду git, которая обязана удаться.
pub fn git(h: &Harness, arguments: &[&str]) {
    let output = git_command(&h.path(""), arguments).output().expect("git");
    assert!(output.status.success(), "{arguments:?}: {output:?}");
}

/// Исполняет команду git, которая обязана отказать: например, слияние с конфликтом.
pub fn git_refused(h: &Harness, arguments: &[&str]) {
    let output = git_command(&h.path(""), arguments).output().expect("git");
    assert!(!output.status.success(), "{arguments:?}: {output:?}");
}

/// Вывод команды git без перевода строки в конце.
pub fn git_output(h: &Harness, arguments: &[&str]) -> String {
    let output = git_command(&h.path(""), arguments).output().expect("git");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{arguments:?}: {error}");
    let output = String::from_utf8(output.stdout).unwrap();

    output.trim_end().to_owned()
}

/// Состояние на диске сменилось: редактор узнаёт об этом, когда окно получает фокус.
pub fn refresh(h: &mut Harness) {
    h.return_to_window();
    h.advance_and_wake(STATUS_DELAY);
    h.settle();
}

pub fn press(h: &mut Harness, name: &str) {
    h.key(name);
    h.settle();
}

pub fn write(h: &Harness, name: &str, text: &str) {
    std::fs::write(h.path(name), text).unwrap();
}

/// Открывает окно проекта `files`, который лежит в репозитории на ветке `trunk` с одним коммитом.
pub fn repo(files: &[(&str, &str)], is_order_reversed: bool) -> Harness {
    let mut h = Harness::not_started(files, is_order_reversed);
    git(&h, &["init", "-q", "-b", "trunk"]);
    git(&h, &["add", "-A"]);
    git(&h, &["commit", "-q", "-m", "начало"]);
    h.begin();

    h
}

/// Исполняет сценарий в репозитории при обоих порядках доставки.
pub(super) fn both_repo(files: &[(&str, &str)], mut scenario: impl FnMut(&mut Harness)) {
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = repo(files, is_order_reversed);
        scenario(&mut h);
        h.check();
    }
}

/// Цвет первого текста `text`, нарисованного в области `area`.
pub fn text_color(h: &Harness, area: &AreaKey, text: &str) -> Option<u32> {
    let draw_list = h.exec.drawn(area).next()?;
    let texts = draw_list.texts();

    texts.iter().find(|it| it.text == text).map(|it| it.color)
}

/// С какой доли оборота начинаются дуги колец хода, нарисованных в области.
pub(super) fn spinner_turns(h: &Harness, area: &AreaKey) -> Vec<f32> {
    let items = h.exec.drawn(area).flat_map(|list| list.items());
    let turn = |item: &Item| match item {
        Item::Ring { from, sweep, .. } if *sweep < 1.0 => Some(*from),
        _ => None,
    };

    items.filter_map(turn).collect()
}

/// Все тексты, нарисованные в области.
pub(super) fn words(h: &Harness, area: &AreaKey) -> Vec<String> {
    h.rows(area).into_iter().map(|(_, text)| text).collect()
}

const FILES: &[(&str, &str)] = &[("a.txt", "один\nдва\n"), ("b.txt", "б\n")];

#[test]
fn the_title_shows_the_branch_of_the_project() {
    both_repo(FILES, |h| {
        assert!(
            words(h, &WINDOW_BACKGROUND).contains(&"trunk".into()),
            "{:?}",
            words(h, &WINDOW_BACKGROUND)
        );
    });
}

#[test]
fn without_git_the_title_has_no_branch() {
    in_both_orders(FILES, |h| {
        let title_texts = words(h, &WINDOW_BACKGROUND);
        assert!(
            !title_texts.iter().any(|it| it == "trunk"),
            "{title_texts:?}"
        );
    });
}

#[test]
fn names_of_tabs_take_the_colour_of_their_state() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("c.txt"), "новый\n").unwrap();
        std::fs::write(h.path("b.txt"), "правлен\n").unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            h.open(name, false);
        }
        h.return_to_window();
        h.advance_and_wake(STATUS_DELAY);
        h.work();
        let theme = &DEFAULT_STYLE.theme;
        let tab_bar = h.tab_bar(0);
        assert_eq!(text_color(h, &tab_bar, "b.txt"), Some(theme.modified));
        assert_eq!(text_color(h, &tab_bar, "c.txt"), Some(theme.untracked));
        assert_ne!(text_color(h, &tab_bar, "a.txt"), Some(theme.modified));
    });
}

#[test]
fn the_cursor_line_is_signed_with_its_author() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        let text_area = h.text_area("a.txt");
        let texts = words(h, &text_area);
        let author_note = texts.iter().find(|it| it.starts_with("Мария Котова, "));
        assert!(
            author_note.is_some_and(|it| it.ends_with("· начало")),
            "{texts:?}"
        );
    });
}

/// Подпись в конце строки, на которой стоит курсор: номер строки и текст.
fn line_note(h: &Harness, name: &str) -> Option<(usize, String)> {
    let decorations = h.see::<Decorations>(&(ComponentId::Vcs, h.path(name)))?;

    decorations.line_end_note.clone()
}

#[test]
fn missing_git_is_asked_about_once_per_project() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(FILES, is_order_reversed);
        git(&h, &["init", "-q", "-b", "trunk"]);
        h.set_missing_programs(&["git"]);
        h.begin();
        assert!(
            h.title().is_some_and(|it| it.contains("git")),
            "{:?}",
            h.title()
        );
        h.key("Esc");
        h.return_to_window();
        h.settle();
        assert_eq!(h.title(), None, "второй раз не спрашивают");
        h.check();
    }
}

/// Со старым git ни веток, ни состояний нет, а почему - сказано один раз, и из подкаталога
/// репозитория тоже.
#[test]
fn old_git_is_told_once_and_asked_nothing() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(FILES, is_order_reversed);
        git(&h, &["init", "-q", "-b", "trunk"]);
        let refusal = Phrase::GitTooOld {
            version: "2.25.1".into(),
            needed: "2.34".into(),
        };
        h.git(|git| git.refusal = Some(refusal.clone().into()));
        h.begin();
        let text = refusal.to_string();
        assert_eq!(h.notice().map(|(text, _)| text), Some(&*text));
        assert!(!words(&h, &WINDOW_BACKGROUND).contains(&"trunk".into()));
        h.open("a.txt", false);
        h.key("Right");
        assert_eq!(h.notice(), None);
        refresh(&mut h);
        assert_eq!(h.notice(), None, "второй раз не говорят");
        h.check();
    }
}

#[test]
fn authors_follow_the_lines_of_an_edited_text() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        assert!(line_note(h, "a.txt").is_some_and(|(line, _)| line == 0));
        h.key("Enter");
        h.work();
        assert_eq!(
            line_note(h, "a.txt").map(|(line, _)| line),
            Some(1),
            "строка уехала"
        );
        h.key("Up");
        assert_eq!(line_note(h, "a.txt"), None, "у новой строки автора нет");
    });
}

/// Указатель над подписью автора - обычная стрелка, и определяется там сама подпись, а не текст.
/// Правее подписи снова текст.
#[test]
fn note_of_the_line_is_a_spot_of_its_own() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        let (_, note_text) = line_note(h, "a.txt").expect("подпись");
        let text_area = h.text_area("a.txt");
        let note_start: String = note_text.chars().take(6).collect();
        let rows = h.rows(&text_area);
        let (rect, _) = rows
            .iter()
            .find(|(_, it)| it.starts_with(&note_start))
            .expect("подпись нарисована");
        let hover_at = |h: &mut Harness, x: f64| {
            h.exec.move_pointer(Point {
                x,
                y: rect.y + rect.height / 2.0,
            });
            let hovered_spot = h
                .see::<PointerTarget>(&())
                .and_then(|target| target.hovered.clone());

            (hovered_spot.map(|(_, spot)| spot), h.exec.cursor_icon())
        };
        let over_note = hover_at(h, rect.x + rect.width / 2.0);
        assert_eq!(
            over_note,
            (Some(HitSpot::LineEndNote(0)), CursorIcon::Default)
        );
        let after_note = hover_at(h, rect.x + rect.width + 20.0);
        assert_eq!(after_note, (Some(HitSpot::Text), CursorIcon::Text));
    });
}

#[test]
fn a_saved_text_asks_git_again() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        h.key("x");
        h.key("Ctrl+S");
        h.settle();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        assert_eq!(line_note(h, "a.txt"), None, "строка не записана в git");
        let tab_bar = h.tab_bar(0);
        assert_eq!(
            text_color(h, &tab_bar, "a.txt"),
            Some(DEFAULT_STYLE.theme.modified)
        );
    });
}

#[test]
fn a_change_inside_git_asks_the_states_again() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("b.txt"), "правлен\n").unwrap();
        h.open("b.txt", false);
        h.return_to_window();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        let tab_bar = h.tab_bar(0);
        assert_eq!(
            text_color(h, &tab_bar, "b.txt"),
            Some(DEFAULT_STYLE.theme.modified)
        );
        git(h, &["commit", "-q", "-am", "второй"]);
        h.watched(&[".git/index"]);
        h.settle();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        assert_ne!(
            text_color(h, &tab_bar, "b.txt"),
            Some(DEFAULT_STYLE.theme.modified)
        );
    });
}

#[test]
fn folders_with_changes_inside_are_painted_in_the_tree() {
    let files = &[("src/x.txt", "x\n"), ("a.txt", "a\n")];
    both_repo(files, |h| {
        std::fs::write(h.path("src/x.txt"), "y\n").unwrap();
        h.return_to_window();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        let theme = &DEFAULT_STYLE.theme;
        assert_eq!(text_color(h, &TREE, "src"), Some(theme.modified));
        assert_eq!(text_color(h, &TREE, "a.txt"), Some(theme.text));
        let settings = pepe_lib::config::settings::Settings {
            changed_folders: false,
            ..Default::default()
        };
        h.exec
            .send(crate::config::msg::ConfigMsg::Settings(Box::new(settings)));
        h.settle();
        assert_eq!(
            text_color(h, &TREE, "src"),
            Some(theme.text),
            "настройка выключена"
        );
    });
}

/// Ссылка запроса на слияние, который открывают сценарии.
pub const REQUEST_LINK: &str = "https://git.example.ru/core/app/-/merge_requests/4812";

/// Открывает в окошке "Открыть MR" запрос, чей каталог - проект сценария, а изменения считаются от
/// ревизии `base`. До этого открыт другой проект, к нему и вернётся закрытый запрос.
pub fn open_review(h: &mut Harness, base: &str) {
    let home = h.state_file("дом");
    std::fs::create_dir_all(&home).unwrap();
    for arguments in [
        &["init", "-q", "-b", "trunk"][..],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "дом",
        ],
    ] {
        let output = git_command(&home, arguments).output();
        assert!(output.unwrap().status.success());
    }
    let info = RequestInfo {
        title: "Отзыв токенов".into(),
        source: "ветка".into(),
        target: "trunk".into(),
    };
    let prepared = PreparedRequest {
        link: REQUEST_LINK.into(),
        number: 4812,
        info: info.clone(),
        repository: h.path(""),
        head: head(h),
        base: base.to_owned(),
    };
    let review = Ok(h.path(""));
    h.git(|git| {
        (git.prepared, git.info, git.review) = (Some(Ok(prepared)), Ok(Some(info)), review);
    });
    h.exec.set_project(home);
    h.settle();
    h.key("Ctrl+Shift+M");
    h.settle();
    h.type_in(REQUEST_LINK);
    h.key("Enter");
    h.settle();
    assert_eq!(h.exec.views().project(), Some(&h.path("")), "запрос открыт");
}

/// Последний коммит проекта.
pub fn head(h: &Harness) -> String {
    git_output(h, &["rev-parse", "HEAD"])
}

/// Проект `files`, открытый как запрос на слияние: его изменения - файлы `changed` из второго
/// коммита.
pub fn review_window(
    files: &[(&str, &str)],
    changed: &[(&str, &str)],
    is_order_reversed: bool,
) -> Harness {
    review_window_without(files, changed, &[], is_order_reversed)
}

/// То же, но запрос ещё и удаляет файлы `deleted`.
pub fn review_window_without(
    files: &[(&str, &str)],
    changed: &[(&str, &str)],
    deleted: &[&str],
    is_order_reversed: bool,
) -> Harness {
    let mut h = Harness::not_started(files, is_order_reversed);
    git(&h, &["init", "-q", "-b", "trunk"]);
    git(&h, &["add", "-A"]);
    git(&h, &["commit", "-q", "-m", "начало"]);
    let base = head(&h);
    for (name, text) in changed {
        std::fs::write(h.path(name), text).unwrap();
    }
    for name in deleted {
        std::fs::remove_file(h.path(name)).unwrap();
    }
    git(&h, &["add", "-A"]);
    git(&h, &["commit", "-q", "--allow-empty", "-m", "ветка"]);
    h.begin();
    open_review(&mut h, &base);

    h
}

fn both_reviews(changed: &[(&str, &str)], scenario: impl Fn(&mut Harness)) {
    let files = &[("a.txt", "1\n2\n3\n4\n5\n6\n"), ("b.txt", "б\n")];
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = review_window(files, changed, is_order_reversed);
        // Первый файл запрос показывает сам.
        if let Some((name, _)) = changed.first() {
            h.close(name);
        }
        scenario(&mut h);
        h.check();
    }
}

fn caret_line(h: &Harness, name: &str) -> usize {
    let caret = h.see::<Caret>(&h.path(name)).expect("курсор");

    caret.position.line
}

#[test]
fn opened_request_paints_changed_files() {
    both_reviews(&[("b.txt", "в\n")], |h| {
        h.open("a.txt", false);
        h.open("b.txt", false);
        h.work();
        let tab_bar = h.tab_bar(0);
        let modified = Some(DEFAULT_STYLE.theme.modified);
        assert_eq!(text_color(h, &tab_bar, "b.txt"), modified);
        assert_ne!(text_color(h, &tab_bar, "a.txt"), modified);
    });
}

/// Файл перечитали с диска, пока git отвечал об изменённых строках: их спрашивают заново. Строка без
/// коммита тоже изменённая.
#[test]
fn changes_are_asked_again_when_the_file_was_reread_meanwhile() {
    both_reviews(&[("a.txt", "1\n2\nтри\n4\n5\n6\n")], |h| {
        let diff_work = open_and_hold(h, "comparison");
        h.change_on_disk("a.txt", "1\n2\nтри\n4\n5\n6\n7\n");
        let finished_diff = diff_work.run(&*h.system);
        h.exec.work_finished(finished_diff);
        h.settle();
        assert_eq!(h.text("a.txt"), "1\n2\nтри\n4\n5\n6\n7\n");
        assert_eq!(h.changed_lines("a.txt"), [2, 6]);
    });
}

#[test]
fn a_reviewed_text_opens_on_its_first_change_and_f7_walks_the_changes() {
    both_reviews(
        &[("a.txt", "1\nдва\n3\nчетыре\n5\nшесть\n")],
        |h| {
            h.open("a.txt", false);
            h.work();
            assert_eq!(caret_line(h, "a.txt"), 1, "первое изменённое место");
            h.key("F7");
            assert_eq!(caret_line(h, "a.txt"), 3);
            h.key("F7");
            assert_eq!(caret_line(h, "a.txt"), 5);
            h.key("F7");
            assert_eq!(caret_line(h, "a.txt"), 1, "по кругу");
            h.key("Shift+F7");
            assert_eq!(caret_line(h, "a.txt"), 5);
        },
    );
}

#[test]
fn f7_without_changes_says_so() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        h.key("F7");
        assert_eq!(caret_line(h, "a.txt"), 0);
        assert_eq!(h.notice(), Some((t(UiText::NoChangedLines), Tone::Plain)));
    });
}

#[test]
fn authors_of_an_earlier_revision_are_moved_to_the_text() {
    both_repo(FILES, |h| {
        h.ask_open("a.txt", false);
        // Текст прочитан и показан, а вопрос об авторах ещё ждёт.
        let finished_reads = h.run_works();
        h.finish(finished_reads);
        h.key("Enter");
        h.work();
        assert_eq!(line_note(h, "a.txt").map(|(line, _)| line), Some(1));
        h.key("Up");
        assert_eq!(line_note(h, "a.txt"), None, "новая строка - без автора");
    });
}

#[test]
fn only_the_shown_text_of_the_active_pane_is_signed() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        h.work();
        assert_eq!(line_note(h, "a.txt"), None);
        assert!(line_note(h, "b.txt").is_some());
    });
}

#[test]
fn the_authors_column_moves_the_text_and_signs_committed_lines() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        h.work();
        let text_area = h.text_area("a.txt");
        let text_left = |h: &Harness| place_of(&h.exec, &text_area).map(|it| it.x);
        let initial_left = text_left(h).unwrap();
        h.key("Ctrl+Alt+A");
        h.work();
        assert_eq!(
            text_left(h).unwrap() - initial_left,
            f64::from(AUTHORS_WIDTH),
            "текст подвинут колонкой"
        );
        let authors_column = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::Blame(h.path("a.txt")),
        };
        assert_eq!(
            words(h, &authors_column).len(),
            4,
            "автор и дата у каждой строки"
        );
        let items = h.exec.drawn(&authors_column).flat_map(|it| it.items());
        let clip_rights: Vec<usize> = items
            .filter_map(|it| match it {
                Item::BeginClip(area, _) => Some(area.left + area.width),
                _ => None,
            })
            .collect();
        let text_start = text_left(h).unwrap() as usize;
        assert!(
            !clip_rights.is_empty()
                && clip_rights
                    .iter()
                    .all(|&clip_right| clip_right <= text_start),
            "над текстом колонка не рисуется: {clip_rights:?} {text_start}"
        );
        let column_place = place_of(&h.exec, &authors_column).unwrap();
        // За границу колонки можно взяться и над текстом: место для этого заходит на
        // `DIVIDER_GRAB_WIDTH` правее края.
        let divider_point = Point {
            x: text_left(h).unwrap() + 2.0,
            y: column_place.y + 10.0,
        };
        h.exec.press(divider_point, Button::Left);
        let drag_end = Point {
            x: divider_point.x + 50.0,
            ..divider_point
        };
        h.exec.move_pointer(drag_end);
        h.exec.release(drag_end, Button::Left);
        let expected_width = f64::from(AUTHORS_WIDTH) + 52.0;
        assert_eq!(
            text_left(h).unwrap() - initial_left,
            expected_width,
            "колонку дотянули"
        );
        let text_point = Point {
            x: text_left(h).unwrap() + f64::from(DIVIDER_GRAB_WIDTH) + 1.0,
            ..divider_point
        };
        h.exec.press(text_point, Button::Left);
        let end = Point {
            x: text_point.x + 50.0,
            ..text_point
        };
        h.exec.move_pointer(end);
        h.exec.release(end, Button::Left);
        assert_eq!(
            text_left(h).unwrap() - initial_left,
            expected_width,
            "дальше места перетаскивания - текст"
        );
        let new_divider_point = Point {
            x: text_left(h).unwrap() - f64::from(DIVIDER_GRAB_WIDTH),
            ..divider_point
        };
        h.exec.press(new_divider_point, Button::Left);
        let drag_end = Point {
            x: column_place.x,
            ..new_divider_point
        };
        h.exec.move_pointer(drag_end);
        h.exec.release(drag_end, Button::Left);
        assert_eq!(
            text_left(h).unwrap() - initial_left,
            f64::from(AUTHORS_MIN),
            "не уже предела"
        );
        h.key("Ctrl+Alt+A");
        assert_eq!(text_left(h).unwrap(), initial_left, "колонки нет");
        assert!(words(h, &authors_column).is_empty());
    });
}

/// Колесо над шапкой и подвалом панели прокручивает показанный в ней список.
#[test]
fn the_wheel_over_the_panel_head_and_foot_scrolls_the_list() {
    let names: Vec<String> = (0..40).map(|number| format!("f{number:02}.txt")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|it| (it.as_str(), "б\n")).collect();
    let changed: Vec<(&str, &str)> = names.iter().map(|it| (it.as_str(), "в\n")).collect();
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let h = &mut review_window(&files, &changed, is_order_reversed);
        h.key("Ctrl+K");
        h.work();
        let changes_list = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::PanelList,
        };
        let first_row = |h: &Harness| {
            let texts = words(h, &changes_list).into_iter();

            texts.filter(|text| text.starts_with('f')).min()
        };
        let initial_row = first_row(h);
        assert!(initial_row.is_some());
        let panel_place = place_of(&h.exec, &crate::files::view::PANEL).unwrap();
        let head_point = Point {
            x: panel_place.x + 100.0,
            y: panel_place.y + 5.0,
        };
        h.wheel(head_point, 3.0);
        h.wait(1000);
        assert_ne!(first_row(h), initial_row, "над шапкой");
        let scrolled_row = first_row(h);
        let foot_point = Point {
            x: panel_place.x + 100.0,
            y: panel_place.y + panel_place.height - 5.0,
        };
        h.wheel(foot_point, -3.0);
        h.wait(1000);
        assert_ne!(first_row(h), scrolled_row, "над подвалом");
        h.check();
    }
}

/// Список изменений открывается и поверх чужого списка, а сегмент "Файлы" закрывает оба.
#[test]
fn files_segment_closes_the_lists_opened_over_each_other() {
    both_reviews(&[("b.txt", "в\n")], |h| {
        let changes = panel_list_area(ComponentId::Vcs);
        let other_list = panel_list_area(ComponentId::ObserverProbe);
        h.exec
            .send(ObserverProbeMsg::ShowFileList(vec!["a.txt".into()]));
        h.settle();
        assert!(h.is_visible(&other_list));
        h.key("Ctrl+K");
        h.work();
        assert!(h.is_visible(&changes) && !h.is_visible(&other_list));
        h.click_label(&PANEL, t(UiText::Files));
        assert!(h.is_visible(&TREE));
        assert!(!h.is_visible(&changes) && !h.is_visible(&other_list));
    });
}

#[test]
fn the_list_of_changes_goes_with_its_project() {
    both_reviews(&[("b.txt", "в\n")], |h| {
        h.key("Ctrl+K");
        h.work();
        let changes_list = AreaKey {
            component: ComponentId::Vcs,
            area: AreaId::PanelList,
        };
        assert!(!words(h, &changes_list).is_empty());
        h.exec.set_project(h.state_file("дом"));
        h.settle();
        assert!(words(h, &changes_list).is_empty());
        assert!(
            h.see::<crate::files::view::PanelList>(&ComponentId::Vcs)
                .is_none()
        );
    });
}

#[test]
fn a_moved_cursor_stays_when_the_changes_come() {
    let changed = &[("a.txt", "1\nдва\n3\n4\n5\n6\n"), ("b.txt", "б\nв\nг\nд\n")];
    both_reviews(changed, |h| {
        h.ask_open("b.txt", false);
        let finished_reads = h.run_works();
        h.finish(finished_reads);
        h.key("Down");
        h.key("Down");
        h.work();
        assert_eq!(caret_line(h, "b.txt"), 2, "курсор уже двигали");
    });
}

#[test]
fn a_found_repository_paints_states_at_once() {
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = Harness::not_started(FILES, is_order_reversed);
        git(&h, &["init", "-q", "-b", "trunk"]);
        git(&h, &["add", "-A"]);
        git(&h, &["commit", "-q", "-m", "начало"]);
        std::fs::write(h.path("b.txt"), "правлен\n").unwrap();
        h.begin();
        h.open("b.txt", false);
        h.work();
        let tab_bar = h.tab_bar(0);
        assert_eq!(
            text_color(&h, &tab_bar, "b.txt"),
            Some(DEFAULT_STYLE.theme.modified)
        );
        h.check();
    }
}

/// Изменённые строки не получены от сервера: об этом сказано, а следующая правка спрашивает снова.
#[test]
fn changes_not_received_are_told_about_and_asked_again() {
    both_reviews(&[("a.txt", "1\n2\nтри\n4\n5\n6\n")], |h| {
        h.git(|git| git.failing = Some("cat-file"));
        h.open("a.txt", false);
        let (notice, tone) = h.notice().expect("отказ git");
        assert!(notice.contains("a.txt"), "{notice}");
        assert_eq!(tone, Tone::Error);
        h.git(|git| git.failing = None);
        h.change_on_disk("a.txt", "1\n2\nтри\n4\n5\n6\nx");
        h.settle();
        assert_eq!(h.changed_lines("a.txt"), [2, 6]);
    });
}

/// Список изменённых файлов не получен: вместо пустого списка сказано о причине.
#[test]
fn list_of_changes_not_received_is_told_about() {
    both_reviews(&[("a.txt", "1\n2\nтри\n4\n5\n6\n")], |h| {
        h.git(|git| git.failing = Some("diff"));
        h.exec.panic_component(ComponentId::Vcs);
        h.settle();
        assert_eq!(h.notice().unwrap().0, t(UiText::ChangedFilesUnknown));
    });
}

/// О правках файла вне рабочего каталога просмотра git не спрашивают: отказ ничего не значил бы.
/// Об авторах строк он отвечает и там.
#[test]
fn file_outside_the_review_is_not_asked_about() {
    both_reviews(&[("a.txt", "1\n2\nтри\n4\n5\n6\n")], |h| {
        let outside = h.state_file("чужой.txt");
        std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
        std::fs::write(&outside, "чужой\n").unwrap();
        h.git(|git| git.calls.clear());
        h.exec.send(TextsMsg::Open {
            path: outside.clone(),
            at: None,
            params: OpenParams {
                show: true,
                ..OpenParams::default()
            },
        });
        h.settle();
        assert_eq!(h.notice(), None);
        assert_eq!(
            h.see::<crate::panes::view::ShownFiles>(&())
                .unwrap()
                .active(),
            Some(&outside)
        );
        let calls = h.git(|git| git.calls.clone());
        let asks = |call: &String| call.contains("чужой.txt") && !call.starts_with("blame ");
        assert!(!calls.iter().any(asks), "{calls:?}");
    });
}

/// Правка записана, но без коммита: отметки стоят у строк самого файла, а не последнего коммита.
#[test]
fn changes_of_a_review_follow_the_saved_file() {
    both_reviews(&[("a.txt", "1\n2\nтри\n4\n5\n6\n")], |h| {
        std::fs::write(h.path("a.txt"), "ноль\n1\n2\nтри\n4\n5\n6\n").unwrap();
        h.open("a.txt", false);
        assert_eq!(h.changed_lines("a.txt"), [0, 3]);
    });
}

/// Git не ответил о состояниях файлов: имена остаются раскрашенными.
#[test]
fn colours_stay_when_git_does_not_answer() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("b.txt"), "правлен\n").unwrap();
        h.return_to_window();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        let modified = Some(DEFAULT_STYLE.theme.modified);
        assert_eq!(text_color(h, &TREE, "b.txt"), modified);
        h.git(|git| {
            git.failing = Some("status");
            git.calls.clear();
        });
        h.watched(&[".git/index"]);
        h.settle();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        let calls = h.git(|git| git.calls.clone());
        assert!(calls.iter().any(|it| it.contains(" status ")), "{calls:?}");
        assert_eq!(text_color(h, &TREE, "b.txt"), modified);
    });
}

/// У проекта из подкаталога и у рабочей копии `git worktree` слежка идёт за каталогом, где git
/// хранит их HEAD и индекс.
#[test]
fn real_git_directories_are_watched() {
    for (project, watched) in [
        ("src", &[".git"][..]),
        ("копия", &[".git/worktrees/копия", ".git"]),
    ] {
        for is_order_reversed in [false, true] {
            let dir = Harness::folder(&[("src/x.txt", "x\n"), (".gitignore", "копия\n")]);
            let window = super::harness::window(WIDTH, HEIGHT);
            let mut h =
                Harness::with_root(dir.clone(), dir.join(project), window, is_order_reversed);
            git(&h, &["init", "-q", "-b", "trunk"]);
            git(&h, &["add", "-A"]);
            git(&h, &["commit", "-q", "-m", "начало"]);
            if project == "копия" {
                git(&h, &["worktree", "add", "-q", "-b", "side", "копия"]);
            }
            h.begin();
            let dirs: Vec<PathBuf> = h.watched_dirs();
            for name in watched {
                assert!(dirs.contains(&dir.join(name)), "{name}: {dirs:?}");
            }
            let changed = dir.join(project).join(if project == "src" {
                "x.txt"
            } else {
                "src/x.txt"
            });
            std::fs::write(changed, "y\n").unwrap();
            h.watched(&[&format!("{}/index", watched[0])]);
            h.settle();
            h.advance_and_wake(STATUS_DELAY);
            h.settle();
            let name = if project == "src" { "x.txt" } else { "src" };
            let modified = Some(DEFAULT_STYLE.theme.modified);
            assert_eq!(text_color(&h, &TREE, name), modified, "{project}");
        }
    }
}
