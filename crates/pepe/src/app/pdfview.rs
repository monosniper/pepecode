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

/// Открытый PDF: документ, прокрутка в строках и нарисованные страницы (ширина и картинка).
pub(super) struct PdfView {
    pub(super) document: Document,
    pub(super) scroll: List,
    pub(super) drawn: HashMap<usize, (usize, Arc<Picture>)>,
    asked: HashSet<(usize, usize)>,
    /// Страница посередине видимой части.
    pub(super) current: usize,
}

impl PdfView {
    /// Забывает, какие страницы уже просили нарисовать.
    pub(super) fn forget(&mut self) {
        self.asked.clear();
    }

    pub(super) fn new(document: Document) -> Self {
        Self {
            document,
            scroll: List::default(),
            drawn: HashMap::new(),
            asked: HashSet::new(),
            current: 0,
        }
    }
}

/// Где стоят страницы: левый край и ширина страниц, промежуток, высота видимой части и
/// строки, в пикселях.
#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub(super) left: usize,
    pub(super) width: usize,
    pub(super) gap: usize,
    pub(super) view: usize,
    pub(super) line: usize,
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
        let width = (area.width as f32 - 4.0 * cell).clamp(100.0, WIDEST) as usize;

        Some(Frame {
            left: area.width.saturating_sub(width) / 2,
            width,
            gap: line / 2,
            view: paint::text_height(area.height, scale),
            line,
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
        let (count, page) = Self::pdf_size(view, frame);

        view.scroll.wheel(wheel, count, page)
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
        view.asked.retain(|(page, _)| keep.contains(page));
        for page in shown {
            let ready = view
                .drawn
                .get(&page)
                .is_some_and(|(width, _)| *width == frame.width);
            if !ready && view.asked.insert((page, frame.width)) {
                view.document.ask(page, frame.width);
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
            view.drawn.insert(page, (width, picture));
            self.redraw();
        }
    }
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
