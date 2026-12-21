//! Чтение вида файла: картинка, кадр видео, архив, PDF; переименование и забытые вкладки.

use super::msg::{Retry, ViewersMsg};
use super::pdf::{Book, frame_in};
use super::{Packed, Sheet, Shot, Shows, Viewers, failed, picked, reading, room};
use super::{msg, pdf};
use crate::{
    exec::{
        Cx, ViewReader,
        view::WorkIndicator,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    need::{
        Need,
        msg::{Answer as Needed, Purpose, Question},
    },
    status::msg::StatusMsg,
    system::DiskStamp,
    texts::view::Text,
    widget::list::ListScroll,
};
use pepe_lib::viewers::{
    archive::{self, Listing},
    kind::ViewKind,
};
use pepe_ui::picture::Picture;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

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
                sight: ListScroll::default(),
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
                let query = Query::new(WorkQueue::Reads, move |world| world.picture(&owned));
                let path = path.to_owned();
                cx.query(query.in_slot(slot), move |answer| ViewersMsg::Decoded {
                    path: path.clone(),
                    answer,
                });
            }
            ViewKind::Video => {
                let query = Query::new(WorkQueue::Reads, move |world| world.video_preview(&owned));
                let query = query
                    .in_slot(slot)
                    .indicator(WorkIndicator::ReadingVideoFrame);
                let path = path.to_owned();
                cx.query(query, move |answer| ViewersMsg::Framed {
                    path: path.clone(),
                    answer,
                });
            }
            ViewKind::Archive(format) => {
                let query =
                    Query::new(WorkQueue::Reads, move |world| world.archive(&owned, format));
                let path = path.to_owned();
                cx.query(query.in_slot(slot), move |answer| ViewersMsg::Listed {
                    path: path.clone(),
                    answer,
                });
            }
            ViewKind::Pdf => {
                let query = Query::new(WorkQueue::Reads, move |world| world.pdf(&owned));
                let path = path.to_owned();
                cx.query(query.in_slot(slot), move |answer| ViewersMsg::Opened {
                    path: path.clone(),
                    answer,
                });
            }
            ViewKind::Text => {}
        }
    }

    /// Текст `path` сменился, появился или исчез: вид встаёт, перечитывается со сменой файла
    /// на диске, едет за переименованным, уходит с закрытым.
    pub(super) fn follow(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let seen = cx.views();
        let text = seen.read::<Text>(path);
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
        let from = self.sheets.iter().find(|(from, sheet)| {
            sheet.opened == text.opened && seen.read::<Text>(*from).is_none()
        });
        match from.map(|(from, _)| from.clone()) {
            Some(from) => self.moved(&from, path.clone(), cx),
            None => self.read(path, stamp, cx),
        }
    }

    /// Вид `from` едет за текстом под имя `to` с масштабом и местом; другой вид файла - читается
    /// заново.
    fn moved(&mut self, from: &PathBuf, to: PathBuf, cx: &mut Cx<Self>) {
        let text = cx.read::<Text>(&to).map(|text| (text.opened, text.disk));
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
    pub(super) fn decoded(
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
                cx.send(StatusMsg::Fail(format!("{}: {error}", path.display())));
            }
        }
    }

    /// Кадр видео пришёл; отказ - в строку статуса и вопрос о недостающей программе.
    pub(super) fn framed(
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
        cx.send(StatusMsg::Fail(format!("{}: {error}", path.display())));
        let programs = vec!["ffprobe", "ffmpeg"];
        self.lacking(path, (programs, Purpose::Video), Retry::Reread, cx);
    }

    /// Список архива пришёл; не прочитан без нужной программы - вопрос о ней.
    pub(super) fn listed(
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
    pub(super) fn opened(
        &mut self,
        path: &PathBuf,
        answer: Answer<msg::Opened>,
        cx: &mut Cx<Self>,
    ) {
        let Some(sheet) = self.sheets.get_mut(path, cx) else {
            return;
        };
        match pdf::opened(path, answer) {
            Ok(book) => sheet.shows = Shows::Pdf(Some(Box::new(book))),
            Err(error) => {
                sheet.shows = Shows::Broken(error.clone());
                cx.send(StatusMsg::Fail(format!("{}: {error}", path.display())));
            }
        }
        self.settle(path, cx);
    }

    /// Страница или миниатюра нарисована; вида нет - отброшена.
    pub(super) fn paged(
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

    pub(super) fn book_mut(&mut self, path: &PathBuf, cx: &mut Cx<Self>) -> Option<&mut Book> {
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
    pub(super) fn settle(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let frame = room(path, &cx.views()).map(|rect| frame_in(rect, &cx.views()));
        if let Some((book, frame)) = frame.and_then(|frame| Some((self.book_mut(path, cx)?, frame)))
        {
            book.settle(path, frame, cx);
        }
    }

    /// Открытые PDF.
    pub(super) fn books(&self) -> Vec<PathBuf> {
        (self.sheets.iter())
            .filter(|(_, sheet)| matches!(sheet.shows, Shows::Pdf(Some(_))))
            .map(|(path, _)| path.clone())
            .collect()
    }

    pub(super) fn packed(&mut self, path: &PathBuf, cx: &mut Cx<Self>) -> Option<&mut Packed> {
        match &mut self.sheets.get_mut(path, cx)?.shows {
            Shows::Archive(packed) => Some(packed),
            _ => None,
        }
    }

    /// Вопрос `Need` о первой недостающей из программ для `purpose`; ответ - `retry`.
    pub(super) fn lacking(
        &mut self,
        path: &Path,
        (programs, purpose): (Vec<&'static str>, Purpose),
        retry: Retry,
        cx: &mut Cx<Self>,
    ) {
        let question = Question::Programs { programs, purpose };
        let path = path.to_owned();
        let slot = RequestSlot::for_file("need", &path);
        cx.ask::<Need>(question, slot, move |reply| ViewersMsg::Needed {
            path: path.clone(),
            retry,
            reply,
        });
    }

    /// Программа есть или поставлена: распаковка начинается; вид перечитывается после
    /// установки.
    pub(super) fn needed(
        &mut self,
        path: &PathBuf,
        retry: Retry,
        answer: Needed,
        cx: &mut Cx<Self>,
    ) {
        match (retry, answer) {
            (Retry::Unpack, Needed::Present | Needed::Installed) => self.start_unpacking(path, cx),
            (Retry::Reread, Needed::Installed) => {
                let text = cx
                    .read::<Text>(path)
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
fn renamed(opened: u64, seen: &ViewReader) -> Option<PathBuf> {
    let mut texts = seen.ids::<Text>();

    texts
        .find(|path| {
            seen.read::<Text>(path)
                .is_some_and(|text| text.opened == opened)
        })
        .cloned()
}
