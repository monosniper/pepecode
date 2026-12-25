//! Экран настроек посреди окна: затемнение вокруг, слева разделы и файл настроек, справа шапка
//! раздела и его строки или вкладка "Клавиши" (`keys`). То, что под точкой, определяется по той же
//! раскладке, по которой экран нарисован.

pub(crate) mod about;
pub(crate) mod card;
pub(crate) mod connections;
pub(crate) mod keys;
pub(crate) mod layout;
pub(crate) mod row;
pub(crate) mod view;

use super::{GhostButton, Painter};
use crate::{
    draw::{
        FILL_HOVER, FILL_SELECTED, Face, FieldLayout, FloatingShape, Icon, Item, PixelRect, Rect,
        Size,
        parts::settings::{
            layout::{SettingRowLayout, SettingsColumns, settings_columns},
            view::{
                Body, FOOTER_HEIGHT, NAV_PAD, NAV_ROW, NAV_TOP, RowPart, SettingRow, SettingsPart,
                SettingsView, pinned_height,
            },
        },
        work_counts::{CountedLayout, count_layout},
    },
    text::{UiText, t},
};

/// Что под указателем на экране настроек: часть экрана или поле значения строки с этим номером.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSpot {
    Spot(SettingsPart),
    Field(usize),
}

/// Раскладка экрана настроек в окне.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingsLayout {
    /// Место экрана настроек в окне.
    pub rect: PixelRect,
    /// Окно.
    window: PixelRect,
}

impl SettingsLayout {
    /// Раскладывает экран настроек на его месте `rect` в окне `window`.
    pub fn new(window: PixelRect, rect: PixelRect) -> Self {
        count_layout(CountedLayout::Settings);

        SettingsLayout { rect, window }
    }

    fn rect(&self) -> Rect {
        Rect {
            left: self.rect.left as f32,
            top: self.rect.top as i32,
            width: self.rect.width as f32,
            height: self.rect.height,
        }
    }

    fn columns(&self, painter: &Painter) -> SettingsColumns {
        settings_columns(self.rect.width, painter.style.scale.ui)
    }

    /// Что под точкой окна `at`; `None` - пустое место экрана настроек.
    pub fn under<A>(
        &self,
        painter: &Painter,
        form: &SettingsView<A>,
        at: (f64, f64),
    ) -> Option<SettingsSpot> {
        if !self.rect().contains(at) {
            return Some(SettingsSpot::Spot(SettingsPart::Outside));
        }
        let at = (at.0 - self.rect.left as f64, at.1 - self.rect.top as f64);
        let ui = painter.style.scale.ui;
        let frame = self.columns(painter);
        let (width, height) = (self.rect.width as f32, self.rect.height);
        let body = frame.body as usize;
        if let Body::Keys(view) = form.body
            && let Some(spot) =
                keys::popup::popup_under(painter, (frame, width, height), view, form.scroll, at)
        {
            return spot.map(|spot| SettingsSpot::Spot(SettingsPart::Keys(spot)));
        }
        if self.close_button(painter).contains(at) {
            return Some(SettingsSpot::Spot(SettingsPart::Close));
        }
        if at.1 < body as f64 {
            return Some(SettingsSpot::Spot(SettingsPart::Head));
        }
        if at.0 < f64::from(frame.nav) {
            let footer_top = height as f32 - painter.scaled(FOOTER_HEIGHT);
            if at.1 >= f64::from(footer_top as i32) {
                return Some(SettingsSpot::Spot(SettingsPart::File));
            }
            let row_height = painter.style.scale.size(NAV_ROW);
            let top = (NAV_TOP * ui) as i32;
            let index = ((at.1 - f64::from(top)) / row_height as f64).floor();
            if index >= 0.0 && (index as usize) < form.sections.len() {
                return Some(SettingsSpot::Spot(SettingsPart::Section(index as usize)));
            }
            return None;
        }
        match form.body {
            Body::Rows(rows) => {
                let (pinned_rows, scrolled_rows) = rows.split_at(form.pinned_rows.min(rows.len()));
                let pinned_height = pinned_height(pinned_rows, frame.column, ui) as usize;
                let y = at.1 - body as f64;
                if y < pinned_height as f64 {
                    return row::row_spot_at(painter, frame, (pinned_rows, 0, 0.0), (at.0, y));
                }
                let scrolled_height = height.saturating_sub(body + pinned_height);
                let y_in_scrolled = at.1 - (body + pinned_height) as f64;
                if y_in_scrolled >= scrolled_height as f64 {
                    return None;
                }
                let rows = (scrolled_rows, pinned_rows.len(), form.scroll);
                row::row_spot_at(painter, frame, rows, (at.0, y_in_scrolled))
            }
            Body::About(view) => {
                about::under(painter, frame, (view, form.scroll, width as usize), at)
            }
            Body::Connections(view) => connections::under(painter, frame, (view, form.scroll), at),
            Body::Keys(view) => {
                keys::under(painter, frame, (view, form.scroll), (width, height), at)
            }
        }
    }

    /// Место поля значения строки `index` или поля поиска вкладки "Клавиши", в точках окна.
    pub fn field<A>(
        &self,
        painter: &Painter,
        form: &SettingsView<A>,
        index: usize,
    ) -> Option<FieldLayout> {
        let ui = painter.style.scale.ui;
        let frame = self.columns(painter);
        let body = frame.body as usize;
        let layout = match form.body {
            Body::About(_) => return None,
            Body::Connections(view) => {
                connections::field(painter, frame, (view, form.scroll), index)?
            }
            Body::Keys(view) => keys::search_field(painter, frame, view),
            Body::Rows(rows) => {
                let (pinned_rows, scrolled_rows) = rows.split_at(form.pinned_rows.min(rows.len()));
                let pinned_height = pinned_height(pinned_rows, frame.column, ui) as usize;
                match index.checked_sub(pinned_rows.len()) {
                    None => row::value_field(painter, frame, (pinned_rows, 0, 0.0), index)?
                        .translated(0.0, body as i32),
                    Some(_) => {
                        let rows = (scrolled_rows, pinned_rows.len(), form.scroll);
                        row::value_field(painter, frame, rows, index)?
                            .translated(0.0, (body + pinned_height) as i32)
                    }
                }
            }
        };

        Some(layout.translated(self.rect.left as f32, self.rect.top as i32))
    }

    /// Кнопка закрытия в шапке, в точках экрана настроек.
    fn close_button(&self, painter: &Painter) -> Rect {
        let body = self.columns(painter).body as usize;
        let button_side = painter.scaled(24.0);

        Rect {
            left: self.rect.width as f32 - painter.scaled(8.0) - button_side,
            top: (body as i32 - button_side as i32) / 2,
            width: button_side,
            height: button_side as usize,
        }
    }

    /// Рисует экран настроек `form` и затемнение вокруг; `hovered` - что под указателем.
    pub fn paint<A>(
        &self,
        painter: &mut Painter,
        form: &SettingsView<A>,
        hovered: Option<SettingsSpot>,
    ) {
        let rect = self.rect();
        painter.part(self.window, |painter| {
            let rect_in_window = Rect {
                left: rect.left - self.window.left as f32,
                top: rect.top - self.window.top as i32,
                ..rect
            };
            painter.out.push(Item::Scrim(None));
            let theme = &painter.style.theme;
            let (edges, top, height) = (
                (rect_in_window.left, rect_in_window.right()),
                rect_in_window.top,
                rect_in_window.height,
            );
            painter.out.push(Item::Shadow {
                edges,
                top,
                height,
                shape: FloatingShape::Dialog,
            });
            let border = painter.style.scale.size(1.0);
            let outer_edges = (edges.0 - border as f32, edges.1 + border as f32);
            let radius = FloatingShape::Dialog.radius() * painter.style.scale.ui + border as f32;
            let outer_rows = (top - border as i32, height + 2 * border);
            painter
                .out
                .round(outer_edges, outer_rows, radius, theme.strong);
        });
        let area = self.rect;
        painter.part(area, |painter| self.paint_content(painter, form, hovered));
    }

    /// Рисует содержимое экрана настроек, отсчитывая места от его угла.
    fn paint_content<A>(
        &self,
        painter: &mut Painter,
        form: &SettingsView<A>,
        hovered: Option<SettingsSpot>,
    ) {
        let theme = painter.style.theme;
        let (ui, scale) = (painter.style.scale.ui, painter.style.scale);
        let (width, height) = (self.rect.width, self.rect.height);
        let frame = self.columns(painter);
        let hovered_part = match hovered {
            Some(SettingsSpot::Spot(spot)) => Some(spot),
            _ => None,
        };
        let radius = FloatingShape::Dialog.radius() * ui;
        painter
            .out
            .round((0.0, width as f32), (0, height), radius, theme.chrome);
        let background_left = (frame.nav - radius).max(0.0);
        painter.out.round(
            (background_left, width as f32),
            (0, height),
            radius,
            theme.background,
        );
        painter
            .out
            .fill((background_left, frame.nav), 0, height, theme.chrome);
        let padding = NAV_PAD * ui;
        let title_top = scale.centered(Face::Title, (8.0 * ui) as i32, scale.size(20.0));
        painter.write(
            Face::Title,
            t(UiText::Settings),
            (padding + 6.0 * ui, title_top),
            theme.text,
        );
        let row_height = scale.size(NAV_ROW);
        for (index, &name) in form.sections.iter().enumerate() {
            let row_top = (NAV_TOP * ui) as i32 + (index * row_height) as i32;
            let row_edges = (padding - 6.0 * ui, frame.nav - padding + 6.0 * ui);
            let is_chosen = index == form.section;
            let fill = match () {
                _ if is_chosen => Some(painter.style.on_chrome(FILL_SELECTED)),
                _ if hovered_part == Some(SettingsPart::Section(index)) => {
                    Some(painter.style.on_chrome(FILL_HOVER))
                }
                _ => None,
            };
            if let Some(fill) = fill {
                painter
                    .out
                    .round(row_edges, (row_top, row_height), 4.0 * ui, fill);
            }
            let (face, color) = match is_chosen {
                true => (Face::Strong, theme.text),
                false => (Face::Body, theme.muted),
            };
            let text_top = scale.centered(face, row_top, row_height);
            painter.write(face, t(name), (padding + 2.0 * ui, text_top), color);
        }
        let footer_top = height as f32 - FOOTER_HEIGHT * ui;
        painter.out.fill(
            (0.0, frame.nav),
            footer_top as i32,
            scale.size(1.0),
            theme.hair,
        );
        let caption_top = footer_top as i32 + (12.0 * ui) as i32;
        painter.write(
            Face::Caption,
            t(UiText::StoredInFile),
            (padding + 4.0 * ui, caption_top),
            theme.dim,
        );
        let max_width = frame.nav - 2.0 * padding - 28.0 * ui;
        let file = painter.fonts.fit(Face::Mono, form.file, max_width, scale);
        let path_top = caption_top + scale.size(22.0) as i32;
        let is_file_hovered = hovered_part == Some(SettingsPart::File);
        let path_color = if is_file_hovered {
            theme.text
        } else {
            theme.muted
        };
        painter
            .out
            .text(&file, (padding + 4.0 * ui, path_top), path_color);
        let icon_top = scale.icon_top(Size::S16, path_top, scale.line(Face::Mono));
        let icon_left = padding + 4.0 * ui + file.width() + 8.0 * ui;
        painter
            .out
            .icon(Icon::External, Size::S16, (icon_left, icon_top), path_color);
        painter
            .out
            .fill((frame.nav, frame.nav + ui.max(1.0)), 0, height, theme.hair);

        let body = frame.body as usize;
        match form.body {
            Body::Rows(rows) => {
                let (pinned_rows, scrolled_rows) = rows.split_at(form.pinned_rows.min(rows.len()));
                let pinned_height = pinned_height(pinned_rows, frame.column, ui) as usize;
                let scrolled_area = PixelRect {
                    left: 0,
                    top: body + pinned_height,
                    width,
                    height: height.saturating_sub(body + pinned_height),
                };
                painter.part(scrolled_area, |painter| {
                    let rows = (scrolled_rows, pinned_rows.len(), form.scroll);
                    row::rows(
                        painter,
                        (frame, scrolled_area.height),
                        (form, rows),
                        hovered,
                    );
                });
                let pinned_area = PixelRect {
                    left: 0,
                    top: body,
                    width,
                    height: pinned_height,
                };
                painter.part(pinned_area, |painter| {
                    row::rows(
                        painter,
                        (frame, pinned_height),
                        (form, (pinned_rows, 0, 0.0)),
                        hovered,
                    );
                });
                if pinned_height > 0 {
                    let border_top = (body + pinned_height) as i32 - scale.size(1.0) as i32;
                    painter.out.fill(
                        (frame.nav, width as f32),
                        border_top,
                        scale.size(1.0),
                        theme.hair,
                    );
                }
            }
            Body::Connections(view) => connections::paint(
                painter,
                frame,
                (view, form.scroll, form.focused(), form.editing),
                (width, height),
                hovered,
            ),
            Body::About(view) => about::paint(
                painter,
                frame,
                (view, form.scroll, form.focused()),
                (width, height),
                hovered,
            ),
            Body::Keys(view) => keys::paint(
                painter,
                frame,
                (view, form.scroll),
                (width, height),
                hovered,
            ),
        }
        painter.out.fill(
            (frame.nav, width as f32),
            body as i32 - scale.size(1.0) as i32,
            scale.size(1.0),
            theme.hair,
        );
        let name = form.sections.get(form.section).map_or("", |&name| t(name));
        let title_top = scale.centered(Face::Title, 0, body);
        let title_left = frame.nav + 16.0 * ui;
        let title_width = painter.write(Face::Title, name, (title_left, title_top), theme.text);
        if !matches!(form.body, Body::About(_)) {
            let note_top = scale.centered(Face::Caption, 0, body);
            painter.write(
                Face::Caption,
                t(UiText::AppliedAtOnce),
                (title_left + title_width + 8.0 * ui, note_top),
                theme.dim,
            );
        }
        let ghost = GhostButton {
            rect: self.close_button(painter),
            radius: 6.0,
            surface: theme.background,
            hovered: hovered_part == Some(SettingsPart::Close),
            is_on: false,
            disabled: false,
        };
        painter.icon_button((Icon::X, theme.dim), ghost);
    }
}

/// Строки раздела, номер первой из них и на сколько они прокручены.
type Rows<'a, A> = (&'a [SettingRow<A>], usize, f32);

/// Видна ли строка `layout`, если колонка высотой `height` прокручена на `scroll_top`.
fn is_visible(layout: &SettingRowLayout, scroll_top: f32, height: usize) -> bool {
    let top = layout.top - scroll_top;

    top + layout.height >= 0.0 && top <= height as f32
}

/// Сдвигает место на `(x, y)`.
trait Translate {
    fn translated(self, x: f32, y: i32) -> Self;
}

impl Translate for FieldLayout {
    fn translated(mut self, x: f32, y: i32) -> Self {
        self.rect.left += x;
        self.rect.top += y;
        self.text.0 += x;

        self
    }
}
