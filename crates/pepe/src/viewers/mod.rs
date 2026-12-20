//! Просмотрщики: вид вкладки не текста - картинка с анимацией, кадр видео с проигрывателем,
//! PDF со страницами и миниатюрами, архив с распаковкой; надписи хода и отказов, перечитывание
//! сменившегося на диске. Вид едет за открытым текстом (`TextView.opened`): переименование его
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

use pepe_lib::{
    infra::util::relative,
    viewers::{
        archive::{self, Format, Listing},
        kind::ViewKind,
        zoom::Spot,
    },
};
use pepe_ui::{
    draw::base::{Zoom, archive_rows},
    draw::{Display, Look},
    keys::Context,
    picture::Picture,
    text::{Phrase, Text as Label, t},
};

use crate::{
    exec::{
        Component, Cx, Due, Family, Frames, KeyRef, Part, Reader, Seen, Tracked, View, feeds,
        input::{Button, Input, Source, Under},
        view::{Area, AreaId, AreaKind, AreaRef, AreaView, Keys, PlaceId, Point, Project, Rect},
        work::{Answer, Lane, Query, Slot},
    },
    need::msg::Purpose,
    status::msg::StatusMsg,
    widget::list::Sight,
    world::DiskStamp,
};
use msg::{Retry, ViewersMsg};
use pdf::Book;
use view::{ACTS, Viewed, ViewedView, view_area};

const FRAME_DEADLINE: &str = "кадр анимации";
const GLIDE_DEADLINE: &str = "доезд списка архива";
const PAGES_DEADLINE: &str = "доезд страниц PDF";

/// Чтение вида файла: повторное снимает прежнее.
fn reading(path: &Path) -> Slot {
    Slot::of("view", path)
}

/// Картинка во вкладке; `since` - начало анимации.
#[derive(Debug)]
struct Shot {
    picture: Arc<Picture>,
    zoom: Option<Zoom>,
    since: Instant,
    video: Option<String>,
}

#[derive(Debug)]
struct Packed {
    format: Format,
    /// `None` - читается.
    listing: Option<Result<Arc<Listing>, String>>,
    sight: Sight,
    unpacking: bool,
    /// Имя места распаковки: считается в работе, без диска в доставке.
    target: Option<String>,
}

impl Packed {
    fn count(&self) -> usize {
        match &self.listing {
            Some(Ok(listing)) => listing.entries.len(),
            _ => 0,
        }
    }

    fn button(&self) -> String {
        match (self.unpacking, &self.target, self.format) {
            (true, ..) => t(Label::Unpacking).into(),
            (_, None, _) => t(Label::Unpack).into(),
            (_, Some(name), Format::Gz) => Phrase::UnpackToFile(&name).to_string(),
            (_, Some(name), _) => Phrase::UnpackToFolder(&name).to_string(),
        }
    }
}

#[derive(Debug)]
enum Shows {
    /// Картинка читается.
    Reading,
    Picture(Shot),
    /// Кадр видео готовится (`None`) или не получен.
    Frame(Option<String>),
    /// Картинка или PDF не прочитались.
    Broken(String),
    Archive(Packed),
    /// PDF разбирается (`None`) или открыт: в коробке - он в разы крупнее остальных.
    Pdf(Option<Box<Book>>),
}

/// Вид вкладки.
#[derive(Debug)]
struct Sheet {
    /// Открытие текста, за которым вид едет.
    opened: u64,
    /// Отметка файла, которую видел последний начатый чтением.
    disk: Option<DiskStamp>,
    shows: Shows,
    /// Прошлая точка протяжки картинки.
    pan: Option<Point>,
}

#[derive(Default)]
pub struct Viewers {
    sheets: Tracked<Sheet>,
}

feeds! { Viewers {
    sheets: Sheet[path: PathBuf] => {
        Viewed(path),
        Area(AreaRef { part: Part::Viewers, area: AreaId::View(path) }),
    }
} }

impl View<Viewed> for Sheet {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> ViewedView {
        let note = |error, title: Label, detail: &str| ViewedView::Note {
            error,
            title: t(title).into(),
            detail: detail.into(),
        };
        match &self.shows {
            Shows::Reading => ViewedView::Reading,
            Shows::Frame(None) => note(false, Label::GettingFrame, ""),
            Shows::Frame(Some(error)) => note(true, Label::FrameFailed, error),
            Shows::Broken(error) => note(true, unreadable(path), error),
            Shows::Pdf(None) => ViewedView::Pdf {
                pages: None,
                current: 0,
                top: 0.0,
                strip: 0.0,
                drawn: Vec::new(),
                thumbs: Vec::new(),
            },
            Shows::Pdf(Some(book)) => {
                let (drawn, thumbs) = book.pictures();
                ViewedView::Pdf {
                    pages: Some(book.pages.len()),
                    current: book.current,
                    top: book.sight.top(),
                    strip: book.strip.top(),
                    drawn,
                    thumbs,
                }
            }
            Shows::Picture(shot) => {
                // Действующий масштаб - по месту под полосой, как спот main.
                seen.see::<crate::panes::view::Islands>(&());
                seen.place(&view_area(path.clone()));
                let room = room(path, &seen.seen());
                let room = room.map(|rect| (rect.width as usize, rect.height as usize));
                let spot = room.map(|room| Spot::new(&shot.picture, shot.zoom, room, (0.0, 0.0)));
                ViewedView::Picture {
                    size: (shot.picture.width, shot.picture.height),
                    frames: shot.picture.frames.len(),
                    zoom: shot.zoom,
                    scale: spot.map(|spot| spot.zoom.scale),
                    video: shot.video.clone(),
                }
            }
            Shows::Archive(packed) => ViewedView::Archive {
                count: packed.listing.as_ref().map(|listing| match listing {
                    Ok(listing) => Ok(listing.count),
                    Err(error) => Err(error.clone()),
                }),
                top: packed.sight.top(),
                button: packed.button(),
                unpacking: packed.unpacking,
            },
        }
    }
}

impl View<Area> for Sheet {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> AreaView {
        let keys = Keys {
            context: Context::Viewer,
            text: false,
            passing: false,
        };

        AreaView {
            keys: Some(keys),
            acts: ACTS,
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}

/// Место вида файла `path` под полосой; нет места - вид не на экране.
fn room(path: &Path, seen: &Seen) -> Option<Rect> {
    paint::pane(path, seen)
}

/// Заголовок отказа чтения вида файла `path`.
fn unreadable(path: &Path) -> Label {
    match ViewKind::of(path) {
        ViewKind::Pdf => Label::PdfUnreadable,
        _ => Label::PictureUnreadable,
    }
}

fn failed(path: &Path) -> String {
    Phrase::ReadFailed(&path.display()).to_string()
}

/// Итог работы чтения: упавшая работа - "не прочитан".
fn picked<V>(path: &Path, answer: Answer<Result<V, String>>) -> Result<V, String> {
    match answer {
        Answer::Fresh(it) | Answer::Cached(it) => it,
        Answer::Failed => Err(failed(path)),
    }
}

impl Shot {
    fn new(picture: Picture, video: Option<String>, since: Instant) -> Self {
        Shot {
            picture: Arc::new(picture),
            zoom: None,
            since,
            video,
        }
    }

    /// Кадр анимации в `now` и когда сменится; `None` - не анимация.
    fn frame(&self, now: Instant) -> Option<(usize, Instant)> {
        let elapsed = now.saturating_duration_since(self.since);
        let (frame, left) = self.picture.frame_at(elapsed)?;

        Some((frame, now + left))
    }
}

/// Распаковка и проигрыватель.
impl Viewers {
    /// Распаковка архива `path` в папку рядом; нужна программа - сначала вопрос о ней.
    fn unpack(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(format) = self.packed(path, cx).map(|packed| packed.format) else {
            return;
        };
        match archive::program(path, format) {
            Some((program, extension)) => {
                let purpose = Purpose::Archive(extension);
                self.lacking(path, (vec![program], purpose), Retry::Unpack, cx);
            }
            None => self.start_unpacking(path, cx),
        }
    }

    /// Распаковка начинается; уже идёт - ничего.
    fn start_unpacking(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let packed = self.packed(path, cx).filter(|packed| !packed.unpacking);
        let Some(packed) = packed else {
            return;
        };
        packed.unpacking = true;
        let (owned, format) = (path.clone(), packed.format);
        let query = Query::new(Lane::Files, move |world| world.unpack(&owned, format));
        let query = query.at(Slot::of("unpack", path)).keep();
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
        if let Some(packed) = self.packed(path, cx) {
            packed.unpacking = false;
            packed.target = Some(next).filter(|name| !name.is_empty());
        }
        match done {
            Ok(target) => {
                let root = cx.see::<Project>(&());
                let shown = root.map_or(&*target, |root| relative(&target, root));
                cx.to(StatusMsg::Done(
                    Phrase::Unpacked(&shown.display()).to_string(),
                ));
            }
            Err(error) => cx.to(StatusMsg::Fail(Phrase::NotUnpacked(&error).to_string())),
        }
    }

    /// Видео открывает программа системы.
    fn play(&mut self, path: &Path, cx: &mut Cx<Self>) {
        let playable =
            (self.sheets.get(&path.to_owned())).is_some_and(|sheet| sheet.playable(path));
        if !playable {
            return;
        }
        let (owned, path) = (path.to_owned(), path.to_owned());
        let query = Query::new(Lane::Tools, move |world| world.play(&owned));
        cx.query(query, move |answer| ViewersMsg::Played {
            path: path.clone(),
            answer,
        });
    }
}

type WheelOf = (winit::event::MouseScrollDelta, winit::event::TouchPhase);

/// Строк списка архива в месте его вида.
fn archive_page(path: &Path, seen: &Seen) -> usize {
    let rect = room(path, seen).unwrap_or_default();

    archive_rows(rect.area(), seen.look().scale.ui).max(1)
}

impl Component for Viewers {
    const PART: Part = Part::Viewers;
    const WATCHES: &'static [Family] = &[Family::Text, Family::Place, Family::Style];
    type Msg = ViewersMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: ViewersMsg, cx: &mut Cx<Self>) {
        match msg {
            ViewersMsg::Decoded { path, answer } => self.decoded(&path, answer, cx),
            ViewersMsg::Framed { path, answer } => self.framed(&path, answer, cx),
            ViewersMsg::Listed { path, answer } => self.listed(&path, answer, cx),
            ViewersMsg::Unpacked { path, answer } => self.unpacked(&path, answer, cx),
            ViewersMsg::Opened { path, answer } => self.opened(&path, answer, cx),
            ViewersMsg::Paged {
                path,
                document,
                job,
                answer,
            } => self.paged(&path, (&document, job), answer, cx),
            ViewersMsg::Played { path, answer } => {
                if let Err(error) = picked(&path, answer) {
                    cx.to(StatusMsg::Fail(error));
                }
            }
            ViewersMsg::Needed { path, retry, reply } => {
                if let crate::exec::Reply::Answered(answer) = reply {
                    self.needed(&path, retry, answer, cx);
                }
            }
        }
    }

    /// Текст сменился - вид за ним; место вида или размеры вида (масштаб, размер кода)
    /// сменились - видимое у PDF.
    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        match key {
            KeyRef::Text(path) => self.follow(path, cx),
            KeyRef::Place(PlaceId {
                area:
                    AreaRef {
                        part: Part::Viewers,
                        area: AreaId::View(path),
                    },
                ..
            }) => self.settle(path, cx),
            KeyRef::Style(()) => {
                for path in self.books() {
                    self.settle(&path, cx);
                }
            }
            _ => {}
        }
    }

    /// Шаг доезда страниц PDF на экране.
    fn deadline(&mut self, cx: &mut Cx<Self>) {
        let now = cx.now;
        let seen = cx.seen();
        let due = |path: &PathBuf| {
            room(path, &seen).is_some()
                && matches!(&self.sheets.get(path).map(|sheet| &sheet.shows),
                    Some(Shows::Pdf(Some(book))) if book.due(now).is_some_and(|at| at <= now))
        };
        let paths: Vec<PathBuf> = self.books().into_iter().filter(due).collect();
        for path in paths {
            self.settle(&path, cx);
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let AreaId::View(path) = area else {
            return;
        };
        match input {
            Input::Act(act, _) => self.act(path, act, cx),
            Input::Pointer {
                at,
                button: Button::Left,
                source: Source::View(spot),
                ..
            } => self.press(path, (spot, at), cx),
            Input::Drag { at, .. } => self.pull(path, at, cx),
            Input::Drop { .. } | Input::Cancel(_) => {
                if let Some(sheet) = self.sheets.get_mut(path, cx) {
                    sheet.pan = None;
                }
            }
            Input::Wheel { at, delta, phase } => self.wheel(path, (at, (delta, phase)), cx),
            _ => {}
        }
    }

    fn under(&self, area: &AreaId, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        let AreaId::View(path) = area else {
            return None;
        };
        let sheet = self.sheets.get(path)?;
        let place = seen.place(&view_area(path.clone()))?.1.rect;

        Some(sheet.under(path, (place, at, now), seen))
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        now: Instant,
        look: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        if let AreaId::View(path) = area
            && let Some(sheet) = self.sheets.get(path)
        {
            sheet.paint(path, (rect, now), (look, seen), out);
        }
    }

    /// Смена кадра анимации - только у вида активной панели, доезд списка архива и страниц PDF -
    /// у вида на экране.
    fn next_deadline(&self, now: Instant, seen: &Seen) -> Option<Due> {
        let shown = self
            .sheets
            .iter()
            .filter(|(path, _)| room(path, seen).is_some());
        let due = |(path, sheet): (&PathBuf, &Sheet)| match &sheet.shows {
            Shows::Picture(shot) if paint::active(path, seen) => {
                shot.frame(now).map(|(_, at)| Due {
                    at,
                    frames: Frames::Once,
                    why: FRAME_DEADLINE,
                })
            }
            Shows::Archive(packed) => packed.sight.due(now).map(|at| Due {
                at,
                frames: Frames::Until,
                why: GLIDE_DEADLINE,
            }),
            Shows::Pdf(Some(book)) => book.due(now).map(|at| Due {
                at,
                frames: Frames::Until,
                why: PAGES_DEADLINE,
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
