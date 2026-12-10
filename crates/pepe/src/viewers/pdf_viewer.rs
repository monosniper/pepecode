//! Вкладка PDF: прокрутка страниц, просьбы нарисовать видимые и забывание далёких.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use winit::keyboard::Key;

use crate::{app::App, editor::keys::scroll_lines};
use crate::{
    editor::scroll::{List, WheelInput},
    paint,
    viewers::{
        pdf::{self, Document, Job},
        picture::Picture,
    },
};

/// Наибольшая ширина страницы на экране, в пикселях.
const WIDEST: f32 = 1400.0;
/// Сколько страниц вокруг видимых остаются нарисованными.
const AROUND: usize = 2;
/// Ширина миниатюры и полосы миниатюр при масштабе 1, в пикселях (`pdf-th`, `pdf-thumbs`).
const THUMB: f32 = 92.0;
const STRIP: f32 = 172.0;
/// Промежуток между страницами (`space-4`) и под номером миниатюры (`space-3`).
const PAGE_GAP: f32 = 16.0;
const THUMB_GAP: f32 = 16.0;
/// Сколько миниатюр вокруг видимых в полосе остаются нарисованными.
const THUMBS_AROUND: usize = 10;
/// Строк прокрутки на нажатие стрелки.
const ARROW: f64 = 3.0;

/// Открытый PDF: документ, прокрутка в строках и нарисованные страницы (ширина и картинка).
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
#[derive(Default)]
struct PageLayout {
    key: (usize, usize),
    placed: Arc<Vec<(usize, usize)>>,
}

/// Раскладка из `laid`, если она для `key`, иначе посчитанная заново.
fn placed(
    laid: &PageLayout,
    pages: &[(f32, f32)],
    key: (usize, usize),
) -> Arc<Vec<(usize, usize)>> {
    match laid.key == key && !laid.placed.is_empty() {
        true => Arc::clone(&laid.placed),
        false => Arc::new(pdf::layout(pages, key.0, key.1)),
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
    fn step_pages(&mut self, frame: Frame, now: Instant) -> (bool, HashSet<Job>) {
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
    fn step_strip(&mut self, frame: Frame, now: Instant) -> (bool, Vec<Job>) {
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
    fn request(&mut self, wanted: HashSet<Job>) {
        self.document.want(wanted.clone());
        self.asked.retain(|job| wanted.contains(job));
        for job in wanted {
            let ready = match job.thumb {
                true => self.thumbs.contains_key(&job.page),
                false => (self.drawn.get(&job.page)).is_some_and(|(drawn, _)| *drawn == job.width),
            };
            if !ready && self.asked.insert(job) {
                self.document.ask(job);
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
    fn lay_out_pages(&mut self, frame: Frame) {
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
fn part_at(x: f64, frame: Frame) -> PdfPart {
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

impl App {
    /// PDF показанной вкладки.
    pub(crate) fn shown_pdf(&self) -> Option<&PdfView> {
        let editor = self.tabs.shown()?;

        self.viewers.pdf(editor.buffer().path())
    }

    /// Расположение страниц в области редактора при нынешнем размере окна.
    pub(crate) fn pdf_frame(&mut self) -> Option<Frame> {
        self.pdf_frame_at(self.tabs.active())
    }

    /// Расположение страниц в области панели, где показана вкладка `tab`.
    fn pdf_frame_at(&mut self, tab: usize) -> Option<Frame> {
        let (area, scale) = self.sheet(tab)?;

        Some(self.pdf_frame_of(area, scale))
    }

    /// Рамка PDF в редакторе `area` при масштабе `scale`.
    pub(crate) fn pdf_frame_of(&mut self, area: paint::Area, scale: f32) -> Frame {
        let (cell, line) = (self.painter.cell_width(scale), paint::line_height(scale));
        let (thumb, column) = ((THUMB * scale) as usize, (STRIP * scale) as usize);
        let pad = column.saturating_sub(thumb) / 2;
        let strip = area.width.saturating_sub(column);
        let width = (strip as f32 - 4.0 * cell).clamp(100.0, WIDEST) as usize;

        Frame {
            left: strip.saturating_sub(width) / 2,
            width,
            gap: (PAGE_GAP * scale) as usize,
            thumb_gap: (THUMB_GAP * scale) as usize,
            view: area.height,
            line,
            strip,
            thumb,
            pad,
        }
    }

    /// Высота видимой части PDF в строках: шаг PgUp и PgDn.
    pub(crate) fn pdf_page_lines(&mut self) -> f64 {
        self.pdf_frame()
            .map_or(1.0, |frame| (frame.view / frame.line).max(1) as f64)
    }

    /// Клавиша во вкладке PDF: стрелки, страница, начало и конец листают документ, где бы ни
    /// стоял указатель. `false` - клавиша не его.
    pub(crate) fn pdf_key(&mut self, key: &Key) -> bool {
        if self.shown_pdf().is_none() {
            return false;
        }
        let Some(lines) = scroll_lines(key, ARROW, self.pdf_page_lines()) else {
            return false;
        };
        if self.pdf_scroll(self.tabs.active(), PdfPart::Pages, WheelInput::Push(lines)) {
            self.redraw();
        }

        true
    }

    /// Часть PDF вкладки `tab` под указателем: её листает колесо.
    pub(crate) fn pdf_part_under(&mut self, tab: usize) -> PdfPart {
        let (Some((area, _)), Some(frame)) = (self.sheet(tab), self.pdf_frame_at(tab)) else {
            return PdfPart::Pages;
        };

        part_at(self.mouse.window().x - area.left as f64, frame)
    }

    /// Листает часть `part` PDF показанной вкладки `tab`; `true` - нужен кадр.
    pub(crate) fn pdf_scroll(&mut self, tab: usize, part: PdfPart, wheel: WheelInput) -> bool {
        let Some(frame) = self.pdf_frame_at(tab) else {
            return false;
        };
        let Some(view) = self
            .view_mut(tab)
            .and_then(crate::viewers::View::as_pdf_mut)
        else {
            return false;
        };
        match part {
            PdfPart::Strip => {
                let (count, page) = strip_size(view, frame);

                view.strip.wheel(wheel, Instant::now(), count, page)
            }
            PdfPart::Pages => {
                let (count, page) = pdf_size(view, frame);

                view.scroll.wheel(wheel, Instant::now(), count, page)
            }
        }
    }

    /// Нажатие на миниатюру: документ встаёт на начало её страницы. `true` - нажатие ей.
    pub(crate) fn thumb_click(&mut self) -> bool {
        let crate::paint::Target::Thumb(page) = self.mouse.hovered_target() else {
            return false;
        };
        let Some(frame) = self.pdf_frame() else {
            return false;
        };
        let Some(view) = self.shown_pdf_mut() else {
            return false;
        };
        let placed = view.pages(frame);
        let (count, rows) = pdf_size(view, frame);
        let top = placed[page].0.saturating_sub(frame.gap) as f64 / frame.line as f64;
        view.scroll.jump(top, count, rows);
        self.redraw();

        true
    }

    /// Перед кадром у PDF обеих панелей: шаг доезда, просьбы нарисовать видимые страницы,
    /// забывание далёких. `true` - прокрутка ещё едет.
    pub(crate) fn pdf_step(&mut self, now: Instant) -> bool {
        let other = self.tabs.panes().shown_other();
        let other = other.is_some_and(|tab| self.pdf_step_at(tab, now));

        self.pdf_step_at(self.tabs.active(), now) | other
    }

    fn pdf_step_at(&mut self, tab: usize, now: Instant) -> bool {
        let Some(frame) = self.pdf_frame_at(tab) else {
            return false;
        };
        let Some(view) = self
            .view_mut(tab)
            .and_then(crate::viewers::View::as_pdf_mut)
        else {
            return false;
        };
        view.lay_out_pages(frame);
        let (gliding, mut wanted) = view.step_pages(frame, now);
        let (strip_gliding, thumbs) = view.step_strip(frame, now);
        wanted.extend(thumbs);
        view.request(wanted);

        gliding | strip_gliding
    }
}

/// Высота документа и видимой части в строках при расположении `frame`.
fn pdf_size(view: &PdfView, frame: Frame) -> (usize, usize) {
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
fn strip_size(view: &PdfView, frame: Frame) -> (usize, usize) {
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
