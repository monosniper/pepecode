//! Заголовок окна: кнопки проекта и ветки слева, кнопки окна справа.

use std::sync::Arc;

use super::{Painter, Run, spinner};
use crate::{
    draw::{
        DrawList, FILL_ACTIVE, FILL_HOVER, Face, Fit, Fonts, Icon, Item, PixelRect, Size, UiStyle,
        title::{Heading, HeadingMark, MarkKind, RequestHeading, TitleBarLayout, TitleButton},
    },
    text::t,
};

/// Заголовок окна на своём месте.
pub struct TitleBar<'a> {
    pub heading: Heading<'a>,
    pub maximized: bool,
    pub area: PixelRect,
    pub style: &'a UiStyle,
    pub fonts: &'a Fonts,
}

/// Значок приложения: сторона и точки.
type TitlePicture<'a> = (usize, &'a Arc<[u32]>);

impl TitleBar<'_> {
    /// Левый и правый край кнопок слева, считая от левого края заголовка.
    pub fn button_edges(&self) -> [(f32, f32); 4] {
        let scale = self.style.scale;
        let mut measure = |face, text: &str| self.fonts.width(face, text, scale);

        TitleBarLayout::button_edges(&mut measure, (self.area.width, scale.ui), self.heading)
    }

    pub fn button_at(&self, (x, y): (f32, f32)) -> Option<TitleButton> {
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
            TitleButton::RefreshRequest,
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
    pub fn paint(
        &self,
        icon: Option<TitlePicture>,
        hovered: Option<TitleButton>,
        spinner_frame: u32,
        out: &mut DrawList,
    ) {
        out.part(self.area, |out| {
            let PixelRect { width, height, .. } = self.area;
            out.fill((0.0, width as f32), 0, height, self.style.theme.chrome);
            let [project, branch, request, refresh] = self.button_edges();
            let mut backdrop = |edges: (f32, f32), is_shown: bool| {
                if is_shown && edges.1 > edges.0 {
                    let vertical_span = TitleBarLayout::button(height, self.style.scale.ui);
                    let radius = 6.0 * self.style.scale.ui;
                    let fill = self.style.on_chrome(FILL_HOVER);
                    out.round(edges, vertical_span, radius, fill);
                }
            };
            backdrop(project, hovered == Some(TitleButton::Project));
            let is_enabled = !self.heading.is_switching;
            backdrop(branch, is_enabled && hovered == Some(TitleButton::Branch));
            let request_spots = [TitleButton::OpenRequest, TitleButton::CloseRequest];
            backdrop(
                request,
                is_enabled && hovered.is_some_and(|spot| request_spots.contains(&spot)),
            );
            backdrop(refresh, hovered == Some(TitleButton::RefreshRequest));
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
            if refresh.1 > refresh.0
                && let Some(heading) = self.heading.request
            {
                self.refresh_button(refresh, heading, out);
            }
            self.window(hovered, out);
        });
    }

    /// Кнопка проекта: значок приложения, имя, стрелка.
    fn project(&self, (left, right): (f32, f32), icon: Option<TitlePicture>, out: &mut DrawList) {
        let (style, height) = (self.style, self.area.height);
        let (scale, ui) = (style.scale, style.scale.ui);
        let icon_left = left + TitleBarLayout::PAD * ui;
        if let Some((size, pixels)) = icon {
            out.push(Item::Picture {
                pixels: Arc::clone(pixels),
                width: size,
                at: (icon_left as usize, (height.saturating_sub(size) / 2) as i32),
            });
        }
        let name_width = right - left - TitleBarLayout::icons_widths(ui)[0];
        let name_left = icon_left + (TitleBarLayout::ICON + TitleBarLayout::GAP) * ui;
        let name = (Face::Strong, self.heading.project);
        let edges = (name_left, name_left + name_width);
        let shown_width = self.write(name, edges, style.theme.text, out);
        let arrow_position = (
            name_left + shown_width + TitleBarLayout::GAP * ui,
            scale.icon_top(Size::S16, 0, height),
        );
        out.icon(
            Icon::ChevronDown,
            Size::S16,
            arrow_position,
            style.theme.muted,
        );
    }

    /// Пишет текст `run` между краями `edges` посередине высоты заголовка. Возвращает ширину
    /// написанного.
    fn write(&self, run: Run, edges: (f32, f32), color: u32, out: &mut DrawList) -> f32 {
        let (style, fonts) = (self.style, self.fonts);
        let row = (edges, 0, self.area.height);

        Painter { out, style, fonts }.write_row(run, row, Fit::CutEnd, color)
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
        let max_width = right - left - icons_width;
        // Метки, рядом с которыми имени не осталось бы места, не показываются.
        let (marks, name_width) = match max_width > marks_width {
            true => (self.heading.marks, max_width - marks_width),
            false => (&[][..], max_width),
        };
        let name_left = icon_left + scale.icon(Size::S16) + gap;
        let name = (Face::Body, self.heading.branch);
        let shown_width = self.write(name, (name_left, name_left + name_width), color, out);
        let mut mark_left = name_left + shown_width + gap;
        for mark in marks {
            let color = match mark.kind {
                MarkKind::Ahead => style.theme.added,
                MarkKind::Behind => style.theme.info,
                MarkKind::Merging => style.theme.conflict,
            };
            let edges = (mark_left, mark_left + mark_width(mark));
            mark_left += self.write((Face::Caption, &mark.text), edges, color, out) + gap;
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
        let title_width = right - left - min_width - gap;
        let mut text_left = icon_left + scale.icon(Size::S16) + gap;
        let (text, dim) = (style.theme.text, style.theme.dim);
        let parts = [
            (heading.number, None, text),
            (heading.title, Some(title_width), text),
            (heading.branches, None, dim),
        ];
        for (part, max_width, color) in parts {
            let width = max_width.unwrap_or_else(|| self.fonts.width(Face::Body, part, scale));
            let edges = (text_left, text_left + width.max(0.0));
            let shown_width = self.write((Face::Body, part), edges, color, out);
            if shown_width > 0.0 {
                text_left += shown_width + gap;
            }
        }
    }

    /// Кнопка "Открыть MR" или "Закрыть MR".
    fn request_button(&self, edges: (f32, f32), out: &mut DrawList) {
        let Some(label) = self.heading.request_label() else {
            return;
        };
        let icon = match self.heading.request {
            Some(_) => Icon::X,
            None => Icon::Merge,
        };
        self.text_button(edges, (icon, t(label)), self.button_color(), out);
    }

    /// Кнопка "Обновить MR"; когда есть что показать, она выделена цветом. В тесноте вместо надписи
    /// у неё метка.
    fn refresh_button(&self, edges: (f32, f32), heading: RequestHeading, out: &mut DrawList) {
        let color = match heading.has_unseen_commits {
            true => self.style.theme.info,
            false => self.button_color(),
        };
        let mut measure = |face, text: &str| self.fonts.width(face, text, self.style.scale);
        let labelled = TitleBarLayout::text_button_width(
            &mut measure,
            self.style.scale.ui,
            heading.refresh_label,
        );
        let label = match edges.1 - edges.0 + 0.5 < labelled {
            true => heading.refresh_mark,
            false => heading.refresh_label,
        };
        self.text_button(edges, (Icon::RotateCcw, label), color, out);
    }

    /// Кнопка со значком и надписью.
    fn text_button(
        &self,
        (left, right): (f32, f32),
        (icon, label): (Icon, &str),
        color: u32,
        out: &mut DrawList,
    ) {
        let (scale, height) = (self.style.scale, self.area.height);
        let icon_left = left + TitleBarLayout::PAD * scale.ui;
        let icon_top = scale.icon_top(Size::S16, 0, height);
        out.icon(icon, Size::S16, (icon_left, icon_top), color);
        let text_left = icon_left + scale.icon(Size::S16) + TitleBarLayout::GAP * scale.ui;
        let text_right = right - TitleBarLayout::PAD * scale.ui;
        self.write((Face::Body, label), (text_left, text_right), color, out);
    }

    /// Круглые кнопки окна.
    fn window(&self, hovered: Option<TitleButton>, out: &mut DrawList) {
        let (style, PixelRect { width, height, .. }) = (self.style, self.area);
        let (scale, theme) = (style.scale, &style.theme);
        let (top, diameter) = TitleBarLayout::window_button(height, scale.ui);
        for (index, button) in TitleBarLayout::WINDOW.into_iter().enumerate() {
            let center = TitleBarLayout::center(index, width, scale.ui);
            let radius = diameter as f32 / 2.0;
            let edges = (center - radius, center + radius);
            let icon = match button {
                TitleButton::Minimize => Icon::WinMin,
                TitleButton::Maximize if self.maximized => Icon::WinRestore,
                TitleButton::Maximize => Icon::WinMax,
                _ => Icon::X,
            };
            let (fill, color) = match hovered == Some(button) {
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
