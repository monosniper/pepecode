//! Git в окне: показывает ветку проекта в заголовке, раздаёт состояния файлов для цвета имён,
//! рисует авторов строк и подпись строки курсора. Команды git идут в очередь работ
//! `WorkQueue::Git`; её сохранённые ответы объявляет устаревшими только `Vcs`.

mod branch_actions;
mod branch_form;
mod branches;
mod changes;
mod lines;
mod link;
pub mod msg;
mod output;
mod project;
mod remote;
mod steps;
mod toasts;
pub mod view;
mod writes;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_lib::{
    infra::process::LOCAL_TIMEOUT,
    vcs::{
        git::{Blame, Blames},
        repository::Operation,
    },
};
use pepe_ui::draw::{DrawList, UiStyle, parts::Painter};

use crate::{
    diffs::msg::{DiffsMsg, HistoryOf, HistoryRequest},
    disk::msg::DiskEvent,
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, RedrawNeed, TrackedMap,
        TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{
            Button, CursorIcon, HitInfo, HitSpot, Input, PointerCapture, TooltipContent,
            TooltipText,
        },
        view::{
            Activity, Area, AreaId, AreaKey, AreaKind, AreaView, Place, PlaceId, PlaceView, Point,
            Rect, Window,
        },
        views_from_state,
        work::{Answer, RequestSlot, Subscription},
    },
    files::view::{FileDecorations, FileDecorationsView, PanelList, PanelTab, PanelTabView},
    panes::view::{pane_rect, text_area},
    status::{msg::StatusMsg, view::StatusInput},
    system::{GitOutput, System},
    texts::view::{Decorations, Viewport},
};
use branch_form::{BranchFormState, FORM_AREA};
use branches::{BRANCHES_AREA, Branches};
use changes::Changes;
use link::{REVIEW_LINK_AREA, ReviewLinkLine};
use msg::{LocalBranches, VcsMsg};
use output::{OUTPUT_AREA, Output};
use steps::{CurrentStep, STEPS_AREA};
use toasts::{TOASTS_AREA, Toasts};
use view::{
    AUTHORS_MAX, AUTHORS_MIN, AUTHORS_WIDTH, BlameColumn, BlameColumnView, BranchLabel,
    BranchLabelView, ComparedCommit, ComparedCommitView, DIVIDER_GRAB_WIDTH, Repository,
    RepositoryView, ReviewStep, STATUS_DELAY, blame_column_width,
};

use writes::{Purpose, RunningWrite, WaitingWrites};

const STATUS_DEADLINE: &str = "состояния файлов";
const SCROLL_DEADLINE: &str = "движение списка";
const STEPS_DEADLINE: &str = "кадр шага подготовки";

const STATUSES: RequestSlot = RequestSlot::new("status");
const LOCAL_BRANCHES: RequestSlot = RequestSlot::new("heads");
const REVIEWED: RequestSlot = RequestSlot::new("reviewed");
const REQUIREMENT_REQUEST: RequestSlot = RequestSlot::new("need");
const BLAME: &str = "blame";

/// Авторы строк текста, сдвинутые до ревизии `revision`.
struct LineInfo {
    revision: u64,
    /// Ревизия, с которой текст загружен с диска: у перечитанного она другая, и git спрашивают
    /// заново.
    loaded_revision: u64,
    /// `None` - git ещё не спрошен; пустой список - авторов у строк нет.
    blame: Option<Arc<Blames>>,
}

/// Что показывает окно просмотра: ревизия, с которой сравнивают, и название.
struct Review {
    base: String,
    label: Option<String>,
}

#[derive(Default)]
pub struct Vcs {
    /// Корень открытого проекта; пустой - проекта нет.
    root: PathBuf,
    review: Option<Review>,
    local_branches: LocalBranches,
    heading: TrackedMap<BranchLabelView>,
    file_decorations: TrackedMap<FileDecorationsView>,
    lines: TrackedMap<LineInfo>,
    blame_enabled: bool,
    /// Когда спросить состояния файлов.
    status_deadline: Option<Instant>,
    /// Номер последнего вопроса о состояниях: ответы на прежние не нужны.
    status_request: u64,
    /// Вопрос, установлена ли программа git, в этом проекте уже задан.
    git_requirement_asked: bool,
    focused: bool,
    /// Слежка за каталогами git проекта.
    git_watches: BTreeMap<PathBuf, Subscription>,
    blame_columns: TrackedMap<BlameColumnState>,
    branches: TrackedMap<Branches>,
    /// Ветки origin для окошка веток.
    remote_branches: Vec<String>,
    /// Список веток с сервера уже пришёл: известные локально его не заменяют.
    has_remote_branches: bool,
    is_fetching_branches: bool,
    /// Сколько раз открывали окошко веток и строку ссылки: по этому числу они получают номера.
    opened_count: u64,
    changes: TrackedMap<Changes>,
    /// Список изменённых файлов просят показать в панели, когда он придёт.
    show_list_pending: bool,
    /// Ширина колонки авторов, выбранная перетаскиванием; `None` - обычная.
    authors_width: Option<f32>,
    /// Идущий шаг подготовки окна просмотра.
    steps: TrackedMap<CurrentStep>,
    /// Строка ссылки на запрос в строке статуса.
    link: TrackedMap<ReviewLinkLine>,
    /// Сегмент "Изменения" в шапке панели файлов окна просмотра.
    changes_tab: TrackedMap<PanelTabView>,
    /// Идущая запись и те, что её ждут.
    running_write: TrackedMap<RunningWrite>,
    waiting_writes: WaitingWrites,
    /// Сколько записей началось: по этому числу они получают номера.
    write_count: u64,
    toasts: TrackedMap<Toasts>,
    /// Окошко с именем новой или прежней ветки.
    branch_form: TrackedMap<BranchFormState>,
    /// Окошко с выводом git.
    output: TrackedMap<Output>,
    /// Последний ответ git о состояниях файлов вместе с веткой и начатым действием.
    repository: TrackedMap<RepositoryView>,
    compared_commit: TrackedMap<ComparedCommitView>,
    /// В каталоге `.git` что-то сменилось, а о ветках ещё не спрошено.
    has_git_dir_changed: bool,
}

views_from_state! { Vcs {
    blame_columns: BlameColumnState[path: PathBuf] => {
        BlameColumn(path),
        Area(AreaKey { component: ComponentId::Vcs, area: AreaId::Blame(path) }),
        Place(PlaceId { area: AreaKey { component: ComponentId::Vcs, area: AreaId::Blame(path) }, .. })
            = column_place(path),
    }
    branches: Branches[id: ()] => {
        Area(BRANCHES_AREA),
        Place(PlaceId { area: BRANCHES_AREA, parent: BRANCHES_AREA }),
    }
    changes: Changes[id: ()] => {
        PanelList(ComponentId::Vcs),
        Area(AreaKey { component: ComponentId::Vcs, area: AreaId::PanelList }),
    }
    link: ReviewLinkLine[id: ()] => {
        StatusInput(ComponentId::Vcs),
        Area(REVIEW_LINK_AREA),
        Place(PlaceId { area: REVIEW_LINK_AREA, parent: REVIEW_LINK_AREA }),
    }
    steps: CurrentStep[id: ()] => {
        ReviewStep(id),
        Area(STEPS_AREA),
        Place(PlaceId { area: STEPS_AREA, parent: STEPS_AREA }),
    }
    running_write: RunningWrite[component: ComponentId] => { Activity(component) }
    toasts: Toasts[id: ()] => {
        Area(TOASTS_AREA),
        Place(PlaceId { area: TOASTS_AREA, parent: TOASTS_AREA }),
    }
    branch_form: BranchFormState[id: ()] => {
        Area(FORM_AREA),
        Place(PlaceId { area: FORM_AREA, parent: FORM_AREA }),
    }
    output: Output[id: ()] => {
        Area(OUTPUT_AREA),
        Place(PlaceId { area: OUTPUT_AREA, parent: OUTPUT_AREA }),
    }
    repository: RepositoryView[id: ()] => { Repository(id) }
    compared_commit: ComparedCommitView[id: ()] => { ComparedCommit(id) }
    changes_tab: PanelTabView[id: ()] => { PanelTab(ComponentId::Vcs) }
    heading: BranchLabelView[id: ()] => { BranchLabel(id) }
    file_decorations: FileDecorationsView[id: ComponentId] => { FileDecorations(id) }
    lines: LineInfo[path: PathBuf] => { Decorations((ComponentId::Vcs, path)) }
} }

impl ComputeView<BranchLabel> for BranchLabelView {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> BranchLabelView {
        self.clone()
    }
}

impl ComputeView<Repository> for RepositoryView {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> RepositoryView {
        self.clone()
    }
}

impl ComputeView<ComparedCommit> for ComparedCommitView {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> ComparedCommitView {
        self.clone()
    }
}

impl ComputeView<PanelTab> for PanelTabView {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PanelTabView {
        self.clone()
    }
}

impl ComputeView<FileDecorations> for FileDecorationsView {
    fn compute_view(&self, _: &ComponentId, _: &mut TrackingReader) -> FileDecorationsView {
        self.clone()
    }
}

struct BlameColumnState(f32);

fn column_area(path: PathBuf) -> AreaKey {
    AreaKey {
        component: ComponentId::Vcs,
        area: AreaId::Blame(path),
    }
}

/// Место колонки: слева от текста, который `Panes` для неё подвинул. Место задаёт она сама, и
/// половина полосы перетаскивания в нём лежит над текстом.
fn column_place(path: PathBuf) -> PlaceId {
    let area = column_area(path);

    PlaceId {
        parent: area.clone(),
        area,
    }
}

impl ComputeView<BlameColumn> for BlameColumnState {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> BlameColumnView {
        BlameColumnView { width: self.0 }
    }
}

impl ComputeView<Area> for BlameColumnState {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Pane)
    }
}

impl ComputeView<Place> for BlameColumnState {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> PlaceView {
        let pane_width = pane_rect(path, views).map(|rect| rect.width);
        let text_rect = views
            .place(&text_area(path.clone()))
            .map(|(_, place)| place.rect);
        let (Some(pane_width), Some(text_rect)) = (pane_width, text_rect) else {
            return PlaceView::default();
        };
        let column = BlameColumnView { width: self.0 };
        let ui = views.style().scale.ui;
        let width = blame_column_width(column, ui, pane_width) as f64;
        let grab_width = f64::from(DIVIDER_GRAB_WIDTH * ui);

        Rect::new(
            text_rect.x - width,
            text_rect.y,
            width + grab_width,
            text_rect.height,
        )
        .into()
    }
}

/// Вывод команды git; `None`, если она не удалась (каталог вне репозитория, программы нет, вышел
/// срок).
fn git_output(system: &dyn System, dir: &Path, arguments: &[&str]) -> GitOutput {
    GitOutput(system.git(dir, arguments, LOCAL_TIMEOUT).ok())
}

/// Вывод git; `None`, если команда не удалась или работа не исполнена.
fn output_or_none(answer: Answer<GitOutput>) -> Option<String> {
    match answer {
        Answer::Cached(GitOutput(output)) | Answer::Fresh(GitOutput(output)) => output,
        Answer::Failed => None,
    }
}

impl Vcs {
    /// Оставляет колонку авторов одному тексту - показанному в активной панели, если колонка
    /// включена и авторы его строк известны.
    fn update_blame_columns(&mut self, cx: &mut Cx<Self>) {
        let shown_path = Self::shown_path(cx).filter(|path| {
            let blame = self.lines.get(path).and_then(|it| it.blame.as_ref());

            self.blame_enabled && blame.is_some_and(|it| !it.is_empty())
        });
        for path in self.blame_columns.ids() {
            if Some(&path) != shown_path.as_ref() {
                self.blame_columns.remove(&path, cx);
            }
        }
        if let Some(path) = shown_path
            && self.blame_columns.get(&path).is_none()
        {
            self.blame_columns
                .insert(path, BlameColumnState(self.column_width()), cx);
        }
    }

    /// Ширина колонки авторов при масштабе 1.
    fn column_width(&self) -> f32 {
        self.authors_width.unwrap_or(AUTHORS_WIDTH)
    }

    /// Двигает границу колонки авторов текста `path` в точку окна `x`, не дальше её пределов.
    fn drag_column(&mut self, path: &PathBuf, x: f64, cx: &mut Cx<Self>) {
        let Some((_, place)) = cx.views().place(&column_area(path.clone())) else {
            return;
        };
        let dragged_width = ((x - place.rect.x) / f64::from(cx.style().scale.ui)) as f32;
        let width = dragged_width.clamp(AUTHORS_MIN, AUTHORS_MAX);
        self.authors_width = Some(width);
        if let Some(column) = self.blame_columns.get_mut(path, cx) {
            column.0 = width;
        }
    }

    /// Полоса у правого края колонки, за которую её тянут.
    fn column_hit_test(&self, path: &PathBuf, at: Point, views: &ViewReader) -> HitInfo {
        let place = views.place(&column_area(path.clone()));
        let grab_width = f64::from(DIVIDER_GRAB_WIDTH * views.style().scale.ui);
        match place {
            Some((_, place)) if at.x >= place.rect.x + place.rect.width - 2.0 * grab_width => {
                HitInfo {
                    spot: HitSpot::BlameDivider,
                    cursor_icon: CursorIcon::EwResize,
                    ..HitInfo::default()
                }
            }
            Some((_, place)) => {
                let line = self.blamed_line(path, at.y - place.rect.y, views);

                line.map_or_else(HitInfo::default, |(line, row_top, blame)| HitInfo {
                    spot: HitSpot::BlamedLine(line),
                    cursor_icon: CursorIcon::Pointer,
                    tooltip: Some(TooltipContent {
                        text: TooltipText::Text(
                            format!("{}, {} · {}", blame.author, blame.date(), blame.summary)
                                .into(),
                        ),
                        anchor: Rect::new(
                            place.rect.x,
                            place.rect.y + f64::from(row_top),
                            place.rect.width,
                            views.style().line() as f64,
                        ),
                    }),
                    ..HitInfo::default()
                })
            }
            None => HitInfo::default(),
        }
    }

    /// Строка колонки авторов на высоте `y`, у которой подписан автор, и верх её ряда.
    fn blamed_line(
        &self,
        path: &PathBuf,
        y: f64,
        views: &ViewReader,
    ) -> Option<(usize, i32, Arc<Blame>)> {
        let line_height = views.style().line() as i32;
        let rows = &views.read::<Viewport>(path)?.rows;
        let row = (rows.iter())
            .find(|row| (row.top..row.top + line_height).contains(&(y.floor() as i32)))?;
        let blames = self.lines.get(path)?.blame.as_ref()?;

        Some((row.line, row.top, blames.get(row.line)?.clone()?))
    }
}

impl Component for Vcs {
    const ID: ComponentId = ComponentId::Vcs;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Project,
        ViewTypeId::Window,
        ViewTypeId::Text,
        ViewTypeId::ShownFiles,
    ];
    type Msg = VcsMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: VcsMsg, cx: &mut Cx<Self>) {
        match msg {
            VcsMsg::Wheel(wheel) => self.change_wheel(wheel, cx),
            VcsMsg::ReviewWindow { base, label } => {
                self.review = Some(Review { base, label });
                self.publish_heading(cx);
                self.publish_compared_commit(cx);
                self.review_files(cx);
            }
            VcsMsg::ChangedFilesListed(answer) => self.changed_files_received(answer, cx),
            VcsMsg::Blame => {
                self.blame_enabled = !self.blame_enabled;
                self.ask_shown_blame(cx);
            }
            VcsMsg::PickCommit(hash) => self.apply_commit(Operation::CherryPick, hash, cx),
            VcsMsg::RevertCommit(hash) => self.apply_commit(Operation::Revert, hash, cx),
            VcsMsg::LocalBranches(Answer::Cached(branches) | Answer::Fresh(branches)) => {
                self.local_branches_received(branches, cx)
            }
            VcsMsg::LocalBranches(Answer::Failed) => {}
            VcsMsg::Statuses(request, answer) => self.statuses_received(request, answer, cx),
            VcsMsg::Blamed {
                path,
                revision,
                answer,
            } => self.blame_received(path, revision, answer, cx),
            VcsMsg::GitDirChanged(watch_event) => self.git_dir_changed(watch_event, cx),
            VcsMsg::RequirementAnswered(reply) => self.requirement_answered(reply, cx),
            VcsMsg::OpenReview if self.review.is_none() => self.toggle_link(cx),
            VcsMsg::OpenReview => {
                self.show_list_pending = true;
                self.review_files(cx);
            }
            VcsMsg::LinkPasted(number, pasted) => self.link_pasted(number, pasted, cx),
            VcsMsg::OpenBranches(cause) => self.toggle_branches(cause, cx),
            VcsMsg::BranchMenuChosen(branch, chosen) => {
                self.branch_menu_chosen(branch, chosen, cx);
            }
            VcsMsg::AskAbort => self.ask_abort(cx),
            VcsMsg::BranchCompared(answer) => self.branch_compared(answer, cx),
            VcsMsg::BaseChosen(bases, reply) => self.base_chosen(&bases, reply, cx),
            VcsMsg::BranchAnswered(subject, reply) => self.branch_answered(subject, reply, cx),
            VcsMsg::DeletionChecked(name, answer) => self.deletion_checked(name, answer, cx),
            VcsMsg::KnownRemoteBranches(answer) => self.known_branches_received(answer, cx),
            VcsMsg::RemoteBranches(answer) => self.remote_branches_received(answer, cx),
            VcsMsg::Write(write, responder) => {
                self.enqueue(write, Purpose::Asked(responder), cx);
            }
            VcsMsg::WriteWithdrawn(id) => self.write_withdrawn(id),
            VcsMsg::WriteProgress(number, percent) => self.write_progress(number, percent, cx),
            VcsMsg::WriteFinished(number, answer) => self.write_finished(number, answer, cx),
            VcsMsg::StopWrite => self.stop_write(cx),
            VcsMsg::ShowOutput(state) => self.show_output(state, cx),
            VcsMsg::Push => self.plan_push(cx),
            VcsMsg::PushPlanned(answer) => self.push_planned(answer, cx),
            VcsMsg::Update => self.update_branch(cx),
            VcsMsg::RemoteAnswered(subject, reply) => self.remote_answered(subject, reply, cx),
            VcsMsg::ServerCommits(answer) => self.server_commits_received(answer, cx),
            VcsMsg::LinkOpened(Answer::Cached(Err(error)) | Answer::Fresh(Err(error))) => {
                cx.send(StatusMsg::Fail(error));
            }
            VcsMsg::LinkOpened(_) => {}
            VcsMsg::Step(step) => {
                if let Some(steps) = self.steps.get_mut(&(), cx) {
                    steps.0 = step;
                }
            }
            VcsMsg::Prepared(answer) => self.prepared(answer, cx),
            VcsMsg::Launched(answer) => self.launched(answer, cx),
            VcsMsg::Pasted(number, pasted) => self.text_pasted(number, pasted, cx),
        }
        self.update_blame_columns(cx);
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Disk(DiskEvent::Changed { paths, moved, all }) => {
                // Появление или пропажа файла могли изменить всё, что git знает о проекте.
                self.outdate(paths, *all || !moved.is_empty(), cx);
                if *all {
                    self.ask_local_branches(cx);
                }
            }
            Event::Disk(DiskEvent::Written {
                path,
                failure: None,
            }) => self.text_written(path, cx),
            _ => {}
        }
        self.update_blame_columns(cx);
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match (area, input) {
            (AreaId::InputLine, input) => self.branch_input(input, cx),
            (AreaId::PanelList, input) => self.change_input(input, cx),
            (AreaId::Status, input) => self.link_input(input, cx),
            (AreaId::Toasts, input) => self.toast_input(input, cx),
            (AreaId::GitOutput, input) => self.output_input(input, cx),
            (AreaId::Modal, input) => self.form_input(input, cx),
            (
                AreaId::Blame(_),
                Input::Pointer {
                    button: Button::Left,
                    spot: HitSpot::BlameDivider,
                    ..
                },
            ) => cx.capture_pointer(PointerCapture::Drag),
            (
                AreaId::Blame(path),
                Input::Pointer {
                    button: Button::Left,
                    spot: HitSpot::BlamedLine(line),
                    ..
                },
            ) => cx.send(DiffsMsg::ShowHistory(HistoryRequest {
                path: Some(path.clone()),
                of: HistoryOf::Line(line),
            })),
            (
                AreaId::Blame(path),
                Input::Drag {
                    at,
                    spot: HitSpot::BlameDivider,
                    ..
                },
            ) => self.drag_column(path, at.x, cx),
            _ => {}
        }
    }

    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        match area {
            AreaId::InputLine => self.branch_hit_test(at, now, views),
            AreaId::PanelList => Some(self.change_hit_test(at, now, views)),
            AreaId::Status => self.link_hit_test(at, views),
            AreaId::Toasts => self.toast_hit_test(at, views),
            AreaId::GitOutput => self.output_hit_test(at, views),
            AreaId::Modal => self.form_hit_test(at, views),
            AreaId::Blame(path) => Some(self.column_hit_test(path, at, views)),
            _ => None,
        }
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        let AreaId::Blame(path) = area else {
            match area {
                AreaId::InputLine => self.branch_paint(now, (style, views), out),
                AreaId::PanelList => self.change_paint(now, (style, views), out),
                AreaId::InfoPopup => self.steps_paint(rect, now, (style, views), out),
                AreaId::Toasts => self.toast_paint(rect, now, (style, views), out),
                AreaId::GitOutput => self.output_paint(rect, now, (style, views), out),
                AreaId::Modal => self.form_paint(rect, now, (style, views), out),
                _ => {}
            }
            return;
        };
        let blames = self.lines.get(path).and_then(|it| it.blame.as_ref());
        let (Some(blames), Some(viewport)) = (blames, views.read::<Viewport>(path)) else {
            return;
        };
        let rows = viewport
            .rows
            .iter()
            .map(|row| (row.top, row.line, row.row_in_line == 0));
        let mut painter = Painter {
            out,
            style,
            fonts: views.fonts(),
        };
        let hovered_line = match views.hovered_spot(&column_area(path.clone())) {
            Some(HitSpot::BlamedLine(line)) => Some(line),
            _ => None,
        };
        // Правее колонки, над текстом, лежит только полоса перетаскивания.
        let grab_width = f64::from(DIVIDER_GRAB_WIDTH * style.scale.ui);
        let column_area = Rect::new(rect.x, rect.y, rect.width - grab_width, rect.height).area();
        painter.part(column_area, |painter| {
            painter.authors(column_area, style.line(), (blames, hovered_line), rows)
        });
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Project(()) => self.project_changed(cx),
            // Окно получило фокус: в репозитории могли что-то сделать вне редактора.
            ViewId::Window(()) => {
                let focused = cx.read::<Window>(&()).is_some_and(|window| window.focused);
                if focused && !std::mem::replace(&mut self.focused, focused) {
                    self.ask_local_branches(cx);
                    self.schedule_statuses(cx);
                }
                self.focused = focused;
            }
            ViewId::Text(path) => self.text_changed(path, cx),
            ViewId::ShownFiles(()) => self.ask_shown_blame(cx),
            _ => {}
        }
        self.update_blame_columns(cx);
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self.status_deadline.is_some_and(|at| at <= cx.now) {
            self.ask_statuses(cx);
        }
    }

    /// Когда спросить состояния файлов или нарисовать следующий кадр: плавной прокрутки списка либо
    /// значка идущего шага подготовки.
    fn next_deadline(&self, now: Instant, views: &ViewReader) -> Option<Deadline> {
        let scroll_end = (self.branch_deadline(now))
            .or(self.change_deadline(now))
            .or(self.output_deadline(now));
        let scroll = scroll_end.map(|at| Deadline {
            at,
            redraw: RedrawNeed::UntilDeadline,
            name: SCROLL_DEADLINE,
        });
        let status = self.status_deadline.map(|at| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name: STATUS_DEADLINE,
        });
        let steps = self.steps_deadline(now, views).map(|at| Deadline {
            at,
            redraw: RedrawNeed::AtDeadline,
            name: STEPS_DEADLINE,
        });

        Deadline::nearest([scroll, status, steps])
    }

    /// Сбрасывает отложенный вопрос, окошки и ждущие записи. Ветки, корень, сведения о строках,
    /// состояния файлов, слежка и уведомления остаются, а идущая запись доживает до конца.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Vcs {
            root: std::mem::take(&mut self.root),
            review: self.review.take(),
            local_branches: std::mem::take(&mut self.local_branches),
            heading: std::mem::take(&mut self.heading),
            changes_tab: std::mem::take(&mut self.changes_tab),
            file_decorations: std::mem::take(&mut self.file_decorations),
            lines: std::mem::take(&mut self.lines),
            blame_columns: std::mem::take(&mut self.blame_columns),
            blame_enabled: self.blame_enabled,
            status_request: self.status_request,
            git_requirement_asked: self.git_requirement_asked,
            focused: self.focused,
            git_watches: std::mem::take(&mut self.git_watches),
            remote_branches: std::mem::take(&mut self.remote_branches),
            opened_count: self.opened_count,
            authors_width: self.authors_width,
            steps: std::mem::take(&mut self.steps),
            running_write: std::mem::take(&mut self.running_write),
            write_count: self.write_count,
            toasts: std::mem::take(&mut self.toasts),
            repository: std::mem::take(&mut self.repository),
            compared_commit: std::mem::take(&mut self.compared_commit),
            ..Vcs::default()
        };
        self.schedule_statuses(cx);
    }
}
