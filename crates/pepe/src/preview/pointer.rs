//! Масштаб SVG и граница: колесо, нажатие и перетаскивание над картинкой и границей.

use super::*;

/// Масштаб SVG и граница.
impl Preview {
    /// Масштаб SVG текста `path` после `op` в его месте.
    fn zoom(&mut self, path: &PathBuf, op: ZoomOp, cx: &mut Cx<Self>) {
        let Some(room) = paint::svg_area(path, &cx.views()) else {
            return;
        };
        let Some(shot) = self.text_previews.get_mut(path, cx) else {
            return;
        };
        let Some(Ready::Svg(svg)) = &shot.parsed else {
            return;
        };
        let Some(picture) = &svg.picture else {
            return;
        };
        let room = (room.width as usize, room.height as usize);
        shot.zoom = PictureZoom::new(picture, shot.zoom, room, (0.0, 0.0)).apply(op);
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
                    ZoomButton::Out => ZoomOp::By(1.0 / STEP, None),
                    ZoomButton::Toggle => ZoomOp::Toggle,
                    ZoomButton::In => ZoomOp::By(STEP, None),
                    ZoomButton::Fit => ZoomOp::Fit,
                };
                self.zoom(path, op, cx);
            }
            PreviewSpot::Picture => {
                if let Some(shot) = self.text_previews.get_mut(path, cx) {
                    shot.last_drag_point = Some(at);
                    cx.capture_pointer(PointerCapture::Drag);
                }
            }
        }
    }

    /// Перетаскивание: граница, картинка SVG или выделение.
    pub(super) fn drag(
        &mut self,
        path: &PathBuf,
        (at, source): (Point, InputSource),
        cx: &mut Cx<Self>,
    ) {
        match source {
            InputSource::Preview(PreviewSpot::Grip) => self.drag_divider(path, at.x, cx),
            InputSource::Preview(PreviewSpot::Picture) => {
                let from = (self.text_previews.get_mut(path, cx))
                    .and_then(|shot| shot.last_drag_point.replace(at));
                if let Some(from) = from {
                    self.zoom(path, ZoomOp::Pan((at.x - from.x, at.y - from.y)), cx);
                }
            }
            _ => self.drag_to(path, at, cx),
        }
    }

    /// Границу тянут к точке `x` окна: доля от неё до правого края предпросмотра.
    fn drag_divider(&mut self, path: &std::path::Path, x: f64, cx: &mut Cx<Self>) {
        let seen = cx.views();
        let Some((left, right)) = paint::divider_range(path, &seen) else {
            return;
        };
        let share = (right - x) / (right - left).max(1.0);
        let board = self.state.get_mut(&(), cx).expect("одна доска");
        board.share = (share as f32).clamp(MIN_SHARE, MAX_SHARE);
    }

    /// Колесо над SVG - его масштаб вокруг точки `at`, над прочим - прокрутка текста.
    pub(super) fn wheel(
        &mut self,
        path: &PathBuf,
        (at, wheel): (Point, WheelEvent),
        cx: &mut Cx<Self>,
    ) {
        let svg =
            |it: &TextPreview| matches!(&it.parsed, Some(Ready::Svg(svg)) if svg.picture.is_some());
        let svg = self.text_previews.get(path).is_some_and(svg);
        if !svg {
            let path = path.clone();
            return cx.send(TextsMsg::Scroll { path, wheel });
        }
        let seen = cx.views();
        let (Some(room), line) = (paint::svg_area(path, &seen), seen.look().line() as f64) else {
            return;
        };
        use pepe_lib::editor::scroll::WheelInput::{Fingers, Notch};
        if let Notch(lines) | Fingers(lines) = wheel_of(wheel.0, wheel.1, line) {
            let at = (at.x - room.x, at.y - room.y);
            self.zoom(path, ZoomOp::By(PER_LINE.powf(-lines as f32), Some(at)), cx);
        }
    }
}
