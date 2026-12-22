//! Чтение вида файла: картинка, кадр видео, архив, PDF; переименование и забытые вкладки.

use super::msg::{AfterInstall, ViewersMsg};
use super::pdf::{PdfTab, frame_in};
use super::{
    ArchiveTab, PictureTab, TabContent, ViewerTab, Viewers, content_rect, failed, read_result,
    read_slot,
};
use super::{msg, pdf};
use crate::{
    exec::{
        Cx, ViewReader,
        view::WorkIndicator,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    requirements::{
        Requirements,
        msg::{Purpose, RequirementAnswer, RequirementQuestion},
    },
    status::msg::StatusMsg,
    system::FileStamp,
    texts::view::Text,
    widget::list::ListScroll,
};
use pepe_lib::viewers::{
    archive::{self, ArchiveContents},
    kind::ContentKind,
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
    fn read(&mut self, path: &Path, (opened, disk): (u64, Option<FileStamp>), cx: &mut Cx<Self>) {
        let kind = ContentKind::of(path);
        let shows = match kind {
            ContentKind::Picture => TabContent::Reading,
            ContentKind::Video => TabContent::Frame(None),
            ContentKind::Archive(format) => TabContent::Archive(ArchiveTab {
                format,
                listing: None,
                list_scroll: ListScroll::default(),
                unpacking: false,
                target: None,
            }),
            ContentKind::Pdf => TabContent::Pdf(None),
            ContentKind::Text => return,
        };
        let keeps = matches!(
            kind,
            ContentKind::Picture | ContentKind::Video | ContentKind::Pdf
        );
        match self.tabs.get_mut(&path.to_owned(), cx) {
            Some(sheet) => {
                sheet.disk = disk;
                if !keeps {
                    sheet.content = shows;
                }
            }
            None => {
                let pan = None;
                let sheet = ViewerTab {
                    opened,
                    disk,
                    content: shows,
                    last_drag_point: pan,
                };
                self.tabs.insert(path.to_owned(), sheet, cx);
            }
        }
        let (owned, slot) = (path.to_owned(), read_slot(path));
        match kind {
            ContentKind::Picture => {
                let query = Query::new(WorkQueue::Reads, move |system| system.picture(&owned));
                let path = path.to_owned();
                cx.query(query.in_slot(slot), move |answer| ViewersMsg::Decoded {
                    path: path.clone(),
                    answer,
                });
            }
            ContentKind::Video => {
                let query =
                    Query::new(WorkQueue::Reads, move |system| system.video_preview(&owned));
                let query = query
                    .in_slot(slot)
                    .indicator(WorkIndicator::ReadingVideoFrame);
                let path = path.to_owned();
                cx.query(query, move |answer| ViewersMsg::VideoFrameReady {
                    path: path.clone(),
                    answer,
                });
            }
            ContentKind::Archive(format) => {
                let query = Query::new(WorkQueue::Reads, move |system| {
                    system.archive(&owned, format)
                });
                let path = path.to_owned();
                cx.query(query.in_slot(slot), move |answer| ViewersMsg::Listed {
                    path: path.clone(),
                    answer,
                });
            }
            ContentKind::Pdf => {
                let query = Query::new(WorkQueue::Reads, move |system| system.pdf(&owned));
                let path = path.to_owned();
                cx.query(query.in_slot(slot), move |answer| ViewersMsg::PdfParsed {
                    path: path.clone(),
                    answer,
                });
            }
            ContentKind::Text => {}
        }
    }

    /// Текст `path` сменился, появился или исчез: вид встаёт, перечитывается со сменой файла
    /// на диске, следует за переименованным, уходит с закрытым.
    pub(super) fn follow(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let views = cx.views();
        let text = views.read::<Text>(path);
        let viewed = text.filter(|_| ContentKind::of(path) != ContentKind::Text);
        let Some(text) = viewed else {
            // Тот же текст под другим именем - переедет туда, когда о нём скажут; если уже
            // переехал - его вид на месте.
            let moved = self
                .tabs
                .get(path)
                .and_then(|sheet| renamed(sheet.opened, &views));
            if let Some(to) = moved {
                return self.moved(path, to, cx);
            }
            self.forget(path, cx);
            return;
        };
        let stamp = (text.opened, text.disk);
        if let Some(sheet) = self.tabs.get(path) {
            if sheet.disk != text.disk {
                self.read(path, stamp, cx);
            }
            return;
        }
        let from = self.tabs.iter().find(|(from, sheet)| {
            sheet.opened == text.opened && views.read::<Text>(*from).is_none()
        });
        match from.map(|(from, _)| from.clone()) {
            Some(from) => self.moved(&from, path.clone(), cx),
            None => self.read(path, stamp, cx),
        }
    }

    /// Вид `from` следует за текстом под имя `to` с масштабом и местом; другой вид файла - читается
    /// заново.
    fn moved(&mut self, from: &PathBuf, to: PathBuf, cx: &mut Cx<Self>) {
        let text = cx.read::<Text>(&to).map(|text| (text.opened, text.disk));
        if self.tabs.get(&to).is_some() || ContentKind::of(from) != ContentKind::of(&to) {
            self.forget(from, cx);
            if let Some(stamp) = text.filter(|_| self.tabs.get(&to).is_none()) {
                self.read(&to, stamp, cx);
            }
            return;
        }
        cx.cancel(read_slot(from));
        if let Some(book) = self.pdf_tab_mut(from, cx) {
            book.forget_requests(from, cx);
        }
        let Some(sheet) = self.tabs.rename(from, to.clone(), cx) else {
            return;
        };
        // Ответы идут по прежнему имени: недочитанное читается под новым.
        let loading = match &mut sheet.content {
            TabContent::Reading | TabContent::Frame(None) | TabContent::Pdf(None) => true,
            TabContent::Archive(packed) => {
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

    /// Вид закрытой вкладки забыт, его чтение отменено.
    fn forget(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if self.tabs.remove(path, cx).is_some() {
            cx.cancel(read_slot(path));
        }
    }

    /// Картинка прочитана; вида нет - отброшена.
    pub(super) fn decoded(
        &mut self,
        path: &PathBuf,
        answer: Answer<Result<Picture, String>>,
        cx: &mut Cx<Self>,
    ) {
        let Some(sheet) = self.tabs.get_mut(path, cx) else {
            return;
        };
        match read_result(path, answer) {
            Ok(picture) => {
                sheet.content = TabContent::Picture(PictureTab::new(picture, None, cx.now))
            }
            Err(error) => {
                sheet.content = TabContent::Broken(error.clone());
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
        let Some(sheet) = self.tabs.get_mut(path, cx) else {
            return;
        };
        let error = match read_result(path, answer) {
            Ok((frame, info)) => {
                sheet.content = TabContent::Picture(PictureTab::new(frame, Some(info), cx.now));
                return;
            }
            Err(error) => error,
        };
        sheet.content = TabContent::Frame(Some(error.clone()));
        cx.send(StatusMsg::Fail(format!("{}: {error}", path.display())));
        let programs = vec!["ffprobe", "ffmpeg"];
        self.ask_for_program(path, (programs, Purpose::Video), AfterInstall::Reread, cx);
    }

    /// Список архива пришёл; не прочитан без нужной программы - вопрос о ней.
    pub(super) fn listed(
        &mut self,
        path: &PathBuf,
        answer: Answer<(Result<ArchiveContents, String>, String)>,
        cx: &mut Cx<Self>,
    ) {
        let Some(packed) = self.archive_tab_mut(path, cx) else {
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
            self.ask_for_program(path, (vec![program], purpose), AfterInstall::Reread, cx);
        }
    }

    /// PDF разобран: встаёт с начала; отказ - надпись и строка статуса.
    pub(super) fn opened(
        &mut self,
        path: &PathBuf,
        answer: Answer<msg::ParsedPdf>,
        cx: &mut Cx<Self>,
    ) {
        let Some(sheet) = self.tabs.get_mut(path, cx) else {
            return;
        };
        match pdf::opened(path, answer) {
            Ok(book) => sheet.content = TabContent::Pdf(Some(Box::new(book))),
            Err(error) => {
                sheet.content = TabContent::Broken(error.clone());
                cx.send(StatusMsg::Fail(format!("{}: {error}", path.display())));
            }
        }
        self.settle(path, cx);
    }

    /// Страница или миниатюра нарисована; вида нет - отброшена.
    pub(super) fn paged(
        &mut self,
        path: &PathBuf,
        (document, job): (&pepe_lib::viewers::pdf::Document, msg::PageRequest),
        answer: Answer<Option<Picture>>,
        cx: &mut Cx<Self>,
    ) {
        let picture = match answer {
            Answer::Fresh(picture) | Answer::Cached(picture) => picture,
            Answer::Failed => None,
        };
        if let Some((book, picture)) = self.pdf_tab_mut(path, cx).zip(picture) {
            book.paged(document, job, picture);
        }
    }

    pub(super) fn pdf_tab_mut(&mut self, path: &PathBuf, cx: &mut Cx<Self>) -> Option<&mut PdfTab> {
        let shows = &self.tabs.get(path)?.content;
        if !matches!(shows, TabContent::Pdf(Some(_))) {
            return None;
        }
        match &mut self.tabs.get_mut(path, cx)?.content {
            TabContent::Pdf(Some(book)) => Some(book),
            _ => None,
        }
    }

    /// PDF файла `path` на экране: страница посередине, прокрутка полосы миниатюр, просьбы
    /// видимого.
    pub(super) fn settle(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let frame = content_rect(path, &cx.views()).map(|rect| frame_in(rect, &cx.views()));
        if let Some((book, frame)) =
            frame.and_then(|frame| Some((self.pdf_tab_mut(path, cx)?, frame)))
        {
            book.settle(path, frame, cx);
        }
    }

    /// Открытые PDF.
    pub(super) fn pdf_tabs(&self) -> Vec<PathBuf> {
        (self.tabs.iter())
            .filter(|(_, sheet)| matches!(sheet.content, TabContent::Pdf(Some(_))))
            .map(|(path, _)| path.clone())
            .collect()
    }

    pub(super) fn archive_tab_mut(
        &mut self,
        path: &PathBuf,
        cx: &mut Cx<Self>,
    ) -> Option<&mut ArchiveTab> {
        match &mut self.tabs.get_mut(path, cx)?.content {
            TabContent::Archive(packed) => Some(packed),
            _ => None,
        }
    }

    /// Вопрос `Requirements` о первой недостающей из программ для `purpose`; ответ - `retry`.
    pub(super) fn ask_for_program(
        &mut self,
        path: &Path,
        (programs, purpose): (Vec<&'static str>, Purpose),
        retry: AfterInstall,
        cx: &mut Cx<Self>,
    ) {
        let question = RequirementQuestion::Programs { programs, purpose };
        let path = path.to_owned();
        let slot = RequestSlot::for_file("need", &path);
        cx.ask::<Requirements>(question, slot, move |reply| {
            ViewersMsg::RequirementAnswered {
                path: path.clone(),
                retry,
                reply,
            }
        });
    }

    /// Программа есть или поставлена: распаковка начинается; вид перечитывается после
    /// установки.
    pub(super) fn needed(
        &mut self,
        path: &PathBuf,
        retry: AfterInstall,
        answer: RequirementAnswer,
        cx: &mut Cx<Self>,
    ) {
        match (retry, answer) {
            (AfterInstall::Unpack, RequirementAnswer::Present | RequirementAnswer::Installed) => {
                self.start_unpacking(path, cx)
            }
            (AfterInstall::Reread, RequirementAnswer::Installed) => {
                let text = cx
                    .read::<Text>(path)
                    .filter(|_| self.tabs.get(path).is_some());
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
fn renamed(opened: u64, views: &ViewReader) -> Option<PathBuf> {
    let mut texts = views.ids::<Text>();

    texts
        .find(|path| {
            views
                .read::<Text>(path)
                .is_some_and(|text| text.opened == opened)
        })
        .cloned()
}
