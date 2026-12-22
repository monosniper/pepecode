//! Указатель над предпросмотром: масштаб и перетаскивание SVG, граница с текстом.

use super::*;

/// Масштаб SVG и граница предпросмотра.
impl Preview {
    /// Меняет масштаб SVG текста `path`, как просит `op`.
    fn zoom(&mut self, path: &PathBuf, op: ZoomOp, cx: &mut Cx<Self>) {
        let Some(svg_rect) = paint::svg_area(path, &cx.views()) else {
            return;
        };
        let Some(text_preview) = self.text_previews.get_mut(path, cx) else {
            return;
        };
        let Some(PreviewContent::Svg(svg)) = &text_preview.parsed else {
            return;
        };
        let Some(picture) = &svg.picture else {
            return;
        };
        let size = (svg_rect.width as usize, svg_rect.height as usize);
        text_preview.zoom =
            PictureZoom::new(picture, text_preview.zoom, size, (0.0, 0.0)).apply(op);
    }

    pub(super) fn press(
        &mut self,
        path: &PathBuf,
        (spot, at, clicks): (PreviewSpot, Point, usize),
        cx: &mut Cx<Self>,
    ) {
        match spot {
            PreviewSpot::Text | PreviewSpot::Link => {
                self.select(path, (at, clicks, spot == PreviewSpot::Link), cx)
            }
            PreviewSpot::Grip => cx.capture_pointer(PointerCapture::Drag),
            PreviewSpot::Zoom(button) => {
                let op = match button {
                    ZoomButton::Out => ZoomOp::By(1.0 / ZOOM_STEP, None),
                    ZoomButton::Toggle => ZoomOp::Toggle,
                    ZoomButton::In => ZoomOp::By(ZOOM_STEP, None),
                    ZoomButton::Fit => ZoomOp::Fit,
                };
                self.zoom(path, op, cx);
            }
            PreviewSpot::Picture => {
                if let Some(text_preview) = self.text_previews.get_mut(path, cx) {
                    text_preview.last_drag_point = Some(at);
                    cx.capture_pointer(PointerCapture::Drag);
                }
            }
        }
    }

    /// Перетаскивание границы, картинки SVG или конца выделения.
    pub(super) fn drag(&mut self, path: &PathBuf, (at, spot): (Point, HitSpot), cx: &mut Cx<Self>) {
        match spot {
            HitSpot::Preview(PreviewSpot::Grip) => self.drag_divider(path, at.x, cx),
            HitSpot::Preview(PreviewSpot::Picture) => {
                let from = (self.text_previews.get_mut(path, cx))
                    .and_then(|text_preview| text_preview.last_drag_point.replace(at));
                if let Some(from) = from {
                    self.zoom(path, ZoomOp::Pan((at.x - from.x, at.y - from.y)), cx);
                }
            }
            _ => self.drag_to(path, at, cx),
        }
    }

    /// Границу тянут к точке `x` окна: предпросмотр займёт долю от неё до своего правого края.
    fn drag_divider(&mut self, path: &std::path::Path, x: f64, cx: &mut Cx<Self>) {
        let views = cx.views();
        let Some((left, right)) = paint::divider_range(path, &views) else {
            return;
        };
        let share = (right - x) / (right - left).max(1.0);
        let state = self.state.get_mut(&(), cx).expect("одна доска");
        state.share = (share as f32).clamp(MIN_SHARE, MAX_SHARE);
    }

    /// Колесо над SVG меняет его масштаб вокруг точки `at`, а над остальным прокручивает текст.
    pub(super) fn wheel(
        &mut self,
        path: &PathBuf,
        (at, wheel): (Point, WheelEvent),
        cx: &mut Cx<Self>,
    ) {
        let has_picture = |it: &TextPreview| matches!(&it.parsed, Some(PreviewContent::Svg(has_picture)) if has_picture.picture.is_some());
        let is_svg = self.text_previews.get(path).is_some_and(has_picture);
        if !is_svg {
            let path = path.clone();
            return cx.send(TextsMsg::Scroll { path, wheel });
        }
        let views = cx.views();
        let (Some(svg_rect), line) = (paint::svg_area(path, &views), views.style().line() as f64)
        else {
            return;
        };
        use pepe_lib::editor::scroll::WheelInput::{Fingers, Notch};
        if let Notch(lines) | Fingers(lines) = wheel_of(wheel.0, wheel.1, line) {
            let at = (at.x - svg_rect.x, at.y - svg_rect.y);
            self.zoom(path, ZoomOp::By(PER_LINE.powf(-lines as f32), Some(at)), cx);
        }
    }
}
