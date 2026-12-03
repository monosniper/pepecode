//! Вкладка PDF: прокрутка страниц, просьбы нарисовать видимые и забывание далёких.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use super::App;
use crate::{
    paint,
    pdf::{self, Document},
    picture::Picture,
    scroll::{List, Wheel},
};

/// Наибольшая ширина страницы на экране, в пикселях.
const WIDEST: f32 = 1400.0;
/// Сколько страниц вокруг видимых остаются нарисованными.
const AROUND: usize = 2;
/// Ширина миниатюры при масштабе 1, в пикселях.
const THUMB: f32 = 112.0;
/// Сколько миниатюр вокруг видимых в полосе остаются нарисованными.
const THUMBS_AROUND: usize = 10;

/// Открытый PDF: документ, прокрутка в строках и нарисованные страницы (ширина и картинка).
pub(super) struct PdfView {
    pub(super) document: Document,
    pub(super) scroll: List,
    pub(super) drawn: HashMap<usize, (usize, Arc<Picture>)>,
    asked: HashSet<(usize, usize)>,
    /// Страница посередине видимой части.
    pub(super) current: usize,
    /// Миниатюры страниц в полосе справа, их ширина и прокрутка полосы.
    pub(super) thumbs: HashMap<usize, Arc<Picture>>,
    thumb_width: usize,
    pub(super) strip: List,
    /// Страница, за которой полоса последней подъехала.
    followed: Option<usize>,
}

impl PdfView {
    /// Забывает, какие страницы уже просили нарисовать.
    pub(super) fn forget(&mut self) {
        self.asked.clear();
        self.thumbs.clear();
    }

    pub(super) fn new(document: Document) -> Self {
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
        }
    }
}

/// Где стоят страницы: левый край и ширина страниц, промежуток, высота видимой части и
/// строки; полоса миниатюр справа - её левый край, ширина миниатюр и отступ. В пикселях.
#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub(super) left: usize,
    pub(super) width: usize,
    pub(super) gap: usize,
    pub(super) view: usize,
    pub(super) line: usize,
    pub(super) strip: usize,
    pub(super) thumb: usize,
    pub(super) pad: usize,
}

impl Frame {
    /// Промежуток между миниатюрами: под каждой - номер страницы.
    pub(super) fn thumb_gap(&self) -> usize {
        self.line + self.pad
    }
}

impl App {
    /// PDF показанной вкладки.
    pub(super) fn shown_pdf(&self) -> Option<&PdfView> {
        let editor = self.tabs.get(self.active)?;

        self.pdfs.get(editor.buffer().path())
    }

    /// Расположение страниц в области редактора при нынешнем размере окна.
    pub(super) fn pdf_frame(&mut self) -> Option<Frame> {
        let surface = self.surface.as_ref()?;
        let window = surface.window();
        let (area, scale) = (
            super::pane(window, self.split),
            super::scale(window, self.split),
        );
        let (cell, line) = (self.painter.cell_width(scale), paint::line_height(scale));
        let (thumb, pad) = ((THUMB * scale) as usize, cell as usize);
        let strip = area.width.saturating_sub(thumb + 2 * pad);
        let width = (strip as f32 - 4.0 * cell).clamp(100.0, WIDEST) as usize;

        Some(Frame {
            left: strip.saturating_sub(width) / 2,
            width,
            gap: line / 2,
            view: paint::text_height(area.height, scale),
            line,
            strip,
            thumb,
            pad,
        })
    }

    /// Высота документа и видимой части в строках при расположении `frame`.
    fn pdf_size(view: &PdfView, frame: Frame) -> (usize, usize) {
        let placed = pdf::layout(&view.document.pages, frame.width, frame.gap);
        let bottom = placed
            .last()
            .map_or(0, |(top, height)| top + height + frame.gap);

        (
            bottom.div_ceil(frame.line),
            (frame.view / frame.line).max(1),
        )
    }

    /// Высота видимой части PDF в строках: шаг PgUp и PgDn.
    pub(super) fn pdf_page_lines(&mut self) -> f64 {
        self.pdf_frame()
            .map_or(1.0, |frame| (frame.view / frame.line).max(1) as f64)
    }

    /// Колесо или тачпад над PDF; `true` - нужен кадр.
    pub(super) fn pdf_wheel(&mut self, wheel: Wheel) -> bool {
        let Some(frame) = self.pdf_frame() else {
            return false;
        };
        let Some(path) = self
            .tabs
            .get(self.active)
            .map(|editor| editor.buffer().path().to_owned())
        else {
            return false;
        };
        let Some(view) = self.pdfs.get_mut(&path) else {
            return false;
        };
        // Над полосой миниатюр колесо листает её.
        if self.pointer.x >= frame.strip as f64 {
            let (count, page) = strip_size(view, frame);

            return view.strip.wheel(wheel, count, page);
        }
        let (count, page) = Self::pdf_size(view, frame);

        view.scroll.wheel(wheel, count, page)
    }

    /// Миниатюра под указателем.
    pub(super) fn thumb_under(&mut self) -> Option<usize> {
        let frame = self.pdf_frame()?;
        // Окошки и списки поверх вкладки забирают указатель себе.
        let covered = self.grepping() || self.listing_modal() || self.menu.is_some();
        if covered
            || self.question().is_some()
            || self.zone != super::Zone::Pane
            || self.pointer.x < frame.strip as f64
            || self.pointer.y >= frame.view as f64
        {
            return None;
        }
        let view = self.shown_pdf()?;
        let placed = pdf::layout(&view.document.pages, frame.thumb, frame.thumb_gap());
        let y = self.pointer.y + view.strip.top() * frame.line as f64;

        placed
            .iter()
            .position(|&(top, height)| y >= top as f64 && y < (top + height + frame.line) as f64)
    }

    /// Нажатие на миниатюру: документ встаёт на начало её страницы. `true` - нажатие ей.
    pub(super) fn thumb_click(&mut self) -> bool {
        let (Some(page), Some(frame)) = (self.thumb_under(), self.pdf_frame()) else {
            return false;
        };
        let Some(path) =
            (self.tabs.get(self.active)).map(|editor| editor.buffer().path().to_owned())
        else {
            return false;
        };
        let Some(view) = self.pdfs.get_mut(&path) else {
            return false;
        };
        let placed = pdf::layout(&view.document.pages, frame.width, frame.gap);
        let (count, rows) = Self::pdf_size(view, frame);
        let top = placed[page].0.saturating_sub(frame.gap) as f64 / frame.line as f64;
        view.scroll.jump(top, count, rows);
        self.redraw();

        true
    }

    /// Перед кадром: шаг доезда, просьбы нарисовать видимые страницы, забывание далёких.
    /// `true` - прокрутка ещё едет.
    pub(super) fn pdf_step(&mut self, now: std::time::Instant) -> bool {
        let Some(frame) = self.pdf_frame() else {
            return false;
        };
        let Some(path) = self
            .tabs
            .get(self.active)
            .map(|editor| editor.buffer().path().to_owned())
        else {
            return false;
        };
        let Some(view) = self.pdfs.get_mut(&path) else {
            return false;
        };
        let (count, page) = Self::pdf_size(view, frame);
        let gliding = view.scroll.step(count, page, now);
        let placed = pdf::layout(&view.document.pages, frame.width, frame.gap);
        let top = view.scroll.top() * frame.line as f64;
        let shown = visible(&placed, top, frame.view);
        // Для строки статуса: страница посередине видимой части.
        let middle = top + frame.view as f64 / 2.0;
        let current = (placed.iter())
            .rposition(|&(at, _)| at as f64 <= middle)
            .unwrap_or(0);
        view.current = current;
        let keep = shown.start.saturating_sub(AROUND)..shown.end + AROUND;
        view.drawn.retain(|page, _| keep.contains(page));
        let mut wanted: HashSet<(usize, usize)> =
            (shown.clone()).map(|page| (page, frame.width)).collect();
        // Полоса миниатюр: подъезжает к текущей странице, когда та сменилась.
        let (count, rows) = strip_size(view, frame);
        let thumbs = pdf::layout(&view.document.pages, frame.thumb, frame.thumb_gap());
        if view.followed != Some(current) {
            view.followed = Some(current);
            let (top, height) = thumbs[current];
            let (line, shown) = (frame.line as f64, view.strip.top() * frame.line as f64);
            let bottom = (top + height + frame.line) as f64;
            if (top as f64) < shown {
                view.strip
                    .jump(top.saturating_sub(frame.pad) as f64 / line, count, rows);
            } else if bottom > shown + frame.view as f64 {
                view.strip.jump(
                    (bottom + frame.pad as f64 - frame.view as f64) / line,
                    count,
                    rows,
                );
            }
        }
        let gliding = gliding | view.strip.step(count, rows, now);
        if view.thumb_width != frame.thumb {
            (view.thumb_width, view.thumbs) = (frame.thumb, HashMap::new());
        }
        let seen = visible(&thumbs, view.strip.top() * frame.line as f64, frame.view);
        let keep = seen.start.saturating_sub(THUMBS_AROUND)..seen.end + THUMBS_AROUND;
        view.thumbs.retain(|page, _| keep.contains(page));
        wanted.extend(seen.map(|page| (page, frame.thumb)));
        // Поток рисует только нужное экрану сейчас; просьба о ненужном забывается и, когда
        // страница снова понадобится, уходит заново.
        view.document.want(wanted.clone());
        view.asked.retain(|job| wanted.contains(job));
        for (page, width) in wanted {
            let ready = match width == frame.thumb {
                true => view.thumbs.contains_key(&page),
                false => view
                    .drawn
                    .get(&page)
                    .is_some_and(|(drawn, _)| *drawn == width),
            };
            if !ready && view.asked.insert((page, width)) {
                view.document.ask(page, width);
            }
        }

        gliding
    }

    /// Нарисованная страница пришла: остаётся, если вкладка ещё открыта.
    pub(super) fn pdf_page(
        &mut self,
        path: &std::path::Path,
        page: usize,
        width: usize,
        picture: Arc<Picture>,
    ) {
        if let Some(view) = self.pdfs.get_mut(path) {
            match width == view.thumb_width {
                true => {
                    view.thumbs.insert(page, picture);
                }
                false => {
                    view.drawn.insert(page, (width, picture));
                }
            }
            self.redraw();
        }
    }
}

/// Высота полосы миниатюр и её видимой части в строках.
fn strip_size(view: &PdfView, frame: Frame) -> (usize, usize) {
    let placed = pdf::layout(&view.document.pages, frame.thumb, frame.thumb_gap());
    let bottom = placed
        .last()
        .map_or(0, |(top, height)| top + height + frame.thumb_gap());

    (
        bottom.div_ceil(frame.line),
        (frame.view / frame.line).max(1),
    )
}

/// Страницы, которые видны в окне высотой `height` при прокрутке на `top` пикселей.
pub(super) fn visible(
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
    fn only_pages_in_the_window_are_visible() {
        let placed = [(10, 100), (120, 100), (230, 100)];
        assert_eq!(visible(&placed, 0.0, 50), 0..1);
        assert_eq!(visible(&placed, 115.0, 50), 1..2);
        assert_eq!(visible(&placed, 100.0, 200), 0..3);
        assert_eq!(visible(&placed, 400.0, 50), 0..0);
    }
}
