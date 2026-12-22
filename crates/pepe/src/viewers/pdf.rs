//! PDF во вкладке: страницы друг под другом, справа полоса миниатюр. Что видно - просится в
//! очереди работ `WorkQueue::PdfPages`, далёкое забывается; страница посередине и плавная
//! прокрутка полосы миниатюр к ней меняются сроком, пока страницы плавно прокручиваются.

use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_lib::viewers::pdf::{
    Document, KEPT_PAGES_AROUND, PdfLayout, PdfPart, THUMBS_AROUND, layout, part_at, pdf_frame,
    visible,
};
use pepe_ui::{
    draw::parts::{Painter, PdfPages, PdfStrip},
    picture::Picture,
};

use super::msg::{PageRequest, ParsedPdf, ViewersMsg};
use crate::{
    exec::{
        Cx, ViewReader,
        view::Rect,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    widget::list::{ListScroll, Rows},
};

/// Шаг плавной прокрутки: страница посередине, прокрутка полосы миниатюр и просьбы видимого - кадр
/// за кадром.
pub(super) const SCROLL_UPDATE_INTERVAL: Duration = Duration::from_millis(16);

impl PageRequest {
    /// Место запроса: у страницы и у миниатюры свои, ширина места не меняет.
    fn slot(self, path: &Path) -> RequestSlot {
        let name = match self.thumb {
            true => "pdf thumb",
            false => "pdf page",
        };

        RequestSlot::indexed(name, path, self.page)
    }
}

/// Открытый документ: размеры страниц в пунктах, прокрутка страниц и полосы миниатюр в
/// строках, нарисованное и спрошенное.
#[derive(Debug)]
pub(super) struct PdfTab {
    document: Document,
    pub(super) pages: Vec<(f32, f32)>,
    pub(super) pages_scroll: ListScroll,
    pub(super) thumbnails_scroll: ListScroll,
    /// Нарисованные страницы: ширина и картинка.
    pub(super) drawn: HashMap<usize, (usize, Arc<Picture>)>,
    pub(super) thumbs: HashMap<usize, Arc<Picture>>,
    thumb_width: usize,
    /// Просьбы, ответа на которые ещё ждут или которые не нарисовать.
    pending_requests: BTreeSet<PageRequest>,
    /// Страница посередине видимого.
    pub(super) current: usize,
    /// Страница, к которой полоса миниатюр последней прокрутилась.
    thumbnails_page: Option<usize>,
    /// Когда посчитаны страница посередине и видимое.
    updated_at: Option<Instant>,
}

/// Рамка PDF в месте `room`: строка - строка кода по виду, а не по общему размеру кода.
pub(super) fn frame_in(room: Rect, views: &ViewReader) -> PdfLayout {
    let style = views.style();
    let cell = views.fonts().cell(style.scale);
    let frame = pdf_frame(room.area(), style.scale.ui, cell);

    PdfLayout {
        line: style.line().max(1),
        ..frame
    }
}

/// Строки страниц и видимых в рамке `frame`.
fn rows(placed: &[(usize, usize)], frame: PdfLayout, gap: usize) -> Rows<'static> {
    let bottom = placed.last().map_or(0, |(top, height)| top + height + gap);

    Rows::Even {
        count: bottom.div_ceil(frame.line),
        page: (frame.view / frame.line).max(1),
    }
}

impl PdfTab {
    pub(super) fn new(document: Document, pages: Vec<(f32, f32)>) -> Self {
        PdfTab {
            document,
            pages,
            pages_scroll: ListScroll::default(),
            thumbnails_scroll: ListScroll::default(),
            drawn: HashMap::new(),
            thumbs: HashMap::new(),
            thumb_width: 0,
            pending_requests: BTreeSet::new(),
            current: 0,
            thumbnails_page: None,
            updated_at: None,
        }
    }

    /// Верх и высота страниц в рамке `frame`.
    pub(super) fn page_spans(&self, frame: PdfLayout) -> Vec<(usize, usize)> {
        layout(&self.pages, frame.width, frame.gap)
    }

    /// Верх и высота миниатюр в рамке `frame`.
    pub(super) fn thumbnail_spans(&self, frame: PdfLayout) -> Vec<(usize, usize)> {
        layout(&self.pages, frame.thumb, frame.thumb_gap())
    }

    fn page_rows(&self, frame: PdfLayout) -> Rows<'static> {
        rows(&self.page_spans(frame), frame, frame.gap)
    }

    fn strip_rows(&self, frame: PdfLayout) -> Rows<'static> {
        rows(&self.thumbnail_spans(frame), frame, frame.thumb_gap())
    }

    /// Срок следующего шага: кадр за кадром, пока страницы или полоса миниатюр плавно
    /// прокручиваются, и один в конце прокрутки, когда бы он ни пришёл.
    pub(super) fn due(&self, now: Instant) -> Option<Instant> {
        let glides = [
            self.pages_scroll.animation(),
            self.thumbnails_scroll.animation(),
        ];
        let end = glides
            .into_iter()
            .flatten()
            .map(|glide| glide.end())
            .max()?;
        let stepped = self.updated_at.unwrap_or(now);

        (stepped < end).then(|| (stepped + SCROLL_UPDATE_INTERVAL).min(end))
    }

    /// Колесо над частью под точкой `x` от левого края места.
    pub(super) fn wheel(
        &mut self,
        (x, wheel): (f64, super::WheelEvent),
        (frame, line): (PdfLayout, f64),
        now: Instant,
    ) {
        match part_at(x, frame) {
            PdfPart::Strip => {
                let rows = self.strip_rows(frame);
                self.thumbnails_scroll.wheel(wheel, line, rows, now);
            }
            PdfPart::Pages => {
                let rows = self.page_rows(frame);
                self.pages_scroll.wheel(wheel, line, rows, now);
            }
        }
    }

    /// Шаг клавишей на `lines` строк с плавной прокруткой.
    pub(super) fn push(&mut self, lines: f64, frame: PdfLayout, now: Instant) {
        let rows = self.page_rows(frame);
        self.pages_scroll.scroll_smoothly(lines, rows, now);
    }

    /// Страницы встают на начало страницы `page`, без плавной прокрутки.
    pub(super) fn go_to(&mut self, page: usize, frame: PdfLayout, now: Instant) {
        let placed = self.page_spans(frame);
        let Some(&(top, _)) = placed.get(page) else {
            return;
        };
        let to = top.saturating_sub(frame.gap) as f64 / frame.line as f64;
        let rows = rows(&placed, frame, frame.gap);
        self.pages_scroll
            .scroll_by(to - self.pages_scroll.drawn_top(now), rows, now);
    }

    /// Страница посередине нарисованного в `now`, прокрутка полосы миниатюр к ней, забывание
    /// далёкого;
    /// что из страниц и миниатюр нужно экрану.
    fn step(&mut self, frame: PdfLayout, now: Instant) -> BTreeSet<PageRequest> {
        let line = frame.line as f64;
        let placed = self.page_spans(frame);
        let top = self.pages_scroll.drawn_top(now) * line;
        let shown = visible(&placed, top, frame.view);
        let middle = top + frame.view as f64 / 2.0;
        self.current = (placed.iter())
            .rposition(|&(at, _)| at as f64 <= middle)
            .unwrap_or(0);
        let keep = shown.start.saturating_sub(KEPT_PAGES_AROUND)..shown.end + KEPT_PAGES_AROUND;
        self.drawn.retain(|page, _| keep.contains(page));
        let pages = shown.map(|page| PageRequest {
            page,
            width: frame.width,
            thumb: false,
        });
        let mut wanted: BTreeSet<PageRequest> = pages.collect();
        let thumbs = self.thumbnail_spans(frame);
        let strip = rows(&thumbs, frame, frame.thumb_gap());
        if self.thumbnails_page != Some(self.current)
            && let Some(&(top, height)) = thumbs.get(self.current)
        {
            self.thumbnails_page = Some(self.current);
            let visible_top = self.thumbnails_scroll.drawn_top(now) * line;
            let bottom = (top + height + frame.line) as f64;
            let to = if (top as f64) < visible_top {
                Some(top.saturating_sub(frame.thumb_gap) as f64 / line)
            } else if bottom > visible_top + frame.view as f64 {
                Some((bottom + frame.thumb_gap as f64 - frame.view as f64) / line)
            } else {
                None
            };
            if let Some(to) = to {
                self.thumbnails_scroll.scroll_by(
                    to - self.thumbnails_scroll.drawn_top(now),
                    strip,
                    now,
                );
            }
        }
        if self.thumb_width != frame.thumb {
            (self.thumb_width, self.thumbs) = (frame.thumb, HashMap::new());
        }
        let visible_pages = visible(
            &thumbs,
            self.thumbnails_scroll.drawn_top(now) * line,
            frame.view,
        );
        let keep =
            visible_pages.start.saturating_sub(THUMBS_AROUND)..visible_pages.end + THUMBS_AROUND;
        self.thumbs.retain(|page, _| keep.contains(page));
        wanted.extend(visible_pages.map(|page| PageRequest {
            page,
            width: frame.thumb,
            thumb: true,
        }));
        self.updated_at = Some(now);

        wanted
    }

    /// Просьба уже исполнена: картинка нужной ширины есть.
    fn ready(&self, job: PageRequest) -> bool {
        match job.thumb {
            true => self.thumbs.contains_key(&job.page),
            false => (self.drawn.get(&job.page)).is_some_and(|(drawn, _)| *drawn == job.width),
        }
    }

    /// Нарисованная страница документа `document` пришла; страница перечитанного документа и
    /// миниатюра прежней ширины не нужны.
    pub(super) fn paged(&mut self, document: &Document, job: PageRequest, picture: Picture) {
        if *document != self.document {
            return;
        }
        let picture = Arc::new(picture);
        match job.thumb {
            true if job.width == self.thumb_width => _ = self.thumbs.insert(job.page, picture),
            true => {}
            false => _ = self.drawn.insert(job.page, (job.width, picture)),
        }
    }

    /// Ответы под прежним именем `from` не придут: спрошенное отменено, миниатюры просятся заново.
    pub(super) fn forget_requests(&mut self, from: &Path, cx: &mut Cx<super::Viewers>) {
        for job in std::mem::take(&mut self.pending_requests) {
            cx.cancel(job.slot(from));
        }
        self.thumbs.clear();
    }

    /// Шаг в `now` и просьбы нарисовать видимое: ненужное отменяется, недостающее просится.
    pub(super) fn settle(&mut self, path: &Path, frame: PdfLayout, cx: &mut Cx<super::Viewers>) {
        let wanted = self.step(frame, cx.now);
        let dropped: Vec<PageRequest> = (self.pending_requests.iter())
            .filter(|job| !wanted.contains(job))
            .copied()
            .collect();
        self.pending_requests.retain(|job| wanted.contains(job));
        for job in dropped {
            let same = |other: &PageRequest| other.slot(path) == job.slot(path);
            if !wanted.iter().any(same) {
                cx.cancel(job.slot(path));
            }
        }
        for job in wanted {
            if self.ready(job) || !self.pending_requests.insert(job) {
                continue;
            }
            let (document, asked) = (self.document.clone(), self.document.clone());
            let draw = move |system: &dyn crate::system::System| {
                system.page(&document, job.page, job.width)
            };
            let query = Query::new(WorkQueue::PdfPages, draw).in_slot(job.slot(path));
            let path = path.to_owned();
            cx.query(query, move |answer| ViewersMsg::PageReady {
                path: path.clone(),
                document: asked.clone(),
                job,
                answer,
            });
        }
    }

    /// Страницы и полоса миниатюр в месте `room` в `now`; под указателем - миниатюра `hovered`.
    pub(super) fn paint(
        &self,
        (room, frame): ((usize, usize), PdfLayout),
        (now, hovered): (Instant, Option<usize>),
        painter: &mut Painter,
    ) {
        let line = frame.line as f64;
        let placed = self.page_spans(frame);
        let pages = PdfPages {
            placed: &placed,
            drawn: &self.drawn,
            left: frame.left,
            width: frame.width,
            top: self.pages_scroll.drawn_top(now) * line,
        };
        painter.pdf(room, pages);
        let thumbs = self.thumbnail_spans(frame);
        painter.pdf_strip(room, self.strip_of(&thumbs, frame, now), hovered);
    }

    /// Полоса миниатюр с местами `thumbs` в `now`.
    pub(super) fn strip_of<'a>(
        &'a self,
        thumbs: &'a [(usize, usize)],
        frame: PdfLayout,
        now: Instant,
    ) -> PdfStrip<'a> {
        PdfStrip {
            placed: thumbs,
            thumbs: &self.thumbs,
            left: frame.strip,
            width: frame.thumb,
            pad: frame.pad,
            top: self.thumbnails_scroll.drawn_top(now) * frame.line as f64,
            current: self.current,
        }
    }

    /// Миниатюра под точкой `at` от угла места `room`.
    pub(super) fn thumb_at(
        &self,
        (room, frame): ((usize, usize), PdfLayout),
        (at, now): ((f64, f64), Instant),
        painter: &Painter,
    ) -> Option<usize> {
        let thumbs = self.thumbnail_spans(frame);
        let strip = self.strip_of(&thumbs, frame, now);
        let places = painter.thumbnail_rects(room, &strip);

        (places.into_iter())
            .find(|(_, place)| place.contains(at))
            .map(|(page, _)| page)
    }

    /// Нарисованные страницы (номер и ширина) и миниатюры по порядку.
    pub(super) fn pictures(&self) -> (Vec<(usize, usize)>, Vec<usize>) {
        let mut drawn: Vec<_> = (self.drawn.iter())
            .map(|(page, (width, _))| (*page, *width))
            .collect();
        let mut thumbs: Vec<_> = self.thumbs.keys().copied().collect();
        drawn.sort_unstable();
        thumbs.sort_unstable();

        (drawn, thumbs)
    }
}

/// Итог разбора: запаниковавшая работа - "не прочитан".
pub(super) fn opened(path: &Path, answer: Answer<ParsedPdf>) -> Result<PdfTab, String> {
    let (document, pages) = super::read_result(path, answer)?;

    Ok(PdfTab::new(document, pages))
}
