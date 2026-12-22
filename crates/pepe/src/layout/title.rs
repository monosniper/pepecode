//! Заголовок окна: кнопки проекта и ветки слева, кнопки окна справа.

use pepe_ui::{
    draw::{
        DrawList, Face, Fonts, Icon, Item, PixelRect, Size, UiStyle,
        code::{FILL_ACTIVE, FILL_HOVER},
        title::{Heading, TitleBarLayout, TitleButton},
    },
    picture::{Picture, shrink},
};

use crate::exec::input::HitSpot;

/// Заголовок в области `area`.
pub(super) struct TitleBar<'a> {
    pub(super) heading: Heading<'a>,
    pub(super) maximized: bool,
    pub(super) area: PixelRect,
    pub(super) style: &'a UiStyle,
    pub(super) fonts: &'a Fonts,
}

impl TitleBar<'_> {
    /// Края кнопок проекта и ветки.
    fn button_edges(&self) -> [(f32, f32); 2] {
        let scale = self.style.scale;
        let mut measure = |face, text: &str| self.fonts.width(face, text, scale);

        TitleBarLayout::button_edges(&mut measure, scale.ui, self.heading)
    }

    /// Края кнопок проекта и ветки от левого края заголовка.
    pub(super) fn project_button_edges(&self) -> [(f32, f32); 2] {
        self.button_edges()
    }

    /// Кнопка под точкой области.
    pub(super) fn button_at(&self, (x, y): (f32, f32)) -> Option<TitleButton> {
        let (ui, height) = (self.style.scale.ui, self.area.height);
        let within = |from: f32, to: f32, (top, side): (i32, usize)| {
            (from..to).contains(&x) && (top as f32..(top as usize + side) as f32).contains(&y)
        };
        let heads = self
            .button_edges()
            .into_iter()
            .zip([TitleButton::Project, TitleButton::Branch]);
        let mut heads = heads.map(|((from, to), button)| (from, to, button));
        let wide = TitleBarLayout::button(height, ui);
        if let Some((.., button)) = heads.find(|&(from, to, _)| within(from, to, wide)) {
            return Some(button);
        }
        let round = TitleBarLayout::window_button(height, ui);
        let mut buttons = TitleBarLayout::WINDOW.into_iter().enumerate();

        buttons.find_map(|(index, button)| {
            let center = TitleBarLayout::center(index, self.area.width, ui);
            let half = round.1 as f32 / 2.0;

            within(center - half, center + half, round).then_some(button)
        })
    }

    /// Весь заголовок; `hovered` - что в нём под указателем.
    pub(super) fn paint(
        &self,
        favicon: Option<&Picture>,
        hovered: Option<HitSpot>,
        out: &mut DrawList,
    ) {
        out.part(self.area, |out| {
            let PixelRect { width, height, .. } = self.area;
            out.fill((0.0, width as f32), 0, height, self.style.theme.chrome);
            let [project, branch] = self.button_edges();
            if project.1 > project.0 {
                if hovered == Some(HitSpot::MenuButton) {
                    let place = TitleBarLayout::button(height, self.style.scale.ui);
                    let radius = 6.0 * self.style.scale.ui;
                    out.round(project, place, radius, self.style.on_chrome(FILL_HOVER));
                }
                self.project(project.0, favicon, out);
            }
            if branch.1 > branch.0 {
                if hovered == Some(HitSpot::Branch) {
                    let place = TitleBarLayout::button(height, self.style.scale.ui);
                    let radius = 6.0 * self.style.scale.ui;
                    out.round(branch, place, radius, self.style.on_chrome(FILL_HOVER));
                }
                self.branch(branch.0, out);
            }
            self.window(hovered, out);
        });
    }

    /// Кнопка проекта: значок приложения, имя, стрелка.
    fn project(&self, left: f32, favicon: Option<&Picture>, out: &mut DrawList) {
        let (style, height) = (self.style, self.area.height);
        let (scale, ui) = (style.scale, style.scale.ui);
        let left = left + TitleBarLayout::PAD * ui;
        let side = (TitleBarLayout::ICON * ui).round() as usize;
        if let Some(picture) = favicon {
            out.push(Item::Picture {
                pixels: shrink(picture, (side, side)).into(),
                width: side,
                at: (left as usize, height.saturating_sub(side) / 2),
            });
        }
        let name = self.fonts.lay(Face::Strong, self.heading.project, scale);
        let left = left + (TitleBarLayout::ICON + TitleBarLayout::GAP) * ui;
        let top = scale.centered(Face::Strong, 0, height);
        out.text(&name, (left, top), style.theme.text);
        let at = (
            left + name.width() + TitleBarLayout::GAP * ui,
            scale.icon_top(Size::S16, 0, height),
        );
        out.icon(Icon::ChevronDown, Size::S16, at, style.theme.muted);
    }

    /// Кнопка ветки: значок, имя, стрелка.
    fn branch(&self, left: f32, out: &mut DrawList) {
        let (style, height) = (self.style, self.area.height);
        let (scale, gap, muted) = (
            style.scale,
            TitleBarLayout::GAP * style.scale.ui,
            style.theme.muted,
        );
        let icon = scale.icon_top(Size::S16, 0, height);
        let left = left + TitleBarLayout::PAD * scale.ui;
        out.icon(Icon::Branch, Size::S16, (left, icon), muted);
        let name = self.fonts.lay(Face::Body, self.heading.branch, scale);
        let left = left + scale.icon(Size::S16) + gap;
        out.text(&name, (left, scale.centered(Face::Body, 0, height)), muted);
        let at = (left + name.width() + gap, icon);
        out.icon(Icon::ChevronDown, Size::S16, at, muted);
    }

    /// Круглые кнопки окна.
    fn window(&self, hovered: Option<HitSpot>, out: &mut DrawList) {
        let (style, PixelRect { width, height, .. }) = (self.style, self.area);
        let (scale, theme) = (style.scale, &style.theme);
        let (top, round) = TitleBarLayout::window_button(height, scale.ui);
        for (index, button) in TitleBarLayout::WINDOW.into_iter().enumerate() {
            let center = TitleBarLayout::center(index, width, scale.ui);
            let half = round as f32 / 2.0;
            let edges = (center - half, center + half);
            let (spot, icon) = match button {
                TitleButton::Minimize => (HitSpot::Minimize, Icon::WinMin),
                TitleButton::Maximize if self.maximized => (HitSpot::Maximize, Icon::WinRestore),
                TitleButton::Maximize => (HitSpot::Maximize, Icon::WinMax),
                _ => (HitSpot::CloseButton, Icon::X),
            };
            let (fill, color) = match hovered == Some(spot) {
                true => (FILL_ACTIVE, theme.text),
                false => (FILL_HOVER, theme.muted),
            };
            out.round(edges, (top, round), half, style.on_chrome(fill));
            let left = center - scale.icon(Size::S16) / 2.0;
            let at = (left, scale.icon_top(Size::S16, top, round));
            out.icon(icon, Size::S16, at, color);
        }
    }
}
