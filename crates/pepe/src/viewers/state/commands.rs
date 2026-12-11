//! Вход просмотрщиков: масштаб и протяжка картинки, проигрыватель видео, листание и доезд PDF
//! и архива в обеих панелях, переход по миниатюре, распаковка, ответы потоков чтения вида. Место
//! вида - `Cx.geometry`, ширина знака - `Cx.measure`.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_ui::keys::Act;

use crate::{
    app::{Answer, Cx, Fx, Keep, ask::Ticket},
    chrome::{
        busy::msg::BackgroundWork,
        busy::msg::BusyMsg,
        need::msg::{NeedAnswer, Purpose},
        notice::msg::NoticeMsg,
    },
    editor::{keys::scroll_lines, scroll::WheelInput},
    paint::{self, Area, Rect, ZoomButton},
    text::Phrase,
    viewers::{
        View, ViewKind, archive,
        msg::{Format, Listing, Pane, ViewTarget, ViewersMsg},
        pdf,
        pdf_viewer::{ARROW, Frame, PdfPart, part_at, pdf_size, strip_size},
        picture::{self, Picture},
        picture_viewer::{PER_LINE, STEP, Spot, ZoomOp, zoom_key},
        video,
        view::pdf_frame,
    },
};

use super::{Retry, Viewers};

/// Шаг доезда прокрутки: кадр за кадром.
const GLIDE_EVERY: Duration = Duration::from_millis(16);

/// Область вида панели `pane` и масштаб; без окна или без другой панели - `None`.
fn sheet(pane: Pane, cx: &Cx) -> Option<(Area, f32)> {
    let rect = match pane {
        _ if cx.screen.width == 0 => return None,
        Pane::Own => cx.geometry.pane.0,
        Pane::Other => cx.geometry.pane.1?,
    };

    Some((area(rect), cx.geometry.scale as f32))
}

fn area(rect: Rect) -> Area {
    Area {
        left: rect.left.max(0.0) as usize,
        top: rect.top.max(0) as usize,
        width: (rect.right() - rect.left).max(0.0) as usize,
        height: rect.height,
    }
}

/// Строк списка архива в области `area`.
fn archive_page(area: Area, scale: f32) -> usize {
    paint::archive_rows(area, scale).max(1)
}

impl Viewers {
    pub(super) fn command(&mut self, msg: ViewersMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            ViewersMsg::Act(act) => self.act(act, cx, fx),
            ViewersMsg::Press { target, at } => self.press(target, at, cx, fx),
            ViewersMsg::Pan { at } => {
                if let Some((from, path)) = self.pan.replace(at).zip(self.shown.clone()) {
                    let shift = (at.0 - from.0, at.1 - from.1);
                    self.zoom(path, ZoomOp::Pan(shift), cx, fx);
                }
            }
            ViewersMsg::Wheel { pane, at, wheel } => self.wheel(pane, at, wheel, cx, fx),
            ViewersMsg::Decoded { path, picture } => {
                if let Some(failure) = self.picture_decoded(path, picture) {
                    fx.to(NoticeMsg::Fail(failure));
                }
                fx.redraw();
            }
            ViewersMsg::Video { path, frame, info } => self.video_read(path, frame, info, fx),
            ViewersMsg::PdfOpened { path, read, pages } => self.pdf_read(path, read, pages, fx),
            ViewersMsg::PdfPage { path, job, picture } => {
                if self.pdf_page(&path, job, picture) {
                    fx.redraw();
                }
            }
            ViewersMsg::ArchiveListed {
                path,
                listing,
                target,
            } => self.listed(path, listing, target, fx),
            ViewersMsg::Unpacked { path, done, next } => self.unpacked(path, done, next, cx, fx),
            ViewersMsg::Copy => self.copy_preview(cx, fx),
            ViewersMsg::Answered(ticket, Answer::Board(answer)) => self.copied(ticket, *answer, fx),
            ViewersMsg::Answered(ticket, answer) => self.answered(ticket, answer, fx),
        }
    }

    /// Открыт или перечитывается файл `path`: вид картинки, PDF, архива читается потоком; у
    /// видео до кадра-превью на месте вида надпись о ходе.
    pub(crate) fn read(&mut self, path: PathBuf, fx: &mut Fx<Self>) {
        match ViewKind::of(&path) {
            ViewKind::Text => {}
            ViewKind::Archive(format) => self.read_archive(path, format, fx),
            ViewKind::Pdf => self.read_pdf(path, fx),
            ViewKind::Picture => {
                self.views.entry(path.clone()).or_insert(View::Reading);
                let lost = ViewersMsg::Decoded {
                    path: path.clone(),
                    picture: Err(Phrase::ReadFailed(&path.display()).to_string()),
                };
                let job = move || {
                    let picture = picture::open(&path);
                    ViewersMsg::Decoded { path, picture }
                };
                fx.background("чтение картинки", job, lost);
            }
            ViewKind::Video => {
                self.views.entry(path.clone()).or_insert(View::Frame(None));
                *self.frames.entry(path.clone()).or_default() += 1;
                fx.to(BusyMsg::Begin {
                    work: BackgroundWork::ReadingVideoFrame,
                    by: fx.by(),
                });
                let lost = ViewersMsg::Video {
                    path: path.clone(),
                    frame: Err(Phrase::ReadFailed(&path.display()).to_string()),
                    info: String::new(),
                };
                let job = move || {
                    let (frame, info) = match video::open(&path) {
                        Ok((frame, info)) => (Ok(frame), info),
                        Err(error) => (Err(error), String::new()),
                    };
                    ViewersMsg::Video { path, frame, info }
                };
                fx.background("кадр видео", job, lost);
            }
        }
    }

    /// Пришёл кадр видео `path`: работа кадра кончилась; вкладка закрыта - отброшен; ошибка -
    /// в строку статуса и вопрос о недостающей программе.
    fn video_read(
        &mut self,
        path: PathBuf,
        frame: Result<Picture, String>,
        info: String,
        fx: &mut Fx<Self>,
    ) {
        let Some(count) = self.frames.get_mut(&path) else {
            return;
        };
        *count -= 1;
        if *count == 0 {
            self.frames.remove(&path);
        }
        fx.to(BusyMsg::End {
            work: BackgroundWork::ReadingVideoFrame,
            by: fx.by(),
        });
        let Some(failure) = self.video(path.clone(), frame, info) else {
            return fx.redraw();
        };
        fx.to(NoticeMsg::Fail(failure));
        self.lacking(
            vec!["ffprobe", "ffmpeg"],
            Purpose::Video,
            Retry::Reread(path),
            fx,
        );
    }

    /// Вкладка видео `path` закрылась: идущие чтения его кадра больше не ждут.
    pub(super) fn framed(&mut self, path: &Path, fx: &mut Fx<Self>) {
        for _ in 0..self.frames.remove(path).unwrap_or_default() {
            fx.to(BusyMsg::End {
                work: BackgroundWork::ReadingVideoFrame,
                by: fx.by(),
            });
        }
    }

    /// Архив встаёт видом сразу (формат - по имени), список содержимого читается потоком.
    fn read_archive(&mut self, path: PathBuf, format: Format, fx: &mut Fx<Self>) {
        self.archive_opened(path.clone(), format);
        let lost = ViewersMsg::ArchiveListed {
            path: path.clone(),
            listing: Err(Phrase::ReadFailed(&path.display()).to_string()),
            target: String::new(),
        };
        let list = move || {
            let listing = archive::list(&path, format);
            let target = archive::target_name(&path);
            ViewersMsg::ArchiveListed {
                path,
                listing,
                target,
            }
        };
        fx.background("чтение архива", list, lost);
        fx.redraw();
    }

    /// PDF разбирается потоком, который потом рисует его страницы; вид встаёт с ответом.
    fn read_pdf(&mut self, path: PathBuf, fx: &mut Fx<Self>) {
        self.reads += 1;
        let (read, (pager, queue)) = (self.reads, pdf::pager());
        self.pdfs.insert(path.clone(), (read, pager));
        let lost = ViewersMsg::PdfOpened {
            path: path.clone(),
            read,
            pages: Err(Phrase::ReadFailed(&path.display()).to_string()),
        };
        let job = move |reply| pdf::read(path, read, queue, reply);
        fx.stream("чтение PDF", job, lost, Keep::Detach);
    }

    /// Разобран PDF чтения `read`: устаревшее (вкладка закрыта, файл перечитывается) отброшено;
    /// ошибка - в строку статуса.
    fn pdf_read(
        &mut self,
        path: PathBuf,
        read: u64,
        pages: Result<Vec<(f32, f32)>, String>,
        fx: &mut Fx<Self>,
    ) {
        if self.pdfs.get(&path).is_none_or(|(asked, _)| *asked != read) {
            return;
        }
        let Some((_, pager)) = self.pdfs.remove(&path) else {
            return;
        };
        let opened = pages.map(|pages| pdf::Document { pages, pager });
        match self.pdf_opened(path, opened) {
            Some(failure) => fx.to(NoticeMsg::Fail(failure)),
            None => fx.redraw(),
        }
    }

    /// Действие `act` слоя `Viewer` - о показанном виде: масштаб картинки, распаковка архива,
    /// листание архива и документа.
    pub(crate) fn takes(&self, act: Act) -> bool {
        let Some(path) = self.shown.as_deref() else {
            return false;
        };
        let scrolls = scroll_lines(Some(act), 1.0, 1.0).is_some();

        match self.views.get(path) {
            Some(View::Picture(_)) => zoom_key(act).is_some(),
            Some(View::Archive(_)) => scrolls || act == Act::ArchiveUnpack,
            Some(View::Pdf(_)) => scrolls,
            _ => false,
        }
    }

    /// Путь вида панели `pane`.
    fn path_in(&self, pane: Pane) -> Option<PathBuf> {
        match pane {
            Pane::Own => self.shown.clone(),
            Pane::Other => self.other.clone(),
        }
    }

    /// Рамка PDF панели `pane`.
    fn frame(pane: Pane, cx: &mut Cx) -> Option<Frame> {
        let (area, scale) = sheet(pane, cx)?;

        Some(pdf_frame(area, scale, cx.measure.cell_width(scale)))
    }

    /// Клавиша слоя `Viewer` у показанного вида: `+`, `-`, `0` масштабируют картинку, Enter
    /// распаковывает архив, стрелки, страницы, начало и конец листают список архива или
    /// документ PDF.
    fn act(&mut self, act: Act, cx: &mut Cx, fx: &mut Fx<Self>) {
        let Some(path) = self.shown.clone() else {
            return;
        };
        if let Some(op) = zoom_key(act).filter(|_| self.picture(&path).is_some()) {
            return self.zoom(path, op, cx, fx);
        }
        if act == Act::ArchiveUnpack {
            return self.unpack(path, fx);
        }
        let moved = match self.archive(&path).is_some() {
            true => sheet(Pane::Own, cx).is_some_and(|(area, scale)| {
                let page = archive_page(area, scale);
                let lines = scroll_lines(Some(act), 1.0, page as f64);
                lines.is_some_and(|lines| {
                    self.archive_wheel(&path, WheelInput::Push(lines), page, cx.now)
                })
            }),
            false => Self::frame(Pane::Own, cx).is_some_and(|frame| {
                let page = (frame.view / frame.line).max(1) as f64;
                let lines = scroll_lines(Some(act), ARROW, page);
                lines.is_some_and(|lines| {
                    let wheel = WheelInput::Push(lines);
                    self.pdf_wheel(&path, PdfPart::Pages, wheel, frame, cx.now)
                })
            }),
        };
        if moved {
            fx.redraw();
        }
    }

    /// Нажатие на цель вида показанной вкладки: проигрыватель, масштаб и начало протяжки
    /// картинки, распаковка, миниатюра страницы PDF.
    fn press(&mut self, target: ViewTarget, at: (f64, f64), cx: &mut Cx, fx: &mut Fx<Self>) {
        let Some(path) = self.shown.clone() else {
            return;
        };
        match target {
            ViewTarget::Play | ViewTarget::Player if self.playable(&path) => {
                if let Err(error) = crate::platform::open(path.as_os_str()) {
                    fx.to(NoticeMsg::Fail(error));
                }
            }
            ViewTarget::Play | ViewTarget::Player => {}
            ViewTarget::Zoom(button) => {
                let op = match button {
                    ZoomButton::Out => ZoomOp::By(1.0 / STEP, None),
                    ZoomButton::Toggle => ZoomOp::Toggle,
                    ZoomButton::In => ZoomOp::By(STEP, None),
                    ZoomButton::Fit => ZoomOp::Fit,
                };
                self.zoom(path, op, cx, fx);
            }
            ViewTarget::Picture => self.pan = Some(at),
            ViewTarget::Unpack => self.unpack(path, fx),
            ViewTarget::Thumb(page) => {
                let frame = Self::frame(Pane::Own, cx);
                if frame.is_some_and(|frame| self.pdf_to_page(&path, page, frame)) {
                    fx.redraw();
                }
            }
        }
    }

    /// Колесо над видом панели `pane`: картинка и SVG предпросмотра масштабируются вокруг точки
    /// `at`, архив листается, у PDF - часть под точкой.
    fn wheel(
        &mut self,
        pane: Pane,
        at: (f64, f64),
        wheel: WheelInput,
        cx: &mut Cx,
        fx: &mut Fx<Self>,
    ) {
        let (Some(path), Some((area, scale))) = (self.path_in(pane), sheet(pane, cx)) else {
            return;
        };
        let picture = self
            .views
            .get(&path)
            .is_none_or(|view| view.as_picture().is_some());
        if pane == Pane::Own && picture {
            if let WheelInput::Push(lines) | WheelInput::Drag(lines) = wheel {
                let at = (at.0 - area.left as f64, at.1 - area.top as f64);
                let op = ZoomOp::By(PER_LINE.powf(-lines as f32), Some(at));
                self.zoom(path, op, cx, fx);
            }
            return;
        }
        let moved = match (self.archive(&path).is_some(), self.pdf(&path).is_some()) {
            (true, _) => self.archive_wheel(&path, wheel, archive_page(area, scale), cx.now),
            (_, true) => {
                let frame = pdf_frame(area, scale, cx.measure.cell_width(scale));
                let part = part_at(at.0 - area.left as f64, frame);
                self.pdf_wheel(&path, part, wheel, frame, cx.now)
            }
            _ => false,
        };
        if moved {
            fx.redraw();
        }
    }

    /// Перед кадром у PDF и архива обеих панелей: шаг доезда, у PDF - просьбы нарисовать
    /// видимые страницы и забывание далёких. Ещё едет - следующий шаг сроком.
    pub(crate) fn step(&mut self, cx: &mut Cx) {
        let mut gliding = false;
        for pane in [Pane::Own, Pane::Other] {
            let (Some(path), Some((area, scale))) = (self.path_in(pane), sheet(pane, cx)) else {
                continue;
            };
            if self.archive(&path).is_some() {
                gliding |= self.archive_step(&path, archive_page(area, scale), cx.now);
            } else if self.pdf(&path).is_some() {
                let frame = pdf_frame(area, scale, cx.measure.cell_width(scale));
                gliding |= self.pdf_step(&path, frame, cx.now);
            }
        }
        self.glide = gliding.then(|| cx.now + GLIDE_EVERY);
    }

    /// Список архива `path` пришёл; не прочитан без нужной программы - нехватка.
    fn listed(
        &mut self,
        path: PathBuf,
        listing: Result<Listing, String>,
        target: String,
        fx: &mut Fx<Self>,
    ) {
        let Some(format) = self.archive(&path).map(|view| view.format) else {
            return;
        };
        let failed = listing.is_err();
        self.archive_listed(&path, listing, target);
        if let Some((program, extension)) = archive::program(&path, format).filter(|_| failed) {
            self.lacking(
                vec![program],
                Purpose::Archive(extension),
                Retry::Reread(path),
                fx,
            );
        }
        fx.redraw();
    }

    /// Распаковка архива `path` в папку рядом; нужна программа - сначала нехватка.
    fn unpack(&mut self, path: PathBuf, fx: &mut Fx<Self>) {
        let Some(format) = self.archive(&path).map(|view| view.format) else {
            return;
        };
        let Some((program, extension)) = archive::program(&path, format) else {
            return self.start_unpacking(path, fx);
        };
        self.lacking(
            vec![program],
            Purpose::Archive(extension),
            Retry::Unpack(path),
            fx,
        );
    }

    /// Распаковка архива `path` начинается в фоне; уже идёт - ничего.
    fn start_unpacking(&mut self, path: PathBuf, fx: &mut Fx<Self>) {
        let Some(view) = self.archive_mut(&path).filter(|view| !view.unpacking) else {
            return;
        };
        view.unpacking = true;
        let (format, next) = (view.format, view.target.clone().unwrap_or_default());
        let lost = ViewersMsg::Unpacked {
            path: path.clone(),
            done: Err(Phrase::ReadFailed(&path.display()).to_string()),
            next,
        };
        let job = move || {
            let target = archive::target(&path);
            let done = archive::extract(&path, format, &target).map(|()| target);
            let next = archive::target_name(&path);
            ViewersMsg::Unpacked { path, done, next }
        };
        fx.background("распаковка", job, lost);
        fx.redraw();
    }

    /// Распаковка кончилась: итог в строке статуса, путь - от корня проекта.
    fn unpacked(
        &mut self,
        path: PathBuf,
        done: Result<PathBuf, String>,
        next: String,
        cx: &Cx,
        fx: &mut Fx<Self>,
    ) {
        if let Some(view) = self.archive_mut(&path) {
            (view.unpacking, view.target) = (false, Some(next).filter(|name| !name.is_empty()));
        }
        match done {
            Ok(target) => {
                let shown = match cx.root.as_deref() {
                    Some(root) => crate::infra::util::relative(&target, root),
                    None => &target,
                };
                let text = Phrase::Unpacked(&shown.display()).to_string();
                fx.to(NoticeMsg::Done(text));
            }
            Err(error) => fx.to(NoticeMsg::Fail(Phrase::NotUnpacked(&error).to_string())),
        }
    }

    /// Колесо над частью `part` PDF файла `path` в рамке `frame`; `true` - нужен кадр.
    fn pdf_wheel(
        &mut self,
        path: &Path,
        part: PdfPart,
        wheel: WheelInput,
        frame: Frame,
        now: Instant,
    ) -> bool {
        let Some(view) = self.pdf_mut(path) else {
            return false;
        };
        match part {
            PdfPart::Strip => {
                let (count, page) = strip_size(view, frame);
                view.strip.wheel(wheel, now, count, page)
            }
            PdfPart::Pages => {
                let (count, page) = pdf_size(view, frame);
                view.scroll.wheel(wheel, now, count, page)
            }
        }
    }

    /// Документ файла `path` встаёт на начало страницы `page`; `false` - это не PDF.
    fn pdf_to_page(&mut self, path: &Path, page: usize, frame: Frame) -> bool {
        let Some(view) = self.pdf_mut(path) else {
            return false;
        };
        let placed = view.pages(frame);
        let Some(&(top, _)) = placed.get(page) else {
            return false;
        };
        let (count, rows) = pdf_size(view, frame);
        let top = top.saturating_sub(frame.gap) as f64 / frame.line as f64;
        view.scroll.jump(top, count, rows);

        true
    }

    /// Перед кадром у PDF файла `path`: шаг доезда, просьбы нарисовать видимые страницы,
    /// забывание далёких. `true` - прокрутка ещё едет.
    fn pdf_step(&mut self, path: &Path, frame: Frame, now: Instant) -> bool {
        let Some(view) = self.pdf_mut(path) else {
            return false;
        };
        view.lay_out_pages(frame);
        let (gliding, mut wanted) = view.step_pages(frame, now);
        let (strip_gliding, thumbs) = view.step_strip(frame, now);
        wanted.extend(thumbs);
        view.request(wanted);

        gliding | strip_gliding
    }

    /// Колесо над архивом файла `path` со страницей `page` строк; `true` - нужен кадр.
    fn archive_wheel(&mut self, path: &Path, wheel: WheelInput, page: usize, now: Instant) -> bool {
        let Some(view) = self.archive_mut(path) else {
            return false;
        };
        let count = view.entries().len();

        view.scroll.wheel(wheel, now, count, page)
    }

    /// Шаг доезда списка архива файла `path`; `true` - ещё едет.
    fn archive_step(&mut self, path: &Path, page: usize, now: Instant) -> bool {
        let Some(view) = self.archive_mut(path) else {
            return false;
        };
        let count = view.entries().len();

        view.scroll.step(count, page, now)
    }

    /// Масштаб картинки файла `path` во вкладке после `op`; у текста - масштаб SVG его
    /// предпросмотра.
    fn zoom(&mut self, path: PathBuf, op: ZoomOp, cx: &Cx, fx: &mut Fx<Self>) {
        let room = sheet(Pane::Own, cx).map(|(area, _)| (area.width, area.height));
        match self.views.get_mut(&path) {
            Some(View::Picture(view)) => {
                if let Some(room) = room {
                    let spot = Spot::new(&view.picture, view.zoom, room, (0.0, 0.0));
                    view.zoom = spot.apply(op);
                    fx.redraw();
                }
            }
            Some(_) => {}
            // мост: Т16в
            None => fx.legacy("масштаб предпросмотра", move |app| {
                app.zoom_preview(op)
            }),
        }
    }

    /// Ответ `Need` о недостающей программе: распаковка начинается, когда программа есть или
    /// поставлена; вид перечитывается после установки.
    fn answered(&mut self, ticket: Ticket, answer: Answer, fx: &mut Fx<Self>) {
        let (Some(retry), Answer::Need(answer)) = (self.asked.take(ticket), answer) else {
            return;
        };
        match (retry, *answer) {
            (Retry::Unpack(path), NeedAnswer::Present | NeedAnswer::Installed) => {
                self.start_unpacking(path, fx)
            }
            (Retry::Reread(path), NeedAnswer::Installed) => self.reread(path, fx),
            _ => {}
        }
    }
}
