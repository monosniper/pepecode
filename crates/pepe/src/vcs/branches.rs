//! Окошко веток под кнопкой ветки: выбор ветки для просмотра (`Branch`) и для перехода
//! (`Checkout`), ветки origin, переход и просмотр.

mod rows;
mod views;

use std::time::Instant;

use pepe_lib::{infra::process::LOCAL_TIMEOUT, vcs::branch_review::GIT_NETWORK_TIMEOUT};
use pepe_ui::{
    draw::{
        DrawList, FieldLayout, PixelRect, UiStyle,
        parts::{BranchLine, BranchesSpot, BranchesView, FindSpot, FinderSpot, Painter},
    },
    keys::Mods,
    text::{Phrase, UiText, t},
};
use rows::{branches_anchor, output_or_none, rows};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{Vcs, msg::VcsMsg, view::BranchLabel};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        input::{
            Action, Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction, PointerCapture,
        },
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, HeldModifiers, KeyHandling, OpenCause,
            Place, PlaceView, Point, Project, Rect, Window, WorkIndicator,
        },
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    layout::view::WINDOW_BACKGROUND,
    status::msg::StatusMsg,
    system::{ClipboardRead, GitOutput, ReviewTarget},
    widget::{
        concat_actions,
        field::{self, Field, FieldOutcome},
        list::{List, Rows},
        with_measuring_pen,
    },
};

/// Область окошка веток.
pub(super) const BRANCHES_AREA: AreaKey = AreaKey {
    component: crate::exec::ComponentId::Vcs,
    area: AreaId::InputLine,
};

const KNOWN_BRANCHES: RequestSlot = RequestSlot::new("known");
const REMOTE_BRANCHES: RequestSlot = RequestSlot::new("served");
const SWITCH: RequestSlot = RequestSlot::new("switch");
const VIEW: RequestSlot = RequestSlot::new("view");
const LAUNCH: RequestSlot = RequestSlot::new("launch");

const OWN: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::GitBranches,
    KeyAction::GitCheckout,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::FindSelectFound,
];
const ACTS: &[KeyAction] =
    &concat_actions::<{ OWN.len() + field::ACTS.len() }>(&[OWN, field::ACTS]);

/// Строка окошка.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Row {
    Title(String),
    /// Ветка; `remote` - её нет локально; номера символов набранного в имени.
    Branch {
        name: String,
        remote: bool,
        matched_letters: Vec<usize>,
    },
}

/// Открытое окошко веток.
pub(super) struct Branches {
    /// Переход на ветку, а не просмотр.
    checkout: bool,
    cause: OpenCause,
    /// Которое это окошко с начала работы: прочитанное из буфера - тому, что просило.
    number: u64,
    field: Field,
    list: List,
    rows: Vec<Row>,
}

/// Окошко веток.
impl Vcs {
    /// Окошко выбора ветки (`checkout` - для перехода) по действию `cause`: открытое того же
    /// вида закрывается, другое встаёт вместо него. Нужен проект; в окне просмотра его открывают
    /// клавиши, кнопка ветки там не нажимается.
    pub(super) fn ask_branch(&mut self, cause: OpenCause, checkout: bool, cx: &mut Cx<Self>) {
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
            cause,
            number: self.opened,
            field: Field::new(""),
            list: List::new(0),
            rows: Vec::new(),
        };
        self.branches.insert((), open, cx);
        cx.focus(BRANCHES_AREA);
        self.update_rows(false, cx);
        self.read_remote_branches(cx);
        if checkout {
            self.ask_local_branches(cx);
        }
    }

    /// Список окошка заново; `kept` - набранное то же: выбор стоит на той же ветке.
    pub(super) fn update_rows(&mut self, kept: bool, cx: &mut Cx<Self>) {
        let Some(open) = self.branches.get(&()) else {
            return;
        };
        let rows = rows(self, open.checkout, open.field.text());
        let label = |row: &Row| match row {
            Row::Branch { name, .. } => Some(name.clone()),
            Row::Title(_) => None,
        };
        let old = (open.rows.get(open.list.selected())).and_then(label);
        let same = old.filter(|_| kept);
        let at = (same.as_ref())
            .and_then(|old| rows.iter().position(|row| label(row).as_ref() == Some(old)));
        let first = rows
            .iter()
            .position(|row| matches!(row, Row::Branch { .. }));
        let selected = at.or(first).unwrap_or(0);
        if let Some(open) = self.branches.get_mut(&(), cx) {
            open.rows = rows;
            match same.is_some() {
                // Список с сервера пришёл позже: он стоит, где был.
                true => open.list.select_without_scroll(selected),
                false => open.list = List::new(selected),
            }
        }
    }

    /// Ветки origin: известные локально, затем с сервера. Сервер только читается; пока идёт
    /// прежнее чтение, новое не начинается: список с сервера придёт от прежнего.
    fn read_remote_branches(&mut self, cx: &mut Cx<Self>) {
        if std::mem::replace(&mut self.is_fetching_branches, true) {
            return;
        }
        self.has_remote_branches = false;
        let root = self.root.clone();
        let known = Query::new(WorkQueue::Git, move |system| {
            let known = [
                "for-each-ref",
                "--format=%(refname:short)",
                "refs/remotes/origin",
            ];

            GitOutput(system.git(&root, &known, LOCAL_TIMEOUT).ok())
        });
        cx.query(known.in_slot(KNOWN_BRANCHES), VcsMsg::KnownRemoteBranches);
        let root = self.root.clone();
        let question = "ls-remote".to_owned();
        let served = Query::new(WorkQueue::Git, move |system| {
            // Сервер может быть недоступен: тогда остаётся список, известный локально.
            let served = system.git(
                &root,
                &["ls-remote", "--heads", "origin"],
                GIT_NETWORK_TIMEOUT,
            );

            GitOutput(served.ok())
        });
        let about = crate::exec::work::DependsOn::File(self.root.clone());
        let served = served
            .cached_for(about, question)
            .indicator(WorkIndicator::LoadingBranches);
        cx.query(served.in_slot(REMOTE_BRANCHES), VcsMsg::RemoteBranches);
    }

    pub(super) fn known_branches_received(&mut self, answer: Answer<GitOutput>, cx: &mut Cx<Self>) {
        let Some(known) = output_or_none(answer).filter(|_| !self.has_remote_branches) else {
            return;
        };
        let names = known
            .lines()
            .filter_map(|name| name.strip_prefix("origin/"));
        let names = names.filter(|name| *name != "HEAD").map(str::to_owned);
        self.remote_branches = names.collect();
        self.update_rows(true, cx);
    }

    pub(super) fn remote_branches_received(
        &mut self,
        answer: Answer<GitOutput>,
        cx: &mut Cx<Self>,
    ) {
        self.is_fetching_branches = false;
        let Some(served) = output_or_none(answer) else {
            return;
        };
        let names = served
            .lines()
            .filter_map(|line| line.split_once("\trefs/heads/"));
        self.remote_branches = names.map(|(_, name)| name.to_owned()).collect();
        self.has_remote_branches = true;
        self.update_rows(true, cx);
    }

    /// Строк окошка видно сразу.
    fn page(&self, cx: &Cx<Self>) -> Rows<'static> {
        let count = self.branches.get(&()).map_or(0, |open| open.rows.len());
        let views = cx.views();
        let page =
            branches_anchor(&views)
                .zip(self.branches.get(&()))
                .map_or(1, |(board, open)| {
                    with_measuring_pen(cx.style(), cx.fonts(), |painter| {
                        open.layout(painter, board).rows()
                    })
                });

        Rows::Even { count, page }
    }

    /// Действие окошка из места `spot`.
    fn branch_act(&mut self, act: KeyAction, spot: HitSpot, cx: &mut Cx<Self>) {
        let Some(open) = self.branches.get(&()) else {
            return;
        };
        let (rows, now, number) = (self.page(cx), cx.now, open.number);
        match act {
            KeyAction::CommonCancel => _ = self.branches.remove(&(), cx),
            // Окошко другого вида открыло это действие: прежнее место открытия забыто.
            KeyAction::GitBranches | KeyAction::GitCheckout => {
                let cause = OpenCause {
                    action: Action::Key(act),
                    spot,
                };
                self.ask_branch(cause, act == KeyAction::GitCheckout, cx);
            }
            KeyAction::ListAccept | KeyAction::ListOpenAside | KeyAction::FindSelectFound => {
                self.submit(cx)
            }
            _ => {
                if let Some(row) = open.list.step(act, rows, false, |row| open.is_title(row)) {
                    if let Some(open) = self.branches.get_mut(&(), cx)
                        && row != open.list.selected()
                    {
                        open.list.select(row, rows, now);
                    }
                    return;
                }
                self.edit(cx, |field, cx| {
                    field.act_with_clipboard(act, move |pasted| VcsMsg::Pasted(number, pasted), cx)
                });
            }
        }
    }

    /// Правка поля; другое набранное - список заново.
    fn edit(
        &mut self,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut Field, &mut Cx<Self>) -> FieldOutcome,
    ) {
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
            self.update_rows(false, cx);
        }
    }

    pub(super) fn pasted(&mut self, number: u64, pasted: ClipboardRead, cx: &mut Cx<Self>) {
        match pasted {
            Ok(Some(clip)) if self.branches.get(&()).is_some_and(|it| it.number == number) => {
                self.edit(cx, |field, _| {
                    field.paste(&clip.text);

                    FieldOutcome::Edited
                });
            }
            Ok(_) => {}
            Err(error) => cx.send(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }

    /// Enter: окошко закрыто; просмотр выбранной (без неё - набранной) ветки или переход на
    /// выбранную.
    fn submit(&mut self, cx: &mut Cx<Self>) {
        let Some(open) = self.branches.remove(&(), cx) else {
            return;
        };
        let selected = open
            .selected_branch()
            .map(|(name, remote)| (name.to_owned(), remote));
        match (open.checkout, selected) {
            (true, Some((name, remote))) => self.checkout(name, remote, cx),
            (true, None) => {}
            (false, selected) => {
                let name = selected.map_or_else(|| open.field.text().to_owned(), |it| it.0);
                self.start_review(ReviewTarget::Branch(name), cx);
            }
        }
    }

    /// Проект - на ветку `name`; ветка origin (`remote`) сначала забирается и заводится локально.
    /// С правками в открытых текстах - отказ.
    fn checkout(&mut self, name: String, remote: bool, cx: &mut Cx<Self>) {
        if !pepe_lib::vcs::git::is_branch(&name) {
            return cx.send(StatusMsg::Show(Phrase::BadBranchName(&name).to_string()));
        }
        if crate::registry::edited(&cx.views()).next().is_some() {
            return cx.send(StatusMsg::Show(t(UiText::SaveBeforeBranch).into()));
        }
        let root = self.root.clone();
        let branch = name.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            system.checkout(&root, &branch, remote)
        });
        let query = query
            .must_finish()
            .indicator(WorkIndicator::SwitchingBranch)
            .in_slot(SWITCH);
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
        self.ask_local_branches(cx);
        self.recheck_everything(cx);
        let done = match answer {
            Answer::Cached(done) | Answer::Fresh(done) => done,
            Answer::Failed => Err(pepe_lib::infra::panics::NOTICE.to_owned()),
        };
        match done {
            Ok(()) => cx.send(StatusMsg::Done(Phrase::BranchIs(&name).to_string())),
            Err(error) => cx.send(StatusMsg::Fail(Phrase::NotSwitched(&error).to_string())),
        }
    }

    /// Рабочий каталог с веткой или запросом на слияние - отдельно от проекта, затем окно с ним.
    pub(super) fn start_review(&mut self, target: ReviewTarget, cx: &mut Cx<Self>) {
        if let ReviewTarget::Branch(name) = &target
            && !pepe_lib::vcs::git::is_branch(name)
        {
            return cx.send(StatusMsg::Show(Phrase::BadBranchName(&name).to_string()));
        }
        let root = self.has_project().then(|| self.root.clone());
        let query = Query::with_progress(WorkQueue::Git, move |system, step| {
            system.prepare_review(root.as_deref(), &target, step)
        });
        self.steps.insert((), super::CurrentStep(0), cx);
        let query = query
            .indicator(WorkIndicator::PreparingReview)
            .in_slot(VIEW);
        cx.query_with_progress(query, VcsMsg::Step, VcsMsg::Prepared);
    }

    pub(super) fn prepared(
        &mut self,
        answer: Answer<crate::system::PreparedReview>,
        cx: &mut Cx<Self>,
    ) {
        self.steps.remove(&(), cx);
        let prepared = match answer {
            Answer::Cached(prepared) | Answer::Fresh(prepared) => prepared,
            Answer::Failed => Err(pepe_lib::infra::panics::NOTICE.to_owned()),
        };
        let (root, base, label) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => return cx.send(StatusMsg::Fail(error)),
        };
        let query = Query::new(WorkQueue::Programs, move |system| {
            system.open_window(&root, base.as_deref(), Some(&label))
        });
        cx.query(query.in_slot(LAUNCH), VcsMsg::Launched);
    }

    pub(super) fn launched(&mut self, answer: Answer<Result<(), String>>, cx: &mut Cx<Self>) {
        if let Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) = answer {
            cx.send(StatusMsg::Fail(error));
        }
    }

    /// Нажатие в окошке.
    fn branch_press(&mut self, at: Point, (spot, clicks): (HitSpot, usize), cx: &mut Cx<Self>) {
        match spot {
            HitSpot::Row(row) => {
                if let Some(open) = self.branches.get_mut(&(), cx) {
                    open.list.select_without_scroll(row);
                }
                self.submit(cx);
            }
            HitSpot::Finder(FinderSpot::Find(FindSpot::Field(_))) => {
                let shift = cx
                    .read::<HeldModifiers>(&())
                    .is_some_and(|held| held.has(Mods::SHIFT));
                self.with_field_at(at, cx, |field, at, by| field.press(at, (clicks, shift), by));
                cx.capture_pointer(PointerCapture::FieldSelection);
            }
            _ => {}
        }
    }

    /// Указатель в точке `at` - полю.
    fn with_field_at(
        &mut self,
        at: Point,
        cx: &mut Cx<Self>,
        give: impl FnOnce(&mut Field, (f64, FieldLayout), (&pepe_ui::draw::Fonts, pepe_ui::draw::Scale)),
    ) {
        let views = cx.views();
        let Some((board, open)) = branches_anchor(&views).zip(self.branches.get(&())) else {
            return;
        };
        let spot = with_measuring_pen(cx.style(), cx.fonts(), |painter| {
            open.layout(painter, board).field(painter)
        });
        let (fonts, scale) = (cx.fonts(), cx.style().scale);
        if let Some(open) = self.branches.get_mut(&(), cx) {
            give(&mut open.field, (at.x, spot), (fonts, scale));
        }
    }

    fn branch_wheel(&mut self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let (rows, now) = (self.page(cx), cx.now);
        let line = cx.style().scale.size(24.0) as f64;
        if let Some(open) = self.branches.get_mut(&(), cx) {
            open.list.wheel(wheel, line, rows, now);
        }
    }

    pub(super) fn branch_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(act, hit_spot) => self.branch_act(act, hit_spot, cx),
            Input::Text(text) => self.edit(cx, |field, _| field.insert_typed(&text)),
            Input::Close => _ = self.branches.remove(&(), cx),
            Input::Pointer {
                at,
                button: Button::Left,
                spot,
                clicks,
            } => self.branch_press(at, (spot, clicks), cx),
            Input::Drag {
                at,
                spot: HitSpot::Finder(FinderSpot::Find(FindSpot::Field(_))),
                ..
            } => self.with_field_at(at, cx, Field::drag_selection),
            Input::Wheel { delta, phase, .. } => self.branch_wheel((delta, phase), cx),
            _ => {}
        }
    }

    pub(super) fn branch_under(
        &self,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let open = self.branches.get(&())?;
        let board = branches_anchor(views)?;
        let point = (at.x, at.y - board.top as f64);
        let list = (open.list.drawn_top(now), open.rows.len());
        let spot = with_measuring_pen(views.style(), views.fonts(), |painter| {
            open.layout(painter, board)
                .under(painter, point, list, |row| open.is_title(row))
        });

        Some(match spot {
            BranchesSpot::Line(row) => HitInfo {
                spot: HitSpot::Row(row),
                cursor_icon: CursorIcon::Pointer,
                click_group: (1, row),
                ..HitInfo::default()
            },
            BranchesSpot::Field => HitInfo {
                spot: HitSpot::Finder(FinderSpot::Find(FindSpot::Field(0))),
                cursor_icon: CursorIcon::Text,
                click_group: (2, 0),
                ..HitInfo::default()
            },
            BranchesSpot::Background | BranchesSpot::Outside => HitInfo::default(),
        })
    }

    pub(super) fn branch_paint(
        &self,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let (Some(open), Some(board)) = (self.branches.get(&()), branches_anchor(views)) else {
            return;
        };
        let current = |name: &str, remote: bool| {
            open.checkout && !remote && name == self.local_branches.current_branch
        };
        let lines: Vec<BranchLine> = (open.rows.iter())
            .map(|row| match row {
                Row::Title(title) => BranchLine::Group(title),
                Row::Branch {
                    name,
                    remote,
                    matched_letters: letters,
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
            top: open.list.drawn_top(now),
            selected: open.list.selected(),
            counter: &counter,
        };
        let hovered = match views.hovered_spot(&BRANCHES_AREA) {
            Some(HitSpot::Row(row)) => Some(row),
            _ => None,
        };
        let mut painter = Painter {
            out,
            style,
            fonts: views.fonts(),
        };
        let area = PixelRect {
            top: board.top,
            ..board.area
        };
        painter.part(area, |painter| {
            open.layout(painter, board).paint(painter, &view, hovered)
        });
    }

    pub(super) fn branch_due(&self, now: Instant) -> Option<Instant> {
        self.branches.get(&())?.list.animation_end(now)
    }
}
