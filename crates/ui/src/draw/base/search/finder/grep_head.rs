//! Шапка окна поиска по проекту: название с клавишей, поле запроса со сводкой и значком,
//! переключатели; при замене - поле замены и кнопка "заменить все" в той же полосе.

use super::grep::{GrepFrame, GrepView, HEAD};
use crate::draw::base::{
    Face, Painter, Rect,
    kit::{Canvas, FieldState, Fill, FindButton, Icon, Size, Solid, Target},
    size,
};
use crate::text::{Text, t};

impl Painter {
    /// Рисует шапку окна `frame` по виду `view`.
    /// В карте попаданий: поле запроса - полем 0, поле замены - полем 1, переключатели -
    /// `Target::Switch`, кнопка замены - `Target::Find(FindButton::ReplaceAll)`.
    pub(super) fn grep_head(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        frame: &GrepFrame,
        view: &GrepView,
    ) {
        let theme = self.theme;
        let rect = frame.rect;
        let head = size(HEAD, scale);
        let x = rect.left + 16.0 * scale;
        let top = Face::Title.centered(rect.top, head, scale);
        let (title, key) = match view.replace {
            Some(_) => (t(Text::ProjectReplace), crate::keys::Act::ReplaceProject),
            None => (t(Text::ProjectSearch), crate::keys::Act::FindProject),
        };
        let wrote = self.write(canvas, scale, Face::Title, title, (x, top), theme.text);
        let place = (x + wrote + 8.0 * scale, rect.top, head);
        self.kbd(canvas, scale, key, place, None);
        let mut spot = self.finder_field(scale, (canvas.area, false, 0));
        let full = spot.rect;
        // При замене поле запроса - левая половина, поле замены с кнопкой - правая.
        let gap = 8.0 * scale;
        if view.replace.is_some() {
            let cut = (full.width + gap) / 2.0;
            spot.rect.width -= cut;
            spot.text.1 = (spot.text.1 - cut).max(0.0);
        }
        let look = FieldState {
            id: 0,
            focus: view.focus && !view.on_replace,
            error: false,
        };
        self.input_field(canvas, scale, spot, view.input, look);
        let field = spot.rect;
        let icon_top = Size::S16.top(field.top, field.height, scale);
        let at = (field.left + 8.0 * scale, icon_top);
        self.icons
            .draw(canvas, scale, Icon::Search, Size::S16, at, theme.dim);
        let status_width = self.measure(Face::Small, view.status, scale);
        let at = field.right() - 10.0 * scale - status_width;
        let top = Face::Small.centered(field.top, field.height, scale);
        let color = if view.bad { theme.error } else { theme.dim };
        self.write(canvas, scale, Face::Small, view.status, (at, top), color);
        let place = (full.right() + gap, full.top, full.height);
        self.switches(canvas, scale, place, (theme.raised, view.switches));
        let Some(input) = view.replace else {
            return;
        };
        let label = t(Text::ReplaceAll);
        let width = self.solid_width(scale, full.height as f32, (None, label, None));
        let button = Rect {
            left: full.right() - width,
            width,
            ..full
        };
        let left = field.right() + gap;
        let replace = crate::draw::base::FieldSpot {
            rect: Rect {
                left,
                width: (button.left - gap - left).max(0.0),
                ..full
            },
            text: (
                left + 10.0 * scale,
                (button.left - gap - left - 20.0 * scale).max(0.0),
            ),
            ..spot
        };
        let look = FieldState {
            id: 1,
            focus: view.focus && view.on_replace,
            error: false,
        };
        self.input_field(canvas, scale, replace, input, look);
        let solid = Solid {
            rect: button,
            kind: Fill::Secondary,
            surface: theme.raised,
            target: Target::Find(FindButton::ReplaceAll),
            disabled: view.bad || view.count == 0,
            focus: false,
            sign: None,
            label,
            key: None,
        };
        self.solid(canvas, scale, solid);
    }
}
