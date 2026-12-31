//! PDF во вкладке: страницы друг под другом и полоса миниатюр справа. Видимые страницы рисует
//! очередь `WorkQueue::PdfPages`, а картинки далёких забываются. Пока страницы плавно
//! прокручиваются, `step` вызывается по сроку: он находит страницу в середине и прокручивает к ней
//! миниатюры.

use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_lib::{
    infra::failure::Failure,
    viewers::pdf::{
        Document, KEPT_PAGES_AROUND, PdfLayout, PdfPart, THUMBS_AROUND, layout, part_at, pdf_frame,
        visible,
    },
};
use pepe_ui::{
    draw::{
        PixelRect,
        parts::{PageSpan, Painter, PdfPages, PdfStrip},
    },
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

/// Как часто во время плавной прокрутки заново считается, что видно.
pub(super) const SCROLL_UPDATE_INTERVAL: Duration = Duration::from_millis(16);

impl PageRequest {
    /// Слот запроса. У страницы и её миниатюры слоты разные, а от ширины слот не зависит.
    fn slot(self, path: &Path) -> RequestSlot {
        let name = match self.thumb {
            true => "pdf thumb",
            false => "pdf page",
        };

        RequestSlot::indexed(name, path, self.page)
    }
}

/// Открытый документ: размеры страниц в пунктах, прокрутка страниц и миниатюр в строках и
/// нарисованные картинки.
#[derive(Debug)]
pub(super) struct PdfTab {
    document: Document,
    pub(super) pages: Vec<(f32, f32)>,
    pub(super) pages_scroll: ListScroll,
    pub(super) thumbnails_scroll: ListScroll,
    /// Нарисованные страницы: ширина и картинка для каждого номера.
    pub(super) page_pictures: HashMap<usize, (usize, Arc<Picture>)>,
    pub(super) thumbnail_pictures: HashMap<usize, Arc<Picture>>,
    thumbnail_width: usize,
    /// Просьбы без ответа. Просьба о странице, которую нельзя нарисовать, остаётся здесь, чтобы не
    /// повторяться.
    pending_requests: BTreeSet<PageRequest>,
    /// Страницы, которые нарисовать не удалось.
    failed_pages: BTreeSet<usize>,
    /// Страница в середине видимой части.
    pub(super) current: usize,
    /// Страница, к которой последний раз прокрутились миниатюры.
    thumbnails_page: Option<usize>,
    /// Когда последний раз выполнялся `step`.
    updated_at: Option<Instant>,
}

/// Раскладка PDF в месте `rect`.
pub(super) fn frame_in(rect: Rect, views: &ViewReader) -> PdfLayout {
    let style = views.style();
    let cell = views.fonts().cell(style.scale);

    pdf_frame(rect.area(), style, cell)
}

/// Сколько строк во всех страницах `spans` и сколько помещается на экране.
fn rows(spans: &[PageSpan], frame: PdfLayout, gap: usize) -> Rows<'static> {
    let bottom = spans.last().map_or(0, |last| last.top + last.height + gap);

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
            page_pictures: HashMap::new(),
            thumbnail_pictures: HashMap::new(),
            thumbnail_width: 0,
            pending_requests: BTreeSet::new(),
            failed_pages: BTreeSet::new(),
            current: 0,
            thumbnails_page: None,
            updated_at: None,
        }
    }

    pub(super) fn page_spans(&self, frame: PdfLayout) -> Vec<PageSpan> {
        layout(&self.pages, frame.width, frame.gap)
    }

    /// Места миниатюр; без полосы их нет.
    pub(super) fn thumbnail_spans(&self, frame: PdfLayout) -> Vec<PageSpan> {
        if !frame.has_strip {
            return Vec::new();
        }

        layout(&self.pages, frame.thumb, frame.thumb_gap())
    }

    fn page_rows(&self, frame: PdfLayout) -> Rows<'static> {
        rows(&self.page_spans(frame), frame, frame.gap)
    }

    fn thumbnail_rows(&self, frame: PdfLayout) -> Rows<'static> {
        rows(&self.thumbnail_spans(frame), frame, frame.thumb_gap())
    }

    /// Когда выполнить следующий шаг. Пока идёт плавная прокрутка, шаги повторяются через
    /// `SCROLL_UPDATE_INTERVAL`, и ещё один нужен в её конце, даже если он опоздал.
    pub(super) fn next_step_at(&self, now: Instant) -> Option<Instant> {
        let animations = [
            self.pages_scroll.animation(),
            self.thumbnails_scroll.animation(),
        ];
        let end = animations
            .into_iter()
            .flatten()
            .map(|animation| animation.end())
            .max()?;
        let updated_at = self.updated_at.unwrap_or(now);

        (updated_at < end).then(|| (updated_at + SCROLL_UPDATE_INTERVAL).min(end))
    }

    /// Колесо прокручивает страницы или миниатюры - то, что под точкой `x` от левого края места.
    pub(super) fn wheel(
        &mut self,
        (x, wheel): (f64, super::WheelEvent),
        (frame, line): (PdfLayout, f64),
        now: Instant,
    ) {
        match part_at(x, frame) {
            PdfPart::Strip => {
                let rows = self.thumbnail_rows(frame);
                self.thumbnails_scroll.wheel(wheel, line, rows, now);
            }
            PdfPart::Pages => {
                let rows = self.page_rows(frame);
                self.pages_scroll.wheel(wheel, line, rows, now);
            }
        }
    }

    /// Плавно прокручивает страницы на `lines` строк.
    pub(super) fn scroll_smoothly(&mut self, lines: f64, frame: PdfLayout, now: Instant) {
        let rows = self.page_rows(frame);
        self.pages_scroll.scroll_smoothly(lines, rows, now);
    }

    /// Сразу прокручивает к началу страницы `page`.
    pub(super) fn go_to(&mut self, page: usize, frame: PdfLayout, now: Instant) {
        let spans = self.page_spans(frame);
        let Some(page) = spans.get(page) else {
            return;
        };
        let target_top = page.top.saturating_sub(frame.gap) as f64 / frame.line as f64;
        let rows = rows(&spans, frame, frame.gap);
        self.pages_scroll
            .scroll_by(target_top - self.pages_scroll.drawn_top(now), rows, now);
    }

    /// Находит страницу в середине видимой части, прокручивает к ней миниатюры и забывает далёкие
    /// картинки. Возвращает страницы и миниатюры, которые должны быть нарисованы.
    fn step(&mut self, frame: PdfLayout, now: Instant) -> BTreeSet<PageRequest> {
        let line = frame.line as f64;
        let page_spans = self.page_spans(frame);
        let top = self.pages_scroll.drawn_top(now) * line;
        let visible_pages = visible(&page_spans, top, frame.view);
        let middle = top + frame.view as f64 / 2.0;
        self.current = (page_spans.iter())
            .rposition(|page| page.top as f64 <= middle)
            .unwrap_or(0);
        let kept_pages = visible_pages.start.saturating_sub(KEPT_PAGES_AROUND)
            ..visible_pages.end + KEPT_PAGES_AROUND;
        self.page_pictures
            .retain(|page, _| kept_pages.contains(page));
        let pages = visible_pages.map(|page| PageRequest {
            page,
            width: frame.width,
            thumb: false,
        });
        let mut needed_requests: BTreeSet<PageRequest> = pages.collect();
        let thumbnail_spans = self.thumbnail_spans(frame);
        let thumbnail_rows = rows(&thumbnail_spans, frame, frame.thumb_gap());
        if self.thumbnails_page != Some(self.current)
            && let Some(&PageSpan {
                top: thumbnail_top,
                height,
                ..
            }) = thumbnail_spans.get(self.current)
        {
            self.thumbnails_page = Some(self.current);
            let visible_top = self.thumbnails_scroll.drawn_top(now) * line;
            let bottom = (thumbnail_top + height + frame.line) as f64;
            let target_top = if (thumbnail_top as f64) < visible_top {
                Some(thumbnail_top.saturating_sub(frame.thumb_gap) as f64 / line)
            } else if bottom > visible_top + frame.view as f64 {
                Some((bottom + frame.thumb_gap as f64 - frame.view as f64) / line)
            } else {
                None
            };
            if let Some(target_top) = target_top {
                self.thumbnails_scroll.scroll_by(
                    target_top - self.thumbnails_scroll.drawn_top(now),
                    thumbnail_rows,
                    now,
                );
            }
        }
        if self.thumbnail_width != frame.thumb {
            (self.thumbnail_width, self.thumbnail_pictures) = (frame.thumb, HashMap::new());
        }
        let visible_thumbnails = visible(
            &thumbnail_spans,
            self.thumbnails_scroll.drawn_top(now) * line,
            frame.view,
        );
        let kept_pages = visible_thumbnails.start.saturating_sub(THUMBS_AROUND)
            ..visible_thumbnails.end + THUMBS_AROUND;
        self.thumbnail_pictures
            .retain(|page, _| kept_pages.contains(page));
        needed_requests.extend(visible_thumbnails.map(|page| PageRequest {
            page,
            width: frame.thumb,
            thumb: true,
        }));
        self.updated_at = Some(now);

        needed_requests
    }

    /// Есть ли уже картинка нужной ширины.
    fn is_drawn(&self, job: PageRequest) -> bool {
        match job.thumb {
            true => self.thumbnail_pictures.contains_key(&job.page),
            false => (self.page_pictures.get(&job.page))
                .is_some_and(|(drawn_width, _)| *drawn_width == job.width),
        }
    }

    /// Запоминает нарисованную страницу; `None` - нарисовать её не удалось. Картинка отбрасывается,
    /// если документ с тех пор перечитан или у миниатюр уже другая ширина.
    pub(super) fn page_ready(
        &mut self,
        document: &Document,
        job: PageRequest,
        picture: Option<Picture>,
    ) {
        if *document != self.document {
            return;
        }
        let Some(picture) = picture else {
            if !job.thumb {
                self.failed_pages.insert(job.page);
            }
            return;
        };
        if !job.thumb {
            self.failed_pages.remove(&job.page);
        }
        let picture = Arc::new(picture);
        match job.thumb {
            true if job.width == self.thumbnail_width => {
                _ = self.thumbnail_pictures.insert(job.page, picture)
            }
            true => {}
            false => _ = self.page_pictures.insert(job.page, (job.width, picture)),
        }
    }

    /// Отменяет запросы: файл переименован, и ответы под прежним именем `from` не дойдут. Миниатюры
    /// будут запрошены заново.
    pub(super) fn forget_requests(&mut self, from: &Path, cx: &mut Cx<super::Viewers>) {
        for job in std::mem::take(&mut self.pending_requests) {
            cx.cancel(job.slot(from));
        }
        self.thumbnail_pictures.clear();
    }

    /// Выполняет шаг и приводит запросы к видимому: отменяет ненужные и просит нарисовать
    /// недостающее.
    pub(super) fn settle(&mut self, path: &Path, frame: PdfLayout, cx: &mut Cx<super::Viewers>) {
        let needed_requests = self.step(frame, cx.now);
        let stale_jobs: Vec<PageRequest> = (self.pending_requests.iter())
            .filter(|job| !needed_requests.contains(job))
            .copied()
            .collect();
        self.pending_requests
            .retain(|job| needed_requests.contains(job));
        for job in stale_jobs {
            let has_same_slot = |other: &PageRequest| other.slot(path) == job.slot(path);
            if !needed_requests.iter().any(has_same_slot) {
                cx.cancel(job.slot(path));
            }
        }
        for job in needed_requests {
            if self.is_drawn(job) || !self.pending_requests.insert(job) {
                continue;
            }
            let (document, requested_document) = (self.document.clone(), self.document.clone());
            let draw = move |system: &dyn crate::system::System| {
                system.page(&document, job.page, job.width)
            };
            let query = Query::new(WorkQueue::PdfPages, draw).in_slot(job.slot(path));
            let path = path.to_owned();
            cx.query(query, move |answer| ViewersMsg::PageReady {
                path: path.clone(),
                document: requested_document.clone(),
                job,
                answer,
            });
        }
    }

    /// Рисует страницы и полосу миниатюр; `hovered` - миниатюра под указателем.
    pub(super) fn paint(
        &self,
        (size, frame): ((usize, usize), PdfLayout),
        (now, hovered): (Instant, Option<usize>),
        painter: &mut Painter,
    ) {
        let line = frame.line as f64;
        let page_spans = self.page_spans(frame);
        let pages = PdfPages {
            page_spans: &page_spans,
            page_pictures: &self.page_pictures,
            failed_pages: &self.failed_pages,
            left: frame.left,
            width: frame.width,
            top: self.pages_scroll.drawn_top(now) * line,
        };
        let thumbnail_spans = self.thumbnail_spans(frame);
        let area = PixelRect {
            left: 0,
            top: 0,
            width: size.0,
            height: size.1,
        };
        painter.viewport(area, |painter| {
            painter.pdf(size, pages);
            if frame.has_strip {
                painter.pdf_strip(size, self.strip_of(&thumbnail_spans, frame, now), hovered);
            }
        });
    }

    /// Полоса миниатюр с местами `spans`, какой она нарисована в `now`.
    pub(super) fn strip_of<'a>(
        &'a self,
        spans: &'a [PageSpan],
        frame: PdfLayout,
        now: Instant,
    ) -> PdfStrip<'a> {
        PdfStrip {
            page_spans: spans,
            thumbs: &self.thumbnail_pictures,
            left: frame.strip,
            width: frame.thumb,
            pad: frame.pad,
            top: self.thumbnails_scroll.drawn_top(now) * frame.line as f64,
            current: self.current,
        }
    }

    /// Номер миниатюры под точкой `point` от угла места.
    pub(super) fn thumb_at(
        &self,
        (size, frame): ((usize, usize), PdfLayout),
        (point, now): ((f64, f64), Instant),
        painter: &Painter,
    ) -> Option<usize> {
        let thumbnail_spans = self.thumbnail_spans(frame);
        let strip = self.strip_of(&thumbnail_spans, frame, now);
        let thumbnail_rects = painter.thumbnail_rects(size, &strip);

        (thumbnail_rects.into_iter())
            .find(|(_, rect)| rect.contains(point))
            .map(|(page, _)| page)
    }

    /// Нарисованные страницы (номер и ширина) и номера нарисованных миниатюр по порядку.
    pub(super) fn pictures(&self) -> (Vec<(usize, usize)>, Vec<usize>) {
        let mut pages: Vec<_> = (self.page_pictures.iter())
            .map(|(page, (width, _))| (*page, *width))
            .collect();
        let mut thumbnails: Vec<_> = self.thumbnail_pictures.keys().copied().collect();
        pages.sort_unstable();
        thumbnails.sort_unstable();

        (pages, thumbnails)
    }
}

/// Вкладка из итога разбора. Если разбор запаниковал, это ошибка "не прочитан".
pub(super) fn parse_result(path: &Path, answer: Answer<ParsedPdf>) -> Result<PdfTab, Failure> {
    let (document, pages) = super::read_result(path, answer)?;

    Ok(PdfTab::new(document, pages))
}
