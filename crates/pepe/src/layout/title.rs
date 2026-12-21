//! Заголовок окна: кнопки проекта и ветки слева, кнопки окна справа.

use pepe_ui::{
    draw::{
        Area, DrawList, Face, Fonts, Icon, Item, Size, UiStyle,
        code::{FILL_ACTIVE, FILL_HOVER},
        title::{Button, Heading, Title},
    },
    picture::{Picture, shrink},
};

use crate::exec::input::InputSource;

/// Заголовок в области `area`.
pub(super) struct TitleBar<'a> {
    pub(super) heading: Heading<'a>,
    pub(super) maximized: bool,
    pub(super) area: Area,
    pub(super) look: &'a UiStyle,
    pub(super) fonts: &'a Fonts,
}

impl TitleBar<'_> {
    /// Края кнопок проекта и ветки.
    fn places(&self) -> [(f32, f32); 2] {
        let scale = self.look.scale;
        let mut measure = |face, text: &str| self.fonts.width(face, text, scale);

        Title::places(&mut measure, scale.ui, self.heading)
    }

    /// Края кнопок проекта и ветки от левого края заголовка.
    pub(super) fn button_places(&self) -> [(f32, f32); 2] {
        self.places()
    }

    /// Кнопка под точкой области.
    pub(super) fn button_at(&self, (x, y): (f32, f32)) -> Option<Button> {
        let (ui, height) = (self.look.scale.ui, self.area.height);
        let within = |from: f32, to: f32, (top, side): (i32, usize)| {
            (from..to).contains(&x) && (top as f32..(top as usize + side) as f32).contains(&y)
        };
        let heads = self
            .places()
            .into_iter()
            .zip([Button::Project, Button::Branch]);
        let mut heads = heads.map(|((from, to), button)| (from, to, button));
        let wide = Title::button(height, ui);
        if let Some((.., button)) = heads.find(|&(from, to, _)| within(from, to, wide)) {
            return Some(button);
        }
        let round = Title::window_button(height, ui);
        let mut buttons = Title::WINDOW.into_iter().enumerate();

        buttons.find_map(|(index, button)| {
            let center = Title::center(index, self.area.width, ui);
            let half = round.1 as f32 / 2.0;

            within(center - half, center + half, round).then_some(button)
        })
    }

    /// Весь заголовок; `hot` - что в нём под указателем.
    pub(super) fn paint(
        &self,
        favicon: Option<&Picture>,
        hot: Option<InputSource>,
        out: &mut DrawList,
    ) {
        out.part(self.area, |out| {
            let Area { width, height, .. } = self.area;
            out.fill((0.0, width as f32), 0, height, self.look.theme.chrome);
            let [project, branch] = self.places();
            if project.1 > project.0 {
                if hot == Some(InputSource::MenuButton) {
                    let place = Title::button(height, self.look.scale.ui);
                    let radius = 6.0 * self.look.scale.ui;
                    out.round(project, place, radius, self.look.on_frame(FILL_HOVER));
                }
                self.project(project.0, favicon, out);
            }
            if branch.1 > branch.0 {
                if hot == Some(InputSource::Branch) {
                    let place = Title::button(height, self.look.scale.ui);
                    let radius = 6.0 * self.look.scale.ui;
                    out.round(branch, place, radius, self.look.on_frame(FILL_HOVER));
                }
                self.branch(branch.0, out);
            }
            self.window(hot, out);
        });
    }

    /// Кнопка проекта: значок приложения, имя, стрелка.
    fn project(&self, left: f32, favicon: Option<&Picture>, out: &mut DrawList) {
        let (look, height) = (self.look, self.area.height);
        let (scale, ui) = (look.scale, look.scale.ui);
        let left = left + Title::PAD * ui;
        let side = (Title::ICON * ui).round() as usize;
        if let Some(picture) = favicon {
            out.push(Item::Picture {
                pixels: shrink(picture, (side, side)).into(),
                width: side,
                at: (left as usize, height.saturating_sub(side) / 2),
            });
        }
        let name = self.fonts.lay(Face::Strong, self.heading.project, scale);
        let left = left + (Title::ICON + Title::GAP) * ui;
        let top = scale.centered(Face::Strong, 0, height);
        out.text(&name, (left, top), look.theme.text);
        let at = (
            left + name.width() + Title::GAP * ui,
            scale.icon_top(Size::S16, 0, height),
        );
        out.icon(Icon::ChevronDown, Size::S16, at, look.theme.muted);
    }

    /// Кнопка ветки: значок, имя, стрелка.
    fn branch(&self, left: f32, out: &mut DrawList) {
        let (look, height) = (self.look, self.area.height);
        let (scale, gap, muted) = (look.scale, Title::GAP * look.scale.ui, look.theme.muted);
        let sign = scale.icon_top(Size::S16, 0, height);
        let left = left + Title::PAD * scale.ui;
        out.icon(Icon::Branch, Size::S16, (left, sign), muted);
        let name = self.fonts.lay(Face::Body, self.heading.branch, scale);
        let left = left + scale.icon(Size::S16) + gap;
        out.text(&name, (left, scale.centered(Face::Body, 0, height)), muted);
        let at = (left + name.width() + gap, sign);
        out.icon(Icon::ChevronDown, Size::S16, at, muted);
    }

    /// Круглые кнопки окна.
    fn window(&self, hot: Option<InputSource>, out: &mut DrawList) {
        let (look, Area { width, height, .. }) = (self.look, self.area);
        let (scale, theme) = (look.scale, &look.theme);
        let (top, round) = Title::window_button(height, scale.ui);
        for (index, button) in Title::WINDOW.into_iter().enumerate() {
            let center = Title::center(index, width, scale.ui);
            let half = round as f32 / 2.0;
            let edges = (center - half, center + half);
            let (source, sign) = match button {
                Button::Minimize => (InputSource::Minimize, Icon::WinMin),
                Button::Maximize if self.maximized => (InputSource::Maximize, Icon::WinRestore),
                Button::Maximize => (InputSource::Maximize, Icon::WinMax),
                _ => (InputSource::CloseButton, Icon::X),
            };
            let (fill, color) = match hot == Some(source) {
                true => (FILL_ACTIVE, theme.text),
                false => (FILL_HOVER, theme.muted),
            };
            out.round(edges, (top, round), half, look.on_frame(fill));
            let left = center - scale.icon(Size::S16) / 2.0;
            let at = (left, scale.icon_top(Size::S16, top, round));
            out.icon(sign, Size::S16, at, color);
        }
    }
}
