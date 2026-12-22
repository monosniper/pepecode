//! Экран настроек посреди окна: затемнение, разделы слева и файл настроек, шапка
//! раздела, строки раздела или вкладка "Клавиши" (`keys`). Что под точкой - по той же
//! раскладке, по которой оно нарисовано.

pub(crate) mod card;
pub(crate) mod keys;
pub(crate) mod layout;
pub(crate) mod row;
pub(crate) mod view;

use super::{GhostButton, Painter};
use crate::{
    draw::{
        FILL_HOVER, FILL_SELECTED, Face, FieldLayout, FloatingShape, Icon, Item, PixelRect, Rect,
        Size, UiStyle,
        parts::{
            modal::clamp_shifted,
            settings::{
                layout::{SettingRowLayout, SettingsColumns, settings_area, settings_columns},
                view::{
                    Body, FOOTER_HEIGHT, NAV_PAD, NAV_ROW, NAV_TOP, SettingRow, SettingsPart,
                    SettingsView, pinned_height,
                },
            },
        },
        work_counts::{CountedLayout, count_layout},
    },
    text::{UiText, t},
};

/// Что под указателем на экране настроек: место или поле значения строки с этим номером.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSpot {
    Spot(SettingsPart),
    Field(usize),
}

/// Место экрана настроек в окне.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingsLayout {
    /// Экран настроек в окне.
    pub rect: PixelRect,
    /// Сдвиг от места посреди окна после упора в края.
    pub shift: (f32, f32),
    /// Окно.
    window: PixelRect,
}

impl SettingsLayout {
    /// Экран настроек в окне `window` со сдвигом `shift` при виде `style`.
    pub fn new(style: &UiStyle, window: PixelRect, shift: (f32, f32)) -> Self {
        count_layout(CountedLayout::Settings);
        let size = (window.width, window.height);
        let area = settings_area(size, style.scale.ui);
        let middle = Rect {
            left: area.left as f32,
            top: area.top as i32,
            width: area.width as f32,
            height: area.height,
        };
        let (moved, shift) = clamp_shifted(middle, shift, size);
        let rect = PixelRect {
            left: window.left + moved.left as usize,
            top: window.top + moved.top as usize,
            ..area
        };

        SettingsLayout {
            rect,
            shift,
            window,
        }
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
        if self.close(painter).contains(at) {
            return Some(SettingsSpot::Spot(SettingsPart::Close));
        }
        if at.1 < body as f64 {
            return Some(SettingsSpot::Spot(SettingsPart::Head));
        }
        if at.0 < f64::from(frame.nav) {
            let foot = height as f32 - painter.scaled(FOOTER_HEIGHT);
            if at.1 >= f64::from(foot as i32) {
                return Some(SettingsSpot::Spot(SettingsPart::File));
            }
            let row = painter.style.scale.size(NAV_ROW);
            let top = (NAV_TOP * ui) as i32;
            let index = ((at.1 - f64::from(top)) / row as f64).floor();
            if index >= 0.0 && (index as usize) < form.sections.len() {
                return Some(SettingsSpot::Spot(SettingsPart::Section(index as usize)));
            }
            return None;
        }
        match form.body {
            Body::Rows(rows) => {
                let (head, rest) = rows.split_at(form.pinned.min(rows.len()));
                let pinned = pinned_height(head, frame.column, ui) as usize;
                let at_y = at.1 - body as f64;
                if at_y < pinned as f64 {
                    return row::under(painter, frame, (head, 0, 0.0), (at.0, at_y));
                }
                let below = height.saturating_sub(body + pinned);
                let in_column = at.1 - (body + pinned) as f64;
                if in_column >= below as f64 {
                    return None;
                }
                let rows = (rest, head.len(), form.scroll);
                row::under(painter, frame, rows, (at.0, in_column))
            }
            Body::Keys(view) => {
                keys::under(painter, frame, (view, form.scroll), (width, height), at)
            }
        }
    }

    /// Поле значения строки `index` или поле поиска вкладки "Клавиши" в точках окна.
    pub fn field<A>(
        &self,
        painter: &Painter,
        form: &SettingsView<A>,
        index: usize,
    ) -> Option<FieldLayout> {
        let ui = painter.style.scale.ui;
        let frame = self.columns(painter);
        let body = frame.body as usize;
        let spot = match form.body {
            Body::Keys(view) => keys::search_field(painter, frame, view),
            Body::Rows(rows) => {
                let (head, rest) = rows.split_at(form.pinned.min(rows.len()));
                let pinned = pinned_height(head, frame.column, ui) as usize;
                match index.checked_sub(head.len()) {
                    None => row::field(painter, frame, (head, 0, 0.0), index)?
                        .translated(0.0, body as i32),
                    Some(_) => {
                        let rows = (rest, head.len(), form.scroll);
                        row::field(painter, frame, rows, index)?
                            .translated(0.0, (body + pinned) as i32)
                    }
                }
            }
        };

        Some(spot.translated(self.rect.left as f32, self.rect.top as i32))
    }

    /// Кнопка закрытия в шапке, в точках экрана настроек.
    fn close(&self, painter: &Painter) -> Rect {
        let body = self.columns(painter).body as usize;
        let side = painter.scaled(24.0);

        Rect {
            left: self.rect.width as f32 - painter.scaled(8.0) - side,
            top: (body as i32 - side as i32) / 2,
            width: side,
            height: side as usize,
        }
    }

    /// Рисует экран настроек `form` над затемнением; `hovered` - что под указателем.
    pub fn paint<A>(
        &self,
        painter: &mut Painter,
        form: &SettingsView<A>,
        hovered: Option<SettingsSpot>,
    ) {
        let rect = self.rect();
        painter.part(self.window, |painter| {
            let local = Rect {
                left: rect.left - self.window.left as f32,
                top: rect.top - self.window.top as i32,
                ..rect
            };
            painter.scrim(local, FloatingShape::Dialog);
            let theme = &painter.style.theme;
            let (edges, top, height) = ((local.left, local.right()), local.top, local.height);
            painter.out.push(Item::Shadow {
                edges,
                top,
                height,
                shape: FloatingShape::Dialog,
            });
            let ring = painter.style.scale.size(1.0);
            let wide = (edges.0 - ring as f32, edges.1 + ring as f32);
            let radius = FloatingShape::Dialog.radius() * painter.style.scale.ui + ring as f32;
            let outer = (top - ring as i32, height + 2 * ring);
            painter.out.round(wide, outer, radius, theme.strong);
        });
        let area = self.rect;
        painter.part(area, |painter| self.inside(painter, form, hovered));
    }

    /// Содержимое экрана настроек в его точках.
    fn inside<A>(
        &self,
        painter: &mut Painter,
        form: &SettingsView<A>,
        hovered: Option<SettingsSpot>,
    ) {
        let theme = painter.style.theme;
        let (ui, sc) = (painter.style.scale.ui, painter.style.scale);
        let (width, height) = (self.rect.width, self.rect.height);
        let frame = self.columns(painter);
        let hover = match hovered {
            Some(SettingsSpot::Spot(spot)) => Some(spot),
            _ => None,
        };
        let radius = FloatingShape::Dialog.radius() * ui;
        painter
            .out
            .round((0.0, width as f32), (0, height), radius, theme.chrome);
        let seam = (frame.nav - radius).max(0.0);
        painter
            .out
            .round((seam, width as f32), (0, height), radius, theme.background);
        painter.out.fill((seam, frame.nav), 0, height, theme.chrome);
        let pad = NAV_PAD * ui;
        let title_top = sc.centered(Face::Title, (8.0 * ui) as i32, sc.size(20.0));
        painter.write(
            Face::Title,
            t(UiText::Settings),
            (pad + 6.0 * ui, title_top),
            theme.text,
        );
        let row = sc.size(NAV_ROW);
        for (index, name) in form.sections.iter().enumerate() {
            let y = (NAV_TOP * ui) as i32 + (index * row) as i32;
            let place = (pad - 6.0 * ui, frame.nav - pad + 6.0 * ui);
            let chosen = index == form.section;
            let fill = match () {
                _ if chosen => Some(painter.style.on_chrome(FILL_SELECTED)),
                _ if hover == Some(SettingsPart::Section(index)) => {
                    Some(painter.style.on_chrome(FILL_HOVER))
                }
                _ => None,
            };
            if let Some(fill) = fill {
                painter.out.round(place, (y, row), 4.0 * ui, fill);
            }
            let (face, color) = match chosen {
                true => (Face::Strong, theme.text),
                false => (Face::Body, theme.muted),
            };
            let top = sc.centered(face, y, row);
            painter.write(face, name, (pad + 2.0 * ui, top), color);
        }
        let foot = height as f32 - FOOTER_HEIGHT * ui;
        painter
            .out
            .fill((0.0, frame.nav), foot as i32, sc.size(1.0), theme.hair);
        let caption_top = foot as i32 + (12.0 * ui) as i32;
        painter.write(
            Face::Caption,
            t(UiText::StoredInFile),
            (pad + 4.0 * ui, caption_top),
            theme.dim,
        );
        let room = frame.nav - 2.0 * pad - 28.0 * ui;
        let file = painter.fonts.fit(Face::Mono, form.file, room, sc);
        let path_top = caption_top + sc.size(22.0) as i32;
        let lit_file = hover == Some(SettingsPart::File);
        let path_color = if lit_file { theme.text } else { theme.muted };
        painter
            .out
            .text(&file, (pad + 4.0 * ui, path_top), path_color);
        let sign_top = sc.icon_top(Size::S16, path_top, sc.line(Face::Mono));
        let sign_left = pad + 4.0 * ui + file.width() + 8.0 * ui;
        painter
            .out
            .icon(Icon::External, Size::S16, (sign_left, sign_top), path_color);
        painter
            .out
            .fill((frame.nav, frame.nav + ui.max(1.0)), 0, height, theme.hair);

        let body = frame.body as usize;
        match form.body {
            Body::Rows(rows) => {
                let (head, rest) = rows.split_at(form.pinned.min(rows.len()));
                let pinned = pinned_height(head, frame.column, ui) as usize;
                let column = PixelRect {
                    left: 0,
                    top: body + pinned,
                    width,
                    height: height.saturating_sub(body + pinned),
                };
                painter.part(column, |painter| {
                    let rows = (rest, head.len(), form.scroll);
                    row::rows(painter, (frame, column.height), (form, rows), hovered);
                });
                let top = PixelRect {
                    left: 0,
                    top: body,
                    width,
                    height: pinned,
                };
                painter.part(top, |painter| {
                    row::rows(painter, (frame, pinned), (form, (head, 0, 0.0)), hovered);
                });
                if pinned > 0 {
                    let line = (body + pinned) as i32 - sc.size(1.0) as i32;
                    painter
                        .out
                        .fill((frame.nav, width as f32), line, sc.size(1.0), theme.hair);
                }
            }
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
            body as i32 - sc.size(1.0) as i32,
            sc.size(1.0),
            theme.hair,
        );
        let name = form.sections.get(form.section).copied().unwrap_or_default();
        let head_top = sc.centered(Face::Title, 0, body);
        let x = frame.nav + 16.0 * ui;
        let wide = painter.write(Face::Title, name, (x, head_top), theme.text);
        let note_top = sc.centered(Face::Caption, 0, body);
        painter.write(
            Face::Caption,
            t(UiText::AppliedAtOnce),
            (x + wide + 8.0 * ui, note_top),
            theme.dim,
        );
        let ghost = GhostButton {
            rect: self.close(painter),
            radius: 6.0,
            surface: theme.background,
            hovered: hover == Some(SettingsPart::Close),
            is_on: false,
            disabled: false,
        };
        painter.icon_button((Icon::X, theme.dim), ghost);
    }
}

/// Строки раздела, их места и с какого номера они идут.
type Rows<'a, A> = (&'a [SettingRow<A>], usize, f32);

/// Видна ли строка `place`, сдвинутая на `shift`, в колонке высотой `height`.
fn shown(place: &SettingRowLayout, shift: f32, height: usize) -> bool {
    let top = place.top - shift;

    top + place.height >= 0.0 && top <= height as f32
}

/// Поле, сдвинутое на `(x, y)`.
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
