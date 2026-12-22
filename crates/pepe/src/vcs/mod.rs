//! Git: ветка проекта в заголовке, состояния файлов для цвета имён, авторы строк и подпись
//! строки курсора. Команды git - очередь работ `WorkQueue::Git`, её кэш объявляет устаревшим только `Vcs`.

mod branches;
mod changes;
mod lines;
mod link;
pub mod msg;
mod project;
mod steps;
pub mod view;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_lib::{infra::process::LOCAL_TIMEOUT, vcs::git::Blames};
use pepe_ui::draw::{DrawList, UiStyle, parts::Painter};

use crate::files::view::{FileDecorations, FileDecorationsView};
use crate::{
    disk::msg::DiskEvent,
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, RedrawNeed, TrackedMap,
        TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{Button, CursorIcon, HitInfo, HitSpot, Input, PointerCapture},
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, Place, PlaceId, PlaceView, Point, Rect,
            Window,
        },
        views_from_state,
        work::{Answer, RequestSlot, Subscription},
    },
    files::view::{PanelList, PanelTab, PanelTabView},
    layout::view::WindowLayout,
    panes::view::{ShownFiles, text_area},
    status::view::StatusInput,
    system::{GitOutput, System},
    texts::view::{Decorations, Viewport},
};
use branches::{BRANCHES_AREA, Branches};
use changes::Changes;
use link::{REVIEW_LINK_AREA, ReviewLinkLine};
use msg::{LocalBranches, VcsMsg};
use steps::{CurrentStep, STEPS_AREA};
use view::{
    BlameColumn, BlameColumnView, BranchLabel, BranchLabelView, ReviewStep, blame_column_width,
};

/// Изменения подряд за это время - один вопрос о состояниях файлов.
const STATUS_DELAY: Duration = Duration::from_millis(300);
const STATUS_DEADLINE: &str = "состояния файлов";
const SCROLL_DEADLINE: &str = "движение списка";
const STEPS_DEADLINE: &str = "кадр шага подготовки";

const STATUSES: RequestSlot = RequestSlot::new("status");
const LOCAL_BRANCHES: RequestSlot = RequestSlot::new("heads");
const REVIEWED: RequestSlot = RequestSlot::new("reviewed");
const REQUIREMENT_REQUEST: RequestSlot = RequestSlot::new("need");
const BLAME: &str = "blame";
const DIFF: &str = "diff";

/// Сведения git о тексте: авторы строк и изменённые строки, сдвинутые до ревизии `revision`.
struct LineInfo {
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
    local_branches: LocalBranches,
    heading: TrackedMap<BranchLabelView>,
    names: TrackedMap<FileDecorationsView>,
    lines: TrackedMap<LineInfo>,
    /// Колонка авторов строк включена.
    blame_enabled: bool,
    /// Когда спросить состояния файлов.
    status_due: Option<Instant>,
    /// Номер последнего вопроса о состояниях: ответы на прежние не нужны.
    status_asked: u64,
    /// Вопрос о программе git в этом проекте задан.
    need_asked: bool,
    focused: bool,
    /// Слежка за каталогом `.git` проекта.
    watch: Option<Subscription>,
    /// Тексты, о чьих изменённых строках git спрошен.
    diffed: BTreeSet<PathBuf>,
    columns: TrackedMap<BlameColumnState>,
    branches: TrackedMap<Branches>,
    /// Ветки origin для окошка веток.
    remote_branches: Vec<String>,
    /// Ветки с сервера пришли этому окошку: известные локально их не заменяют.
    has_remote_branches: bool,
    /// Идёт чтение веток с сервера.
    is_fetching_branches: bool,
    /// Сколько окошек веток и строк ссылки открыто за всё время.
    opened: u64,
    changes: TrackedMap<Changes>,
    /// Файлы просмотра просили показать списком.
    show_list_pending: bool,
    /// Ширина колонки авторов, которую дотянули; `None` - обычная.
    authors: Option<f32>,
    /// Идущий шаг подготовки окна просмотра.
    steps: TrackedMap<CurrentStep>,
    /// Строка ссылки на запрос в строке статуса.
    link: TrackedMap<ReviewLinkLine>,
    /// Сегмент "Изменения" в шапке панели файлов окна просмотра.
    segment: TrackedMap<PanelTabView>,
}

views_from_state! { Vcs {
    columns: BlameColumnState[path: PathBuf] => {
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
    segment: PanelTabView[id: ()] => { PanelTab(ComponentId::Vcs) }
    heading: BranchLabelView[id: ()] => { BranchLabel(id) }
    names: FileDecorationsView[id: ComponentId] => { FileDecorations(id) }
    lines: LineInfo[path: PathBuf] => { Decorations((ComponentId::Vcs, path)) }
} }

impl ComputeView<BranchLabel> for BranchLabelView {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> BranchLabelView {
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

/// Ширина колонки авторов при масштабе 1 и пределы, в которых её тянут.
const AUTHORS_WIDTH: f32 = 160.0;
const AUTHORS_MIN: f32 = 80.0;
const AUTHORS_MAX: f32 = 600.0;
/// Место перетаскивания при масштабе 1 - по столько по обе стороны правого края колонки: половина
/// зазора между страницами панелей. Место колонки берёт и его половину над текстом.
const DIVIDER_GRAB_WIDTH: f32 = 3.0;

/// Колонка авторов строк показанного текста: её ширина при масштабе 1.
struct BlameColumnState(f32);

fn column_area(path: PathBuf) -> AreaKey {
    AreaKey {
        component: ComponentId::Vcs,
        area: AreaId::Blame(path),
    }
}

/// Место колонки ставит себе она сама - слева от текста, который `Panes` для неё подвинул, и
/// половина места перетаскивания над текстом.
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
        let shown = views.read::<ShownFiles>(&()).cloned();
        let side = shown.and_then(|it| it.shown.iter().position(|it| it.as_ref() == Some(path)));
        let room = side
            .zip(views.read::<WindowLayout>(&()))
            .map(|(side, rooms)| rooms.columns[side].width);
        let text = views
            .place(&text_area(path.clone()))
            .map(|(_, place)| place.rect);
        let (Some(room), Some(text)) = (room, text) else {
            return PlaceView::default();
        };
        let authors = BlameColumnView { width: self.0 };
        let ui = views.style().scale.ui;
        let width = blame_column_width(authors, ui, room) as f64;
        let grab_width = f64::from(DIVIDER_GRAB_WIDTH * ui);

        Rect::new(text.x - width, text.y, width + grab_width, text.height).into()
    }
}

/// Вывод команды git; отказ - пустой: каталог вне репозитория, программы нет.
fn git_output(system: &dyn System, dir: &Path, arguments: &[&str]) -> GitOutput {
    GitOutput(Some(
        system
            .git(dir, arguments, LOCAL_TIMEOUT)
            .unwrap_or_default(),
    ))
}

/// Ответ git; отказ очереди работ - пусто.
fn output_or_empty(answer: Answer<GitOutput>) -> String {
    match answer {
        Answer::Cached(GitOutput(said)) | Answer::Fresh(GitOutput(said)) => {
            said.unwrap_or_default()
        }
        Answer::Failed => String::new(),
    }
}

impl Vcs {
    /// Колонка авторов - у показанного текста активной панели, пока она включена и у его
    /// строк есть авторы.
    fn columns(&mut self, cx: &mut Cx<Self>) {
        let shown = Self::shown(cx).filter(|path| {
            let blame = self.lines.get(path).and_then(|it| it.blame.as_ref());

            self.blame_enabled && blame.is_some_and(|it| !it.is_empty())
        });
        for path in self.columns.ids() {
            if Some(&path) != shown.as_ref() {
                self.columns.remove(&path, cx);
            }
        }
        if let Some(path) = shown
            && self.columns.get(&path).is_none()
        {
            self.columns
                .insert(path, BlameColumnState(self.width()), cx);
        }
    }

    /// Ширина колонки авторов при масштабе 1.
    fn width(&self) -> f32 {
        self.authors.unwrap_or(AUTHORS_WIDTH)
    }

    /// Граница колонки авторов `path` - к точке окна `x`, в своих пределах.
    fn drag_column(&mut self, path: &PathBuf, x: f64, cx: &mut Cx<Self>) {
        let Some((_, place)) = cx.views().place(&column_area(path.clone())) else {
            return;
        };
        let width = ((x - place.rect.x) / f64::from(cx.style().scale.ui)) as f32;
        let width = width.clamp(AUTHORS_MIN, AUTHORS_MAX);
        self.authors = Some(width);
        if let Some(column) = self.columns.get_mut(path, cx) {
            column.0 = width;
        }
    }

    /// Место перетаскивания по обе стороны правого края колонки.
    fn column_under(path: &Path, at: Point, views: &ViewReader) -> HitInfo {
        let place = views.place(&column_area(path.to_owned()));
        let grab_width = f64::from(DIVIDER_GRAB_WIDTH * views.style().scale.ui);
        match place {
            Some((_, place)) if at.x >= place.rect.x + place.rect.width - 2.0 * grab_width => {
                HitInfo {
                    spot: HitSpot::BlameDivider,
                    cursor_icon: CursorIcon::EwResize,
                    ..HitInfo::default()
                }
            }
            _ => HitInfo::default(),
        }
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
                self.review_files(cx);
            }
            VcsMsg::ChangedFilesListed(answer) => self.reviewed(answer, cx),
            VcsMsg::Blame => {
                self.blame_enabled = !self.blame_enabled;
                self.blame_shown(cx);
            }
            VcsMsg::LocalBranches(Answer::Cached(heads) | Answer::Fresh(heads)) => {
                self.local_branches_received(heads, cx)
            }
            VcsMsg::LocalBranches(Answer::Failed) => {}
            VcsMsg::Statuses(asked, answer) => self.statuses(asked, answer, cx),
            VcsMsg::Blamed {
                path,
                revision,
                answer,
            } => self.blamed(path, revision, answer, cx),
            VcsMsg::GitDirChanged(watched) => self.git_dir_changed(watched, cx),
            VcsMsg::Diffed {
                path,
                revision,
                answer,
            } => self.diffed(path, revision, answer, cx),
            VcsMsg::Jump(step) => self.jump(step, cx),
            VcsMsg::RequirementAnswered(reply) => self.needed(reply, cx),
            VcsMsg::OpenReview if self.review.is_none() => self.ask_link(cx),
            VcsMsg::OpenReview => {
                self.show_list_pending = true;
                self.review_files(cx);
            }
            VcsMsg::LinkPasted(number, pasted) => self.linked(number, pasted, cx),
            VcsMsg::OpenBranches {
                origin: cause,
                checkout,
            } => self.ask_branch(cause, checkout, cx),
            VcsMsg::KnownRemoteBranches(answer) => self.known_branches_received(answer, cx),
            VcsMsg::RemoteBranches(answer) => self.remote_branches_received(answer, cx),
            VcsMsg::Switched { name, answer } => self.switched(&name, answer, cx),
            VcsMsg::Step(step) => {
                if let Some(steps) = self.steps.get_mut(&(), cx) {
                    steps.0 = step;
                }
            }
            VcsMsg::Prepared(answer) => self.prepared(answer, cx),
            VcsMsg::Launched(answer) => self.launched(answer, cx),
            VcsMsg::Pasted(number, pasted) => self.pasted(number, pasted, cx),
        }
        self.columns(cx);
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Disk(DiskEvent::Changed { paths, moved, all }) => {
                // Файл появился или пропал - могло смениться всё, что знает git о проекте.
                self.outdate(paths, *all || !moved.is_empty(), cx);
                if *all {
                    self.ask_local_branches(cx);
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

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match (area, input) {
            (AreaId::InputLine, input) => self.branch_input(input, cx),
            (AreaId::PanelList, input) => self.change_input(input, cx),
            (AreaId::Status, input) => self.link_input(input, cx),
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
            AreaId::InputLine => self.branch_under(at, now, views),
            AreaId::PanelList => Some(self.change_under(at, now, views)),
            AreaId::Status => self.link_under(at, views),
            AreaId::Blame(path) => Some(Self::column_under(path, at, views)),
            _ => None,
        }
    }

    /// Окошко веток; колонка авторов - по ряду видимого текста.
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
        // Над текстом - только место перетаскивания.
        let grab_width = f64::from(DIVIDER_GRAB_WIDTH * style.scale.ui);
        let area = Rect::new(rect.x, rect.y, rect.width - grab_width, rect.height).area();
        painter.part(area, |painter| {
            painter.authors(area, style.line(), blames, rows)
        });
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Project(()) => self.project(cx),
            // Окно получило фокус: в git могли что-то сделать вне редактора.
            ViewId::Window(()) => {
                let focused = cx.read::<Window>(&()).is_some_and(|window| window.focused);
                if focused && !std::mem::replace(&mut self.focused, focused) {
                    self.ask_local_branches(cx);
                    self.status_soon(cx);
                }
                self.focused = focused;
            }
            ViewId::Text(path) => self.follow(path, cx),
            ViewId::ShownFiles(()) => self.blame_shown(cx),
            _ => {}
        }
        self.columns(cx);
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self.status_due.is_some_and(|at| at <= cx.now) {
            self.ask_statuses(cx);
        }
    }

    /// Вопрос о состояниях файлов; список окошка веток плавно прокручивается и значок шага
    /// подготовки вращается - кадры.
    fn next_deadline(&self, now: Instant, views: &ViewReader) -> Option<Deadline> {
        let glide = self.branch_due(now).or(self.change_due(now));
        let glide = glide.map(|at| Deadline {
            at,
            redraw: RedrawNeed::UntilDeadline,
            name: SCROLL_DEADLINE,
        });
        let status = self.status_due.map(|at| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name: STATUS_DEADLINE,
        });
        let steps = self.steps_due(now, views).map(|at| Deadline {
            at,
            redraw: RedrawNeed::AtDeadline,
            name: STEPS_DEADLINE,
        });

        glide.or_else(|| {
            [status, steps]
                .into_iter()
                .flatten()
                .min_by_key(|due| due.at)
        })
    }

    /// Ветки, корень, сведения о строках, состояния и слежка остаются; отложенный вопрос и окошко
    /// веток - нет.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Vcs {
            root: std::mem::take(&mut self.root),
            review: self.review.take(),
            local_branches: std::mem::take(&mut self.local_branches),
            heading: std::mem::take(&mut self.heading),
            segment: std::mem::take(&mut self.segment),
            names: std::mem::take(&mut self.names),
            lines: std::mem::take(&mut self.lines),
            columns: std::mem::take(&mut self.columns),
            blame_enabled: self.blame_enabled,
            status_asked: self.status_asked,
            need_asked: self.need_asked,
            focused: self.focused,
            watch: self.watch.take(),
            remote_branches: std::mem::take(&mut self.remote_branches),
            opened: self.opened,
            authors: self.authors,
            steps: std::mem::take(&mut self.steps),
            ..Vcs::default()
        };
        self.status_soon(cx);
    }
}
