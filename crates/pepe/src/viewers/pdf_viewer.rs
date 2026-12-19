//! Вкладка PDF: прокрутка страниц, просьбы нарисовать видимые и забывание далёких.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use crate::{
    editor::scroll::List,
    viewers::{msg::Job, pdf::Document},
};
use pepe_lib::viewers::pdf::{AROUND, THUMBS_AROUND, visible};
pub(crate) use pepe_lib::viewers::pdf::{ARROW, Frame, PdfPart, part_at};
use pepe_lib::viewers::picture::Picture;

/// Открытый PDF: документ, прокрутка в строках и нарисованные страницы (ширина и картинка).
#[derive(Debug)]
pub(crate) struct PdfView {
    pub(crate) document: Document,
    pub(crate) scroll: List,
    pub(crate) drawn: HashMap<usize, (usize, Arc<Picture>)>,
    asked: HashSet<Job>,
    /// Страница посередине видимой части.
    pub(crate) current: usize,
    /// Миниатюры страниц в полосе справа, их ширина и прокрутка полосы.
    pub(crate) thumbs: HashMap<usize, Arc<Picture>>,
    thumb_width: usize,
    pub(crate) strip: List,
    /// Страница, за которой полоса последней подъехала.
    followed: Option<usize>,
    /// Раскладка страниц документа и миниатюр при последнем кадре.
    pages_laid: PageLayout,
    thumbs_laid: PageLayout,
}

/// Раскладка страниц для ширины и промежутка `key` (`pdf::layout`).
#[derive(Debug, Default)]
pub(crate) struct PageLayout {
    key: (usize, usize),
    placed: Arc<Vec<(usize, usize)>>,
}

/// Раскладка из `laid`, если она для `key`, иначе посчитанная заново.
pub(crate) fn placed(
    laid: &PageLayout,
    pages: &[(f32, f32)],
    key: (usize, usize),
) -> Arc<Vec<(usize, usize)>> {
    match laid.key == key && !laid.placed.is_empty() {
        true => Arc::clone(&laid.placed),
        false => Arc::new(pepe_lib::viewers::pdf::layout(pages, key.0, key.1)),
    }
}

impl PdfView {
    pub(crate) fn new(document: Document) -> Self {
        Self {
            document,
            scroll: List::default(),
            drawn: HashMap::new(),
            asked: HashSet::new(),
            current: 0,
            thumbs: HashMap::new(),
            thumb_width: 0,
            strip: List::default(),
            followed: None,
            pages_laid: PageLayout::default(),
            thumbs_laid: PageLayout::default(),
        }
    }

    /// Шаг доезда страниц и страница посередине; что из страниц нужно экрану. `true` - едет.
    pub(crate) fn step_pages(&mut self, frame: Frame, now: Instant) -> (bool, HashSet<Job>) {
        let (count, page) = pdf_size(self, frame);
        let gliding = self.scroll.step(count, page, now);
        let placed = self.pages(frame);
        let top = self.scroll.top() * frame.line as f64;
        let shown = visible(&placed, top, frame.view);
        // Для строки статуса: страница посередине видимой части.
        let middle = top + frame.view as f64 / 2.0;
        self.current = (placed.iter())
            .rposition(|&(at, _)| at as f64 <= middle)
            .unwrap_or(0);
        let keep = shown.start.saturating_sub(AROUND)..shown.end + AROUND;
        self.drawn.retain(|page, _| keep.contains(page));
        let wanted = shown.map(|page| Job {
            page,
            width: frame.width,
            thumb: false,
        });

        (gliding, wanted.collect())
    }

    /// Полоса миниатюр: подъезжает к текущей странице, когда та сменилась, делает шаг доезда
    /// и забывает далёкие миниатюры; что из миниатюр нужно экрану. `true` - едет.
    pub(crate) fn step_strip(&mut self, frame: Frame, now: Instant) -> (bool, Vec<Job>) {
        let (count, rows) = strip_size(self, frame);
        let thumbs = self.thumbs_placed(frame);
        let current = self.current;
        if self.followed != Some(current) {
            self.followed = Some(current);
            let (top, height) = thumbs[current];
            let (line, shown) = (frame.line as f64, self.strip.top() * frame.line as f64);
            let bottom = (top + height + frame.line) as f64;
            if (top as f64) < shown {
                self.strip.jump(
                    top.saturating_sub(frame.thumb_gap) as f64 / line,
                    count,
                    rows,
                );
            } else if bottom > shown + frame.view as f64 {
                self.strip.jump(
                    (bottom + frame.thumb_gap as f64 - frame.view as f64) / line,
                    count,
                    rows,
                );
            }
        }
        let gliding = self.strip.step(count, rows, now);
        if self.thumb_width != frame.thumb {
            (self.thumb_width, self.thumbs) = (frame.thumb, HashMap::new());
        }
        let seen = visible(&thumbs, self.strip.top() * frame.line as f64, frame.view);
        let keep = seen.start.saturating_sub(THUMBS_AROUND)..seen.end + THUMBS_AROUND;
        self.thumbs.retain(|page, _| keep.contains(page));
        let wanted = seen.map(|page| Job {
            page,
            width: frame.thumb,
            thumb: true,
        });

        (gliding, wanted.collect())
    }

    /// Поток рисует только нужное экрану сейчас (`wanted`); просьба о ненужном забывается и,
    /// когда страница снова понадобится, уходит заново.
    pub(crate) fn request(&mut self, wanted: HashSet<Job>) {
        self.document.pager.want(wanted.clone());
        self.asked.retain(|job| wanted.contains(job));
        for job in wanted {
            let ready = match job.thumb {
                true => self.thumbs.contains_key(&job.page),
                false => (self.drawn.get(&job.page)).is_some_and(|(drawn, _)| *drawn == job.width),
            };
            if !ready && self.asked.insert(job) {
                self.document.pager.ask(job);
            }
        }
    }

    /// Раскладка страниц документа при расположении `frame`.
    pub(crate) fn pages(&self, frame: Frame) -> Arc<Vec<(usize, usize)>> {
        placed(
            &self.pages_laid,
            &self.document.pages,
            (frame.width, frame.gap),
        )
    }

    /// Раскладка миниатюр при расположении `frame`.
    pub(crate) fn thumbs_placed(&self, frame: Frame) -> Arc<Vec<(usize, usize)>> {
        placed(
            &self.thumbs_laid,
            &self.document.pages,
            (frame.thumb, frame.thumb_gap()),
        )
    }

    /// Запоминает раскладки для `frame`: следующие вызовы до смены размера их не считают.
    pub(crate) fn lay_out_pages(&mut self, frame: Frame) {
        let (pages, thumbs) = (self.pages(frame), self.thumbs_placed(frame));
        self.pages_laid = PageLayout {
            key: (frame.width, frame.gap),
            placed: pages,
        };
        self.thumbs_laid = PageLayout {
            key: (frame.thumb, frame.thumb_gap()),
            placed: thumbs,
        };
    }

    /// Забывает, какие страницы и миниатюры просили нарисовать, и нарисованные миниатюры.
    pub(crate) fn forget_requests(&mut self) {
        self.asked.clear();
        self.thumbs.clear();
    }
}

impl super::Viewers {
    /// PDF файла `path` открыт или нет; ошибка - текст для строки статуса.
    pub(crate) fn pdf_opened(
        &mut self,
        path: PathBuf,
        opened: Result<Document, String>,
    ) -> Option<String> {
        let (view, failure) = match opened {
            Ok(document) => (super::View::Pdf(Box::new(PdfView::new(document))), None),
            Err(error) => {
                let failure = format!("{}: {error}", path.display());
                (super::View::Broken(error), Some(failure))
            }
        };
        self.views.insert(path, view);

        failure
    }

    /// Нарисованная страница пришла: остаётся, если вкладка ещё открыта. `true` - осталась.
    pub(crate) fn pdf_page(&mut self, path: &Path, job: Job, picture: Arc<Picture>) -> bool {
        let Some(view) = self.pdf_mut(path) else {
            return false;
        };
        match job.thumb {
            true if job.width == view.thumb_width => {
                view.thumbs.insert(job.page, picture);
            }
            true => {}
            false => {
                view.drawn.insert(job.page, (job.width, picture));
            }
        }

        true
    }
}

/// Высота документа и видимой части в строках при расположении `frame`.
pub(crate) fn pdf_size(view: &PdfView, frame: Frame) -> (usize, usize) {
    let placed = view.pages(frame);
    let bottom = placed
        .last()
        .map_or(0, |(top, height)| top + height + frame.gap);

    (
        bottom.div_ceil(frame.line),
        (frame.view / frame.line).max(1),
    )
}

/// Высота полосы миниатюр и её видимой части в строках.
pub(crate) fn strip_size(view: &PdfView, frame: Frame) -> (usize, usize) {
    let placed = view.thumbs_placed(frame);
    let bottom = placed
        .last()
        .map_or(0, |(top, height)| top + height + frame.thumb_gap());

    (
        bottom.div_ceil(frame.line),
        (frame.view / frame.line).max(1),
    )
}
