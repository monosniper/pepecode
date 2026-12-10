//! Команды просмотрщиков по файлу вкладки: листание и доезд PDF и архива, переход по
//! миниатюре, масштаб картинки, ход распаковки. Геометрию вида приносит маршрутизатор.

use std::{path::Path, time::Instant};

use crate::{
    editor::scroll::WheelInput,
    paint::Zoom,
    viewers::{
        View,
        archive::Format,
        pdf_viewer::{Frame, PdfPart, pdf_size, strip_size},
        state::Viewers,
    },
};

impl Viewers {
    /// Колесо над частью `part` PDF файла `path` в рамке `frame`; `true` - нужен кадр.
    pub(crate) fn pdf_wheel(
        &mut self,
        path: &Path,
        part: PdfPart,
        wheel: WheelInput,
        frame: Frame,
    ) -> bool {
        let Some(view) = self.pdf_mut(path) else {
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

    /// Документ файла `path` встаёт на начало страницы `page`; `false` - это не PDF.
    pub(crate) fn pdf_to_page(&mut self, path: &Path, page: usize, frame: Frame) -> bool {
        let Some(view) = self.pdf_mut(path) else {
            return false;
        };
        let placed = view.pages(frame);
        let (count, rows) = pdf_size(view, frame);
        let top = placed[page].0.saturating_sub(frame.gap) as f64 / frame.line as f64;
        view.scroll.jump(top, count, rows);

        true
    }

    /// Перед кадром у PDF файла `path`: шаг доезда, просьбы нарисовать видимые страницы,
    /// забывание далёких. `true` - прокрутка ещё едет.
    pub(crate) fn pdf_step(&mut self, path: &Path, frame: Frame, now: Instant) -> bool {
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
    pub(crate) fn archive_wheel(&mut self, path: &Path, wheel: WheelInput, page: usize) -> bool {
        let Some(view) = self.archive_mut(path) else {
            return false;
        };
        let count = view.entries().len();

        view.scroll.wheel(wheel, Instant::now(), count, page)
    }

    /// Шаг доезда списка архива файла `path`; `true` - ещё едет.
    pub(crate) fn archive_step(&mut self, path: &Path, page: usize, now: Instant) -> bool {
        let Some(view) = self.archive_mut(path) else {
            return false;
        };
        let count = view.entries().len();

        view.scroll.step(count, page, now)
    }

    /// Начинается распаковка архива файла `path`: его формат; `None` - не архив или уже
    /// распаковывается.
    pub(crate) fn start_unpacking(&mut self, path: &Path) -> Option<Format> {
        let view = self.archive_mut(path).filter(|view| !view.unpacking)?;
        view.unpacking = true;

        Some(view.format)
    }

    /// Распаковка архива файла `path` кончилась; `next` - имя папки следующей.
    pub(crate) fn unpacked(&mut self, path: &Path, next: String) {
        if let Some(view) = self.archive_mut(path) {
            (view.unpacking, view.target) = (false, Some(next));
        }
    }

    /// Заданный масштаб картинки файла `path`; `None` - вписана целиком.
    pub(crate) fn set_picture_zoom(&mut self, path: &Path, zoom: Option<Zoom>) {
        if let Some(view) = self.views.get_mut(path).and_then(View::as_picture_mut) {
            view.zoom = zoom;
        }
    }
}
