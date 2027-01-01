//! Чтение файлов для просмотрщиков: картинка, кадр видео, архив, PDF. Здесь же вкладки следуют за
//! переименованными и закрытыми файлами.

use super::{
    ArchiveTab, PictureTab, TabContent, ViewerTab, Viewers, content_rect, msg,
    msg::{AfterInstall, ViewersMsg},
    pdf,
    pdf::{PdfTab, frame_in},
    read_failure, read_result, read_slot,
};
use pepe_core::visible_path;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    exec::{
        Cx, ViewReader,
        view::WorkRank,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    requirements::{
        Requirements,
        msg::{Purpose, RequirementAnswer, RequirementQuestion},
    },
    system::FileStamp,
    texts::view::{Text, content_kind},
    widget::list::ListScroll,
};

use pepe_lib::{
    infra::failure::Failure,
    vcs::lfs::Pointer,
    viewers::{
        archive::{self, ArchiveContents},
        kind::ContentKind,
    },
};
use pepe_ui::{
    picture::Picture,
    text::{Phrase, UiText, shown},
};

/// Чтение содержимого.
impl Viewers {
    /// Читает файл `path` открытого текста `opening_id`. Старая картинка, кадр или PDF остаётся во
    /// вкладке, пока не прочитается новое содержимое, а архив читается с пустого списка.
    fn read(
        &mut self,
        path: &Path,
        (opening_id, disk): (u64, Option<FileStamp>),
        cx: &mut Cx<Self>,
    ) {
        let kind = content_kind(path, &cx.views());
        let content = match kind {
            ContentKind::LfsPointer => {
                let text = cx.read::<Text>(&path.to_owned());
                let pointer = text.map(|text| text.snapshot.text()).unwrap_or_default();
                let Some(pointer) = Pointer::parse(pointer.as_bytes()) else {
                    return;
                };

                TabContent::Lfs(pointer)
            }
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
            ContentKind::MarkdownPage => TabContent::MarkdownPage(None),
            ContentKind::Text | ContentKind::GitPage => return,
        };
        let keeps_content = matches!(
            kind,
            ContentKind::Picture
                | ContentKind::Video
                | ContentKind::Pdf
                | ContentKind::MarkdownPage
        );
        match self.tabs.get_mut(&path.to_owned(), cx) {
            Some(tab) => {
                tab.disk = disk;
                if !keeps_content {
                    tab.content = content;
                }
            }
            None => {
                let last_drag_point = None;
                let tab = ViewerTab {
                    opening_id,
                    disk,
                    content,
                    last_drag_point,
                };
                self.tabs.insert(path.to_owned(), tab, cx);
            }
        }
        let (file_path, slot) = (path.to_owned(), read_slot(path));
        match kind {
            ContentKind::Picture => {
                let query = Query::new(WorkQueue::Reads, move |system| system.picture(&file_path));
                let path = path.to_owned();
                cx.query(query.in_slot(slot), move |answer| ViewersMsg::Decoded {
                    path: path.clone(),
                    answer,
                });
            }
            ContentKind::Video => {
                // ffmpeg работает долго и не должен задерживать чтение текстов.
                let query = Query::new(WorkQueue::Programs, move |system| {
                    system.video_preview(&file_path)
                });
                let query = query
                    .in_slot(slot)
                    .shown(UiText::WorkReadingVideoFrame, WorkRank::Requested);
                let path = path.to_owned();
                cx.query(query, move |answer| ViewersMsg::VideoFrameReady {
                    path: path.clone(),
                    answer,
                });
            }
            ContentKind::Archive(format) => {
                // Сжатый tar ради списка разжимается весь и тоже не должен задерживать чтение
                // текстов.
                let query = Query::cancellable(WorkQueue::Programs, move |system, cancel_token| {
                    system.archive(&file_path, format, &|| cancel_token.is_needed())
                });
                let path = path.to_owned();
                cx.query(query.in_slot(slot), move |answer| ViewersMsg::Listed {
                    path: path.clone(),
                    answer,
                });
            }
            ContentKind::Pdf => {
                let query = Query::new(WorkQueue::Reads, move |system| system.pdf(&file_path));
                let path = path.to_owned();
                cx.query(query.in_slot(slot), move |answer| ViewersMsg::PdfParsed {
                    path: path.clone(),
                    answer,
                });
            }
            ContentKind::MarkdownPage => {
                let query = Query::new(WorkQueue::Reads, move |system| {
                    system.markdown_page(&file_path)
                });
                let path = path.to_owned();
                cx.query(query.in_slot(slot), move |answer| {
                    ViewersMsg::MarkdownRead {
                        path: path.clone(),
                        answer,
                    }
                });
            }
            ContentKind::Text | ContentKind::GitPage => {}
            // Прежнее чтение было о содержимом, которого на диске больше нет.
            ContentKind::LfsPointer => cx.cancel(slot),
        }
    }

    /// Читает заново файлы, вместо содержимого которых показана ошибка.
    pub(super) fn reread_failed(&mut self, cx: &mut Cx<Self>) {
        let is_failed = |tab: &ViewerTab| match &tab.content {
            TabContent::Broken(_) | TabContent::Frame(Some(_)) => true,
            TabContent::Archive(archive_tab) => matches!(archive_tab.listing, Some(Err(_))),
            _ => false,
        };
        let failed_tabs: Vec<_> = (self.tabs.iter())
            .filter(|(_, tab)| is_failed(tab))
            .map(|(path, tab)| (path.clone(), (tab.opening_id, tab.disk)))
            .collect();
        for (path, read_params) in failed_tabs {
            self.read(&path, read_params, cx);
        }
    }

    /// Приводит вкладку к тексту `path`: заводит её, перечитывает, если файл на диске сменился,
    /// убирает, если текст закрыт, а если он переименован - переносит под новое имя.
    pub(super) fn sync_with_text(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let views = cx.views();
        let text = views.read::<Text>(path);
        let shown_text = text.filter(|_| content_kind(path, &views) != ContentKind::Text);
        let Some(text) = shown_text else {
            // Возможно, текст не закрыт, а переименован. Если вкладка уже перенесена под новое имя,
            // `rename` уберёт эту.
            let new_path = self
                .tabs
                .get(path)
                .and_then(|tab| find_renamed(tab.opening_id, &views));
            if let Some(to) = new_path {
                return self.rename(path, to, cx);
            }
            self.forget(path, cx);
            return;
        };
        let read_params = (text.opening_id, text.disk);
        if let Some(tab) = self.tabs.get(path) {
            if tab.disk != text.disk {
                self.read(path, read_params, cx);
            }
            return;
        }
        let from = self.tabs.iter().find(|(from, tab)| {
            tab.opening_id == text.opening_id && views.read::<Text>(*from).is_none()
        });
        match from.map(|(from, _)| from.clone()) {
            Some(from) => self.rename(&from, path.clone(), cx),
            None => self.read(path, read_params, cx),
        }
    }

    /// Переносит вкладку `from` под имя `to`, сохраняя масштаб и прокрутку. Если по новому имени
    /// это содержимое другого вида, оно читается заново.
    fn rename(&mut self, from: &PathBuf, to: PathBuf, cx: &mut Cx<Self>) {
        let read_params = cx
            .read::<Text>(&to)
            .map(|text| (text.opening_id, text.disk));
        if self.tabs.get(&to).is_some() || ContentKind::of(from) != ContentKind::of(&to) {
            self.forget(from, cx);
            if let Some(params) = read_params.filter(|_| self.tabs.get(&to).is_none()) {
                self.read(&to, params, cx);
            }
            return;
        }
        cx.cancel(read_slot(from));
        if let Some(pdf_tab) = self.pdf_tab_mut(from, cx) {
            pdf_tab.forget_requests(from, cx);
        }
        let Some(tab) = self.tabs.rename(from, to.clone(), cx) else {
            return;
        };
        // Ответы придут под прежним именем и пропадут, поэтому недочитанное читается заново под
        // новым.
        let is_loading = match &mut tab.content {
            TabContent::Reading
            | TabContent::Frame(None)
            | TabContent::Pdf(None)
            | TabContent::MarkdownPage(None) => true,
            TabContent::Archive(archive_tab) => {
                archive_tab.unpacking = false;
                archive_tab.listing.is_none()
            }
            _ => false,
        };
        match read_params {
            Some(params) if is_loading => self.read(&to, params, cx),
            Some((_, disk)) => tab.disk = disk,
            None => {}
        }
        self.settle(&to, cx);
    }

    /// Убирает вкладку закрытого текста и отменяет её чтение.
    fn forget(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if self.tabs.remove(path, cx).is_some() {
            cx.cancel(read_slot(path));
        }
    }

    /// Картинка прочитана. Если вкладку уже закрыли, она отбрасывается.
    pub(super) fn store_decoded(
        &mut self,
        path: &PathBuf,
        answer: Answer<Result<Picture, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let Some(tab) = self.tabs.get_mut(path, cx) else {
            return;
        };
        match read_result(path, answer) {
            Ok(picture) => {
                tab.content = TabContent::Picture(PictureTab::new(picture, None, cx.now))
            }
            Err(error) => {
                tab.content = TabContent::Broken(error.clone());
                cx.tell_failure(
                    UiText::WorkOpening,
                    error.of(Phrase::OfFile(shown(visible_path(path)))),
                );
            }
        }
    }

    /// Прочитан кадр видео. Об ошибке говорит строка статуса, и задаётся вопрос о недостающей
    /// программе.
    pub(super) fn video_frame_ready(
        &mut self,
        path: &PathBuf,
        answer: Answer<Result<(Picture, String), Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let Some(tab) = self.tabs.get_mut(path, cx) else {
            return;
        };
        let error = match read_result(path, answer) {
            Ok((frame, info)) => {
                tab.content = TabContent::Picture(PictureTab::new(frame, Some(info), cx.now));
                return;
            }
            Err(error) => error,
        };
        tab.content = TabContent::Frame(Some(error.clone()));
        cx.tell_failure(
            UiText::WorkOpening,
            error.of(Phrase::OfFile(shown(visible_path(path)))),
        );
        let programs = vec!["ffprobe", "ffmpeg"];
        self.ask_for_program(path, (programs, Purpose::Video), AfterInstall::Reread, cx);
    }

    /// Прочитан список архива. Если для этого не хватило программы, задаётся вопрос о ней.
    pub(super) fn store_archive_list(
        &mut self,
        path: &PathBuf,
        answer: Answer<(Result<ArchiveContents, Failure>, String)>,
        cx: &mut Cx<Self>,
    ) {
        let Some(archive_tab) = self.archive_tab_mut(path, cx) else {
            return;
        };
        let (listing, target) = match answer {
            Answer::Fresh(it) | Answer::Cached(it) => it,
            Answer::Failed => (Err(read_failure(path)), String::new()),
        };
        let is_failed = listing.is_err();
        archive_tab.listing = Some(listing.map(Arc::new));
        archive_tab.target = Some(target).filter(|name| !name.is_empty());
        let program = archive::program(path, archive_tab.format).filter(|_| is_failed);
        if let Some((program, extension)) = program {
            let purpose = Purpose::Archive(extension);
            self.ask_for_program(path, (vec![program], purpose), AfterInstall::Reread, cx);
        }
    }

    /// PDF разобран и показывается с начала. Об ошибке говорят надпись во вкладке и строка статуса.
    pub(super) fn pdf_parsed(
        &mut self,
        path: &PathBuf,
        answer: Answer<msg::ParsedPdf>,
        cx: &mut Cx<Self>,
    ) {
        let Some(tab) = self.tabs.get_mut(path, cx) else {
            return;
        };
        match pdf::parse_result(path, answer) {
            Ok(pdf_tab) => tab.content = TabContent::Pdf(Some(Box::new(pdf_tab))),
            Err(error) => {
                tab.content = TabContent::Broken(error.clone());
                cx.tell_failure(
                    UiText::WorkOpening,
                    error.of(Phrase::OfFile(shown(visible_path(path)))),
                );
            }
        }
        self.settle(path, cx);
    }

    /// Нарисована страница или миниатюра, или этого не вышло. Если вкладку уже закрыли, картинка отбрасывается.
    pub(super) fn page_ready(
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
        if let Some(pdf_tab) = self.pdf_tab_mut(path, cx) {
            pdf_tab.page_ready(document, job, picture);
        }
    }

    pub(super) fn pdf_tab_mut(&mut self, path: &PathBuf, cx: &mut Cx<Self>) -> Option<&mut PdfTab> {
        let content = &self.tabs.get(path)?.content;
        if !matches!(content, TabContent::Pdf(Some(_))) {
            return None;
        }
        match &mut self.tabs.get_mut(path, cx)?.content {
            TabContent::Pdf(Some(pdf_tab)) => Some(pdf_tab),
            _ => None,
        }
    }

    /// Обновляет PDF файла `path`, если он на экране: страницу в середине, прокрутку миниатюр и
    /// список страниц, которые нужно нарисовать.
    pub(super) fn settle(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let frame = content_rect(path, &cx.views()).map(|rect| frame_in(rect, &cx.views()));
        if let Some((pdf_tab, frame)) =
            frame.and_then(|frame| Some((self.pdf_tab_mut(path, cx)?, frame)))
        {
            pdf_tab.settle(path, frame, cx);
        }
    }

    /// Пути открытых PDF.
    pub(super) fn pdf_tabs(&self) -> Vec<PathBuf> {
        (self.tabs.iter())
            .filter(|(_, tab)| matches!(tab.content, TabContent::Pdf(Some(_))))
            .map(|(path, _)| path.clone())
            .collect()
    }

    pub(super) fn archive_tab_mut(
        &mut self,
        path: &PathBuf,
        cx: &mut Cx<Self>,
    ) -> Option<&mut ArchiveTab> {
        match &mut self.tabs.get_mut(path, cx)?.content {
            TabContent::Archive(archive_tab) => Some(archive_tab),
            _ => None,
        }
    }

    /// Спрашивает о первой из программ `programs`, которой не хватает для `purpose`. `retry` - что
    /// сделать, когда она будет.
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

    /// Программа найдена или установлена: распаковка начинается сразу, а файл перечитывается только
    /// после установки.
    pub(super) fn requirement_answered(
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
                    let read_params = (text.opening_id, text.disk);
                    self.read(path, read_params, cx);
                }
            }
            _ => {}
        }
    }
}

/// Путь, под которым сейчас открыт текст с номером открытия `opening_id`.
fn find_renamed(opening_id: u64, views: &ViewReader) -> Option<PathBuf> {
    let mut texts = views.ids::<Text>();

    texts
        .find(|path| {
            views
                .read::<Text>(path)
                .is_some_and(|text| text.opening_id == opening_id)
        })
        .cloned()
}
