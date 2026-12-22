//! Просмотрщики: вид вкладки не текста - картинка с анимацией, кадр видео с проигрывателем,
//! PDF со страницами и миниатюрами, архив с распаковкой; надписи хода и отказов, перечитывание
//! сменившегося на диске. Вид следует за открытым текстом (`TextView.opened`): переименование его
//! не сбрасывает.

mod input;
pub mod msg;
mod paint;
mod pdf;
mod read;
pub mod view;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use msg::{AfterInstall, ViewersMsg};
use pdf::PdfTab;
use pepe_lib::{
    infra::util::relative,
    viewers::{
        archive::{self, ArchiveContents, Format},
        kind::ContentKind,
        zoom::PictureZoom,
    },
};
use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        parts::{ZoomState, archive_rows},
    },
    keys::Context,
    picture::Picture,
    text::{Phrase, UiText, t},
};
use view::{ACTS, ViewerContent, ViewerContentView, viewer_area};

use crate::{
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, RedrawNeed, TrackedMap, TrackingReader,
        ViewId, ViewReader, ViewTypeId,
        input::{Button, HitInfo, HitSpot, Input},
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, KeyHandling, PlaceId, Point, Project, Rect,
        },
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    requirements::msg::Purpose,
    status::msg::StatusMsg,
    system::FileStamp,
    widget::list::ListScroll,
};

const FRAME_DEADLINE: &str = "кадр анимации";
const SCROLL_DEADLINE: &str = "движение списка архива";
const PAGES_DEADLINE: &str = "движение страниц PDF";

/// Чтение вида файла: повторное отменяет прежнее.
fn read_slot(path: &Path) -> RequestSlot {
    RequestSlot::for_file("view", path)
}

/// Картинка во вкладке; `since` - начало анимации.
#[derive(Debug)]
struct PictureTab {
    picture: Arc<Picture>,
    zoom: Option<ZoomState>,
    animation_start: Instant,
    video: Option<String>,
}

#[derive(Debug)]
struct ArchiveTab {
    format: Format,
    /// `None` - читается.
    listing: Option<Result<Arc<ArchiveContents>, String>>,
    list_scroll: ListScroll,
    unpacking: bool,
    /// Имя места распаковки: считается в работе, без диска в доставке.
    target: Option<String>,
}

impl ArchiveTab {
    fn count(&self) -> usize {
        match &self.listing {
            Some(Ok(listing)) => listing.entries.len(),
            _ => 0,
        }
    }

    fn button(&self) -> String {
        match (self.unpacking, &self.target, self.format) {
            (true, ..) => t(UiText::Unpacking).into(),
            (_, None, _) => t(UiText::Unpack).into(),
            (_, Some(name), Format::Gz) => Phrase::UnpackToFile(&name).to_string(),
            (_, Some(name), _) => Phrase::UnpackToFolder(&name).to_string(),
        }
    }
}

#[derive(Debug)]
enum TabContent {
    /// Картинка читается.
    Reading,
    Picture(PictureTab),
    /// Кадр видео готовится (`None`) или не получен.
    Frame(Option<String>),
    /// Картинка или PDF не прочитались.
    Broken(String),
    Archive(ArchiveTab),
    /// PDF разбирается (`None`) или открыт: в коробке - он в разы крупнее остальных.
    Pdf(Option<Box<PdfTab>>),
}

/// Вид вкладки.
#[derive(Debug)]
struct ViewerTab {
    /// Открытие текста, за которым вид следует.
    opened: u64,
    /// Отметка файла, которую видел последний начатый чтением.
    disk: Option<FileStamp>,
    content: TabContent,
    /// Прошлая точка перетаскивания картинки.
    last_drag_point: Option<Point>,
}

#[derive(Default)]
pub struct Viewers {
    tabs: TrackedMap<ViewerTab>,
}

views_from_state! { Viewers {
    tabs: ViewerTab[path: PathBuf] => {
        ViewerContent(path),
        Area(AreaKey { component: ComponentId::Viewers, area: AreaId::Viewer(path) }),
    }
} }

impl ComputeView<ViewerContent> for ViewerTab {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> ViewerContentView {
        let note = |is_error, title: UiText, detail: &str| ViewerContentView::Note {
            is_error,
            title: t(title).into(),
            detail: detail.into(),
        };
        match &self.content {
            TabContent::Reading => ViewerContentView::Reading,
            TabContent::Frame(None) => note(false, UiText::GettingFrame, ""),
            TabContent::Frame(Some(error)) => note(true, UiText::FrameFailed, error),
            TabContent::Broken(error) => note(true, unreadable(path), error),
            TabContent::Pdf(None) => ViewerContentView::Pdf {
                pages: None,
                current: 0,
                top: 0.0,
                thumbnails_top: 0.0,
                drawn: Vec::new(),
                thumbs: Vec::new(),
            },
            TabContent::Pdf(Some(book)) => {
                let (drawn, thumbs) = book.pictures();
                ViewerContentView::Pdf {
                    pages: Some(book.pages.len()),
                    current: book.current,
                    top: book.pages_scroll.top(),
                    thumbnails_top: book.thumbnails_scroll.top(),
                    drawn,
                    thumbs,
                }
            }
            TabContent::Picture(shot) => {
                // Действующий масштаб - по месту под полосой.
                views.read::<crate::panes::view::PaneRects>(&());
                views.place(&viewer_area(path.clone()));
                let room = content_rect(path, &views.views());
                let room = room.map(|rect| (rect.width as usize, rect.height as usize));
                let spot =
                    room.map(|room| PictureZoom::new(&shot.picture, shot.zoom, room, (0.0, 0.0)));
                ViewerContentView::Picture {
                    size: (shot.picture.width, shot.picture.height),
                    frames: shot.picture.frames.len(),
                    zoom: shot.zoom,
                    scale: spot.map(|spot| spot.zoom.scale),
                    video: shot.video.clone(),
                }
            }
            TabContent::Archive(packed) => ViewerContentView::Archive {
                count: packed.listing.as_ref().map(|listing| match listing {
                    Ok(listing) => Ok(listing.count),
                    Err(error) => Err(error.clone()),
                }),
                top: packed.list_scroll.top(),
                button: packed.button(),
                unpacking: packed.unpacking,
            },
        }
    }
}

impl ComputeView<Area> for ViewerTab {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> AreaView {
        let keys = KeyHandling {
            context: Context::Viewer,
            accepts_text: false,
            sees_unhandled: false,
        };

        AreaView {
            key_handling: Some(keys),
            actions: ACTS,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

/// Место вида файла `path` под полосой; нет места - вид не на экране.
fn content_rect(path: &Path, views: &ViewReader) -> Option<Rect> {
    paint::pane(path, views)
}

/// Заголовок отказа чтения вида файла `path`.
fn unreadable(path: &Path) -> UiText {
    match ContentKind::of(path) {
        ContentKind::Pdf => UiText::PdfUnreadable,
        _ => UiText::PictureUnreadable,
    }
}

fn failed(path: &Path) -> String {
    Phrase::ReadFailed(&path.display()).to_string()
}

/// Итог работы чтения: запаниковавшая работа - "не прочитан".
fn read_result<V>(path: &Path, answer: Answer<Result<V, String>>) -> Result<V, String> {
    match answer {
        Answer::Fresh(it) | Answer::Cached(it) => it,
        Answer::Failed => Err(failed(path)),
    }
}

impl PictureTab {
    fn new(picture: Picture, video: Option<String>, animation_start: Instant) -> Self {
        PictureTab {
            picture: Arc::new(picture),
            zoom: None,
            animation_start,
            video,
        }
    }

    /// Кадр анимации в `now` и когда сменится; `None` - не анимация.
    fn frame(&self, now: Instant) -> Option<(usize, Instant)> {
        let elapsed = now.saturating_duration_since(self.animation_start);
        let (frame, left) = self.picture.frame_at(elapsed)?;

        Some((frame, now + left))
    }
}

/// Распаковка и проигрыватель.
impl Viewers {
    /// Распаковка архива `path` в папку рядом; нужна программа - сначала вопрос о ней.
    fn unpack(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(format) = self.archive_tab_mut(path, cx).map(|packed| packed.format) else {
            return;
        };
        match archive::program(path, format) {
            Some((program, extension)) => {
                let purpose = Purpose::Archive(extension);
                self.ask_for_program(path, (vec![program], purpose), AfterInstall::Unpack, cx);
            }
            None => self.start_unpacking(path, cx),
        }
    }

    /// Распаковка начинается; уже идёт - ничего.
    fn start_unpacking(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let packed = self
            .archive_tab_mut(path, cx)
            .filter(|packed| !packed.unpacking);
        let Some(packed) = packed else {
            return;
        };
        packed.unpacking = true;
        let (owned, format) = (path.clone(), packed.format);
        let query = Query::new(WorkQueue::FileOps, move |system| {
            system.unpack(&owned, format)
        });
        let query = query
            .in_slot(RequestSlot::for_file("unpack", path))
            .must_finish();
        let path = path.clone();
        cx.query(query, move |answer| ViewersMsg::Unpacked {
            path: path.clone(),
            answer,
        });
    }

    /// Распаковка кончилась: итог в строке статуса, путь - от корня проекта.
    fn unpacked(
        &mut self,
        path: &PathBuf,
        answer: Answer<(Result<PathBuf, String>, String)>,
        cx: &mut Cx<Self>,
    ) {
        let (done, next) = match answer {
            Answer::Fresh(it) | Answer::Cached(it) => it,
            Answer::Failed => (Err(failed(path)), String::new()),
        };
        if let Some(packed) = self.archive_tab_mut(path, cx) {
            packed.unpacking = false;
            packed.target = Some(next).filter(|name| !name.is_empty());
        }
        match done {
            Ok(target) => {
                let root = cx.read::<Project>(&());
                let shown = root.map_or(&*target, |root| relative(&target, root));
                cx.send(StatusMsg::Done(
                    Phrase::Unpacked(&shown.display()).to_string(),
                ));
            }
            Err(error) => cx.send(StatusMsg::Fail(Phrase::NotUnpacked(&error).to_string())),
        }
    }

    /// Видео открывает программа системы.
    fn play(&mut self, path: &Path, cx: &mut Cx<Self>) {
        let playable =
            (self.tabs.get(&path.to_owned())).is_some_and(|sheet| sheet.is_playable(path));
        if !playable {
            return;
        }
        let (owned, path) = (path.to_owned(), path.to_owned());
        let query = Query::new(WorkQueue::Programs, move |system| {
            system.open_externally(&owned)
        });
        cx.query(query, move |answer| ViewersMsg::Played {
            path: path.clone(),
            answer,
        });
    }
}

type WheelEvent = (winit::event::MouseScrollDelta, winit::event::TouchPhase);

/// Строк списка архива в месте его вида.
fn archive_page(path: &Path, views: &ViewReader) -> usize {
    let rect = content_rect(path, views).unwrap_or_default();

    archive_rows(rect.area(), views.style().scale.ui).max(1)
}

impl Component for Viewers {
    const ID: ComponentId = ComponentId::Viewers;
    const WATCHES: &'static [ViewTypeId] =
        &[ViewTypeId::Text, ViewTypeId::Place, ViewTypeId::Style];
    type Msg = ViewersMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: ViewersMsg, cx: &mut Cx<Self>) {
        match msg {
            ViewersMsg::Decoded { path, answer } => self.decoded(&path, answer, cx),
            ViewersMsg::VideoFrameReady { path, answer } => self.framed(&path, answer, cx),
            ViewersMsg::Listed { path, answer } => self.listed(&path, answer, cx),
            ViewersMsg::Unpacked { path, answer } => self.unpacked(&path, answer, cx),
            ViewersMsg::PdfParsed { path, answer } => self.opened(&path, answer, cx),
            ViewersMsg::PageReady {
                path,
                document,
                job,
                answer,
            } => self.paged(&path, (&document, job), answer, cx),
            ViewersMsg::Played { path, answer } => {
                if let Err(error) = read_result(&path, answer) {
                    cx.send(StatusMsg::Fail(error));
                }
            }
            ViewersMsg::RequirementAnswered { path, retry, reply } => {
                if let crate::exec::Reply::Answered(answer) = reply {
                    self.needed(&path, retry, answer, cx);
                }
            }
        }
    }

    /// Текст сменился - вид за ним; место вида или размеры вида (масштаб, размер кода)
    /// сменились - видимое у PDF.
    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Text(path) => self.follow(path, cx),
            ViewId::Place(PlaceId {
                area:
                    AreaKey {
                        component: ComponentId::Viewers,
                        area: AreaId::Viewer(path),
                    },
                ..
            }) => self.settle(path, cx),
            ViewId::Style(()) => {
                for path in self.pdf_tabs() {
                    self.settle(&path, cx);
                }
            }
            _ => {}
        }
    }

    /// Шаг плавной прокрутки страниц PDF на экране.
    fn deadline(&mut self, cx: &mut Cx<Self>) {
        let now = cx.now;
        let views = cx.views();
        let due = |path: &PathBuf| {
            content_rect(path, &views).is_some()
                && matches!(&self.tabs.get(path).map(|sheet| &sheet.content),
                    Some(TabContent::Pdf(Some(book))) if book.due(now).is_some_and(|at| at <= now))
        };
        let paths: Vec<PathBuf> = self.pdf_tabs().into_iter().filter(due).collect();
        for path in paths {
            self.settle(&path, cx);
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let AreaId::Viewer(path) = area else {
            return;
        };
        match input {
            Input::Action(act, _) => self.act(path, act, cx),
            Input::Pointer {
                at,
                button: Button::Left,
                spot: HitSpot::Viewer(spot),
                ..
            } => self.press(path, (spot, at), cx),
            Input::Drag { at, .. } => self.pull(path, at, cx),
            Input::Release { .. } | Input::Cancel(_) => {
                if let Some(sheet) = self.tabs.get_mut(path, cx) {
                    sheet.last_drag_point = None;
                }
            }
            Input::Wheel { at, delta, phase } => self.wheel(path, (at, (delta, phase)), cx),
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
        let AreaId::Viewer(path) = area else {
            return None;
        };
        let sheet = self.tabs.get(path)?;
        let place = views.place(&viewer_area(path.clone()))?.1.rect;

        Some(sheet.under(path, (place, at, now), views))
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
        if let AreaId::Viewer(path) = area
            && let Some(sheet) = self.tabs.get(path)
        {
            sheet.paint(path, (rect, now), (style, views), out);
        }
    }

    /// Смена кадра анимации - только у вида активной панели, плавная прокрутка списка
    /// архива и страниц PDF -
    /// у вида на экране.
    fn next_deadline(&self, now: Instant, views: &ViewReader) -> Option<Deadline> {
        let shown = self
            .tabs
            .iter()
            .filter(|(path, _)| content_rect(path, views).is_some());
        let due = |(path, sheet): (&PathBuf, &ViewerTab)| match &sheet.content {
            TabContent::Picture(shot) if paint::active(path, views) => {
                shot.frame(now).map(|(_, at)| Deadline {
                    at,
                    redraw: RedrawNeed::AtDeadline,
                    name: FRAME_DEADLINE,
                })
            }
            TabContent::Archive(packed) => {
                packed.list_scroll.animation_end(now).map(|at| Deadline {
                    at,
                    redraw: RedrawNeed::UntilDeadline,
                    name: SCROLL_DEADLINE,
                })
            }
            TabContent::Pdf(Some(book)) => book.due(now).map(|at| Deadline {
                at,
                redraw: RedrawNeed::UntilDeadline,
                name: PAGES_DEADLINE,
            }),
            _ => None,
        };

        shown.filter_map(due).min_by_key(|due| due.at)
    }

    /// Виды забыты; по живым текстам они читаются заново.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Viewers::default();
    }
}
