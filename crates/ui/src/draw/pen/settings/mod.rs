//! Экран настроек посреди окна: затемнение, разделы слева и файл настроек, шапка
//! раздела, строки раздела или вкладка "Клавиши" (`keys`). Что под точкой - по той же
//! раскладке, по которой оно нарисовано.

pub(crate) mod card;
pub(crate) mod keys;
pub(crate) mod layout;
pub(crate) mod row;
pub(crate) mod view;

use super::{GhostButton, Pen};
use crate::{
    draw::{
        Area, Elevation, FILL_HOVER, FILL_SELECTED, Face, FieldLayout, Icon, Item, Rect, Size,
        UiStyle,
        pen::{
            modal::clamp_shifted,
            settings::{
                layout::{RowPlacement, SettingsColumns, settings_area, settings_columns},
                view::{
                    Body, FOOT, NAV_PAD, NAV_ROW, NAV_TOP, SettingRow, SettingsPart, SettingsView,
                    pinned_height,
                },
            },
        },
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
    pub area: Area,
    /// Сдвиг от места посреди окна после упора в края.
    pub shift: (f32, f32),
    /// Окно.
    window: Area,
}

impl SettingsLayout {
    /// Экран настроек в окне `window` со сдвигом `shift` при виде `look`.
    pub fn new(look: &UiStyle, window: Area, shift: (f32, f32)) -> Self {
        let size = (window.width, window.height);
        let area = settings_area(size, look.scale.ui);
        let middle = Rect {
            left: area.left as f32,
            top: area.top as i32,
            width: area.width as f32,
            height: area.height,
        };
        let (moved, shift) = clamp_shifted(middle, shift, size);
        let area = Area {
            left: window.left + moved.left as usize,
            top: window.top + moved.top as usize,
            ..area
        };

        SettingsLayout {
            area,
            shift,
            window,
        }
    }

    fn rect(&self) -> Rect {
        Rect {
            left: self.area.left as f32,
            top: self.area.top as i32,
            width: self.area.width as f32,
            height: self.area.height,
        }
    }

    fn columns(&self, pen: &Pen) -> SettingsColumns {
        settings_columns(self.area.width, pen.look.scale.ui)
    }

    /// Что под точкой окна `at`; `None` - пустое место экрана настроек.
    pub fn under<A>(
        &self,
        pen: &Pen,
        form: &SettingsView<A>,
        at: (f64, f64),
    ) -> Option<SettingsSpot> {
        if !self.rect().contains(at) {
            return Some(SettingsSpot::Spot(SettingsPart::Outside));
        }
        let at = (at.0 - self.area.left as f64, at.1 - self.area.top as f64);
        let ui = pen.look.scale.ui;
        let frame = self.columns(pen);
        let (width, height) = (self.area.width as f32, self.area.height);
        let body = frame.body as usize;
        if let Body::Keys(view) = form.body
            && let Some(spot) =
                keys::popup::popup_under(pen, (frame, width, height), view, form.scroll, at)
        {
            return spot.map(|spot| SettingsSpot::Spot(SettingsPart::Keys(spot)));
        }
        if self.close(pen).contains(at) {
            return Some(SettingsSpot::Spot(SettingsPart::Close));
        }
        if at.1 < body as f64 {
            return Some(SettingsSpot::Spot(SettingsPart::Head));
        }
        if at.0 < f64::from(frame.nav) {
            let foot = height as f32 - pen.scaled(FOOT);
            if at.1 >= f64::from(foot as i32) {
                return Some(SettingsSpot::Spot(SettingsPart::File));
            }
            let row = pen.look.scale.size(NAV_ROW);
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
                    return row::under(pen, frame, (head, 0, 0.0), (at.0, at_y));
                }
                let below = height.saturating_sub(body + pinned);
                let in_column = at.1 - (body + pinned) as f64;
                if in_column >= below as f64 {
                    return None;
                }
                let rows = (rest, head.len(), form.scroll);
                row::under(pen, frame, rows, (at.0, in_column))
            }
            Body::Keys(view) => keys::under(pen, frame, (view, form.scroll), (width, height), at),
        }
    }

    /// Поле значения строки `index` или поле поиска вкладки "Клавиши" в точках окна.
    pub fn field<A>(&self, pen: &Pen, form: &SettingsView<A>, index: usize) -> Option<FieldLayout> {
        let ui = pen.look.scale.ui;
        let frame = self.columns(pen);
        let body = frame.body as usize;
        let spot = match form.body {
            Body::Keys(view) => keys::search_field(pen, frame, view),
            Body::Rows(rows) => {
                let (head, rest) = rows.split_at(form.pinned.min(rows.len()));
                let pinned = pinned_height(head, frame.column, ui) as usize;
                match index.checked_sub(head.len()) {
                    None => {
                        row::field(pen, frame, (head, 0, 0.0), index)?.translated(0.0, body as i32)
                    }
                    Some(_) => {
                        let rows = (rest, head.len(), form.scroll);
                        row::field(pen, frame, rows, index)?.translated(0.0, (body + pinned) as i32)
                    }
                }
            }
        };

        Some(spot.translated(self.area.left as f32, self.area.top as i32))
    }

    /// Кнопка закрытия в шапке, в точках экрана настроек.
    fn close(&self, pen: &Pen) -> Rect {
        let body = self.columns(pen).body as usize;
        let side = pen.scaled(24.0);

        Rect {
            left: self.area.width as f32 - pen.scaled(8.0) - side,
            top: (body as i32 - side as i32) / 2,
            width: side,
            height: side as usize,
        }
    }

    /// Рисует экран настроек `form` над затемнением; `lit` - что под указателем.
    pub fn paint<A>(&self, pen: &mut Pen, form: &SettingsView<A>, lit: Option<SettingsSpot>) {
        let rect = self.rect();
        pen.part(self.window, |pen| {
            let local = Rect {
                left: rect.left - self.window.left as f32,
                top: rect.top - self.window.top as i32,
                ..rect
            };
            pen.scrim(local, Elevation::High);
            let theme = &pen.look.theme;
            let (edges, top, height) = ((local.left, local.right()), local.top, local.height);
            pen.out.push(Item::Shadow {
                edges,
                top,
                height,
                elevation: Elevation::High,
            });
            let ring = pen.look.scale.size(1.0);
            let wide = (edges.0 - ring as f32, edges.1 + ring as f32);
            let radius = Elevation::High.radius() * pen.look.scale.ui + ring as f32;
            let outer = (top - ring as i32, height + 2 * ring);
            pen.out.round(wide, outer, radius, theme.strong);
        });
        let area = self.area;
        pen.part(area, |pen| self.inside(pen, form, lit));
    }

    /// Содержимое экрана настроек в его точках.
    fn inside<A>(&self, pen: &mut Pen, form: &SettingsView<A>, lit: Option<SettingsSpot>) {
        let theme = pen.look.theme;
        let (ui, sc) = (pen.look.scale.ui, pen.look.scale);
        let (width, height) = (self.area.width, self.area.height);
        let frame = self.columns(pen);
        let hover = match lit {
            Some(SettingsSpot::Spot(spot)) => Some(spot),
            _ => None,
        };
        let radius = Elevation::High.radius() * ui;
        pen.out
            .round((0.0, width as f32), (0, height), radius, theme.chrome);
        let seam = (frame.nav - radius).max(0.0);
        pen.out
            .round((seam, width as f32), (0, height), radius, theme.background);
        pen.out.fill((seam, frame.nav), 0, height, theme.chrome);
        let pad = NAV_PAD * ui;
        let title_top = sc.centered(Face::Title, (8.0 * ui) as i32, sc.size(20.0));
        pen.write(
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
                _ if chosen => Some(pen.look.on_frame(FILL_SELECTED)),
                _ if hover == Some(SettingsPart::Section(index)) => {
                    Some(pen.look.on_frame(FILL_HOVER))
                }
                _ => None,
            };
            if let Some(fill) = fill {
                pen.out.round(place, (y, row), 4.0 * ui, fill);
            }
            let (face, color) = match chosen {
                true => (Face::Strong, theme.text),
                false => (Face::Body, theme.muted),
            };
            let top = sc.centered(face, y, row);
            pen.write(face, name, (pad + 2.0 * ui, top), color);
        }
        let foot = height as f32 - FOOT * ui;
        pen.out
            .fill((0.0, frame.nav), foot as i32, sc.size(1.0), theme.hair);
        let caption_top = foot as i32 + (12.0 * ui) as i32;
        pen.write(
            Face::Caption,
            t(UiText::StoredInFile),
            (pad + 4.0 * ui, caption_top),
            theme.dim,
        );
        let room = frame.nav - 2.0 * pad - 28.0 * ui;
        let file = pen.fonts.fit(Face::Mono, form.file, room, sc);
        let path_top = caption_top + sc.size(22.0) as i32;
        let lit_file = hover == Some(SettingsPart::File);
        let path_color = if lit_file { theme.text } else { theme.muted };
        pen.out.text(&file, (pad + 4.0 * ui, path_top), path_color);
        let sign_top = sc.icon_top(Size::S16, path_top, sc.line(Face::Mono));
        let sign_left = pad + 4.0 * ui + file.width() + 8.0 * ui;
        pen.out
            .icon(Icon::External, Size::S16, (sign_left, sign_top), path_color);
        pen.out
            .fill((frame.nav, frame.nav + ui.max(1.0)), 0, height, theme.hair);

        let body = frame.body as usize;
        match form.body {
            Body::Rows(rows) => {
                let (head, rest) = rows.split_at(form.pinned.min(rows.len()));
                let pinned = pinned_height(head, frame.column, ui) as usize;
                let column = Area {
                    left: 0,
                    top: body + pinned,
                    width,
                    height: height.saturating_sub(body + pinned),
                };
                pen.part(column, |pen| {
                    let rows = (rest, head.len(), form.scroll);
                    row::rows(pen, (frame, column.height), (form, rows), lit);
                });
                let top = Area {
                    left: 0,
                    top: body,
                    width,
                    height: pinned,
                };
                pen.part(top, |pen| {
                    row::rows(pen, (frame, pinned), (form, (head, 0, 0.0)), lit);
                });
                if pinned > 0 {
                    let line = (body + pinned) as i32 - sc.size(1.0) as i32;
                    pen.out
                        .fill((frame.nav, width as f32), line, sc.size(1.0), theme.hair);
                }
            }
            Body::Keys(view) => keys::paint(pen, frame, (view, form.scroll), (width, height), lit),
        }
        pen.out.fill(
            (frame.nav, width as f32),
            body as i32 - sc.size(1.0) as i32,
            sc.size(1.0),
            theme.hair,
        );
        let name = form.sections.get(form.section).copied().unwrap_or_default();
        let head_top = sc.centered(Face::Title, 0, body);
        let x = frame.nav + 16.0 * ui;
        let wide = pen.write(Face::Title, name, (x, head_top), theme.text);
        let note_top = sc.centered(Face::Caption, 0, body);
        pen.write(
            Face::Caption,
            t(UiText::AppliedAtOnce),
            (x + wide + 8.0 * ui, note_top),
            theme.dim,
        );
        let ghost = GhostButton {
            rect: self.close(pen),
            radius: 6.0,
            surface: theme.background,
            hovered: hover == Some(SettingsPart::Close),
            is_on: false,
            disabled: false,
        };
        pen.icon_button((Icon::X, theme.dim), ghost);
    }
}

/// Строки раздела, их места и с какого номера они идут.
type Rows<'a, A> = (&'a [SettingRow<A>], usize, f32);

/// Видна ли строка `place`, сдвинутая на `shift`, в колонке высотой `height`.
fn shown(place: &RowPlacement, shift: f32, height: usize) -> bool {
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
