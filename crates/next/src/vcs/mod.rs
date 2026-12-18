//! Git: ветка проекта в заголовке, состояния файлов для цвета имён, авторы строк и подпись
//! строки курсора. Команды git - полоса `Lane::Git`, её память старит только `Vcs`.

pub mod msg;
pub mod view;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::Cursor;
use pepe_lib::{
    infra::process::LOCAL,
    vcs::{
        branch_review::NETWORK,
        git::{self, Blames},
        status::{STATUS, of_letter, parse},
    },
};
use pepe_ui::{
    draw::{Display, Look, pen::Pen},
    git_status::GitStatuses,
    paint::TextDecorations,
    text::{Text as Words, t},
};

use crate::{
    disk::msg::{DiskEvent, DiskMsg},
    exec::{
        Component, Cx, Due, Event, Family, Frames, KeyRef, Part, Reader, Reply, Tracked, View,
        feeds,
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, Place, PlaceId, PlaceView, Project, Rect,
            Window,
        },
        work::{About, Answer, Feed, Lane, Query, Slot, Stream, Sub, Touch},
    },
    layout::view::Rooms,
    need::{
        Need,
        msg::{Answer as Needed, Purpose, Question},
    },
    panes::view::{Shown, text_area},
    status::msg::StatusMsg,
    texts::{
        msg::{Aim, Cause, TextsMsg},
        view::{Caret, Decor, Journal, Text, Viewport},
    },
    world::{GitSaid, Watched, World},
};
use msg::{Heads, VcsMsg};
use view::{Authors, AuthorsView, Heading, HeadingView, NamePaint, NamePaintView, authors_width};

/// Изменения подряд за это время - один вопрос о состояниях файлов.
const STATUS_DELAY: Duration = Duration::from_millis(300);
const STATUS_DEADLINE: &str = "состояния файлов";

const STATUSES: Slot = Slot::new("status");
const HEADS: Slot = Slot::new("heads");
const REVIEWED: Slot = Slot::new("reviewed");
const NEED: Slot = Slot::new("need");
const BLAME: &str = "blame";
const DIFF: &str = "diff";

/// Сведения git о тексте: авторы строк и изменённые строки, сдвинутые до ревизии `revision`.
struct Lines {
    revision: u64,
    /// Первая ревизия истории правок, о которой они: перечитанный текст спрашивает заново.
    loaded: u64,
    /// `None` - не спрашивали; пусто - у строк авторов нет.
    blame: Option<Arc<Blames>>,
    changes: Arc<Vec<usize>>,
}

/// Подпись того, что окно просматривает: ревизия сравнения и что это.
struct Review {
    base: String,
    label: Option<String>,
}

#[derive(Default)]
pub struct Vcs {
    /// Корень открытого проекта; пустой - проекта нет.
    root: PathBuf,
    review: Option<Review>,
    heads: Heads,
    heading: Tracked<HeadingView>,
    names: Tracked<NamePaintView>,
    lines: Tracked<Lines>,
    /// Колонка авторов строк включена.
    blaming: bool,
    /// Когда спросить состояния файлов.
    status_due: Option<Instant>,
    /// Номер последнего вопроса о состояниях: ответы на прежние не нужны.
    status_asked: u64,
    /// Вопрос о программе git в этом проекте задан.
    need_asked: bool,
    focused: bool,
    /// Слежка за каталогом `.git` проекта.
    watch: Option<Sub>,
    /// Тексты, о чьих изменённых строках git спрошен.
    diffed: BTreeSet<PathBuf>,
    columns: Tracked<Column>,
}

feeds! { Vcs {
    columns: Column[path: PathBuf] => {
        Authors(path),
        Area(AreaRef { part: Part::Vcs, area: AreaId::Blame(path) }),
        Place(PlaceId { area: AreaRef { part: Part::Vcs, area: AreaId::Blame(path) }, .. })
            = column_place(path),
    }
    heading: HeadingView[id: ()] => { Heading(id) }
    names: NamePaintView[id: Part] => { NamePaint(id) }
    lines: Lines[path: PathBuf] => { Decor((Part::Vcs, path)) }
} }

impl View<Heading> for HeadingView {
    fn view(&self, (): &(), _: &mut Reader) -> HeadingView {
        self.clone()
    }
}

impl View<NamePaint> for NamePaintView {
    fn view(&self, _: &Part, _: &mut Reader) -> NamePaintView {
        self.clone()
    }
}

impl View<Decor> for Lines {
    /// Подпись строки курсора и изменённые строки - у показанного текста.
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> TextDecorations {
        let shown = seen.see::<Shown>(&()).and_then(|shown| shown.active());
        if shown != Some(path) {
            return TextDecorations::default();
        }
        let line = seen.see::<Caret>(path).map(|caret| caret.cursor.line);
        let blame = self.blame.as_ref().zip(line);
        let note = blame.and_then(|(blames, line)| {
            let blame = blames.get(line)?.as_ref()?;
            let date = git::date(blame.time);

            Some((
                line,
                format!("{}, {date} · {}", blame.author, blame.summary),
            ))
        });

        TextDecorations {
            note,
            changed: Arc::clone(&self.changes),
            ..TextDecorations::default()
        }
    }
}

/// Ширина колонки авторов при масштабе 1.
const AUTHORS: f32 = 160.0;

/// Колонка авторов строк показанного текста.
struct Column;

fn column_area(path: PathBuf) -> AreaRef {
    AreaRef {
        part: Part::Vcs,
        area: AreaId::Blame(path),
    }
}

/// Место колонки ставит себе она сама - слева от текста, который `Panes` для неё подвинул.
fn column_place(path: PathBuf) -> PlaceId {
    let area = column_area(path);

    PlaceId {
        by: area.clone(),
        area,
    }
}

impl View<Authors> for Column {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> AuthorsView {
        AuthorsView { width: AUTHORS }
    }
}

impl View<Area> for Column {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> AreaView {
        AreaView::plain(AreaKind::Pane)
    }
}

impl View<Place> for Column {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> PlaceView {
        let shown = seen.see::<Shown>(&()).cloned();
        let side = shown.and_then(|it| it.shown.iter().position(|it| it.as_ref() == Some(path)));
        let room = side
            .zip(seen.see::<Rooms>(&()))
            .map(|(side, rooms)| rooms.columns[side].width);
        let text = seen
            .place(&text_area(path.clone()))
            .map(|(_, place)| place.rect);
        let (Some(room), Some(text)) = (room, text) else {
            return PlaceView::default();
        };
        let authors = AuthorsView { width: AUTHORS };
        let width = authors_width(authors, seen.look().scale.ui, room) as f64;

        Rect::new(text.x - width, text.y, width, text.height).into()
    }
}

/// Слежка за каталогом `.git`.
struct GitWatch(PathBuf);

impl Stream for GitWatch {
    type Item = Watched;

    fn open(self, world: &dyn World, feed: Feed<Watched>) {
        world.watch(self.0, feed);
    }
}

/// Вывод команды git; отказ - пустой: каталог вне репозитория, программы нет.
fn said(world: &dyn World, dir: &Path, arguments: &[&str]) -> GitSaid {
    GitSaid(Some(world.git(dir, arguments, LOCAL).unwrap_or_default()))
}

/// Сказанное git; отказ полосы - пусто.
fn heard(answer: Answer<GitSaid>) -> String {
    match answer {
        Answer::Cached(GitSaid(said)) | Answer::Fresh(GitSaid(said)) => said.unwrap_or_default(),
        Answer::Failed => String::new(),
    }
}

/// Проект, ветки, состояния файлов.
impl Vcs {
    fn has_project(&self) -> bool {
        !self.root.as_os_str().is_empty()
    }

    /// Открыт проект: другой корень - ветки, состояния и слежка заново, вопрос о git снова
    /// возможен.
    fn project(&mut self, cx: &mut Cx<Self>) {
        let root = cx.see::<Project>(&()).cloned().unwrap_or_default();
        if root == self.root {
            return;
        }
        self.root = root;
        self.need_asked = false;
        self.repo(false, cx);
        self.watch = None;
        self.heads(cx);
        self.review_files(cx);
    }

    /// Файлы, изменённые от ревизии просмотра: их имена красятся по состоянию.
    fn review_files(&mut self, cx: &mut Cx<Self>) {
        let Some(Review { base, .. }) = &self.review else {
            return;
        };
        if !self.has_project() {
            return;
        }
        let (root, base) = (self.root.clone(), base.clone());
        let query = Query::new(Lane::Git, move |world| {
            let range = [
                "diff",
                "--relative",
                "--name-status",
                "--no-renames",
                "-z",
                &base,
                "HEAD",
            ];

            GitSaid(Some(world.git(&root, &range, LOCAL).unwrap_or_default()))
        });
        cx.query(query.at(REVIEWED), VcsMsg::Reviewed);
    }

    fn reviewed(&mut self, answer: Answer<GitSaid>, cx: &mut Cx<Self>) {
        let listed = heard(answer);
        let listed = git::statuses(&listed);
        let statuses =
            (listed.iter()).map(|(status, file)| (self.root.join(file), of_letter(status)));
        let paint = NamePaintView {
            root: self.root.clone(),
            statuses: Arc::new(GitStatuses::new(&self.root, statuses)),
            folders: true,
        };
        if self.names.get(&Part::Vcs) != Some(&paint) {
            self.names.insert(Part::Vcs, paint, cx);
        }
    }

    /// Есть ли у проекта `.git`: без него ни состояний, ни авторов.
    fn repo(&mut self, repo: bool, cx: &mut Cx<Self>) {
        self.heads.repo = repo;
        if !self.has_project() {
            self.heads = Heads::default();
            self.names.remove(&Part::Vcs, cx);
        }
        self.publish_heading(cx);
    }

    fn publish_heading(&mut self, cx: &mut Cx<Self>) {
        if !self.has_project() {
            self.heading.remove(&(), cx);
            return;
        }
        let heading = match &self.review {
            Some(Review {
                label: Some(label), ..
            }) => HeadingView {
                branch: label.clone(),
                review: true,
            },
            review => HeadingView {
                branch: self.heads.head.clone(),
                review: review.is_some(),
            },
        };
        if self.heading.get(&()) != Some(&heading) {
            self.heading.insert((), heading, cx);
        }
    }

    /// Текущая ветка и локальные ветки проекта; в окне просмотра их нет.
    fn heads(&self, cx: &mut Cx<Self>) {
        if !self.has_project() || self.review.is_some() {
            return;
        }
        let root = self.root.clone();
        let query = Query::new(Lane::Git, move |world| {
            let head = world.git(&root, &["symbolic-ref", "--short", "-q", "HEAD"], LOCAL);
            let locals = [
                "for-each-ref",
                "--sort=-committerdate",
                "--format=%(refname:short)",
                "refs/heads",
            ];
            let locals = world.git(&root, &locals, LOCAL).unwrap_or_default();
            let repo = world.stamp(&root.join(".git")).is_ok_and(|it| it.is_some());

            Heads {
                head: head.unwrap_or_default().trim().to_owned(),
                locals: locals.lines().map(str::to_owned).collect(),
                repo,
            }
        });
        cx.query(query.at(HEADS), VcsMsg::Heads);
    }

    fn headed(&mut self, heads: Heads, cx: &mut Cx<Self>) {
        // Окно просмотра о ветках не спрашивает: вопрос мог уйти до того, как оно это узнало.
        if self.review.is_some() {
            return;
        }
        let found = heads.repo && !self.heads.repo;
        self.heads = heads;
        if self.watch.is_some() != self.heads.repo {
            self.watch = self.heads.repo.then(|| {
                let git = self.root.join(".git");

                cx.subscribe(GitWatch(git), VcsMsg::Seen)
            });
        }
        self.publish_heading(cx);
        if self.heads.repo {
            self.need_git(cx);
        }
        if found {
            self.ask_statuses(cx);
            self.blame_shown(cx);
        }
    }

    /// Состояния файлов могли смениться: спросить через `STATUS_DELAY`, если не назначено.
    fn status_soon(&mut self, cx: &Cx<Self>) {
        if self.heads.repo && self.review.is_none() {
            self.status_due.get_or_insert(cx.now + STATUS_DELAY);
        }
    }

    /// Состояния файлов проекта: сохранённые - сразу, свежие - следом.
    fn ask_statuses(&mut self, cx: &mut Cx<Self>) {
        self.status_due = None;
        if !self.has_project() || self.review.is_some() {
            return;
        }
        self.status_asked += 1;
        let (asked, root) = (self.status_asked, self.root.clone());
        let question = format!("status {}", root.display());
        let query = Query::new(Lane::Git, move |world| {
            let top = world.git(&root, &["rev-parse", "--show-toplevel"], LOCAL);
            let listed = top.and_then(|top| Ok((top, world.git(&root, &STATUS, LOCAL)?)));
            let said = listed.map(|(top, listed)| format!("{}\0{listed}", top.trim_end()));

            GitSaid(Some(said.unwrap_or_default()))
        });
        let query = query.about(About::Project, question).at(STATUSES);
        cx.query(query, move |answer| VcsMsg::Statuses(asked, answer));
    }

    fn statuses(&mut self, asked: u64, answer: Answer<GitSaid>, cx: &mut Cx<Self>) {
        if asked != self.status_asked || !self.has_project() {
            return;
        }
        let statuses = Arc::new(GitStatuses::new(&self.root, parse(&heard(answer))));
        let paint = NamePaintView {
            root: self.root.clone(),
            statuses,
            folders: true,
        };
        if self.names.get(&Part::Vcs) != Some(&paint) {
            self.names.insert(Part::Vcs, paint, cx);
        }
    }

    /// Ответы git о путях `paths` устарели; `all` - обо всём, и сам git.
    fn outdate(&mut self, paths: &[PathBuf], all: bool, cx: &mut Cx<Self>) {
        match all {
            true => cx.outdate(Lane::Git, Touch::All),
            false => {
                for path in paths {
                    cx.outdate(Lane::Git, Touch::File(path.clone()));
                }
            }
        }
        self.status_soon(cx);
    }

    /// У проекта есть git: есть ли программа - вопрос `Need`, один раз на проект.
    fn need_git(&mut self, cx: &mut Cx<Self>) {
        if std::mem::replace(&mut self.need_asked, true) {
            return;
        }
        let question = Question::Programs {
            programs: vec!["git"],
            purpose: Purpose::Git,
        };
        cx.ask::<Need>(question, NEED, VcsMsg::Needed);
    }

    /// Git поставлен: вопрос снова возможен, ветки заново, всё на диске сверяется.
    fn needed(&mut self, reply: Reply<Needed>, cx: &mut Cx<Self>) {
        if !matches!(reply, Reply::Answered(Needed::Installed)) {
            return;
        }
        self.need_asked = false;
        self.heads(cx);
        self.resync(cx);
    }

    /// Всё на диске могло смениться: свои ответы git устарели, остальные сверяют своё.
    fn resync(&mut self, cx: &mut Cx<Self>) {
        self.outdate(&[], true, cx);
        cx.to(DiskMsg::Sweep);
    }

    /// Каталог `.git` сменился не нами: всё, что знает git, устарело.
    fn seen(&mut self, watched: Watched, cx: &mut Cx<Self>) {
        self.outdate(&[], true, cx);
        if matches!(watched, Watched::Lost) {
            self.heads(cx);
        }
    }
}

/// Авторы строк.
impl Vcs {
    fn shown(cx: &Cx<Self>) -> Option<PathBuf> {
        cx.see::<Shown>(&())?.active().cloned()
    }

    /// Показанному тексту без авторов строк они нужны.
    fn blame_shown(&mut self, cx: &mut Cx<Self>) {
        let Some(path) = Self::shown(cx) else {
            return;
        };
        if self
            .lines
            .get(&path)
            .is_none_or(|lines| lines.blame.is_none())
        {
            self.ask_blame(&path, cx);
        }
    }

    /// Авторы строк текста `path` заново: показанный - вопрос git, скрытый - прежние забыты до
    /// показа. О тексте с правками git не спрашивают: он знает только записанный.
    fn ask_blame(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.see::<Text>(path) else {
            return;
        };
        if !self.heads.repo || !text.supported || text.dirty {
            return;
        }
        let revision = text.revision();
        if Self::shown(cx).as_ref() != Some(path) {
            if let Some(lines) = self.lines.get_mut(path, cx) {
                lines.blame = None;
            }
            return;
        }
        let file = path.clone();
        let query = Query::new(Lane::Git, move |world| {
            let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else {
                return GitSaid(Some(String::new()));
            };
            let name = name.to_string_lossy();

            said(world, dir, &["blame", "--porcelain", "--", &name])
        });
        let query = query.about(About::File(path.clone()), BLAME.into());
        let path = path.clone();
        cx.query(query.at(Slot::of(BLAME, &path)), move |answer| {
            VcsMsg::Blamed {
                path: path.clone(),
                revision,
                answer,
            }
        });
    }

    /// Ответ git о строках текста `revision`: сдвинут вслед за правками с тех пор.
    fn blamed(&mut self, path: PathBuf, revision: u64, answer: Answer<GitSaid>, cx: &mut Cx<Self>) {
        let Some(text) = cx.see::<Text>(&path) else {
            return;
        };
        let Some(moves) = cx.see::<Journal>(&path).and_then(|it| it.since(revision)) else {
            return;
        };
        let blames = git::blame(&heard(answer));
        // Без записанных строк (файл вне репозитория) авторов нет.
        let blames = match blames.iter().any(Option::is_some) {
            true => blames,
            false => Vec::new(),
        };
        let (now, loaded, count) = (text.revision(), text.loaded, text.snapshot.line_count());
        let changes = self.lines.get(&path).map(|it| Arc::clone(&it.changes));
        let mut lines = Lines {
            revision: now,
            loaded,
            blame: Some(Arc::new(blames)),
            changes: changes.unwrap_or_default(),
        };
        // Изменённые строки уже о нынешней ревизии: сдвигаются только авторы.
        let mut kept = Arc::default();
        git::shift(&mut kept, &mut lines.blame, &moves, count);
        self.lines.insert(path, lines, cx);
    }

    /// Текст сменился, появился или закрыт: сведения едут за правками; перечитанный с диска -
    /// авторы заново.
    fn follow(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.see::<Text>(path) else {
            self.lines.remove(path, cx);
            self.diffed.remove(path);
            return;
        };
        let (revision, loaded, count) = (text.revision(), text.loaded, text.snapshot.line_count());
        let Some(known) = self.lines.get(path) else {
            return self.diff(path, cx);
        };
        if known.loaded != loaded {
            self.lines.remove(path, cx);
            self.diffed.remove(path);
            self.diff(path, cx);
            return self.ask_blame(path, cx);
        }
        if known.revision == revision {
            return;
        }
        let moves = cx
            .see::<Journal>(path)
            .and_then(|it| it.since(known.revision));
        let Some(lines) = self.lines.get_mut(path, cx) else {
            return;
        };
        lines.revision = revision;
        match moves {
            Some(moves) => git::shift(&mut lines.changes, &mut lines.blame, &moves, count),
            // Журнал той ревизии не помнит: авторов ждут свежих.
            None => lines.blame = None,
        }
    }

    /// Строки текста `path`, изменённые от ревизии просмотра: спрашиваются раз на открытие.
    fn diff(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(Review { base, .. }) = &self.review else {
            return;
        };
        let Some(text) = cx.see::<Text>(path) else {
            return;
        };
        if !self.diffed.insert(path.clone()) {
            return;
        }
        let (file, base, revision) = (path.clone(), base.clone(), text.revision());
        let query = Query::new(Lane::Git, move |world| {
            let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else {
                return GitSaid(Some(String::new()));
            };
            let name = name.to_string_lossy();
            // Рабочий каталог просмотра - частичный клон: содержимое git дочитывает с сервера.
            let diff = ["diff", "-U0", &base, "HEAD", "--", &name];

            GitSaid(Some(world.git(dir, &diff, NETWORK).unwrap_or_default()))
        });
        let question = format!("diff {}", self.review.as_ref().map_or("", |it| &it.base));
        let query = query.about(About::File(path.clone()), question);
        let path = path.clone();
        cx.query(query.at(Slot::of(DIFF, &path)), move |answer| {
            VcsMsg::Diffed {
                path: path.clone(),
                revision,
                answer,
            }
        });
    }

    /// Строки, изменённые от ревизии просмотра, о тексте `revision`; курсор только что открытого и
    /// показанного текста встаёт на первую из них.
    fn diffed(&mut self, path: PathBuf, revision: u64, answer: Answer<GitSaid>, cx: &mut Cx<Self>) {
        let Some(text) = cx.see::<Text>(&path) else {
            return;
        };
        let Some(moves) = cx.see::<Journal>(&path).and_then(|it| it.since(revision)) else {
            return;
        };
        let (now, loaded, count) = (text.revision(), text.loaded, text.snapshot.line_count());
        let mut changes = Arc::new(git::changed(&heard(answer)));
        git::shift(&mut changes, &mut None, &moves, count);
        let start = Cursor { line: 0, column: 0 };
        let fresh = Self::shown(cx).as_ref() == Some(&path)
            && cx
                .see::<Caret>(&path)
                .is_some_and(|caret| caret.cursor == start);
        let first = changes.first().copied().filter(|_| fresh);
        match self.lines.get_mut(&path, cx) {
            Some(lines) => lines.changes = changes,
            None => {
                let lines = Lines {
                    revision: now,
                    loaded,
                    blame: None,
                    changes,
                };
                self.lines.insert(path.clone(), lines, cx);
            }
        }
        if let Some(line) = first {
            let at = Aim {
                at: Cursor { line, column: 0 },
                end: None,
                center: false,
                utf16: false,
            };
            cx.to(TextsMsg::Go {
                path,
                at,
                cause: Cause::Quiet,
            });
        }
    }

    /// F7, Shift+F7: курсор к началу следующего (`step` 1) или прошлого изменённого места
    /// показанного текста, по кругу.
    fn jump(&mut self, step: isize, cx: &mut Cx<Self>) {
        let Some(path) = Self::shown(cx) else {
            return;
        };
        let changes = self.lines.get(&path).map(|it| Arc::clone(&it.changes));
        let line = cx.see::<Caret>(&path).map_or(0, |caret| caret.cursor.line);
        match git::next_change(&changes.unwrap_or_default(), line, step) {
            Some(line) => {
                let at = Aim {
                    at: Cursor { line, column: 0 },
                    end: None,
                    center: true,
                    utf16: false,
                };
                cx.to(TextsMsg::Go {
                    path,
                    at,
                    cause: Cause::Jump,
                });
            }
            None => cx.to(StatusMsg::Show(t(Words::NoChangedLines).into())),
        }
    }

    /// Колонка авторов - у показанного текста активной панели, пока она включена и у его
    /// строк есть авторы.
    fn columns(&mut self, cx: &mut Cx<Self>) {
        let shown = Self::shown(cx).filter(|path| {
            let blame = self.lines.get(path).and_then(|it| it.blame.as_ref());

            self.blaming && blame.is_some_and(|it| !it.is_empty())
        });
        for path in self.columns.ids() {
            if Some(&path) != shown.as_ref() {
                self.columns.remove(&path, cx);
            }
        }
        if let Some(path) = shown
            && self.columns.get(&path).is_none()
        {
            self.columns.insert(path, Column, cx);
        }
    }

    /// Записан текст `path`: ответы о нём устарели, авторы заново.
    fn written(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        self.outdate(std::slice::from_ref(path), false, cx);
        self.ask_blame(path, cx);
    }
}

impl Component for Vcs {
    const PART: Part = Part::Vcs;
    const WATCHES: &'static [Family] =
        &[Family::Project, Family::Window, Family::Text, Family::Shown];
    type Msg = VcsMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: VcsMsg, cx: &mut Cx<Self>) {
        match msg {
            VcsMsg::Review { base, label } => {
                self.review = Some(Review { base, label });
                self.publish_heading(cx);
                self.review_files(cx);
            }
            VcsMsg::Reviewed(answer) => self.reviewed(answer, cx),
            VcsMsg::Blame => {
                self.blaming = !self.blaming;
                self.blame_shown(cx);
            }
            VcsMsg::Heads(Answer::Cached(heads) | Answer::Fresh(heads)) => self.headed(heads, cx),
            VcsMsg::Heads(Answer::Failed) => {}
            VcsMsg::Statuses(asked, answer) => self.statuses(asked, answer, cx),
            VcsMsg::Blamed {
                path,
                revision,
                answer,
            } => self.blamed(path, revision, answer, cx),
            VcsMsg::Seen(watched) => self.seen(watched, cx),
            VcsMsg::Diffed {
                path,
                revision,
                answer,
            } => self.diffed(path, revision, answer, cx),
            VcsMsg::Jump(step) => self.jump(step, cx),
            VcsMsg::Needed(reply) => self.needed(reply, cx),
        }
        self.columns(cx);
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Disk(DiskEvent::Changed { paths, moved, all }) => {
                // Файл появился или пропал - могло смениться всё, что знает git о проекте.
                self.outdate(paths, *all || !moved.is_empty(), cx);
                if *all {
                    self.heads(cx);
                }
            }
            Event::Disk(DiskEvent::Written {
                path,
                failure: None,
            }) => self.written(path, cx),
            _ => {}
        }
        self.columns(cx);
    }

    /// Колонка авторов: по ряду видимого текста.
    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        _: Instant,
        look: &Look,
        seen: &crate::exec::Seen,
        out: &mut Display,
    ) {
        let AreaId::Blame(path) = area else {
            return;
        };
        let blames = self.lines.get(path).and_then(|it| it.blame.as_ref());
        let (Some(blames), Some(viewport)) = (blames, seen.see::<Viewport>(path)) else {
            return;
        };
        let rows = viewport
            .rows
            .iter()
            .map(|row| (row.top, row.line, row.piece == 0));
        let mut pen = Pen {
            out,
            look,
            fonts: seen.fonts(),
        };
        pen.part(rect.area(), |pen| {
            pen.authors(rect.area(), look.line(), blames, rows);
        });
    }

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        match key {
            KeyRef::Project(()) => self.project(cx),
            // Окно получило фокус: в git могли что-то сделать вне редактора.
            KeyRef::Window(()) => {
                let focused = cx.see::<Window>(&()).is_some_and(|window| window.focused);
                if focused && !std::mem::replace(&mut self.focused, focused) {
                    self.heads(cx);
                    self.status_soon(cx);
                }
                self.focused = focused;
            }
            KeyRef::Text(path) => self.follow(path, cx),
            KeyRef::Shown(()) => self.blame_shown(cx),
            _ => {}
        }
        self.columns(cx);
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self.status_due.is_some_and(|at| at <= cx.now) {
            self.ask_statuses(cx);
        }
    }

    fn next_deadline(&self, _: Instant, _: &crate::exec::Seen) -> Option<Due> {
        let at = self.status_due?;

        Some(Due {
            at,
            frames: Frames::No,
            why: STATUS_DEADLINE,
        })
    }

    /// Ветки, корень, сведения о строках, состояния и слежка остаются; отложенный вопрос - нет.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Vcs {
            root: std::mem::take(&mut self.root),
            review: self.review.take(),
            heads: std::mem::take(&mut self.heads),
            heading: std::mem::take(&mut self.heading),
            names: std::mem::take(&mut self.names),
            lines: std::mem::take(&mut self.lines),
            columns: std::mem::take(&mut self.columns),
            blaming: self.blaming,
            status_asked: self.status_asked,
            need_asked: self.need_asked,
            focused: self.focused,
            watch: self.watch.take(),
            ..Vcs::default()
        };
        self.status_soon(cx);
    }
}
