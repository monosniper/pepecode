//! Окошко веток под кнопкой ветки: выбор ветки для просмотра (`Branch`) и для перехода
//! (`Checkout`), ветки origin, переход и просмотр.

use std::time::Instant;

use pepe_lib::{infra::process::LOCAL, search::fuzzy, vcs::branch_review::NETWORK};
use pepe_ui::{
    draw::base::{BranchLine, BranchesView, Heading as Title, Title as Places},
    draw::{
        Area as Board, Display, FieldSpot, Look,
        pen::{BranchSpot, BranchesPlace, FindSpot, FinderSpot, Pen},
    },
    keys::Mods,
    text::{Phrase, Text as Words, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Vcs,
    msg::VcsMsg,
    view::{Heading, HeadingView},
};
use crate::{
    exec::{
        Cx, Reader, Seen, View,
        input::{Act, Button, Context, Cursor, Grab, Input, K, Source, Under},
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, Held, Keys, Origin, Place, PlaceView, Point,
            Project, Rect, Sign, Window,
        },
        work::{Answer, Lane, Query, Slot},
    },
    layout::view::FRAME,
    status::msg::StatusMsg,
    widget::{
        field::{self, Field, Outcome},
        joined,
        list::{List, Rows},
        measured,
    },
    world::{GitSaid, Pasted, Target},
};

/// Область окошка веток.
pub(super) const LINE: AreaRef = AreaRef {
    part: crate::exec::Part::Vcs,
    area: AreaId::Prompt,
};

/// Сколько последних по коммиту локальных веток стоит в группе "Недавние".
const RECENT: usize = 3;
/// Сколько веток origin в списке выбора ветки для просмотра.
const LISTED: usize = 200;

const KNOWN: Slot = Slot::new("known");
const SERVED: Slot = Slot::new("served");
const SWITCH: Slot = Slot::new("switch");
const VIEW: Slot = Slot::new("view");
const LAUNCH: Slot = Slot::new("launch");

const OWN: &[K] = &[
    K::CommonCancel,
    K::GitBranches,
    K::GitCheckout,
    K::ListUp,
    K::ListDown,
    K::ListPageUp,
    K::ListPageDown,
    K::ListAccept,
    K::ListOpenAside,
    K::FindSelectFound,
];
const ACTS: &[K] = &joined::<{ OWN.len() + field::ACTS.len() }>(&[OWN, field::ACTS]);

/// Строка окошка.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Row {
    Title(String),
    /// Ветка; `remote` - её нет локально; номера символов набранного в имени.
    Branch {
        name: String,
        remote: bool,
        letters: Vec<usize>,
    },
}

/// Открытое окошко веток.
pub(super) struct Branches {
    /// Переход на ветку, а не просмотр.
    checkout: bool,
    origin: Origin,
    /// Которое это окошко с начала работы: прочитанное из буфера - тому, что просило.
    number: u64,
    field: Field,
    list: List,
    rows: Vec<Row>,
}

impl View<Area> for Branches {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            origin: Some(self.origin.clone()),
            keys: Some(Keys {
                context: Context::Prompt,
                text: true,
                passing: false,
            }),
            take: true,
            acts: ACTS,
            ..AreaView::plain(AreaKind::Line {
                dismiss: true,
                keeps: false,
                high: true,
            })
        }
    }
}

impl View<Place> for Branches {
    /// Под кнопкой ветки в заголовке.
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        seen.see::<Window>(&());
        seen.see::<Project>(&());
        seen.see::<Heading>(&());
        seen.place(&FRAME);
        let look = seen.look();
        let Some(board) = board(&seen.seen()) else {
            return PlaceView::default();
        };
        let rect = measured(look, seen.fonts(), |pen| self.place(pen, board).rect);

        Rect::new(
            f64::from(rect.left),
            f64::from(rect.top) + board.top as f64,
            f64::from(rect.width),
            rect.height as f64,
        )
        .into()
    }
}

/// Место под заголовком окна и левый край кнопки ветки в нём.
#[derive(Clone, Copy)]
struct BoardAt {
    top: usize,
    area: Board,
    left: f32,
}

fn board(seen: &Seen) -> Option<BoardAt> {
    let window = seen.see::<Window>(&())?;
    let (_, frame) = seen.place(&FRAME)?;
    let top = frame.rect.height as usize;
    let project = seen.see::<Project>(&())?.file_name()?.to_string_lossy();
    let branch = seen
        .see::<Heading>(&())
        .map_or("", |it: &HeadingView| it.branch.as_str());
    let (look, fonts) = (seen.look(), seen.fonts());
    let heading = Title {
        project: &project,
        branch,
        checkout: true,
    };
    let measure = &mut |face, text: &str| fonts.width(face, text, look.scale);
    let left = Places::places(measure, look.scale.ui, heading)[1].0;
    let area = Board {
        left: 0,
        top: 0,
        width: window.width as usize,
        height: (window.height as usize).saturating_sub(top),
    };

    Some(BoardAt { top, area, left })
}

impl Branches {
    fn place(&self, pen: &Pen, board: BoardAt) -> BranchesPlace {
        BranchesPlace::new(pen, board.area, (board.left, self.rows.len()))
    }

    fn title(&self, row: usize) -> bool {
        matches!(self.rows.get(row), Some(Row::Title(_)))
    }

    fn picked(&self) -> Option<(&str, bool)> {
        match self.rows.get(self.list.picked())? {
            Row::Branch { name, remote, .. } => Some((name, *remote)),
            Row::Title(_) => None,
        }
    }
}

/// Строки окошка по набранному `typed`.
fn rows(vcs: &Vcs, checkout: bool, typed: &str) -> Vec<Row> {
    let names = match checkout {
        true => groups(&vcs.heads.locals, &vcs.origins, typed),
        false => {
            let names = fuzzy::rank(&vcs.origins, typed, false, LISTED);

            (names.into_iter())
                .map(|name| (name.clone(), Some(false)))
                .collect()
        }
    };
    let query = fuzzy::Query::new(typed);

    (names.into_iter())
        .map(|(label, remote)| match remote {
            None => Row::Title(label),
            Some(remote) => Row::Branch {
                letters: (query.find(&label)).map_or(Vec::new(), |found| found.letters()),
                name: label,
                remote,
            },
        })
        .collect()
}

/// Группы окошка перехода для набранного `typed`: недавние (последние по коммиту локальные),
/// локальные по алфавиту, затем ветки origin, которых локально нет. Шапка группы - `None`,
/// у ветки - нет ли её локально.
fn groups(locals: &[String], origins: &[String], typed: &str) -> Vec<(String, Option<bool>)> {
    let fits = |name: &&String| fuzzy::find(typed, name).is_some();
    let recent: Vec<&String> = locals.iter().take(RECENT).filter(fits).collect();
    let mut local: Vec<&String> = locals.iter().filter(fits).collect();
    local.sort();
    let remote = origins.iter().filter(|name| !locals.contains(name));
    let remote: Vec<&String> = remote.filter(fits).collect();
    let counts = (local.len(), remote.len());
    let mut rows = Vec::new();
    for (title, names, far) in [
        (t(Words::Recent).to_owned(), recent, false),
        (Phrase::Locals(counts.0).to_string(), local, false),
        (format!("origin · {}", counts.1), remote, true),
    ] {
        if names.is_empty() {
            continue;
        }
        rows.push((title, None));
        rows.extend(names.into_iter().map(|name| (name.clone(), Some(far))));
    }

    rows
}

/// Сказанное git; отказ - `None`.
fn said(answer: Answer<GitSaid>) -> Option<String> {
    match answer {
        Answer::Cached(GitSaid(said)) | Answer::Fresh(GitSaid(said)) => said,
        Answer::Failed => None,
    }
}

/// Окошко веток.
impl Vcs {
    /// Окошко выбора ветки (`checkout` - для перехода) по действию `origin`: открытое того же
    /// вида закрывается, другое встаёт вместо него. Нужен проект; в окне просмотра его открывают
    /// клавиши, кнопка ветки там не нажимается.
    pub(super) fn ask_branch(&mut self, origin: Origin, checkout: bool, cx: &mut Cx<Self>) {
        if let Some(open) = self.branches.get(&())
            && open.checkout == checkout
        {
            self.branches.remove(&(), cx);
            return;
        }
        if !self.has_project() {
            return;
        }
        self.opened += 1;
        let open = Branches {
            checkout,
            origin,
            number: self.opened,
            field: Field::new(""),
            list: List::new(0),
            rows: Vec::new(),
        };
        self.branches.insert((), open, cx);
        cx.focus(LINE);
        self.offer(false, cx);
        self.origins_read(cx);
        if checkout {
            self.heads(cx);
        }
    }

    /// Список окошка заново; `kept` - набранное то же: выбор стоит на той же ветке.
    pub(super) fn offer(&mut self, kept: bool, cx: &mut Cx<Self>) {
        let Some(open) = self.branches.get(&()) else {
            return;
        };
        let rows = rows(self, open.checkout, open.field.text());
        let label = |row: &Row| match row {
            Row::Branch { name, .. } => Some(name.clone()),
            Row::Title(_) => None,
        };
        let old = (open.rows.get(open.list.picked())).and_then(label);
        let same = old.filter(|_| kept);
        let at = (same.as_ref())
            .and_then(|old| rows.iter().position(|row| label(row).as_ref() == Some(old)));
        let first = rows
            .iter()
            .position(|row| matches!(row, Row::Branch { .. }));
        let picked = at.or(first).unwrap_or(0);
        if let Some(open) = self.branches.get_mut(&(), cx) {
            open.rows = rows;
            match same.is_some() {
                // Список с сервера пришёл позже: он стоит, где был.
                true => open.list.mark(picked),
                false => open.list = List::new(picked),
            }
        }
    }

    /// Ветки origin: известные локально, затем с сервера. Сервер только читается; пока идёт
    /// прежнее чтение, новое не начинается: список с сервера придёт от прежнего.
    fn origins_read(&mut self, cx: &mut Cx<Self>) {
        if std::mem::replace(&mut self.branching, true) {
            return;
        }
        self.served = false;
        let root = self.root.clone();
        let known = Query::new(Lane::Git, move |world| {
            let known = [
                "for-each-ref",
                "--format=%(refname:short)",
                "refs/remotes/origin",
            ];

            GitSaid(world.git(&root, &known, LOCAL).ok())
        });
        cx.query(known.at(KNOWN), VcsMsg::Known);
        let root = self.root.clone();
        let question = "ls-remote".to_owned();
        let served = Query::new(Lane::Git, move |world| {
            // Сервер может быть недоступен: тогда остаётся список, известный локально.
            let served = world.git(&root, &["ls-remote", "--heads", "origin"], NETWORK);

            GitSaid(served.ok())
        });
        let about = crate::exec::work::About::File(self.root.clone());
        let served = served.about(about, question).sign(Sign::Branching);
        cx.query(served.at(SERVED), VcsMsg::Served);
    }

    pub(super) fn known(&mut self, answer: Answer<GitSaid>, cx: &mut Cx<Self>) {
        let Some(known) = said(answer).filter(|_| !self.served) else {
            return;
        };
        let names = known
            .lines()
            .filter_map(|name| name.strip_prefix("origin/"));
        let names = names.filter(|name| *name != "HEAD").map(str::to_owned);
        self.origins = names.collect();
        self.offer(true, cx);
    }

    pub(super) fn served(&mut self, answer: Answer<GitSaid>, cx: &mut Cx<Self>) {
        self.branching = false;
        let Some(served) = said(answer) else {
            return;
        };
        let names = served
            .lines()
            .filter_map(|line| line.split_once("\trefs/heads/"));
        self.origins = names.map(|(_, name)| name.to_owned()).collect();
        self.served = true;
        self.offer(true, cx);
    }

    /// Строк окошка видно сразу.
    fn page(&self, cx: &Cx<Self>) -> Rows<'static> {
        let count = self.branches.get(&()).map_or(0, |open| open.rows.len());
        let seen = cx.seen();
        let page = board(&seen)
            .zip(self.branches.get(&()))
            .map_or(1, |(board, open)| {
                measured(cx.look(), cx.fonts(), |pen| open.place(pen, board).rows())
            });

        Rows::Even { count, page }
    }

    /// Действие окошка из места `source`.
    fn branch_act(&mut self, act: K, source: Source, cx: &mut Cx<Self>) {
        let Some(open) = self.branches.get(&()) else {
            return;
        };
        let (rows, now, number) = (self.page(cx), cx.now, open.number);
        match act {
            K::CommonCancel => _ = self.branches.remove(&(), cx),
            // Окошко другого вида открыло это действие: прежнее место открытия забыто, как у main.
            K::GitBranches | K::GitCheckout => {
                let origin = Origin {
                    act: Act::Key(act),
                    source,
                };
                self.ask_branch(origin, act == K::GitCheckout, cx);
            }
            K::ListAccept | K::ListOpenAside | K::FindSelectFound => self.submit(cx),
            _ => {
                if let Some(row) = open.list.step(act, rows, false, |row| open.title(row)) {
                    if let Some(open) = self.branches.get_mut(&(), cx)
                        && row != open.list.picked()
                    {
                        open.list.choose(row, rows, now);
                    }
                    return;
                }
                self.edit(cx, |field, cx| {
                    field.serve(act, move |pasted| VcsMsg::Pasted(number, pasted), cx)
                });
            }
        }
    }

    /// Правка поля; другое набранное - список заново.
    fn edit(&mut self, cx: &mut Cx<Self>, edit: impl FnOnce(&mut Field, &mut Cx<Self>) -> Outcome) {
        let Some(open) = self.branches.get_mut(&(), cx) else {
            return;
        };
        let before = open.field.text().to_owned();
        edit(&mut open.field, cx);
        if self
            .branches
            .get(&())
            .is_some_and(|open| open.field.text() != before)
        {
            self.offer(false, cx);
        }
    }

    pub(super) fn pasted(&mut self, number: u64, pasted: Pasted, cx: &mut Cx<Self>) {
        match pasted {
            Ok(Some(clip)) if self.branches.get(&()).is_some_and(|it| it.number == number) => {
                self.edit(cx, |field, _| {
                    field.paste(&clip.text);

                    Outcome::Edited
                });
            }
            Ok(_) => {}
            Err(error) => cx.to(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }

    /// Enter: окошко закрыто; просмотр выбранной (без неё - набранной) ветки или переход на
    /// выбранную.
    fn submit(&mut self, cx: &mut Cx<Self>) {
        let Some(open) = self.branches.remove(&(), cx) else {
            return;
        };
        let picked = open
            .picked()
            .map(|(name, remote)| (name.to_owned(), remote));
        match (open.checkout, picked) {
            (true, Some((name, remote))) => self.checkout(name, remote, cx),
            (true, None) => {}
            (false, picked) => {
                let name = picked.map_or_else(|| open.field.text().to_owned(), |it| it.0);
                self.view(Target::Branch(name), cx);
            }
        }
    }

    /// Проект - на ветку `name`; ветка origin (`remote`) сначала забирается и заводится локально.
    /// С правками в открытых текстах - отказ.
    fn checkout(&mut self, name: String, remote: bool, cx: &mut Cx<Self>) {
        if !pepe_lib::vcs::git::is_branch(&name) {
            return cx.to(StatusMsg::Show(Phrase::BadBranchName(&name).to_string()));
        }
        if crate::list::edited(&cx.seen()).next().is_some() {
            return cx.to(StatusMsg::Show(t(Words::SaveBeforeBranch).into()));
        }
        let root = self.root.clone();
        let branch = name.clone();
        let query = Query::new(Lane::Git, move |world| {
            world.checkout(&root, &branch, remote)
        });
        let query = query.keep().sign(Sign::Switching).at(SWITCH);
        cx.query(query, move |answer| VcsMsg::Switched {
            name: name.clone(),
            answer,
        });
    }

    /// Ветка сменилась или нет: файлы под вкладками и деревом сменились вместе с ней.
    pub(super) fn switched(
        &mut self,
        name: &str,
        answer: Answer<Result<(), String>>,
        cx: &mut Cx<Self>,
    ) {
        self.heads(cx);
        self.resync(cx);
        let done = match answer {
            Answer::Cached(done) | Answer::Fresh(done) => done,
            Answer::Failed => Err(pepe_lib::infra::guard::NOTICE.to_owned()),
        };
        match done {
            Ok(()) => cx.to(StatusMsg::Done(Phrase::BranchIs(&name).to_string())),
            Err(error) => cx.to(StatusMsg::Fail(Phrase::NotSwitched(&error).to_string())),
        }
    }

    /// Рабочий каталог с веткой или запросом на слияние - отдельно от проекта, затем окно с ним.
    pub(super) fn view(&mut self, target: Target, cx: &mut Cx<Self>) {
        if let Target::Branch(name) = &target
            && !pepe_lib::vcs::git::is_branch(name)
        {
            return cx.to(StatusMsg::Show(Phrase::BadBranchName(&name).to_string()));
        }
        let root = self.has_project().then(|| self.root.clone());
        let query = Query::stepped(Lane::Git, move |world, step| {
            world.prepare(root.as_deref(), &target, step)
        });
        self.steps.insert((), super::Steps(0), cx);
        let query = query.sign(Sign::Viewing).at(VIEW);
        cx.query_stepped(query, VcsMsg::Step, VcsMsg::Prepared);
    }

    pub(super) fn prepared(&mut self, answer: Answer<crate::world::Prepared>, cx: &mut Cx<Self>) {
        self.steps.remove(&(), cx);
        let prepared = match answer {
            Answer::Cached(prepared) | Answer::Fresh(prepared) => prepared,
            Answer::Failed => Err(pepe_lib::infra::guard::NOTICE.to_owned()),
        };
        let (root, base, label) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => return cx.to(StatusMsg::Fail(error)),
        };
        let query = Query::new(Lane::Tools, move |world| {
            world.launch(&root, base.as_deref(), Some(&label))
        });
        cx.query(query.at(LAUNCH), VcsMsg::Launched);
    }

    pub(super) fn launched(&mut self, answer: Answer<Result<(), String>>, cx: &mut Cx<Self>) {
        if let Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) = answer {
            cx.to(StatusMsg::Fail(error));
        }
    }

    /// Нажатие в окошке.
    fn branch_press(&mut self, at: Point, (source, clicks): (Source, usize), cx: &mut Cx<Self>) {
        match source {
            Source::Row(row) => {
                if let Some(open) = self.branches.get_mut(&(), cx) {
                    open.list.mark(row);
                }
                self.submit(cx);
            }
            Source::Finder(FinderSpot::Find(FindSpot::Field(_))) => {
                let shift = cx
                    .see::<Held>(&())
                    .is_some_and(|held| held.has(Mods::SHIFT));
                self.aim_field(at, cx, |field, at, by| field.press(at, (clicks, shift), by));
                cx.grab(Grab::Field);
            }
            _ => {}
        }
    }

    /// Указатель в точке `at` - полю.
    fn aim_field(
        &mut self,
        at: Point,
        cx: &mut Cx<Self>,
        give: impl FnOnce(&mut Field, (f64, FieldSpot), (&pepe_ui::draw::Fonts, pepe_ui::draw::Scale)),
    ) {
        let seen = cx.seen();
        let Some((board, open)) = board(&seen).zip(self.branches.get(&())) else {
            return;
        };
        let spot = measured(cx.look(), cx.fonts(), |pen| {
            open.place(pen, board).field(pen)
        });
        let (fonts, scale) = (cx.fonts(), cx.look().scale);
        if let Some(open) = self.branches.get_mut(&(), cx) {
            give(&mut open.field, (at.x, spot), (fonts, scale));
        }
    }

    fn branch_wheel(&mut self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let (rows, now) = (self.page(cx), cx.now);
        let line = cx.look().scale.size(24.0) as f64;
        if let Some(open) = self.branches.get_mut(&(), cx) {
            open.list.wheel(wheel, line, rows, now);
        }
    }

    pub(super) fn branch_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Act(act, source) => self.branch_act(act, source, cx),
            Input::Text(text) => self.edit(cx, |field, _| field.typed(&text)),
            Input::Close => _ = self.branches.remove(&(), cx),
            Input::Pointer {
                at,
                button: Button::Left,
                source,
                clicks,
            } => self.branch_press(at, (source, clicks), cx),
            Input::Drag {
                at,
                source: Source::Finder(FinderSpot::Find(FindSpot::Field(_))),
                ..
            } => self.aim_field(at, cx, Field::pull),
            Input::Wheel { delta, phase, .. } => self.branch_wheel((delta, phase), cx),
            _ => {}
        }
    }

    pub(super) fn branch_under(&self, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        let open = self.branches.get(&())?;
        let board = board(seen)?;
        let point = (at.x, at.y - board.top as f64);
        let list = (open.list.drawn(now), open.rows.len());
        let spot = measured(seen.look(), seen.fonts(), |pen| {
            open.place(pen, board)
                .under(pen, point, list, |row| open.title(row))
        });

        Some(match spot {
            BranchSpot::Line(row) => Under {
                source: Source::Row(row),
                cursor: Cursor::Pointer,
                spot: (1, row),
                ..Under::default()
            },
            BranchSpot::Field => Under {
                source: Source::Finder(FinderSpot::Find(FindSpot::Field(0))),
                cursor: Cursor::Text,
                spot: (2, 0),
                ..Under::default()
            },
            BranchSpot::Float | BranchSpot::Outside => Under::default(),
        })
    }

    pub(super) fn branch_paint(
        &self,
        now: Instant,
        (look, seen): (&Look, &Seen),
        out: &mut Display,
    ) {
        let (Some(open), Some(board)) = (self.branches.get(&()), board(seen)) else {
            return;
        };
        let current =
            |name: &str, remote: bool| open.checkout && !remote && name == self.heads.head;
        let lines: Vec<BranchLine> = (open.rows.iter())
            .map(|row| match row {
                Row::Title(title) => BranchLine::Group(title),
                Row::Branch {
                    name,
                    remote,
                    letters,
                } => BranchLine::Branch(name, current(name, *remote), letters),
            })
            .collect();
        let count = lines
            .iter()
            .filter(|line| matches!(line, BranchLine::Branch(..)))
            .count();
        let counter = Phrase::Branches(count).to_string();
        let view = BranchesView {
            left: board.left,
            input: open.field.input(),
            lines: &lines,
            top: open.list.drawn(now),
            picked: open.list.picked(),
            counter: &counter,
        };
        let lit = match seen.hot(&LINE) {
            Some(Source::Row(row)) => Some(row),
            _ => None,
        };
        let mut pen = Pen {
            out,
            look,
            fonts: seen.fonts(),
        };
        let area = Board {
            top: board.top,
            ..board.area
        };
        pen.part(area, |pen| open.place(pen, board).paint(pen, &view, lit));
    }

    pub(super) fn branch_due(&self, now: Instant) -> Option<Instant> {
        self.branches.get(&())?.list.due(now)
    }
}
