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
use pepe_lib::viewers::picture::Picture;

/// Наибольшая ширина страницы на экране, в пикселях.
pub(crate) const WIDEST: f32 = 1400.0;
/// Сколько страниц вокруг видимых остаются нарисованными.
const AROUND: usize = 2;
/// Ширина миниатюры и полосы миниатюр при масштабе 1, в пикселях (`pdf-th`, `pdf-thumbs`).
pub(crate) const THUMB: f32 = 92.0;
pub(crate) const STRIP: f32 = 172.0;
/// Промежуток между страницами (`space-4`) и под номером миниатюры (`space-3`).
pub(crate) const PAGE_GAP: f32 = 16.0;
pub(crate) const THUMB_GAP: f32 = 16.0;
/// Сколько миниатюр вокруг видимых в полосе остаются нарисованными.
const THUMBS_AROUND: usize = 10;
/// Строк прокрутки на нажатие стрелки.
pub(crate) const ARROW: f64 = 3.0;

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

/// Листаемая часть вкладки PDF.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum PdfPart {
    Pages,
    /// Полоса миниатюр справа.
    Strip,
}

/// Часть PDF в точке окна с левым краем `x`.
pub(crate) fn part_at(x: f64, frame: Frame) -> PdfPart {
    match x >= frame.strip as f64 {
        true => PdfPart::Strip,
        false => PdfPart::Pages,
    }
}

/// Где стоят страницы: левый край и ширина страниц, промежуток, высота видимой части и
/// строки; полоса миниатюр справа - её левый край, ширина миниатюр и отступ. В пикселях.
#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub(crate) left: usize,
    pub(crate) width: usize,
    pub(crate) gap: usize,
    pub(crate) view: usize,
    pub(crate) line: usize,
    pub(crate) strip: usize,
    pub(crate) thumb: usize,
    /// Отступ миниатюр от левого края полосы: они стоят посередине.
    pub(crate) pad: usize,
    /// Промежуток под номером миниатюры.
    pub(crate) thumb_gap: usize,
}

impl Frame {
    /// Промежуток между миниатюрами: под каждой - номер страницы.
    pub(crate) fn thumb_gap(&self) -> usize {
        self.line + self.thumb_gap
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

/// Страницы, которые видны в окне высотой `height` при прокрутке на `top` пикселей.
pub(crate) fn visible(
    placed: &[(usize, usize)],
    top: f64,
    height: usize,
) -> std::ops::Range<usize> {
    let bottom = top + height as f64;
    let first = placed
        .iter()
        .position(|&(at, tall)| (at + tall) as f64 > top);
    let Some(first) = first else {
        return 0..0;
    };
    let last = placed[first..]
        .iter()
        .position(|&(at, _)| at as f64 >= bottom)
        .map_or(placed.len(), |shift| first + shift);

    first..last
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_scrolls_the_part_under_pointer() {
        let frame = Frame {
            left: 0,
            width: 500,
            gap: 8,
            view: 600,
            line: 20,
            strip: 700,
            thumb: 100,
            pad: 10,
            thumb_gap: 4,
        };
        assert_eq!(part_at(699.0, frame), PdfPart::Pages);
        assert_eq!(part_at(700.0, frame), PdfPart::Strip);
    }

    #[test]
    fn only_pages_in_the_window_are_visible() {
        let placed = [(10, 100), (120, 100), (230, 100)];
        assert_eq!(visible(&placed, 0.0, 50), 0..1);
        assert_eq!(visible(&placed, 115.0, 50), 1..2);
        assert_eq!(visible(&placed, 100.0, 200), 0..3);
        assert_eq!(visible(&placed, 400.0, 50), 0..0);
    }
}
