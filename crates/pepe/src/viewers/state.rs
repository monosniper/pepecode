//! Состояние просмотрщиков: виды вкладок без текста по пути файла, чтения видов, показанное в
//! панелях, кадр анимации и доезд вида; предпросмотр справа - копии текстов с ним, разбор
//! своим потоком по снимку, масштаб SVG, выделение мышью и его копия; вопрос `Need` о
//! недостающей программе.

use crate::app::ask::Never;
use pepe_lib::platform::needs::Purpose;
use std::{
    collections::HashMap,
    ffi::OsStr,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::Snapshot;

use crate::app::ask::{Pending, Ticket};
use crate::app::{Cx, Fact, Fx, Layer, Layers, Part};
use crate::chrome::{
    need::{Need, msg::NeedMsg},
    notice::msg::NoticeMsg,
};
use crate::editor::board::{
    Board,
    msg::{BoardAnswer, BoardMsg},
};
use crate::editor::pointer::Clicks;
use crate::paint::{Area, Icon, MarkdownSpot, Notice, Rect};
use crate::text::{Phrase, Text, t};
use crate::viewers::{
    View, ViewKind,
    archive_viewer::ArchiveView,
    msg::{Pane, ViewersMsg},
    pdf::Pager,
    pdf_viewer::PdfView,
    picture_viewer::{Spot, ZoomOp},
    view::Previewed,
};
use pepe_lib::viewers::{
    preview::{self, LIMIT, Preview, keep_last, too_large},
    preview_images::Images,
};

mod commands;

#[derive(Debug)]
pub(crate) struct Viewers {
    /// Виды вкладок по пути файла.
    pub(super) views: HashMap<PathBuf, View>,
    /// Нарисованный кадр анимации картинки и когда сменится следующий.
    shown_frame: Option<(usize, Instant)>,
    /// Предпросмотр справа (Markdown, таблица, SVG) включён: Ctrl+Shift+V.
    preview_shown: bool,
    /// Снимки открытых текстов с предпросмотром - копии `Opened`/`Edited`/`Resynced`.
    shots: HashMap<PathBuf, Snapshot>,
    /// Текст, который сейчас разбирает поток предпросмотра: следующий разбор - по его ответу.
    parsing: Option<PathBuf>,
    /// Кэш картинок Markdown: уходит потоку разбора копией и возвращается с ответом.
    images: Images,
    selection: Selection,
    /// Показанный текст - копия `Shown.path`: его вид держит клавиши.
    shown: Option<PathBuf>,
    /// Текст другой панели - копия `Shown.other`.
    other: Option<PathBuf>,
    /// Разбираемые PDF: номер чтения и очередь просьб его будущему виду.
    pdfs: HashMap<PathBuf, (u64, Pager)>,
    /// Номер последнего чтения PDF.
    reads: u64,
    /// Следующий шаг доезда прокрутки PDF и архива.
    glide: Option<Instant>,
    /// Идущие чтения кадра видео по пути: на каждое начата работа `ReadingVideoFrame`.
    frames: HashMap<PathBuf, usize>,
    /// Прошлая точка окна протяжки картинки.
    pan: Option<(f64, f64)>,
    /// Предпросмотр справа открытых текстов.
    previews: HashMap<PathBuf, Previewed>,
    /// Вопросы `Need` о недостающей программе.
    asked: Pending<Retry>,
    /// Копии выделенного в предпросмотре, ждущие ответа `Board`.
    copying: Pending<()>,
}

impl Default for Viewers {
    fn default() -> Self {
        Self {
            views: HashMap::new(),
            shown_frame: None,
            preview_shown: true,
            shots: HashMap::new(),
            parsing: None,
            images: Images::default(),
            selection: Selection::default(),
            shown: None,
            other: None,
            pdfs: HashMap::new(),
            reads: 0,
            glide: None,
            frames: HashMap::new(),
            pan: None,
            previews: HashMap::new(),
            asked: Pending::default(),
            copying: Pending::default(),
        }
    }
}

/// Имена сроков в трассе.
const FRAME_DEADLINE: &str = "кадр анимации";
const GLIDE_DEADLINE: &str = "доезд вида";

impl crate::app::Component for Viewers {
    const PART: crate::app::Part = crate::app::Part::Viewers;
    type Msg = ViewersMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx, fx: &mut Fx<Self>) {
        self.command(msg, cx, fx);
    }

    /// Открыт файл не текста - его вид читается потоком; вид закрытого текста забыт; после
    /// сброса виды открытых читаются заново; файл вида изменился на диске - тоже. Снимки текстов
    /// с предпросмотром - копии; показанный текст разбирается для предпросмотра.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Opened(doc) => {
                self.copy(&doc.snapshot);
                self.read(doc.path.clone(), fx);
            }
            Fact::Edited { doc, .. } => self.copy(&doc.snapshot),
            Fact::Resynced(state) => {
                self.views.retain(|path, _| state.has(path));
                self.pdfs.retain(|path, _| state.has(path));
                self.shots.clear();
                for doc in state.docs.iter() {
                    self.copy(&doc.snapshot);
                    if !self.reads(&doc.path) {
                        self.read(doc.path.clone(), fx);
                    }
                }
            }
            Fact::Closed { path, .. } => {
                self.forget(path);
                self.framed(path, fx);
            }
            Fact::Moved(old, new) => self.moved(old, new),
            Fact::Shown { path, other, .. } => {
                (self.shown, self.other) = (path.clone(), other.clone());
            }
            // Файл вида изменился на диске (потеряны события - любой): вид читается заново.
            Fact::DiskChanged(batch, lost) => {
                let paths: std::collections::BTreeSet<PathBuf> = match lost {
                    true => (self.views.keys())
                        .chain(self.pdfs.keys())
                        .cloned()
                        .collect(),
                    false => batch.tabs.iter().cloned().collect(),
                };
                paths.into_iter().for_each(|path| self.reread(path, fx));
            }
            Fact::Reset(part) => {
                self.asked.forget(*part);
                self.copying.forget(*part);
                if *part == Part::Mouse {
                    (self.pan, self.selection.dragging) = (None, false);
                }
            }
            _ => {}
        }
        if let Fact::Opened(_) | Fact::Edited { .. } | Fact::Resynced(_) | Fact::Shown { .. } = fact
        {
            self.ask(fx);
        }
    }

    fn layers(&self) -> Layers {
        let path = self.shown.as_deref();
        let viewer = path.is_some_and(|path| {
            self.picture(path).is_some() || self.archive(path).is_some() || self.pdf(path).is_some()
        });
        (Layers::default())
            .when(viewer, Layer::Viewer)
            .when(self.selection.focused, Layer::Preview)
    }

    fn waits_on(&self, part: crate::app::Part) -> bool {
        self.asked.waits_on(part) || self.copying.waits_on(part)
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    /// Смена кадра анимации показанной картинки и шаг доезда прокрутки PDF и архива.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        let frame = self.shown_frame.map(|(_, due)| (due, FRAME_DEADLINE));
        let glide = self.glide.map(|due| (due, GLIDE_DEADLINE));

        frame.into_iter().chain(glide).min_by_key(|(due, _)| *due)
    }

    fn on_deadline(&mut self, now: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
        if self.shown_frame.is_some_and(|(_, due)| due <= now) {
            self.shown_frame = None;
        }
        if self.glide.is_some_and(|due| due <= now) {
            self.glide = None;
        }
        fx.redraw();
    }

    /// Виды, чтения, сроки, протяжка, снимки текстов, разбор и выделение в предпросмотре забыты
    /// (работы кадра гаснут у `Busy`): виды и снимки открытых - по повтору `Resynced`,
    /// показанное - по повтору `Shown`.
    fn reset_after_panic(&mut self) {
        self.views.clear();
        self.pdfs.clear();
        self.frames.clear();
        self.pan = None;
        (self.asked, self.copying) = (Pending::default(), Pending::default());
        self.selection = Selection::default();
        (self.shots, self.parsing) = (HashMap::new(), None);
        (self.shown_frame, self.glide) = (None, None);
        (self.shown, self.other) = (None, None);
    }
}

impl Viewers {
    /// Файл открытой вкладки `path` изменился на диске: его вид читается заново.
    fn reread(&mut self, path: PathBuf, fx: &mut Fx<Self>) {
        if self.reads(&path) {
            self.read(path, fx);
        }
    }

    /// Вид файла `path` есть или читается: вкладка открыта.
    fn reads(&self, path: &Path) -> bool {
        self.views.contains_key(path) || self.pdfs.contains_key(path)
    }

    /// Вкладка файла `path` закрылась: её вид и предпросмотр забываются.
    fn forget(&mut self, path: &Path) {
        self.views.remove(path);
        self.pdfs.remove(path);
        self.previews.remove(path);
        self.shots.remove(path);
        if self.parsing.as_deref() == Some(path) {
            self.parsing = None;
        }
    }

    /// Путь `old` переехал в `new`: виды файлов под ним переезжают, страницы PDF просятся
    /// заново, остальное о прежних путях забыто.
    fn moved(&mut self, old: &Path, new: &Path) {
        let known = (self.views.keys()).chain(self.pdfs.keys());
        let known = known.chain(self.previews.keys()).chain(self.shots.keys());
        for from in crate::infra::util::under(known, old) {
            self.pdfs.remove(&from);
            let to = crate::infra::util::moved(&from, old, new);
            if let (Some(mut view), Some(to)) = (self.views.remove(&from), to) {
                if let View::Pdf(pdf) = &mut view {
                    pdf.forget_requests();
                }
                self.views.insert(to, view);
            }
            self.forget(&from);
        }
    }

    /// Нарисован кадр анимации и время смены его следующим; `None` - анимации на экране нет.
    pub(crate) fn frame_drawn(&mut self, frame: Option<(usize, Instant)>) {
        self.shown_frame = frame;
    }

    pub(crate) fn preview_shown(&self) -> bool {
        self.preview_shown
    }

    /// Предпросмотр файла `path`.
    pub(crate) fn previewed_of(&self, path: &Path) -> Option<&Previewed> {
        self.previews.get(path)
    }

    /// Выделение в предпросмотре показанного текста: начало и конец.
    pub(crate) fn preview_chosen(&self) -> Option<(MarkdownSpot, MarkdownSpot)> {
        let (path, from, to) = self.selection.range.as_ref()?;

        (Some(path) == self.shown.as_ref()).then_some((*from, *to))
    }

    /// В предпросмотре есть выделение или фокус: нажатие мимо его снимает.
    pub(crate) fn preview_selected(&self) -> bool {
        self.selection.focused || self.selection.range.is_some()
    }

    /// Надпись посреди вкладки `path` без текста и без картинки: ход или отказ кадра видео,
    /// отказ картинки или PDF.
    pub(crate) fn note(&self, path: &Path) -> Option<Notice> {
        let notice = |sign, error, title: &str, detail: &str| Notice {
            sign,
            error,
            title: title.to_owned(),
            detail: detail.to_owned(),
        };

        match self.views.get(path)? {
            View::Frame(None) => Some(notice(Icon::Film, false, t(Text::GettingFrame), "")),
            View::Frame(Some(error)) => Some(notice(Icon::Film, true, t(Text::FrameFailed), error)),
            View::Broken(error) => {
                let title = match ViewKind::of(path) {
                    ViewKind::Pdf => t(Text::PdfUnreadable),
                    _ => t(Text::PictureUnreadable),
                };
                Some(notice(Icon::Film, true, title, error))
            }
            _ => None,
        }
    }

    pub(super) fn pdf_mut(&mut self, path: &Path) -> Option<&mut PdfView> {
        self.views.get_mut(path)?.as_pdf_mut()
    }
    pub(super) fn archive_mut(&mut self, path: &Path) -> Option<&mut ArchiveView> {
        self.views.get_mut(path)?.as_archive_mut()
    }
    /// Файл `path` - видео: его открывает внешний плеер.
    pub(crate) fn playable(&self, path: &Path) -> bool {
        (self.picture(path)).is_some_and(|view| view.video.is_some())
            || ViewKind::of(path) == ViewKind::Video
    }
}

/// Что сделать по ответу `Need` о недостающей программе.
#[derive(Debug)]
enum Retry {
    /// Прочитать заново вид файла (архив, видео) после установки.
    Reread(PathBuf),
    /// Распаковать архив.
    Unpack(PathBuf),
}

impl Viewers {
    /// Вопрос `Need` о первой недостающей из программ `programs` для `purpose`: ответ - `retry`.
    fn lacking(
        &mut self,
        programs: Vec<&'static str>,
        purpose: Purpose,
        retry: Retry,
        fx: &mut Fx<Viewers>,
    ) {
        let (ticket, asker) = fx.ask::<Need>();
        self.asked.wait(ticket, retry);
        fx.to(NeedMsg::Lacking {
            programs,
            purpose,
            asker,
        });
    }
}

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

/// Выделение в предпросмотре справа.
#[derive(Debug, Default)]
struct Selection {
    /// Файл, в предпросмотре которого выделено, начало и конец выделения.
    range: Option<(PathBuf, MarkdownSpot, MarkdownSpot)>,
    /// Последнее нажатие было в предпросмотре: Ctrl+C - его (слой `Preview`).
    focused: bool,
    dragging: bool,
    /// Адрес ссылки под нажатием: отпускание без протяжки открывает её.
    link: Option<String>,
    clicks: Clicks<MarkdownSpot>,
}

/// Предпросмотр справа: копии текстов, разбор, масштаб SVG, выделение мышью и его копия.
impl Viewers {
    /// Снимок текста с предпросмотром - копия; старше хранимого не берётся.
    fn copy(&mut self, snapshot: &Snapshot) {
        let path = snapshot.path();
        if !preview::has(path) || !ViewKind::of(path).edits_text() {
            return;
        }
        let newer =
            (self.shots.get(path)).is_none_or(|known| known.revision() < snapshot.revision());
        if newer {
            self.shots.insert(path.to_owned(), snapshot.clone());
        }
    }

    /// Предпросмотр показанного текста: ревизия ещё не спрошена - разбор потоком (идёт разбор
    /// другого - по его ответу), крупный файл - надпись вместо разбора.
    fn ask(&mut self, fx: &mut Fx<Self>) {
        let Some(path) = self.shown.clone().filter(|_| self.preview_shown) else {
            return;
        };
        let Some(snapshot) = self.shots.get(&path).cloned() else {
            return;
        };
        let revision = snapshot.revision();
        let known = self.previews.entry(path.clone()).or_default();
        if known.asked == Some(revision) || self.parsing.is_some() {
            return;
        }
        known.asked = Some(revision);
        if snapshot.len_bytes() > LIMIT {
            known.preview = Some(too_large());
            return fx.redraw();
        }
        self.parsing = Some(path.clone());
        let mut images = self.images.clone();
        let lost = ViewersMsg::Previewed {
            path: path.clone(),
            revision,
            preview: None,
            images: Images::default(),
        };
        let job = move || {
            let preview = preview::parse(&path, &snapshot.text(), &mut images);
            ViewersMsg::Previewed {
                path,
                revision,
                preview: Some(preview),
                images,
            }
        };
        fx.background("предпросмотр", job, lost);
    }

    /// Разобран текст номер `revision` файла `path`: вкладки нет или ревизия не последняя
    /// спрошенная - отброшен; дальше - разбор показанного, если он новее.
    fn parsed(
        &mut self,
        (path, revision): (PathBuf, u64),
        preview: Option<Preview>,
        images: Images,
        fx: &mut Fx<Self>,
    ) {
        if self.parsing.as_ref() == Some(&path) {
            (self.parsing, self.images) = (None, images);
        }
        let known = (self.previews.get_mut(&path))
            .filter(|known| known.asked == Some(revision) && self.shots.contains_key(&path));
        if let (Some(known), Some(preview)) = (known, preview) {
            known.preview = Some(keep_last(known.preview.as_ref(), preview));
            fx.redraw();
        }
        self.ask(fx);
    }

    /// Ctrl+Shift+V: предпросмотр справа включается или выключается.
    fn toggle(&mut self, fx: &mut Fx<Self>) {
        self.preview_shown = !self.preview_shown;
        self.ask(fx);
        fx.redraw();
    }

    /// Масштаб картинки SVG в предпросмотре текста `path` после `op`.
    fn zoom_preview(&mut self, path: &Path, op: ZoomOp, cx: &Cx, fx: &mut Fx<Self>) {
        let (Some(rect), Some(known)) = (cx.geometry.preview, self.previews.get_mut(path)) else {
            return;
        };
        let Some(Preview::Svg(svg)) = &known.preview else {
            return;
        };
        let (Some(picture), place, pane) = (&svg.picture, area(rect), area(cx.geometry.pane.0))
        else {
            return;
        };
        let origin = (
            place.left as f64 - pane.left as f64,
            place.top as f64 - pane.top as f64,
        );
        let spot = Spot::new(picture, known.zoom, (place.width, place.height), origin);
        known.zoom = spot.apply(op);
        fx.redraw();
    }

    /// Нажатие над предпросмотром Markdown в точке окна `at`: место по раскладке прошлого кадра,
    /// слово (второе нажатие подряд) или абзац (третье); с одиночного начинается протяжка, и
    /// ссылка `link` под ним запоминается. Мимо текста - как нажатие мимо предпросмотра.
    fn select(&mut self, at: (f64, f64), link: Option<usize>, cx: &mut Cx, fx: &mut Fx<Self>) {
        let path = (self.shown.clone()).filter(|path| super::view::markdown_shown(self, path));
        let spot = path
            .as_ref()
            .and_then(|_| cx.measure.markdown_spot(at.0, at.1));
        let (Some(path), Some(spot)) = (path, spot) else {
            return self.leave(fx);
        };
        let clicks = self.selection.clicks.press(cx.now, spot);
        let (from, to) = match clicks {
            1 => (spot, spot),
            2 => cx.measure.markdown_word(spot),
            _ => cx.measure.markdown_paragraph(spot),
        };
        let selection = &mut self.selection;
        selection.range = Some((path, from, to));
        (selection.focused, selection.dragging) = (true, clicks == 1);
        selection.link = link
            .filter(|_| clicks == 1)
            .and_then(|index| cx.measure.link(index));
        fx.redraw();
    }

    /// Указатель в точке окна `at` при протяжке: конец выделения идёт за ним, ссылка под
    /// нажатием уже не откроется.
    fn drag_to(&mut self, at: (f64, f64), cx: &mut Cx, fx: &mut Fx<Self>) {
        if !self.selection.dragging {
            return;
        }
        let Some(spot) = cx.measure.markdown_spot(at.0, at.1) else {
            return;
        };
        let selection = &mut self.selection;
        let Some((_, from, to)) = &mut selection.range else {
            return;
        };
        if *to == spot {
            return;
        }
        *to = spot;
        if *from != spot {
            selection.link = None;
        }
        fx.redraw();
    }

    /// Кнопка отпущена: протяжки кончились; нажатие на ссылке без протяжки открывает её
    /// браузером, редактор его не ждёт.
    fn release(&mut self, fx: &mut Fx<Self>) {
        self.pan = None;
        let selection = &mut self.selection;
        let link = std::mem::take(&mut selection.dragging)
            .then(|| selection.link.take())
            .flatten();
        let Some(url) = link else {
            return;
        };
        match crate::platform::open(OsStr::new(&url)) {
            Ok(()) => fx.to(NoticeMsg::Show(Phrase::Opening(&url).to_string())),
            Err(error) => fx.to(NoticeMsg::Fail(error)),
        }
    }

    /// Нажатие мимо предпросмотра: выделение в нём снято, Ctrl+C снова о тексте.
    fn leave(&mut self, fx: &mut Fx<Self>) {
        self.selection.focused = false;
        if self.selection.range.take().is_some() {
            fx.redraw();
        }
    }

    /// Ctrl+C при фокусе у предпросмотра: выделенное в нём у показанного текста по раскладке
    /// прошлого кадра - в буфер обмена (`BoardMsg::Copy`); без выделения - ничего.
    fn copy_chosen(&mut self, cx: &mut Cx, fx: &mut Fx<Self>) {
        let chosen = self.preview_chosen().filter(|_| self.selection.focused);
        let text = chosen.map(|(from, to)| cx.measure.markdown_text(from, to));
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return;
        };
        let (ticket, asker) = fx.ask::<Board>();
        self.copying.wait(ticket, ());
        let lines = false;
        fx.to(BoardMsg::Copy { text, lines, asker });
    }

    /// Ответ `Board` о копии из предпросмотра: отказ - "буфер занят".
    fn copied(&mut self, ticket: Ticket, answer: BoardAnswer, fx: &mut Fx<Self>) {
        if self.copying.take(ticket).is_some() && matches!(answer, BoardAnswer::Refused) {
            fx.to(NoticeMsg::Show(t(Text::ClipboardBusy).into()));
        }
    }
}
