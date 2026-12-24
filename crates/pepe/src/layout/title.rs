//! Заголовок окна: кнопки проекта и ветки слева, кнопки окна справа.

use std::sync::Arc;

use pepe_ui::draw::{
    DrawList, Face, Fonts, Icon, Item, PixelRect, Size, UiStyle,
    code::{FILL_ACTIVE, FILL_HOVER},
    title::{Heading, HeadingMark, MarkKind, TitleBarLayout, TitleButton},
};

use super::view::TitleIconView;
use crate::exec::input::HitSpot;

/// Запас на округление ширины имени, которое помещается целиком.
const ROUNDING: f32 = 0.01;

pub(super) struct TitleBar<'a> {
    pub(super) heading: Heading<'a>,
    pub(super) maximized: bool,
    pub(super) area: PixelRect,
    pub(super) style: &'a UiStyle,
    pub(super) fonts: &'a Fonts,
}

impl TitleBar<'_> {
    /// Левый и правый край кнопок проекта и ветки, считая от левого края заголовка.
    fn button_edges(&self) -> [(f32, f32); 2] {
        let scale = self.style.scale;
        let mut measure = |face, text: &str| self.fonts.width(face, text, scale);

        TitleBarLayout::button_edges(&mut measure, (self.area.width, scale.ui), self.heading)
    }

    pub(super) fn project_button_edges(&self) -> [(f32, f32); 2] {
        self.button_edges()
    }

    pub(super) fn button_at(&self, (x, y): (f32, f32)) -> Option<TitleButton> {
        let (ui, title_height) = (self.style.scale.ui, self.area.height);
        let contains = |left: f32, right: f32, (top, height): (i32, usize)| {
            (left..right).contains(&x) && (top as f32..(top as usize + height) as f32).contains(&y)
        };
        let window_button_span = TitleBarLayout::window_button(title_height, ui);
        let mut buttons = TitleBarLayout::WINDOW.into_iter().enumerate();
        let window_button = buttons.find_map(|(index, button)| {
            let center = TitleBarLayout::center(index, self.area.width, ui);
            let radius = window_button_span.1 as f32 / 2.0;

            contains(center - radius, center + radius, window_button_span).then_some(button)
        });
        if window_button.is_some() {
            return window_button;
        }
        let project_buttons = self
            .button_edges()
            .into_iter()
            .zip([TitleButton::Project, TitleButton::Branch]);
        let mut project_buttons =
            project_buttons.map(|((left, right), button)| (left, right, button));
        let button_span = TitleBarLayout::button(title_height, ui);

        project_buttons
            .find(|&(left, right, _)| contains(left, right, button_span))
            .map(|(.., button)| button)
    }

    /// Рисует заголовок; `hovered` - что в нём под указателем.
    pub(super) fn paint(
        &self,
        icon: Option<&TitleIconView>,
        hovered: Option<HitSpot>,
        out: &mut DrawList,
    ) {
        out.part(self.area, |out| {
            let PixelRect { width, height, .. } = self.area;
            out.fill((0.0, width as f32), 0, height, self.style.theme.chrome);
            let [project, branch] = self.button_edges();
            if project.1 > project.0 {
                if hovered == Some(HitSpot::MenuButton) {
                    let vertical_span = TitleBarLayout::button(height, self.style.scale.ui);
                    let radius = 6.0 * self.style.scale.ui;
                    out.round(
                        project,
                        vertical_span,
                        radius,
                        self.style.on_chrome(FILL_HOVER),
                    );
                }
                self.project(project, icon, out);
            }
            if branch.1 > branch.0 {
                if hovered == Some(HitSpot::Branch) {
                    let vertical_span = TitleBarLayout::button(height, self.style.scale.ui);
                    let radius = 6.0 * self.style.scale.ui;
                    out.round(
                        branch,
                        vertical_span,
                        radius,
                        self.style.on_chrome(FILL_HOVER),
                    );
                }
                self.branch(branch, out);
            }
            self.window(hovered, out);
        });
    }

    /// Кнопка проекта: значок приложения, имя, стрелка.
    fn project(&self, (left, right): (f32, f32), icon: Option<&TitleIconView>, out: &mut DrawList) {
        let (style, height) = (self.style, self.area.height);
        let (scale, ui) = (style.scale, style.scale.ui);
        let icon_left = left + TitleBarLayout::PAD * ui;
        if let Some(TitleIconView { size, pixels }) = icon {
            out.push(Item::Picture {
                pixels: Arc::clone(pixels),
                width: *size,
                at: (icon_left as usize, height.saturating_sub(*size) / 2),
            });
        }
        let name_width = right - left - TitleBarLayout::icons_widths(ui)[0] + ROUNDING;
        let project = self.heading.project;
        let name = (self.fonts).fit(Face::Strong, project, name_width, scale);
        let name_left = icon_left + (TitleBarLayout::ICON + TitleBarLayout::GAP) * ui;
        let top = scale.centered(Face::Strong, 0, height);
        out.text(&name, (name_left, top), style.theme.text);
        let arrow_position = (
            name_left + name.width() + TitleBarLayout::GAP * ui,
            scale.icon_top(Size::S16, 0, height),
        );
        out.icon(
            Icon::ChevronDown,
            Size::S16,
            arrow_position,
            style.theme.muted,
        );
    }

    /// Кнопка ветки: значок, имя, стрелка.
    fn branch(&self, (left, right): (f32, f32), out: &mut DrawList) {
        let (style, height) = (self.style, self.area.height);
        let (scale, gap, muted) = (
            style.scale,
            TitleBarLayout::GAP * style.scale.ui,
            style.theme.muted,
        );
        let icon_top = scale.icon_top(Size::S16, 0, height);
        let icon_left = left + TitleBarLayout::PAD * scale.ui;
        out.icon(Icon::Branch, Size::S16, (icon_left, icon_top), muted);
        let mark_width =
            |mark: &HeadingMark| self.fonts.width(Face::Caption, &mark.text, scale) + gap;
        let marks_width: f32 = self.heading.marks.iter().map(mark_width).sum();
        let icons_width = TitleBarLayout::icons_widths(scale.ui)[1];
        let name_width = right - left - icons_width - marks_width + ROUNDING;
        let branch = self.heading.branch;
        let name = self.fonts.fit(Face::Body, branch, name_width, scale);
        let name_left = icon_left + scale.icon(Size::S16) + gap;
        out.text(
            &name,
            (name_left, scale.centered(Face::Body, 0, height)),
            muted,
        );
        let mut mark_left = name_left + name.width() + gap;
        for mark in self.heading.marks {
            let color = match mark.kind {
                MarkKind::Ahead => style.theme.added,
                MarkKind::Behind => style.theme.info,
                MarkKind::Merging => style.theme.conflict,
            };
            let text = self.fonts.lay(Face::Caption, &mark.text, scale);
            let top = scale.centered(Face::Caption, 0, height);
            out.text(&text, (mark_left, top), color);
            mark_left += text.width() + gap;
        }
        let arrow_position = (mark_left, icon_top);
        out.icon(Icon::ChevronDown, Size::S16, arrow_position, muted);
    }

    /// Круглые кнопки окна.
    fn window(&self, hovered: Option<HitSpot>, out: &mut DrawList) {
        let (style, PixelRect { width, height, .. }) = (self.style, self.area);
        let (scale, theme) = (style.scale, &style.theme);
        let (top, diameter) = TitleBarLayout::window_button(height, scale.ui);
        for (index, button) in TitleBarLayout::WINDOW.into_iter().enumerate() {
            let center = TitleBarLayout::center(index, width, scale.ui);
            let radius = diameter as f32 / 2.0;
            let edges = (center - radius, center + radius);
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
            out.round(edges, (top, diameter), radius, style.on_chrome(fill));
            let left = center - scale.icon(Size::S16) / 2.0;
            let icon_position = (left, scale.icon_top(Size::S16, top, diameter));
            out.icon(icon, Size::S16, icon_position, color);
        }
    }
}
