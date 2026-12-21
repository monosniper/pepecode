//! PDF во вкладке: страницы друг под другом, справа полоса миниатюр. Что видно - просится
//! полосе `Pages`, далёкое забывается; страница посередине и подъезд полосы к ней меняются
//! сроком, пока страницы едут.

use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_lib::viewers::pdf::{
    AROUND, Document, Frame, PdfPart, THUMBS_AROUND, layout, part_at, pdf_frame, visible,
};
use pepe_ui::{
    draw::pen::{PdfPages, PdfStrip, Pen},
    picture::Picture,
};

use super::msg::{Job, Opened, ViewersMsg};
use crate::{
    exec::{
        Cx, ViewReader,
        view::Rect,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    widget::list::{ListScroll, Rows},
};

/// Шаг доезда: страница посередине, подъезд полосы и просьбы видимого - кадр за кадром.
pub(super) const GLIDE_EVERY: Duration = Duration::from_millis(16);

impl Job {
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
pub(super) struct Book {
    document: Document,
    pub(super) pages: Vec<(f32, f32)>,
    pub(super) sight: ListScroll,
    pub(super) strip: ListScroll,
    /// Нарисованные страницы: ширина и картинка.
    pub(super) drawn: HashMap<usize, (usize, Arc<Picture>)>,
    pub(super) thumbs: HashMap<usize, Arc<Picture>>,
    thumb_width: usize,
    /// Просьбы, ответа на которые ещё ждут или которые не нарисовать.
    asked: BTreeSet<Job>,
    /// Страница посередине видимого.
    pub(super) current: usize,
    /// Страница, за которой полоса последней подъехала.
    followed: Option<usize>,
    /// Когда посчитаны страница посередине и видимое.
    stepped: Option<Instant>,
}

/// Рамка PDF в месте `room`: строка - строка кода по виду, а не по общему размеру кода.
pub(super) fn frame_in(room: Rect, seen: &ViewReader) -> Frame {
    let look = seen.look();
    let cell = seen.fonts().cell(look.scale);
    let frame = pdf_frame(room.area(), look.scale.ui, cell);

    Frame {
        line: look.line().max(1),
        ..frame
    }
}

/// Строки страниц и видимых в рамке `frame`.
fn rows(placed: &[(usize, usize)], frame: Frame, gap: usize) -> Rows<'static> {
    let bottom = placed.last().map_or(0, |(top, height)| top + height + gap);

    Rows::Even {
        count: bottom.div_ceil(frame.line),
        page: (frame.view / frame.line).max(1),
    }
}

impl Book {
    pub(super) fn new(document: Document, pages: Vec<(f32, f32)>) -> Self {
        Book {
            document,
            pages,
            sight: ListScroll::default(),
            strip: ListScroll::default(),
            drawn: HashMap::new(),
            thumbs: HashMap::new(),
            thumb_width: 0,
            asked: BTreeSet::new(),
            current: 0,
            followed: None,
            stepped: None,
        }
    }

    /// Верх и высота страниц в рамке `frame`.
    pub(super) fn placed(&self, frame: Frame) -> Vec<(usize, usize)> {
        layout(&self.pages, frame.width, frame.gap)
    }

    /// Верх и высота миниатюр в рамке `frame`.
    pub(super) fn thumbs_placed(&self, frame: Frame) -> Vec<(usize, usize)> {
        layout(&self.pages, frame.thumb, frame.thumb_gap())
    }

    fn page_rows(&self, frame: Frame) -> Rows<'static> {
        rows(&self.placed(frame), frame, frame.gap)
    }

    fn strip_rows(&self, frame: Frame) -> Rows<'static> {
        rows(&self.thumbs_placed(frame), frame, frame.thumb_gap())
    }

    /// Срок следующего шага: кадр за кадром, пока страницы или полоса едут, и один в конце
    /// доезда, когда бы он ни пришёл.
    pub(super) fn due(&self, now: Instant) -> Option<Instant> {
        let glides = [self.sight.animation(), self.strip.animation()];
        let end = glides
            .into_iter()
            .flatten()
            .map(|glide| glide.end())
            .max()?;
        let stepped = self.stepped.unwrap_or(now);

        (stepped < end).then(|| (stepped + GLIDE_EVERY).min(end))
    }

    /// Колесо над частью под точкой `x` от левого края места.
    pub(super) fn wheel(
        &mut self,
        (x, wheel): (f64, super::WheelOf),
        (frame, line): (Frame, f64),
        now: Instant,
    ) {
        match part_at(x, frame) {
            PdfPart::Strip => {
                let rows = self.strip_rows(frame);
                self.strip.wheel(wheel, line, rows, now);
            }
            PdfPart::Pages => {
                let rows = self.page_rows(frame);
                self.sight.wheel(wheel, line, rows, now);
            }
        }
    }

    /// Шаг клавишей на `lines` строк с доездом.
    pub(super) fn push(&mut self, lines: f64, frame: Frame, now: Instant) {
        let rows = self.page_rows(frame);
        self.sight.scroll_smoothly(lines, rows, now);
    }

    /// Страницы встают на начало страницы `page`, без доезда.
    pub(super) fn go_to(&mut self, page: usize, frame: Frame, now: Instant) {
        let placed = self.placed(frame);
        let Some(&(top, _)) = placed.get(page) else {
            return;
        };
        let to = top.saturating_sub(frame.gap) as f64 / frame.line as f64;
        let rows = rows(&placed, frame, frame.gap);
        self.sight
            .scroll_by(to - self.sight.drawn_top(now), rows, now);
    }

    /// Страница посередине нарисованного в `now`, подъезд полосы к ней, забывание далёкого;
    /// что из страниц и миниатюр нужно экрану.
    fn step(&mut self, frame: Frame, now: Instant) -> BTreeSet<Job> {
        let line = frame.line as f64;
        let placed = self.placed(frame);
        let top = self.sight.drawn_top(now) * line;
        let shown = visible(&placed, top, frame.view);
        let middle = top + frame.view as f64 / 2.0;
        self.current = (placed.iter())
            .rposition(|&(at, _)| at as f64 <= middle)
            .unwrap_or(0);
        let keep = shown.start.saturating_sub(AROUND)..shown.end + AROUND;
        self.drawn.retain(|page, _| keep.contains(page));
        let pages = shown.map(|page| Job {
            page,
            width: frame.width,
            thumb: false,
        });
        let mut wanted: BTreeSet<Job> = pages.collect();
        let thumbs = self.thumbs_placed(frame);
        let strip = rows(&thumbs, frame, frame.thumb_gap());
        if self.followed != Some(self.current)
            && let Some(&(top, height)) = thumbs.get(self.current)
        {
            self.followed = Some(self.current);
            let seen = self.strip.drawn_top(now) * line;
            let bottom = (top + height + frame.line) as f64;
            let to = if (top as f64) < seen {
                Some(top.saturating_sub(frame.thumb_gap) as f64 / line)
            } else if bottom > seen + frame.view as f64 {
                Some((bottom + frame.thumb_gap as f64 - frame.view as f64) / line)
            } else {
                None
            };
            if let Some(to) = to {
                self.strip
                    .scroll_by(to - self.strip.drawn_top(now), strip, now);
            }
        }
        if self.thumb_width != frame.thumb {
            (self.thumb_width, self.thumbs) = (frame.thumb, HashMap::new());
        }
        let seen = visible(&thumbs, self.strip.drawn_top(now) * line, frame.view);
        let keep = seen.start.saturating_sub(THUMBS_AROUND)..seen.end + THUMBS_AROUND;
        self.thumbs.retain(|page, _| keep.contains(page));
        wanted.extend(seen.map(|page| Job {
            page,
            width: frame.thumb,
            thumb: true,
        }));
        self.stepped = Some(now);

        wanted
    }

    /// Просьба уже исполнена: картинка нужной ширины есть.
    fn ready(&self, job: Job) -> bool {
        match job.thumb {
            true => self.thumbs.contains_key(&job.page),
            false => (self.drawn.get(&job.page)).is_some_and(|(drawn, _)| *drawn == job.width),
        }
    }

    /// Нарисованная страница документа `document` пришла; страница перечитанного документа и
    /// миниатюра прежней ширины не нужны.
    pub(super) fn paged(&mut self, document: &Document, job: Job, picture: Picture) {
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

    /// Ответы под прежним именем `from` не придут: спрошенное снято, миниатюры просятся заново.
    pub(super) fn forget_requests(&mut self, from: &Path, cx: &mut Cx<super::Viewers>) {
        for job in std::mem::take(&mut self.asked) {
            cx.cancel(job.slot(from));
        }
        self.thumbs.clear();
    }

    /// Шаг в `now` и просьбы нарисовать видимое: ненужное снимается, недостающее просится.
    pub(super) fn settle(&mut self, path: &Path, frame: Frame, cx: &mut Cx<super::Viewers>) {
        let wanted = self.step(frame, cx.now);
        let dropped: Vec<Job> = (self.asked.iter())
            .filter(|job| !wanted.contains(job))
            .copied()
            .collect();
        self.asked.retain(|job| wanted.contains(job));
        for job in dropped {
            let same = |other: &Job| other.slot(path) == job.slot(path);
            if !wanted.iter().any(same) {
                cx.cancel(job.slot(path));
            }
        }
        for job in wanted {
            if self.ready(job) || !self.asked.insert(job) {
                continue;
            }
            let (document, asked) = (self.document.clone(), self.document.clone());
            let draw =
                move |world: &dyn crate::system::System| world.page(&document, job.page, job.width);
            let query = Query::new(WorkQueue::PdfPages, draw).in_slot(job.slot(path));
            let path = path.to_owned();
            cx.query(query, move |answer| ViewersMsg::Paged {
                path: path.clone(),
                document: asked.clone(),
                job,
                answer,
            });
        }
    }

    /// Страницы и полоса миниатюр в месте `room` в `now`; под указателем - миниатюра `lit`.
    pub(super) fn paint(
        &self,
        (room, frame): ((usize, usize), Frame),
        (now, lit): (Instant, Option<usize>),
        pen: &mut Pen,
    ) {
        let line = frame.line as f64;
        let placed = self.placed(frame);
        let pages = PdfPages {
            placed: &placed,
            drawn: &self.drawn,
            left: frame.left,
            width: frame.width,
            top: self.sight.drawn_top(now) * line,
        };
        pen.pdf(room, pages);
        let thumbs = self.thumbs_placed(frame);
        pen.pdf_strip(room, self.strip_of(&thumbs, frame, now), lit);
    }

    /// Полоса миниатюр с местами `thumbs` в `now`.
    pub(super) fn strip_of<'a>(
        &'a self,
        thumbs: &'a [(usize, usize)],
        frame: Frame,
        now: Instant,
    ) -> PdfStrip<'a> {
        PdfStrip {
            placed: thumbs,
            thumbs: &self.thumbs,
            left: frame.strip,
            width: frame.thumb,
            pad: frame.pad,
            top: self.strip.drawn_top(now) * frame.line as f64,
            current: self.current,
        }
    }

    /// Миниатюра под точкой `at` от угла места `room`.
    pub(super) fn thumb_at(
        &self,
        (room, frame): ((usize, usize), Frame),
        (at, now): ((f64, f64), Instant),
        pen: &Pen,
    ) -> Option<usize> {
        let thumbs = self.thumbs_placed(frame);
        let strip = self.strip_of(&thumbs, frame, now);
        let places = pen.thumb_places(room, &strip);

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

/// Итог разбора: упавшая работа - "не прочитан".
pub(super) fn opened(path: &Path, answer: Answer<Opened>) -> Result<Book, String> {
    let (document, pages) = super::picked(path, answer)?;

    Ok(Book::new(document, pages))
}
