//! Заголовок окна: кнопки проекта и ветки слева, кнопки окна справа.

use std::sync::Arc;

use pepe_ui::draw::{
    DrawList, Face, Fonts, Icon, Item, PixelRect, Size, UiStyle,
    code::{FILL_ACTIVE, FILL_HOVER},
    parts::spinner,
    title::{Heading, HeadingMark, MarkKind, RequestHeading, TitleBarLayout, TitleButton},
};
use pepe_ui::text::t;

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
    pub(super) fn button_edges(&self) -> [(f32, f32); 3] {
        let scale = self.style.scale;
        let mut measure = |face, text: &str| self.fonts.width(face, text, scale);

        TitleBarLayout::button_edges(&mut measure, (self.area.width, scale.ui), self.heading)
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
        let request_button = match self.heading.request {
            Some(_) => TitleButton::CloseRequest,
            None => TitleButton::OpenRequest,
        };
        let project_buttons = self.button_edges().into_iter().zip([
            TitleButton::Project,
            TitleButton::Branch,
            request_button,
        ]);
        let mut project_buttons =
            project_buttons.map(|((left, right), button)| (left, right, button));
        let button_span = TitleBarLayout::button(title_height, ui);

        project_buttons
            .find(|&(left, right, _)| contains(left, right, button_span))
            .map(|(.., button)| button)
    }

    /// Рисует заголовок; `hovered` - что в нём под указателем, `spinner_frame` - кадр вращения
    /// кольца у ветки, на которую идёт переключение.
    pub(super) fn paint(
        &self,
        icon: Option<&TitleIconView>,
        hovered: Option<HitSpot>,
        spinner_frame: u32,
        out: &mut DrawList,
    ) {
        out.part(self.area, |out| {
            let PixelRect { width, height, .. } = self.area;
            out.fill((0.0, width as f32), 0, height, self.style.theme.chrome);
            let [project, branch, request] = self.button_edges();
            let mut backdrop = |edges: (f32, f32), is_shown: bool| {
                if is_shown && edges.1 > edges.0 {
                    let vertical_span = TitleBarLayout::button(height, self.style.scale.ui);
                    let radius = 6.0 * self.style.scale.ui;
                    let fill = self.style.on_chrome(FILL_HOVER);
                    out.round(edges, vertical_span, radius, fill);
                }
            };
            backdrop(project, hovered == Some(HitSpot::MenuButton));
            let is_enabled = !self.heading.is_switching;
            backdrop(branch, is_enabled && hovered == Some(HitSpot::Branch));
            let request_spots = [HitSpot::OpenRequest, HitSpot::CloseRequest];
            backdrop(
                request,
                is_enabled && hovered.is_some_and(|spot| request_spots.contains(&spot)),
            );
            if project.1 > project.0 {
                self.project(project, icon, out);
            }
            if branch.1 > branch.0 {
                match self.heading.request {
                    Some(heading) => self.request(branch, heading, out),
                    None => self.branch(branch, spinner_frame, out),
                }
            }
            if request.1 > request.0 {
                self.request_button(request, out);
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

    /// Цвет кнопок ветки и запроса; пока ветка переключается, они неактивны.
    fn button_color(&self) -> u32 {
        match self.heading.is_switching {
            true => self.style.theme.disabled,
            false => self.style.theme.muted,
        }
    }

    /// Кнопка ветки: значок, имя, стрелка, а пока идёт переключение - кольцо на её месте.
    fn branch(&self, (left, right): (f32, f32), spinner_frame: u32, out: &mut DrawList) {
        let (style, height) = (self.style, self.area.height);
        let (scale, gap, color) = (
            style.scale,
            TitleBarLayout::GAP * style.scale.ui,
            self.button_color(),
        );
        let icon_top = scale.icon_top(Size::S16, 0, height);
        let icon_left = left + TitleBarLayout::PAD * scale.ui;
        out.icon(Icon::Branch, Size::S16, (icon_left, icon_top), color);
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
            color,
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
        if self.heading.is_switching {
            let colors = (style.on_chrome(FILL_ACTIVE), style.theme.muted);

            return spinner(out, (mark_left, 0, height), spinner_frame, colors, scale);
        }
        let arrow_position = (mark_left, icon_top);
        out.icon(Icon::ChevronDown, Size::S16, arrow_position, color);
    }

    /// Плашка открытого запроса: номер, название и ветки.
    fn request(&self, (left, right): (f32, f32), heading: RequestHeading, out: &mut DrawList) {
        let (style, height) = (self.style, self.area.height);
        let (scale, gap) = (style.scale, TitleBarLayout::GAP * style.scale.ui);
        let icon_left = left + TitleBarLayout::PAD * scale.ui;
        let icon_top = scale.icon_top(Size::S16, 0, height);
        out.icon(
            Icon::Merge,
            Size::S16,
            (icon_left, icon_top),
            style.theme.muted,
        );
        let mut measure = |face, text: &str| self.fonts.width(face, text, scale);
        let min_width = TitleBarLayout::request_width(&mut measure, scale.ui, heading);
        let room = right - left - min_width - gap + ROUNDING;
        let title = self.fonts.fit(Face::Body, heading.title, room, scale);
        let mut text_left = icon_left + scale.icon(Size::S16) + gap;
        let top = scale.centered(Face::Body, 0, height);
        let number = self.fonts.lay(Face::Body, heading.number, scale);
        let branches = self.fonts.lay(Face::Body, heading.branches, scale);
        let (text, dim) = (style.theme.text, style.theme.dim);
        for (line, color) in [(&number, text), (&title, text), (&branches, dim)] {
            out.text(line, (text_left, top), color);
            if line.width() > 0.0 {
                text_left += line.width() + gap;
            }
        }
    }

    /// Кнопка "Открыть MR" или "Закрыть MR".
    fn request_button(&self, (left, _): (f32, f32), out: &mut DrawList) {
        let Some(label) = self.heading.request_label() else {
            return;
        };
        let (style, height) = (self.style, self.area.height);
        let scale = style.scale;
        let icon = match self.heading.request {
            Some(_) => Icon::X,
            None => Icon::Merge,
        };
        let icon_left = left + TitleBarLayout::PAD * scale.ui;
        let icon_top = scale.icon_top(Size::S16, 0, height);
        let color = self.button_color();
        out.icon(icon, Size::S16, (icon_left, icon_top), color);
        let text_left = icon_left + scale.icon(Size::S16) + TitleBarLayout::GAP * scale.ui;
        let line = self.fonts.lay(Face::Body, t(label), scale);
        out.text(
            &line,
            (text_left, scale.centered(Face::Body, 0, height)),
            color,
        );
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
