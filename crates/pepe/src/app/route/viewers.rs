//! Маршрутизация к просмотрщикам: масштаб SVG в предпросмотре (предпросмотр у `Lang` до Т16в).

use std::path::Path;

use crate::{
    app::{App, screen},
    frame::derive,
    viewers::picture_viewer::ZoomOp,
};

impl App {
    /// Масштаб SVG в предпросмотре показанного текста после `op`.
    pub(crate) fn zoom_preview(&mut self, op: ZoomOp) {
        let Some(window) = screen(&self.surface) else {
            return;
        };
        let (Some(path), Some(spot)) = (
            self.parts.panes.shown().map(Path::to_owned),
            derive::zoom_spot(&self.parts, window),
        ) else {
            return;
        };
        self.parts.lang.set_zoom(&path, spot.apply(op));
        self.redraw();
    }
}
