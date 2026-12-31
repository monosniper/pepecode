//! Git в окне: показывает ветку проекта в заголовке, раздаёт состояния файлов для цвета имён,
//! рисует авторов строк и подпись строки курсора. Команды git идут в очередь работ
//! `WorkQueue::Git`; её сохранённые ответы объявляет устаревшими только `Vcs`.

mod branch_actions;
mod branch_form;
mod branches;
mod freshness;
mod lfs;
mod lines;
pub mod msg;
mod offers;
mod project;
mod remote;
mod request_panel;
mod request_restore;
mod requests;
mod review;
mod submodules;
mod title_anchor;
mod unfinished;
pub mod view;
mod writes;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_lib::{
    infra::process::LOCAL_TIMEOUT,
    vcs::{
        git::{Blame, Blames},
        merge_requests::PreparedRequest,
        remotes::RemoteBranch,
        repository::Operation,
        status::StatusEntry,
    },
};
use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        parts::{AuthorRow, Painter},
    },
    text::UiText,
};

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
            Area, AreaId, AreaKey, AreaKind, AreaView, Place, PlaceId, PlaceView, Point, Rect,
            Window, Works,
        },
        views_from_state,
        work::{Answer, RequestSlot, Subscription},
    },
    files::view::{FileDecorations, FileDecorationsView, PanelList, PanelTab, PanelTabView},
    panes::view::{pane_rect, text_area},
    status::{
        msg::{Offers, StatusEvent},
        view::{StatusParts, StatusSubject},
    },
    system::{GitAnswer, System},
    texts::view::{Decorations, Viewport},
};
use branch_actions::BranchSwitch;
use branch_form::{BranchFormState, FORM_AREA};
use branches::{BRANCHES_AREA, Branches};
use freshness::Freshness;
use lfs::{FoundLfsPointers, Pull};
use msg::{BranchChange, LocalBranches, RemoteAction, VcsMsg};
use offers::Offer;
use request_panel::RequestPanel;
use requests::{REQUESTS_AREA, Requests};
use review::Review;
use view::{
    AUTHORS_MAX, AUTHORS_MIN, AUTHORS_WIDTH, AuthorsColumn, BlameColumn, BlameColumnView,
    BranchLabel, BranchLabelView, CommittedFile, ComparedCommit, ComparedCommitView,
    DIVIDER_GRAB_WIDTH, LfsPointers, LfsPull, OpenedRequest, Repository, RepositoryView,
    RunningGitWrite, STATUS_DELAY, blame_column_width, compared_commit_of,
};

use writes::{Purpose, RunningWrite, WaitingWrites};

const STATUS_DEADLINE: &str = "состояния файлов";
const SCROLL_DEADLINE: &str = "движение списка";
const REQUEST_CHECK_DEADLINE: &str = "проверка открытого запроса";
const REQUEST_TITLE_DEADLINE: &str = "кадр загрузки названия запроса";

const STATUSES: RequestSlot = RequestSlot::new("status");
const LOCAL_BRANCHES: RequestSlot = RequestSlot::new("heads");
const REVIEWED: RequestSlot = RequestSlot::new("reviewed");
const REQUIREMENT_REQUEST: RequestSlot = RequestSlot::new("need");
const VERSION_CHECK: RequestSlot = RequestSlot::new("git-version");
const BLAME: &str = "blame";

/// Авторы строк текста, сдвинутые до ревизии `revision`.
struct LineInfo {
    revision: u64,
    /// Ревизия, с которой текст загружен с диска: у перечитанного она другая, и git спрашивают
    /// заново.
    loaded_revision: u64,
    /// `None` - git ещё не спрошен; пустой список - авторов у строк нет.
    blame: Option<Arc<Blames>>,
    /// Время самой старой и самой новой правки в ответе git: по ним красится колонка авторов. От
    /// правок текста цвета не меняются.
    time_range: (u64, u64),
}

#[derive(Default)]
pub struct Vcs {
    /// Корень открытого проекта; пустой - проекта нет.
    root: PathBuf,
    /// Открытый запрос на слияние и тот, чей каталог сейчас открывается.
    review: TrackedMap<Review>,
    pending_review: Option<Review>,
    /// Запрос, который сейчас раскладывают в копии просмотра.
    laid_out_request: Option<PreparedRequest>,
    /// Запрос только что открыли: его изменения ещё не показаны.
    has_unseen_review: bool,
    /// Запрос обновился сразу после открытия: вкладки файлов, которых в нём больше нет, закроются,
    /// когда придёт новый список.
    closes_left_files: bool,
    /// Файл открытого запроса, который покажет сеанс: пока он не показан, панель запроса не следит
    /// за показанным.
    awaited_file: Option<String>,
    /// Проверка, нет ли у открытого запроса нового на сервере.
    freshness: Freshness,
    /// Вкладки запроса в панели файлов и показанная из них.
    request_tabs: TrackedMap<RequestTabs>,
    request_panel: TrackedMap<RequestPanel>,
    /// Показанный файл, за которым панель уже последовала.
    followed_file: Option<String>,
    /// Окошко "Открыть MR" и недавние запросы.
    requests: TrackedMap<Requests>,
    recent_requests: Vec<PreparedRequest>,
    local_branches: LocalBranches,
    heading: TrackedMap<BranchLabelView>,
    file_decorations: TrackedMap<FileDecorationsView>,
    lines: TrackedMap<LineInfo>,
    blame_enabled: bool,
    /// Когда спросить состояния файлов.
    status_deadline: Option<Instant>,
    /// Номер последнего вопроса о состояниях: ответы на прежние не нужны.
    status_request: u64,
    /// Состояния файлов до команды, которая их переписала: вместе с новыми они говорят, какие файлы
    /// сменились. `None` - такой команды не было, или о них уже сказано.
    rewritten_entries: Option<Arc<Vec<StatusEntry>>>,
    /// Вопрос, установлена ли программа git, в этом проекте уже задан.
    git_requirement_asked: bool,
    focused: bool,
    /// Слежка за каталогами git проекта.
    git_watches: BTreeMap<PathBuf, Subscription>,
    /// Слежка за каталогами git подмодулей.
    submodule_watches: BTreeMap<PathBuf, Subscription>,
    lfs_pointers: TrackedMap<FoundLfsPointers>,
    /// Скачивания файлов LFS: идущее и ждущие.
    lfs_pulls: TrackedMap<Pull>,
    blame_columns: TrackedMap<BlameColumnState>,
    /// Включённая колонка авторов; пусто - выключена.
    authors_column: TrackedMap<ShownAuthors>,
    branches: TrackedMap<Branches>,
    /// Ветки удалённого репозитория для окошка веток.
    remote_branches: Vec<RemoteBranch>,
    /// Список веток с сервера уже пришёл: известные локально его не заменяют.
    has_remote_branches: bool,
    is_fetching_branches: bool,
    /// Сколько раз открывали окошко веток и строку ссылки: по этому числу они получают номера.
    opened_count: u64,
    /// Ширина колонки авторов, выбранная перетаскиванием; `None` - обычная.
    authors_width: Option<f32>,
    /// Переключение ветки, которое видно в заголовке.
    branch_switch: Option<BranchSwitch>,
    /// Идущая запись и те, что её ждут.
    running_write: TrackedMap<RunningWrite>,
    waiting_writes: WaitingWrites,
    /// Действия, предложенные сообщениями git.
    offers: Offers<Offer>,
    /// Окошко с именем новой или прежней ветки.
    branch_form: TrackedMap<BranchFormState>,
    /// Окошко с выводом git.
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
    authors_column: ShownAuthors[id: ()] => { AuthorsColumn(id) }
    branches: Branches[id: ()] => {
        Area(BRANCHES_AREA),
        Place(PlaceId { area: BRANCHES_AREA, parent: BRANCHES_AREA }),
    }
    review: Review[id: ()] => {
        OpenedRequest(id),
        StatusParts((ComponentId::Vcs, StatusSubject::Window)),
    }
    request_tabs: RequestTabs[id: ()] => { PanelTab(ComponentId::Vcs) }
    request_panel: RequestPanel[id: ()] => {
        PanelList(ComponentId::Vcs),
        Area(AreaKey { component: ComponentId::Vcs, area: AreaId::PanelList }),
    }
    requests: Requests[id: ()] => {
        Area(REQUESTS_AREA),
        Place(PlaceId { area: REQUESTS_AREA, parent: REQUESTS_AREA }),
    }
    running_write: RunningWrite[component: ComponentId] => {
        Works(component),
        RunningGitWrite(component),
    }
    branch_form: BranchFormState[id: ()] => {
        Area(FORM_AREA),
        Place(PlaceId { area: FORM_AREA, parent: FORM_AREA }),
    }
    repository: RepositoryView[id: ()] => { Repository(id) }
    lfs_pointers: FoundLfsPointers[id: ()] => { LfsPointers(id) }
    lfs_pulls: Pull[path: PathBuf] => { LfsPull(path) }
    compared_commit: ComparedCommitView[id: ()] => { ComparedCommit(id) }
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

/// Вкладки панели файлов, пока открыт запрос.
struct RequestTabs(Vec<PanelTabView>);

impl ComputeView<PanelTab> for RequestTabs {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Vec<PanelTabView> {
        self.0.clone()
    }
}

impl ComputeView<FileDecorations> for FileDecorationsView {
    fn compute_view(&self, _: &ComponentId, _: &mut TrackingReader) -> FileDecorationsView {
        self.clone()
    }
}

/// Ширина включённой колонки авторов при масштабе 1.
struct ShownAuthors(f32);

impl ComputeView<AuthorsColumn> for ShownAuthors {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> BlameColumnView {
        BlameColumnView { width: self.0 }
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
fn git_output(system: &dyn System, dir: &Path, arguments: &[&str]) -> GitAnswer {
    GitAnswer(system.git(dir, arguments, LOCAL_TIMEOUT).ok())
}

/// Вывод git; `None`, если команда не удалась или работа не исполнена.
fn output_or_none(answer: Answer<GitAnswer>) -> Option<String> {
    match answer {
        Answer::Cached(GitAnswer(output)) | Answer::Fresh(GitAnswer(output)) => output,
        Answer::Failed => None,
    }
}

impl Vcs {
    /// Оставляет колонку авторов одному тексту - показанному в активной панели, если колонка
    /// включена и авторы его строк известны.
    fn update_blame_columns(&mut self, cx: &mut Cx<Self>) {
        let width = self.blame_enabled.then(|| self.column_width());
        if self.authors_column.get(&()).map(|column| column.0) != width {
            match width {
                Some(width) => _ = self.authors_column.insert((), ShownAuthors(width), cx),
                None => _ = self.authors_column.remove(&(), cx),
            }
        }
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
        self.authors_column.insert((), ShownAuthors(width), cx);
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
                let rows = self.author_rows(path, views);
                let y = (at.y - place.rect.y).floor() as i32;
                let line_height = views.style().line() as i32;
                let row = rows
                    .into_iter()
                    .find(|(top, ..)| (*top..top + line_height).contains(&y));

                row.map_or_else(HitInfo::default, |(row_top, spot, blame)| HitInfo {
                    spot,
                    cursor_icon: CursorIcon::Pointer,
                    tooltip: Some(TooltipContent {
                        text: TooltipText::Text(blame.note().into()),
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

    /// Видимые ряды колонки, у строк которых есть автор: верх, место и автор. Удалённые строки
    /// стоят в промежутках текста.
    fn author_rows(&self, path: &PathBuf, views: &ViewReader) -> Vec<(i32, HitSpot, Arc<Blame>)> {
        let blames = self.lines.get(path).and_then(|it| it.blame.as_ref());
        let (Some(blames), Some(viewport)) = (blames, views.read::<Viewport>(path)) else {
            return Vec::new();
        };
        let rows = viewport.rows.iter().filter_map(|row| {
            let blame = blames.get(row.line)?.clone()?;

            Some((row.top, HitSpot::BlamedLine(row.line), blame))
        });
        let mut author_rows: Vec<_> = rows.collect();
        let changes_decorations = (ComponentId::Changes, path.clone());
        let decorations = views.read::<Decorations>(&changes_decorations);
        let Some(diff) = decorations.and_then(|it| it.inline_diff.as_ref()) else {
            return author_rows;
        };
        let bottom = views
            .place(&column_area(path.clone()))
            .map_or(0.0, |(_, place)| place.rect.height);
        let line_height = views.style().line();
        for (next_line, gap_top) in &viewport.gaps {
            let removed_lines = diff.removed_before(*next_line).map(|it| it.old.clone());
            for (offset, line) in removed_lines.into_iter().flatten().enumerate() {
                let top = gap_top + (offset * line_height) as i32;
                if f64::from(top) >= bottom {
                    break;
                }
                let blame = diff
                    .old_blame(line)
                    .filter(|_| top + line_height as i32 > 0);
                if let Some(blame) = blame {
                    author_rows.push((top, HitSpot::BlamedOldLine(line), Arc::clone(blame)));
                }
            }
        }

        author_rows
    }

    /// Файл текста `path` в коммите, с которым его сравнивают.
    fn compared_file(path: &Path, cx: &Cx<Self>) -> Option<CommittedFile> {
        let compared_commit = compared_commit_of(path, &cx.views())?;
        let name = path.strip_prefix(&compared_commit.toplevel).ok()?;

        Some(CommittedFile {
            name: name.to_str()?.to_owned(),
            toplevel: compared_commit.toplevel,
            commit: compared_commit.commit,
        })
    }
}

impl Component for Vcs {
    const ID: ComponentId = ComponentId::Vcs;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Project,
        ViewTypeId::Window,
        ViewTypeId::Text,
        ViewTypeId::ShownFiles,
        ViewTypeId::ExpandedFolders,
        ViewTypeId::SavedReview,
    ];
    type Msg = VcsMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: VcsMsg, cx: &mut Cx<Self>) {
        match msg {
            VcsMsg::Wheel(wheel) => self.panel_wheel(wheel, cx),
            VcsMsg::Blame => {
                self.blame_enabled = !self.blame_enabled;
                self.ask_shown_blame(cx);
            }
            VcsMsg::PickCommit(hash) => {
                self.start_branch_change(BranchChange::Apply(Operation::CherryPick, hash), cx);
            }
            VcsMsg::RevertCommit(hash) => {
                self.start_branch_change(BranchChange::Apply(Operation::Revert, hash), cx);
            }
            VcsMsg::LocalBranches(Answer::Cached(branches) | Answer::Fresh(branches)) => {
                self.local_branches_received(branches, cx)
            }
            VcsMsg::LocalBranches(Answer::Failed) => {
                self.forget_finished_switch();
                self.publish_heading(cx);
            }
            VcsMsg::HeadMoved { root, answer } => self.head_moved(&root, answer, cx),
            VcsMsg::Statuses(request, answer) => self.statuses_received(request, answer, cx),
            VcsMsg::LfsPointersFound(folder, answer) => {
                self.lfs_pointers_found(folder, answer, cx);
            }
            VcsMsg::PullLfs(path) => self.pull_lfs(path, cx),
            VcsMsg::CancelLfsPull(path) => self.cancel_lfs_pull(&path, cx),
            VcsMsg::Blamed {
                path,
                revision,
                answer,
            } => self.blame_received(path, revision, answer, cx),
            VcsMsg::GitDirChanged(watch_event) => self.git_dir_changed(watch_event, cx),
            VcsMsg::RequirementAnswered(reply) => self.requirement_answered(reply, cx),
            VcsMsg::GitVersionChecked(answer) => self.git_version_checked(answer, cx),
            VcsMsg::OpenRequests => self.toggle_requests(cx),
            VcsMsg::CloseRequest => self.close_request(cx),
            VcsMsg::RefreshRequest => self.ask_refresh(cx),
            VcsMsg::ShowRequest(view) => self.toggle_request_panel(view, cx),
            VcsMsg::NeighbourFile(path, step) => self.open_neighbour_file(Some(&path), step, cx),
            VcsMsg::RecentRequests(answer) => self.recent_requests_received(answer, cx),
            VcsMsg::RequestsKept => {}
            VcsMsg::RestoreRequest(link) => self.restore_request(&link, cx),
            VcsMsg::LeftRequestChecked(request, answer) => {
                self.left_request_checked(request, answer, cx);
            }
            VcsMsg::LeftRequestPrepared(answer) => self.left_request_prepared(answer, cx),
            VcsMsg::RequestShown => self.laid_out_request = None,
            VcsMsg::RequestInfoAsked(link) => self.request_info_asked(&link, cx),
            VcsMsg::RequestInfoReceived(link, answer) => {
                self.request_info_received(link, answer, cx)
            }
            VcsMsg::RequestPrepared(answer) => self.request_prepared(answer, cx),
            VcsMsg::RequestHeadReceived(answer) => self.request_head_received(answer, cx),
            VcsMsg::NewCommitsReceived(answer) => self.new_commits_received(answer, cx),
            VcsMsg::RequestRefreshed(answer) => self.request_refreshed(answer, cx),
            VcsMsg::RequestChecked(request, answer) => self.request_checked(request, answer, cx),
            VcsMsg::RequestLeft(request, reply) => self.request_left(request, reply, cx),
            VcsMsg::RequestLaidOut(request, answer) => self.request_laid_out(request, answer, cx),
            VcsMsg::Reviewed(answer) => self.review_received(answer, cx),
            VcsMsg::RequestPasted(number, clipboard) => self.request_pasted(number, clipboard, cx),
            VcsMsg::FilterPasted(clipboard) => match clipboard {
                Ok(Some(clip)) => self.filter_pasted(&clip.text, cx),
                Ok(None) => {}
                Err(error) => cx.tell_failure(UiText::Paste, error.of(UiText::Clipboard)),
            },
            VcsMsg::OpenBranches(cause) => self.toggle_branches(cause, cx),
            VcsMsg::BranchMenuChosen(branch, chosen_item) => {
                self.branch_menu_chosen(branch, chosen_item, cx);
            }
            VcsMsg::AskAbort => self.ask_abort(cx),
            VcsMsg::BranchCompared(answer) => self.branch_compared(answer, cx),
            VcsMsg::BaseChosen(bases, reply) => self.base_chosen(&bases, reply, cx),
            VcsMsg::BranchAnswered(subject, reply) => self.branch_answered(subject, reply, cx),
            VcsMsg::DeletionChecked(name, answer) => self.deletion_checked(name, answer, cx),
            VcsMsg::KnownRemoteBranches(remote, answer) => {
                self.known_branches_received(&remote, answer, cx);
            }
            VcsMsg::RemoteBranches(remote, answer) => {
                self.remote_branches_received(&remote, answer, cx);
            }
            VcsMsg::RemoteChosen(action, remotes, reply) => {
                self.remote_chosen(action, &remotes, reply, cx);
            }
            VcsMsg::Write(write, responder) => {
                self.enqueue(write, Purpose::Asked(responder), cx);
            }
            VcsMsg::WriteWithdrawn(id) => self.write_withdrawn(id),
            VcsMsg::WriteProgress(number, percent) => self.write_progress(number, percent, cx),
            VcsMsg::WriteFinished(number, answer) => self.write_finished(number, answer, cx),
            VcsMsg::ChangeStarted(number) => self.change_started(number, cx),
            VcsMsg::UpdateChecked(action, answer) => self.update_checked(*action, answer, cx),
            VcsMsg::StopWrite => self.stop_write(cx),
            VcsMsg::Push => self.start_remote_action(RemoteAction::Push, cx),
            VcsMsg::PushPlanned(answer) => self.push_planned(answer, cx),
            VcsMsg::Update => self.start_remote_action(RemoteAction::Update, cx),
            VcsMsg::RemoteAnswered(subject, reply) => self.remote_answered(subject, reply, cx),
            VcsMsg::ServerCommits(answer) => self.server_commits_received(answer, cx),
            VcsMsg::LinkOpened(Answer::Cached(Err(error)) | Answer::Fresh(Err(error))) => {
                cx.tell_failure(UiText::OpenLink, error);
            }
            VcsMsg::LinkOpened(Answer::Failed) => {
                cx.tell_failure(UiText::OpenLink, UiText::InternalError);
            }
            VcsMsg::LinkOpened(Answer::Cached(Ok(())) | Answer::Fresh(Ok(()))) => {}
            VcsMsg::Pasted(number, clipboard) => self.text_pasted(number, clipboard, cx),
        }
        self.update_blame_columns(cx);
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Disk(DiskEvent::Changed {
                paths,
                created_or_deleted,
                all,
            }) => {
                // Появление или пропажа файла могли изменить всё, что git знает о проекте.
                self.outdate(paths, *all || !created_or_deleted.is_empty(), cx);
                if *all {
                    self.ask_local_branches(cx);
                }
            }
            Event::Disk(DiskEvent::Written {
                path,
                failure: None,
            }) => self.text_written(path, cx),
            Event::Status(StatusEvent::StopChosen(id)) => self.stop_work(*id, cx),
            Event::Status(StatusEvent::ActionChosen { origin, action })
                if origin.component == ComponentId::Vcs =>
            {
                self.offer_chosen(origin, *action, cx);
            }
            _ => {}
        }
        self.update_blame_columns(cx);
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match (area, input) {
            (AreaId::InputLine, input) => self.branch_input(input, cx),
            (AreaId::PanelList, input) => self.panel_input(input, cx),
            (AreaId::Requests, input) => self.requests_input(input, cx),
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
                Input::Pointer {
                    button: Button::Left,
                    spot: HitSpot::BlamedOldLine(line),
                    ..
                },
            ) => {
                if let Some(file) = Self::compared_file(path, cx) {
                    cx.send(DiffsMsg::ShowCommittedLine(file, line));
                }
            }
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
            AreaId::PanelList => Some(self.panel_hit_test(at, now, views)),
            AreaId::Requests => self.requests_hit_test(at, now, views),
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
                AreaId::PanelList => self.panel_paint(now, (style, views), out),
                AreaId::Requests => self.requests_paint(now, (style, views), out),
                AreaId::Modal => self.form_paint(rect, now, (style, views), out),
                _ => {}
            }
            return;
        };
        let lines = self.lines.get(path);
        let time_range = (lines.filter(|it| it.blame.is_some())).map(|it| it.time_range);
        let (Some(time_range), Some(viewport)) = (time_range, views.read::<Viewport>(path)) else {
            return;
        };
        let hovered_spot = views.hovered_spot(&column_area(path.clone()));
        let author_rows = self.author_rows(path, views);
        // Подписаны первые ряды строк и самый верхний видимый.
        let continued_rows = viewport
            .rows
            .iter()
            .skip(1)
            .filter(|row| row.row_in_line > 0);
        let continued_tops: BTreeSet<i32> = continued_rows.map(|row| row.top).collect();
        let rows = (author_rows.iter())
            .filter(|(top, ..)| !continued_tops.contains(top))
            .map(|(top, spot, blame)| AuthorRow {
                top: *top,
                blame,
                is_hovered: hovered_spot == Some(*spot),
            });
        let mut painter = Painter {
            out,
            style,
            fonts: views.fonts(),
        };
        // Правее колонки, над текстом, лежит только полоса перетаскивания.
        let grab_width = f64::from(DIVIDER_GRAB_WIDTH * style.scale.ui);
        let column_area = Rect::new(rect.x, rect.y, rect.width - grab_width, rect.height).area();
        painter.viewport(column_area, |painter| {
            painter.authors(column_area, style.line(), time_range, rows)
        });
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Project(()) => self.project_changed(cx),
            // Окно получило фокус: в репозитории и на сервере могли что-то сделать вне редактора.
            ViewId::Window(()) => {
                let focused = cx.read::<Window>(&()).is_some_and(|window| window.focused);
                if focused && !std::mem::replace(&mut self.focused, focused) {
                    self.ask_local_branches(cx);
                    self.schedule_statuses(cx);
                    self.check_request(cx);
                }
                self.focused = focused;
                if !focused {
                    self.schedule_check(cx);
                }
            }
            ViewId::SavedReview(()) => self.show_opened_request(cx),
            ViewId::Text(path) => self.text_changed(path, cx),
            ViewId::ExpandedFolders(()) => self.ask_lfs_pointers(true, cx),
            ViewId::ShownFiles(()) => {
                self.ask_shown_blame(cx);
                self.follow_shown_file(cx);
            }
            _ => {}
        }
        self.update_blame_columns(cx);
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self.status_deadline.is_some_and(|at| at <= cx.now) {
            self.ask_statuses(cx);
        }
        if self.freshness.next_check.is_some_and(|at| at <= cx.now) {
            self.check_request(cx);
        }
    }

    /// Когда спросить состояния файлов или сервер запроса, или нарисовать следующий кадр: плавной прокрутки списка.
    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        let scroll_end = (self.branch_deadline(now))
            .or(self.panel_deadline(now))
            .or(self.requests_deadline(now));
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
        let title = self.request_title_deadline(now).map(|at| Deadline {
            at,
            redraw: RedrawNeed::AtDeadline,
            name: REQUEST_TITLE_DEADLINE,
        });
        let check = self.freshness.next_check.map(|at| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name: REQUEST_CHECK_DEADLINE,
        });
        Deadline::nearest([scroll, status, title, check])
    }

    /// Сбрасывает отложенный вопрос, окошки и ждущие записи. Ветки, корень, сведения о строках,
    /// состояния файлов, слежка и уведомления остаются, а идущая запись доживает до конца.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Vcs {
            root: std::mem::take(&mut self.root),
            review: std::mem::take(&mut self.review),
            pending_review: self.pending_review.take(),
            laid_out_request: self.laid_out_request.take(),
            has_unseen_review: self.has_unseen_review,
            closes_left_files: self.closes_left_files,
            request_tabs: std::mem::take(&mut self.request_tabs),
            recent_requests: std::mem::take(&mut self.recent_requests),
            local_branches: std::mem::take(&mut self.local_branches),
            heading: std::mem::take(&mut self.heading),
            file_decorations: std::mem::take(&mut self.file_decorations),
            lines: std::mem::take(&mut self.lines),
            blame_columns: std::mem::take(&mut self.blame_columns),
            authors_column: std::mem::take(&mut self.authors_column),
            blame_enabled: self.blame_enabled,
            status_request: self.status_request,
            git_requirement_asked: self.git_requirement_asked,
            focused: self.focused,
            git_watches: std::mem::take(&mut self.git_watches),
            submodule_watches: std::mem::take(&mut self.submodule_watches),
            lfs_pointers: std::mem::take(&mut self.lfs_pointers),
            remote_branches: std::mem::take(&mut self.remote_branches),
            opened_count: self.opened_count,
            authors_width: self.authors_width,
            running_write: std::mem::take(&mut self.running_write),
            offers: std::mem::take(&mut self.offers),
            repository: std::mem::take(&mut self.repository),
            compared_commit: std::mem::take(&mut self.compared_commit),
            ..Vcs::default()
        };
        self.schedule_statuses(cx);
        self.schedule_check(cx);
        self.ask_review(cx);
        self.restore_branch_switch(cx);
        // Ответ отброшен, а копия уже могла переключиться: раскладка повторяется.
        if let Some(request) = self.laid_out_request.take() {
            self.lay_out_request(request, cx);
        }
    }
}
