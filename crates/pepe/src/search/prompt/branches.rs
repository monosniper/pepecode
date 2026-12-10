//! Окошко веток под кнопкой ветки: строки веток, страница, нажатие.

use super::{PromptKind, RowTarget};
use crate::app::App;
use crate::paint;

impl App {
    /// Окошко веток: левый край кнопки ветки и строки списка.
    pub(crate) fn branch_lines(&mut self) -> (f32, Vec<(String, Option<bool>)>) {
        let scale = (self.surface.as_ref()).map_or(1.0, |surface| {
            crate::editor::layout::scale(surface.window(), self.split)
        });
        let (project, branch) = crate::project::heading(&self.files, &self.review);
        let heading = paint::Heading {
            project: &project,
            branch: &branch,
            checkout: true,
        };
        let left = self.painter.branch_left(scale, heading);
        let checkout = self.find.asking(&[PromptKind::Checkout]);
        let lines = (self.find.hits.iter())
            .map(|hit| match &hit.aim {
                RowTarget::Branch { name, remote } => {
                    let current = checkout && !remote && *name == self.review.head();
                    (hit.label.clone(), Some(current))
                }
                _ => (hit.label.clone(), None),
            })
            .collect();

        (left, lines)
    }

    /// Сколько строк видно в окошке веток.
    pub(super) fn branches_page(&mut self) -> usize {
        let Some(surface) = &self.surface else {
            return 1;
        };
        let window = surface.window();
        let (title, scale) = (
            crate::editor::layout::layout(window, self.split).title,
            crate::editor::layout::scale(window, self.split),
        );
        let size = window.inner_size();
        let area = (
            size.width as usize,
            (size.height as usize).saturating_sub(title.height),
        );

        self.painter
            .branches_page(scale, area, self.find.hits.len())
    }

    /// Нажатие при открытом окошке веток: строка переключает ветку, нажатие мимо закрывает
    /// окошко. `true` - нажатие досталось окошку.
    pub(crate) fn branch_click(&mut self) -> bool {
        if !self.find.branch_popup() {
            return false;
        }
        match self.mouse.hovered_target() {
            paint::Target::Line(row) => self.open_hit(row, false),
            _ if self.mouse.zone() == paint::Zone::Float => {}
            _ => {
                self.dismiss();

                return false;
            }
        }

        true
    }
}
