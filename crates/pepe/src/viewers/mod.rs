//! Просмотрщики: вид вкладки не текста - картинка с анимацией, кадр видео с проигрывателем,
//! PDF со страницами и миниатюрами, архив с распаковкой; надписи хода и отказов, перечитывание
//! сменившегося на диске. Вид едет за открытым текстом (`TextView.opened`): переименование его
//! не сбрасывает.

pub mod msg;
mod paint;
mod pdf;
pub mod view;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_lib::{
    editor::{list::scroll_lines, scroll::wheel_of},
    infra::util::relative,
    viewers::{
        archive::{self, Format, Listing},
        kind::ViewKind,
        pdf::ARROW,
        zoom::{PER_LINE, STEP, Spot, ZoomOp, zoom_key},
    },
};
use pepe_ui::{
    draw::base::{Zoom, ZoomButton, archive_rows},
    draw::{Display, Look, pen::ViewSpot},
    keys::Context,
    picture::Picture,
    text::{Phrase, Text as Label, t},
};

use crate::{
    exec::{
        Component, Cx, Due, Family, Frames, KeyRef, Part, Reader, Seen, Tracked, View, feeds,
        input::{Button, Grab, Input, K, Source, Under},
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, Keys, PlaceId, Point, Project, Rect, Sign,
        },
        work::{Answer, Lane, Query, Slot},
    },
    need::{
        Need,
        msg::{Answer as Needed, Purpose, Question},
    },
    status::msg::StatusMsg,
    texts::view::Text,
    widget::list::{Rows, Sight},
    world::DiskStamp,
};
use msg::{Retry, ViewersMsg};
use pdf::{Book, frame_in};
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

/// Чтение вида.
impl Viewers {
    /// Вид файла `path` текста `text` читается: картинка и архив - с нуля, у видео до кадра на
    /// месте надпись о ходе. Перечитываемая картинка стоит, пока не придёт новая.
    fn read(&mut self, path: &Path, (opened, disk): (u64, Option<DiskStamp>), cx: &mut Cx<Self>) {
        let kind = ViewKind::of(path);
        let shows = match kind {
            ViewKind::Picture => Shows::Reading,
            ViewKind::Video => Shows::Frame(None),
            ViewKind::Archive(format) => Shows::Archive(Packed {
                format,
                listing: None,
                sight: Sight::default(),
                unpacking: false,
                target: None,
            }),
            ViewKind::Pdf => Shows::Pdf(None),
            ViewKind::Text => return,
        };
        let keeps = matches!(kind, ViewKind::Picture | ViewKind::Video | ViewKind::Pdf);
        match self.sheets.get_mut(&path.to_owned(), cx) {
            Some(sheet) => {
                sheet.disk = disk;
                if !keeps {
                    sheet.shows = shows;
                }
            }
            None => {
                let pan = None;
                let sheet = Sheet {
                    opened,
                    disk,
                    shows,
                    pan,
                };
                self.sheets.insert(path.to_owned(), sheet, cx);
            }
        }
        let (owned, slot) = (path.to_owned(), reading(path));
        match kind {
            ViewKind::Picture => {
                let query = Query::new(Lane::Reads, move |world| world.picture(&owned));
                let path = path.to_owned();
                cx.query(query.at(slot), move |answer| ViewersMsg::Decoded {
                    path: path.clone(),
                    answer,
                });
            }
            ViewKind::Video => {
                let query = Query::new(Lane::Reads, move |world| world.video(&owned));
                let query = query.at(slot).sign(Sign::ReadingVideoFrame);
                let path = path.to_owned();
                cx.query(query, move |answer| ViewersMsg::Framed {
                    path: path.clone(),
                    answer,
                });
            }
            ViewKind::Archive(format) => {
                let query = Query::new(Lane::Reads, move |world| world.archive(&owned, format));
                let path = path.to_owned();
                cx.query(query.at(slot), move |answer| ViewersMsg::Listed {
                    path: path.clone(),
                    answer,
                });
            }
            ViewKind::Pdf => {
                let query = Query::new(Lane::Reads, move |world| world.pdf(&owned));
                let path = path.to_owned();
                cx.query(query.at(slot), move |answer| ViewersMsg::Opened {
                    path: path.clone(),
                    answer,
                });
            }
            ViewKind::Text => {}
        }
    }

    /// Текст `path` сменился, появился или исчез: вид встаёт, перечитывается со сменой файла
    /// на диске, едет за переименованным, уходит с закрытым.
    fn follow(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let seen = cx.seen();
        let text = seen.see::<Text>(path);
        let viewed = text.filter(|_| ViewKind::of(path) != ViewKind::Text);
        let Some(text) = viewed else {
            // Тот же текст под другим именем - переедет туда, когда о нём скажут; если уже
            // переехал - его вид на месте.
            let moved = self
                .sheets
                .get(path)
                .and_then(|sheet| renamed(sheet.opened, &seen));
            if let Some(to) = moved {
                return self.moved(path, to, cx);
            }
            self.forget(path, cx);
            return;
        };
        let stamp = (text.opened, text.disk);
        if let Some(sheet) = self.sheets.get(path) {
            if sheet.disk != text.disk {
                self.read(path, stamp, cx);
            }
            return;
        }
        let from = self
            .sheets
            .iter()
            .find(|(from, sheet)| sheet.opened == text.opened && seen.see::<Text>(*from).is_none());
        match from.map(|(from, _)| from.clone()) {
            Some(from) => self.moved(&from, path.clone(), cx),
            None => self.read(path, stamp, cx),
        }
    }

    /// Вид `from` едет за текстом под имя `to` с масштабом и местом; другой вид файла - читается
    /// заново.
    fn moved(&mut self, from: &PathBuf, to: PathBuf, cx: &mut Cx<Self>) {
        let text = cx.see::<Text>(&to).map(|text| (text.opened, text.disk));
        if self.sheets.get(&to).is_some() || ViewKind::of(from) != ViewKind::of(&to) {
            self.forget(from, cx);
            if let Some(stamp) = text.filter(|_| self.sheets.get(&to).is_none()) {
                self.read(&to, stamp, cx);
            }
            return;
        }
        cx.cancel(reading(from));
        if let Some(book) = self.book_mut(from, cx) {
            book.forget_requests(from, cx);
        }
        let Some(sheet) = self.sheets.rename(from, to.clone(), cx) else {
            return;
        };
        // Ответы идут по прежнему имени: недочитанное читается под новым.
        let loading = match &mut sheet.shows {
            Shows::Reading | Shows::Frame(None) | Shows::Pdf(None) => true,
            Shows::Archive(packed) => {
                packed.unpacking = false;
                packed.listing.is_none()
            }
            _ => false,
        };
        match text {
            Some(stamp) if loading => self.read(&to, stamp, cx),
            Some((_, disk)) => sheet.disk = disk,
            None => {}
        }
        self.settle(&to, cx);
    }

    /// Вид закрытой вкладки забыт, его чтение снято.
    fn forget(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if self.sheets.remove(path, cx).is_some() {
            cx.cancel(reading(path));
        }
    }

    /// Картинка прочитана; вида нет - отброшена.
    fn decoded(
        &mut self,
        path: &PathBuf,
        answer: Answer<Result<Picture, String>>,
        cx: &mut Cx<Self>,
    ) {
        let Some(sheet) = self.sheets.get_mut(path, cx) else {
            return;
        };
        match picked(path, answer) {
            Ok(picture) => sheet.shows = Shows::Picture(Shot::new(picture, None, cx.now)),
            Err(error) => {
                sheet.shows = Shows::Broken(error.clone());
                cx.to(StatusMsg::Fail(format!("{}: {error}", path.display())));
            }
        }
    }

    /// Кадр видео пришёл; отказ - в строку статуса и вопрос о недостающей программе.
    fn framed(
        &mut self,
        path: &PathBuf,
        answer: Answer<Result<(Picture, String), String>>,
        cx: &mut Cx<Self>,
    ) {
        let Some(sheet) = self.sheets.get_mut(path, cx) else {
            return;
        };
        let error = match picked(path, answer) {
            Ok((frame, info)) => {
                sheet.shows = Shows::Picture(Shot::new(frame, Some(info), cx.now));
                return;
            }
            Err(error) => error,
        };
        sheet.shows = Shows::Frame(Some(error.clone()));
        cx.to(StatusMsg::Fail(format!("{}: {error}", path.display())));
        let programs = vec!["ffprobe", "ffmpeg"];
        self.lacking(path, (programs, Purpose::Video), Retry::Reread, cx);
    }

    /// Список архива пришёл; не прочитан без нужной программы - вопрос о ней.
    fn listed(
        &mut self,
        path: &PathBuf,
        answer: Answer<(Result<Listing, String>, String)>,
        cx: &mut Cx<Self>,
    ) {
        let Some(packed) = self.packed(path, cx) else {
            return;
        };
        let (listing, target) = match answer {
            Answer::Fresh(it) | Answer::Cached(it) => it,
            Answer::Failed => (Err(failed(path)), String::new()),
        };
        let failed = listing.is_err();
        packed.listing = Some(listing.map(Arc::new));
        packed.target = Some(target).filter(|name| !name.is_empty());
        let program = archive::program(path, packed.format).filter(|_| failed);
        if let Some((program, extension)) = program {
            let purpose = Purpose::Archive(extension);
            self.lacking(path, (vec![program], purpose), Retry::Reread, cx);
        }
    }

    /// PDF разобран: встаёт с начала; отказ - надпись и строка статуса.
    fn opened(&mut self, path: &PathBuf, answer: Answer<msg::Opened>, cx: &mut Cx<Self>) {
        let Some(sheet) = self.sheets.get_mut(path, cx) else {
            return;
        };
        match pdf::opened(path, answer) {
            Ok(book) => sheet.shows = Shows::Pdf(Some(Box::new(book))),
            Err(error) => {
                sheet.shows = Shows::Broken(error.clone());
                cx.to(StatusMsg::Fail(format!("{}: {error}", path.display())));
            }
        }
        self.settle(path, cx);
    }

    /// Страница или миниатюра нарисована; вида нет - отброшена.
    fn paged(
        &mut self,
        path: &PathBuf,
        (document, job): (&pepe_lib::viewers::pdf::Document, msg::Job),
        answer: Answer<Option<Picture>>,
        cx: &mut Cx<Self>,
    ) {
        let picture = match answer {
            Answer::Fresh(picture) | Answer::Cached(picture) => picture,
            Answer::Failed => None,
        };
        if let Some((book, picture)) = self.book_mut(path, cx).zip(picture) {
            book.paged(document, job, picture);
        }
    }

    fn book_mut(&mut self, path: &PathBuf, cx: &mut Cx<Self>) -> Option<&mut Book> {
        let shows = &self.sheets.get(path)?.shows;
        if !matches!(shows, Shows::Pdf(Some(_))) {
            return None;
        }
        match &mut self.sheets.get_mut(path, cx)?.shows {
            Shows::Pdf(Some(book)) => Some(book),
            _ => None,
        }
    }

    /// PDF файла `path` на экране: страница посередине, подъезд полосы, просьбы видимого.
    fn settle(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let frame = room(path, &cx.seen()).map(|rect| frame_in(rect, &cx.seen()));
        if let Some((book, frame)) = frame.and_then(|frame| Some((self.book_mut(path, cx)?, frame)))
        {
            book.settle(path, frame, cx);
        }
    }

    /// Открытые PDF.
    fn books(&self) -> Vec<PathBuf> {
        (self.sheets.iter())
            .filter(|(_, sheet)| matches!(sheet.shows, Shows::Pdf(Some(_))))
            .map(|(path, _)| path.clone())
            .collect()
    }

    fn packed(&mut self, path: &PathBuf, cx: &mut Cx<Self>) -> Option<&mut Packed> {
        match &mut self.sheets.get_mut(path, cx)?.shows {
            Shows::Archive(packed) => Some(packed),
            _ => None,
        }
    }

    /// Вопрос `Need` о первой недостающей из программ для `purpose`; ответ - `retry`.
    fn lacking(
        &mut self,
        path: &Path,
        (programs, purpose): (Vec<&'static str>, Purpose),
        retry: Retry,
        cx: &mut Cx<Self>,
    ) {
        let question = Question::Programs { programs, purpose };
        let path = path.to_owned();
        let slot = Slot::of("need", &path);
        cx.ask::<Need>(question, slot, move |reply| ViewersMsg::Needed {
            path: path.clone(),
            retry,
            reply,
        });
    }

    /// Программа есть или поставлена: распаковка начинается; вид перечитывается после
    /// установки.
    fn needed(&mut self, path: &PathBuf, retry: Retry, answer: Needed, cx: &mut Cx<Self>) {
        match (retry, answer) {
            (Retry::Unpack, Needed::Present | Needed::Installed) => self.start_unpacking(path, cx),
            (Retry::Reread, Needed::Installed) => {
                let text = cx
                    .see::<Text>(path)
                    .filter(|_| self.sheets.get(path).is_some());
                if let Some(text) = text {
                    let stamp = (text.opened, text.disk);
                    self.read(path, stamp, cx);
                }
            }
            _ => {}
        }
    }
}

/// Тот же текст `opened` под другим именем.
fn renamed(opened: u64, seen: &Seen) -> Option<PathBuf> {
    let mut texts = seen.ids::<Text>();

    texts
        .find(|path| {
            seen.see::<Text>(path)
                .is_some_and(|text| text.opened == opened)
        })
        .cloned()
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

/// Масштаб, протяжка, листание.
impl Viewers {
    /// Масштаб картинки `path` после `op` в её месте.
    fn zoom(&mut self, path: &PathBuf, op: ZoomOp, cx: &mut Cx<Self>) {
        let Some(rect) = room(path, &cx.seen()) else {
            return;
        };
        let Some(Sheet {
            shows: Shows::Picture(shot),
            ..
        }) = self.sheets.get_mut(path, cx)
        else {
            return;
        };
        let room = (rect.width as usize, rect.height as usize);
        shot.zoom = Spot::new(&shot.picture, shot.zoom, room, (0.0, 0.0)).apply(op);
    }

    /// Клавиша вида: масштаб картинки, распаковка и листание архива.
    fn act(&mut self, path: &PathBuf, act: K, cx: &mut Cx<Self>) {
        let picture = matches!(
            self.sheets.get(path).map(|sheet| &sheet.shows),
            Some(Shows::Picture(_))
        );
        if let Some(op) = zoom_key(act).filter(|_| picture) {
            return self.zoom(path, op, cx);
        }
        if act == K::ArchiveUnpack {
            return self.unpack(path, cx);
        }
        if let Some(rect) = room(path, &cx.seen()) {
            let (frame, now) = (frame_in(rect, &cx.seen()), cx.now);
            let page = (frame.view / frame.line).max(1) as f64;
            let lines = scroll_lines(Some(act), ARROW, page);
            if let Some((book, lines)) = self.book_mut(path, cx).zip(lines) {
                book.push(lines, frame, now);
                return self.settle(path, cx);
            }
        }
        let (now, page) = (cx.now, archive_page(path, &cx.seen()));
        let Some(packed) = self.packed(path, cx) else {
            return;
        };
        if let Some(lines) = scroll_lines(Some(act), 1.0, page as f64) {
            let rows = Rows::Even {
                count: packed.count(),
                page,
            };
            packed.sight.push(lines, rows, now);
        }
    }

    /// Нажатие левой кнопкой на место вида.
    fn press(&mut self, path: &PathBuf, (spot, at): (ViewSpot, Point), cx: &mut Cx<Self>) {
        match spot {
            ViewSpot::Play | ViewSpot::Player => self.play(path, cx),
            ViewSpot::Zoom(button) => {
                let op = match button {
                    ZoomButton::Out => ZoomOp::By(1.0 / STEP, None),
                    ZoomButton::Toggle => ZoomOp::Toggle,
                    ZoomButton::In => ZoomOp::By(STEP, None),
                    ZoomButton::Fit => ZoomOp::Fit,
                };
                self.zoom(path, op, cx);
            }
            ViewSpot::Picture => {
                if let Some(sheet) = self.sheets.get_mut(path, cx) {
                    sheet.pan = Some(at);
                    cx.grab(Grab::Hold);
                }
            }
            ViewSpot::Unpack => self.unpack(path, cx),
            ViewSpot::Thumb(page) => {
                let Some(rect) = room(path, &cx.seen()) else {
                    return;
                };
                let (frame, now) = (frame_in(rect, &cx.seen()), cx.now);
                if let Some(book) = self.book_mut(path, cx) {
                    book.go_to(page, frame, now);
                    self.settle(path, cx);
                }
            }
        }
    }

    /// Протяжка картинки: середина идёт за указателем.
    fn pull(&mut self, path: &PathBuf, at: Point, cx: &mut Cx<Self>) {
        let from = (self.sheets.get_mut(path, cx)).and_then(|sheet| sheet.pan.replace(at));
        if let Some(from) = from {
            self.zoom(path, ZoomOp::Pan((at.x - from.x, at.y - from.y)), cx);
        }
    }

    /// Колесо: картинка масштабируется вокруг точки `at`, архив листается.
    fn wheel(&mut self, path: &PathBuf, (at, wheel): (Point, WheelOf), cx: &mut Cx<Self>) {
        let seen = cx.seen();
        let (Some(rect), line) = (room(path, &seen), seen.look().line() as f64) else {
            return;
        };
        let (now, page) = (cx.now, archive_page(path, &seen));
        match self.sheets.get(path).map(|sheet| &sheet.shows) {
            Some(Shows::Picture(_)) => {
                use pepe_lib::editor::scroll::WheelInput::{Drag, Push};
                if let Push(lines) | Drag(lines) = wheel_of(wheel.0, wheel.1, line) {
                    let at = (at.x - rect.x, at.y - rect.y);
                    self.zoom(path, ZoomOp::By(PER_LINE.powf(-lines as f32), Some(at)), cx);
                }
            }
            Some(Shows::Archive(_)) => {
                if let Some(packed) = self.packed(path, cx) {
                    let rows = Rows::Even {
                        count: packed.count(),
                        page,
                    };
                    packed.sight.wheel(wheel, line, rows, now);
                }
            }
            Some(Shows::Pdf(Some(_))) => {
                let frame = frame_in(rect, &seen);
                if let Some(book) = self.book_mut(path, cx) {
                    book.wheel((at.x - rect.x, wheel), (frame, line), now);
                    self.settle(path, cx);
                }
            }
            _ => {}
        }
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
