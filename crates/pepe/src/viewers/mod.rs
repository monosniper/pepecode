//! Просмотрщики: что показывает вкладка, если файл - не текст. Это картинка, в том числе с
//! анимацией, кадр видео, PDF со страницами и миниатюрами, архив, который можно распаковать,
//! страница с оформленным текстом или заглушка файла Git LFS.
//! Просмотрщик следует за открытым текстом по `TextView.opened`, поэтому переименование файла его
//! не сбрасывает. Если файл сменился на диске, он перечитывается.

mod input;
mod lfs;
mod markdown_page;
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

use markdown_page::MarkdownPageTab;
use msg::{AfterInstall, ViewersMsg};
use pdf::PdfTab;
use pepe_lib::{
    infra::{failure::Failure, util::relative},
    vcs::lfs::Pointer,
    viewers::{
        archive::{self, ArchiveContents, Format},
        kind::{ContentKind, media_type},
        zoom::PictureZoom,
    },
};
use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        parts::{StatusPart, StatusSlot, ZoomState, archive_rows},
    },
    keys::Context,
    picture::Picture,
    text::{Phrase, UiText, shown, t},
};
use view::{ACTS, ViewerContent, ViewerContentView, viewer_area};

use crate::{
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, ExecEvent, RedrawNeed,
        TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{Button, HitInfo, HitSpot, Input},
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, KeyHandling, PlaceId, Point, Project, Rect,
        },
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    requirements::{msg::Purpose, view::Environment},
    status::view::{StatusParts, StatusSubject},
    system::{FileStamp, UnpackedArchive},
    vcs::view::LfsPull,
    widget::list::ListScroll,
};

const FRAME_DEADLINE: &str = "кадр анимации";
const SCROLL_DEADLINE: &str = "движение списка архива или страницы";
const PAGES_DEADLINE: &str = "движение страниц PDF";

/// Слот чтения файла: новое чтение отменяет прежнее.
fn read_slot(path: &Path) -> RequestSlot {
    RequestSlot::for_file("view", path)
}

/// Картинка или кадр видео во вкладке. У кадра в `video` сведения о видео.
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
    /// Содержимое или ошибка; `None` - ещё читается.
    listing: Option<Result<Arc<ArchiveContents>, Failure>>,
    list_scroll: ListScroll,
    unpacking: bool,
    /// Имя, под которым архив распакуется. Его находит работа: здесь диск читать нельзя.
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
            (_, Some(name), Format::Gz) => Phrase::UnpackToFile(shown(name)).to_string(),
            (_, Some(name), _) => Phrase::UnpackToFolder(shown(name)).to_string(),
        }
    }
}

#[derive(Debug)]
enum TabContent {
    /// Картинка читается.
    Reading,
    Picture(PictureTab),
    /// Кадр видео: `None` - ещё готовится, `Some` - ошибка.
    Frame(Option<Failure>),
    /// Картинка или PDF не прочитались: текст ошибки.
    Broken(Failure),
    Archive(ArchiveTab),
    /// PDF; `None` - ещё разбирается. Он лежит в `Box`, потому что в разы больше остальных
    /// вариантов.
    Pdf(Option<Box<PdfTab>>),
    /// Страница с оформленным текстом; `None` - ещё читается.
    MarkdownPage(Option<MarkdownPageTab>),
    /// На диске лежит указатель Git LFS.
    Lfs(Pointer),
}

/// Вкладка, в которой открыт не текст.
#[derive(Debug)]
struct ViewerTab {
    /// Номер открытия текста, за которым следует вкладка.
    opening_id: u64,
    /// Отметка файла, с которой началось последнее чтение.
    disk: Option<FileStamp>,
    content: TabContent,
    /// Где был указатель, когда картинку тянули последний раз.
    last_drag_point: Option<Point>,
}

#[derive(Default)]
pub struct Viewers {
    tabs: TrackedMap<ViewerTab>,
}

views_from_state! { Viewers {
    tabs: ViewerTab[path: PathBuf] => {
        ViewerContent(path),
        StatusParts((ComponentId::Viewers, StatusSubject::File(path))),
        Area(AreaKey { component: ComponentId::Viewers, area: AreaId::Viewer(path) }),
    }
} }

impl ComputeView<StatusParts> for ViewerTab {
    /// Страница документа, размер и масштаб картинки, длительность видео или вид содержимого,
    /// которое лежит на сервере LFS.
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> Vec<StatusPart> {
        let part = match views.read::<ViewerContent>(path) {
            Some(ViewerContentView::Pdf {
                pages: Some(pages),
                current,
                ..
            }) => {
                let (page, pages) = (current + 1, *pages);

                StatusPart::new(StatusSlot::Position, Phrase::PageOf { page, pages })
            }
            Some(ViewerContentView::Picture {
                size: (width, height),
                scale,
                video,
                ..
            }) => {
                let facts = Phrase::PictureFacts {
                    width: *width,
                    height: *height,
                    video: video.as_deref().map(Into::into),
                    percent: scale.map(|scale| (scale * 100.0).round() as usize),
                };

                StatusPart::new(StatusSlot::Viewer, facts)
            }
            Some(ViewerContentView::Lfs { .. }) => {
                let content = Phrase::ContentInLfs(media_type(path).into());

                StatusPart::new(StatusSlot::Viewer, content)
            }
            _ => return Vec::new(),
        };

        vec![part]
    }
}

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
            TabContent::Frame(Some(error)) => note(true, UiText::FrameFailed, &error.full_text()),
            TabContent::Broken(error) => note(true, unreadable(path), &error.full_text()),
            TabContent::Pdf(None) => ViewerContentView::Pdf {
                pages: None,
                current: 0,
                top: 0.0,
                thumbnails_top: 0.0,
                drawn_pages: Vec::new(),
                thumbs: Vec::new(),
            },
            TabContent::Pdf(Some(pdf_tab)) => {
                let (drawn_pages, thumbs) = pdf_tab.pictures();
                ViewerContentView::Pdf {
                    pages: Some(pdf_tab.pages.len()),
                    current: pdf_tab.current,
                    top: pdf_tab.pages_scroll.top(),
                    thumbnails_top: pdf_tab.thumbnails_scroll.top(),
                    drawn_pages,
                    thumbs,
                }
            }
            TabContent::MarkdownPage(page_tab) => ViewerContentView::MarkdownPage {
                blocks: page_tab.as_ref().map(|page_tab| page_tab.blocks.len()),
                top: page_tab
                    .as_ref()
                    .map_or(0.0, |page_tab| page_tab.scroll.top()),
            },
            TabContent::Lfs(pointer) => ViewerContentView::Lfs {
                size: pointer.size,
                state: {
                    views.read::<LfsPull>(path);
                    views.read::<Environment>(&());

                    lfs::state(path, &views.views())
                },
            },
            TabContent::Picture(picture_tab) => {
                // Масштаб вписанной картинки зависит от места под полосой просмотрщика.
                views.read::<crate::panes::view::PaneRects>(&());
                views.place(&viewer_area(path.clone()));
                let size = content_rect(path, &views.views());
                let size = size.map(|rect| (rect.width as usize, rect.height as usize));
                let picture_zoom = size.map(|size| {
                    PictureZoom::new(&picture_tab.picture, picture_tab.zoom, size, (0.0, 0.0))
                });
                ViewerContentView::Picture {
                    size: (picture_tab.picture.width, picture_tab.picture.height),
                    frames: picture_tab.picture.frames.len(),
                    zoom: picture_tab.zoom,
                    scale: picture_zoom.map(|picture_zoom| picture_zoom.zoom.scale),
                    video: picture_tab.video.clone(),
                }
            }
            TabContent::Archive(archive_tab) => ViewerContentView::Archive {
                count: archive_tab.listing.as_ref().map(|listing| match listing {
                    Ok(listing) => Ok(listing.count),
                    Err(error) => Err(error.clone()),
                }),
                top: archive_tab.list_scroll.top(),
                button: archive_tab.button(),
                unpacking: archive_tab.unpacking,
            },
        }
    }
}

impl ComputeView<Area> for ViewerTab {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> AreaView {
        let key_handling = KeyHandling {
            context: Context::Viewer,
            accepts_text: false,
            sees_unhandled: false,
        };

        AreaView {
            key_handling: Some(key_handling),
            actions: ACTS,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

/// Место содержимого файла `path` под полосой просмотрщика; `None` - его нет на экране.
fn content_rect(path: &Path, views: &ViewReader) -> Option<Rect> {
    paint::content_rect(path, views)
}

/// Заголовок надписи о том, что файл `path` не прочитался.
fn unreadable(path: &Path) -> UiText {
    match ContentKind::of(path) {
        ContentKind::Pdf => UiText::PdfUnreadable,
        ContentKind::MarkdownPage => UiText::MarkdownUnreadable,
        _ => UiText::PictureUnreadable,
    }
}

fn read_failure(path: &Path) -> Failure {
    Phrase::ReadFailed(shown(path.display())).into()
}

/// Итог работы чтения. Если работа запаниковала, это ошибка "не прочитан".
fn read_result<V, E: From<Failure>>(path: &Path, answer: Answer<Result<V, E>>) -> Result<V, E> {
    match answer {
        Answer::Fresh(it) | Answer::Cached(it) => it,
        Answer::Failed => Err(read_failure(path).into()),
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

    /// Кадр анимации в `now` и время следующего; `None` - картинка неподвижна.
    fn frame(&self, now: Instant) -> Option<(usize, Instant)> {
        let elapsed = now.saturating_duration_since(self.animation_start);
        let (frame, remaining_time) = self.picture.frame_at(elapsed)?;

        Some((frame, now + remaining_time))
    }
}

/// Распаковка архива и открытие видео.
impl Viewers {
    /// Распаковывает архив `path` рядом с ним. Если для этого нужна программа, сначала спрашивает о
    /// ней.
    fn unpack(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(format) = self
            .archive_tab_mut(path, cx)
            .map(|archive_tab| archive_tab.format)
        else {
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

    /// Начинает распаковку, если она ещё не идёт.
    fn start_unpacking(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let archive_tab = self
            .archive_tab_mut(path, cx)
            .filter(|archive_tab| !archive_tab.unpacking);
        let Some(archive_tab) = archive_tab else {
            return;
        };
        archive_tab.unpacking = true;
        let (archive_path, format) = (path.clone(), archive_tab.format);
        let query = Query::new(WorkQueue::FileOps, move |system| {
            system.unpack(&archive_path, format)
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

    /// Распаковка кончилась: итог показывает строка статуса.
    fn handle_unpack_result(
        &mut self,
        path: &PathBuf,
        answer: Answer<(Result<UnpackedArchive, Failure>, String)>,
        cx: &mut Cx<Self>,
    ) {
        let (result, next_name) = match answer {
            Answer::Fresh(it) | Answer::Cached(it) => it,
            Answer::Failed => (Err(read_failure(path)), String::new()),
        };
        if let Some(archive_tab) = self.archive_tab_mut(path, cx) {
            archive_tab.unpacking = false;
            archive_tab.target = Some(next_name).filter(|name| !name.is_empty());
        }
        match result {
            Ok(UnpackedArchive {
                target,
                skipped_count,
            }) => {
                let root = cx.read::<Project>(&());
                let shown_path = root.map_or(&*target, |root| relative(&target, root));
                let target = &shown_path.display();
                let target = shown(target);
                match skipped_count {
                    0 => cx.tell_done(UiText::Unpack, Phrase::Unpacked(target)),
                    skipped_count => cx.tell_failure(
                        UiText::Unpack,
                        Phrase::UnpackedPartly {
                            target,
                            skipped_count,
                        },
                    ),
                }
            }
            Err(error) => cx.tell_failure(UiText::Unpack, error.of(UiText::ArchiveNotUnpacked)),
        }
    }

    /// Открывает видео программой системы.
    fn play(&mut self, path: &Path, cx: &mut Cx<Self>) {
        let is_playable =
            (self.tabs.get(&path.to_owned())).is_some_and(|tab| tab.is_playable(path));
        if !is_playable {
            return;
        }
        let (file_path, path) = (path.to_owned(), path.to_owned());
        let query = Query::new(WorkQueue::Programs, move |system| {
            system.open_externally(&file_path)
        });
        cx.query(query, move |answer| ViewersMsg::Played {
            path: path.clone(),
            answer,
        });
    }
}

type WheelEvent = (winit::event::MouseScrollDelta, winit::event::TouchPhase);

/// Сколько строк списка архива помещается в его месте.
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
            ViewersMsg::Decoded { path, answer } => self.store_decoded(&path, answer, cx),
            ViewersMsg::VideoFrameReady { path, answer } => {
                self.video_frame_ready(&path, answer, cx)
            }
            ViewersMsg::Listed { path, answer } => self.store_archive_list(&path, answer, cx),
            ViewersMsg::Unpacked { path, answer } => self.handle_unpack_result(&path, answer, cx),
            ViewersMsg::PdfParsed { path, answer } => self.pdf_parsed(&path, answer, cx),
            ViewersMsg::MarkdownRead { path, answer } => self.page_read(&path, answer, cx),
            ViewersMsg::LinkOpened(answer) => match answer {
                Answer::Fresh(Ok(())) | Answer::Cached(Ok(())) => {}
                Answer::Fresh(Err(error)) | Answer::Cached(Err(error)) => {
                    cx.tell_failure(UiText::OpenLink, error);
                }
                Answer::Failed => cx.tell_failure(UiText::OpenLink, UiText::InternalError),
            },
            ViewersMsg::PageReady {
                path,
                document,
                job,
                answer,
            } => self.page_ready(&path, (&document, job), answer, cx),
            ViewersMsg::Played { path, answer } => {
                if let Err(error) = read_result(&path, answer) {
                    cx.tell_failure(UiText::OpenInPlayer, error);
                }
            }
            ViewersMsg::ProgramChosen(answer) => self.program_chosen(answer, cx),
            ViewersMsg::RequirementAnswered { path, retry, reply } => {
                if let crate::exec::Reply::Answered(answer) = reply {
                    self.requirement_answered(&path, retry, answer, cx);
                }
            }
        }
    }

    /// Ошибки чтения сказаны на прежнем языке, поэтому такие файлы читаются заново.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        if matches!(event, Event::Exec(ExecEvent::LanguageChanged)) {
            self.reread_failed(cx);
        }
    }

    /// Когда сменился текст, вкладка следует за ним. Когда сменились место, масштаб или размер
    /// кода, у PDF заново считается видимое.
    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Text(path) => self.sync_with_text(path, cx),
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

    /// Делает шаг плавной прокрутки у тех PDF на экране, чей срок наступил.
    fn deadline(&mut self, cx: &mut Cx<Self>) {
        let now = cx.now;
        let views = cx.views();
        let is_step_due = |path: &PathBuf| {
            content_rect(path, &views).is_some()
                && matches!(&self.tabs.get(path).map(|tab| &tab.content),
                    Some(TabContent::Pdf(Some(pdf_tab))) if pdf_tab.next_step_at(now).is_some_and(|at| at <= now))
        };
        let paths: Vec<PathBuf> = self.pdf_tabs().into_iter().filter(is_step_due).collect();
        for path in paths {
            self.settle(&path, cx);
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let AreaId::Viewer(path) = area else {
            return;
        };
        match input {
            Input::Action(action, _) => self.act(path, action, cx),
            Input::Pointer {
                at,
                button: Button::Left,
                spot: HitSpot::Viewer(spot),
                ..
            } => self.press(path, (spot, at), cx),
            Input::Drag { at, .. } => self.drag_to(path, at, cx),
            Input::Release { .. } | Input::Cancel(_) => {
                let is_dragged =
                    (self.tabs.get(path)).is_some_and(|tab| tab.last_drag_point.is_some());
                if is_dragged && let Some(tab) = self.tabs.get_mut(path, cx) {
                    tab.last_drag_point = None;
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
        let tab = self.tabs.get(path)?;
        let rect = views.place(&viewer_area(path.clone()))?.1.rect;

        Some(tab.hit_info(path, (rect, at, now), views))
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
            && let Some(tab) = self.tabs.get(path)
        {
            tab.paint(path, (rect, now), (style, views), out);
        }
    }

    /// Ближайший срок: кадр анимации картинки в активной панели или шаг плавной прокрутки архива,
    /// PDF и страницы Markdown на экране.
    fn next_deadline(&self, now: Instant, views: &ViewReader) -> Option<Deadline> {
        let visible_tabs = self
            .tabs
            .iter()
            .filter(|(path, _)| content_rect(path, views).is_some());
        let tab_deadline = |(path, tab): (&PathBuf, &ViewerTab)| match &tab.content {
            TabContent::Picture(picture_tab) if paint::is_active(path, views) => {
                picture_tab.frame(now).map(|(_, at)| Deadline {
                    at,
                    redraw: RedrawNeed::AtDeadline,
                    name: FRAME_DEADLINE,
                })
            }
            TabContent::Archive(archive_tab) => {
                archive_tab
                    .list_scroll
                    .animation_end(now)
                    .map(|at| Deadline {
                        at,
                        redraw: RedrawNeed::UntilDeadline,
                        name: SCROLL_DEADLINE,
                    })
            }
            TabContent::MarkdownPage(Some(page_tab)) => {
                page_tab.scroll.animation_end(now).map(|at| Deadline {
                    at,
                    redraw: RedrawNeed::UntilDeadline,
                    name: SCROLL_DEADLINE,
                })
            }
            TabContent::Pdf(Some(pdf_tab)) => pdf_tab.next_step_at(now).map(|at| Deadline {
                at,
                redraw: RedrawNeed::UntilDeadline,
                name: PAGES_DEADLINE,
            }),
            _ => None,
        };

        visible_tabs
            .filter_map(tab_deadline)
            .min_by_key(|deadline| deadline.at)
    }

    /// Все вкладки забываются, а файлы открытых текстов читаются заново.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Viewers::default();
    }
}
