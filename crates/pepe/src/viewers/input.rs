//! Ввод просмотрщиков: масштаб, перетаскивание, листание и клавиши.

use std::path::PathBuf;

use pepe_lib::{
    editor::{list::scroll_lines, scroll::wheel_of},
    viewers::{
        pdf::ARROW,
        zoom::{PER_LINE, PictureZoom, ZOOM_STEP, ZoomOp, zoom_key},
    },
};
use pepe_ui::draw::{buttons::ZoomButton, parts::ViewerSpot};

use super::pdf::frame_in;
use super::{TabContent, ViewerTab, Viewers, WheelEvent, archive_page, content_rect};
use crate::{
    exec::{
        Cx,
        input::{KeyAction, PointerCapture},
        view::Point,
    },
    widget::list::Rows,
};

/// Масштаб, перетаскивание и листание.
impl Viewers {
    /// Меняет масштаб картинки `path`, как просит `op`.
    fn zoom(&mut self, path: &PathBuf, op: ZoomOp, cx: &mut Cx<Self>) {
        let Some(rect) = content_rect(path, &cx.views()) else {
            return;
        };
        let Some(ViewerTab {
            content: TabContent::Picture(picture_tab),
            ..
        }) = self.tabs.get_mut(path, cx)
        else {
            return;
        };
        let size = (rect.width as usize, rect.height as usize);
        picture_tab.zoom =
            PictureZoom::new(&picture_tab.picture, picture_tab.zoom, size, (0.0, 0.0)).apply(op);
    }

    /// Действие клавиши: масштаб картинки, распаковка архива, листание архива или PDF.
    pub(super) fn act(&mut self, path: &PathBuf, action: KeyAction, cx: &mut Cx<Self>) {
        let is_picture = matches!(
            self.tabs.get(path).map(|tab| &tab.content),
            Some(TabContent::Picture(_))
        );
        if let Some(op) = zoom_key(action).filter(|_| is_picture) {
            return self.zoom(path, op, cx);
        }
        if action == KeyAction::ArchiveUnpack {
            return self.unpack(path, cx);
        }
        if self.act_on_page(path, action, cx) {
            return;
        }
        if let Some(rect) = content_rect(path, &cx.views()) {
            let (frame, now) = (frame_in(rect, &cx.views()), cx.now);
            let page_lines = (frame.view / frame.line).max(1) as f64;
            let lines = scroll_lines(Some(action), ARROW, page_lines);
            if let Some((pdf_tab, lines)) = self.pdf_tab_mut(path, cx).zip(lines) {
                pdf_tab.scroll_smoothly(lines, frame, now);
                return self.settle(path, cx);
            }
        }
        let (now, page) = (cx.now, archive_page(path, &cx.views()));
        let Some(archive_tab) = self.archive_tab_mut(path, cx) else {
            return;
        };
        if let Some(lines) = scroll_lines(Some(action), 1.0, page as f64) {
            let rows = Rows::Even {
                count: archive_tab.count(),
                page,
            };
            archive_tab.list_scroll.scroll_smoothly(lines, rows, now);
        }
    }

    /// Нажатие левой кнопкой в месте `spot` просмотрщика.
    pub(super) fn press(
        &mut self,
        path: &PathBuf,
        (spot, at): (ViewerSpot, Point),
        cx: &mut Cx<Self>,
    ) {
        match spot {
            ViewerSpot::Play | ViewerSpot::Player => self.play(path, cx),
            ViewerSpot::Zoom(button) => {
                let op = match button {
                    ZoomButton::Out => ZoomOp::By(1.0 / ZOOM_STEP, None),
                    ZoomButton::Toggle => ZoomOp::Toggle,
                    ZoomButton::In => ZoomOp::By(ZOOM_STEP, None),
                    ZoomButton::Fit => ZoomOp::Fit,
                };
                self.zoom(path, op, cx);
            }
            ViewerSpot::Picture => {
                if let Some(tab) = self.tabs.get_mut(path, cx) {
                    tab.last_drag_point = Some(at);
                    cx.capture_pointer(PointerCapture::Drag);
                }
            }
            ViewerSpot::Unpack => self.unpack(path, cx),
            ViewerSpot::Lfs(button) => self.press_lfs_button(path, button, cx),
            ViewerSpot::MarkdownLink => self.open_page_link(path, at, cx),
            ViewerSpot::Thumb(page) => {
                let Some(rect) = content_rect(path, &cx.views()) else {
                    return;
                };
                let (frame, now) = (frame_in(rect, &cx.views()), cx.now);
                if let Some(pdf_tab) = self.pdf_tab_mut(path, cx) {
                    pdf_tab.go_to(page, frame, now);
                    self.settle(path, cx);
                }
            }
        }
    }

    /// Картинку тянут: она движется вслед за указателем.
    pub(super) fn drag_to(&mut self, path: &PathBuf, at: Point, cx: &mut Cx<Self>) {
        let from = (self.tabs.get_mut(path, cx)).and_then(|tab| tab.last_drag_point.replace(at));
        if let Some(from) = from {
            self.zoom(path, ZoomOp::Pan((at.x - from.x, at.y - from.y)), cx);
        }
    }

    /// Колесо меняет масштаб картинки вокруг точки `at`, а архив и PDF листает.
    pub(super) fn wheel(
        &mut self,
        path: &PathBuf,
        (at, wheel): (Point, WheelEvent),
        cx: &mut Cx<Self>,
    ) {
        let views = cx.views();
        let (Some(rect), line) = (content_rect(path, &views), views.style().line() as f64) else {
            return;
        };
        let (now, page) = (cx.now, archive_page(path, &views));
        match self.tabs.get(path).map(|tab| &tab.content) {
            Some(TabContent::Picture(_)) => {
                use pepe_lib::editor::scroll::WheelInput::{Fingers, Notch};
                if let Notch(lines) | Fingers(lines) = wheel_of(wheel.0, wheel.1, line) {
                    let at = (at.x - rect.x, at.y - rect.y);
                    self.zoom(path, ZoomOp::By(PER_LINE.powf(-lines as f32), Some(at)), cx);
                }
            }
            Some(TabContent::Archive(_)) => {
                if let Some(archive_tab) = self.archive_tab_mut(path, cx) {
                    let rows = Rows::Even {
                        count: archive_tab.count(),
                        page,
                    };
                    archive_tab.list_scroll.wheel(wheel, line, rows, now);
                }
            }
            Some(TabContent::MarkdownPage(_)) => self.wheel_page(path, wheel, cx),
            Some(TabContent::Pdf(Some(_))) => {
                let frame = frame_in(rect, &views);
                if let Some(pdf_tab) = self.pdf_tab_mut(path, cx) {
                    pdf_tab.wheel((at.x - rect.x, wheel), (frame, line), now);
                    self.settle(path, cx);
                }
            }
            _ => {}
        }
    }
}
