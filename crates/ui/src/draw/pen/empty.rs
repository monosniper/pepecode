//! Пустой редактор проекта: приглушённый значок приложения, "Нет открытых файлов", сочетания
//! поиска.

use super::{GhostButton, Pen};
use crate::{
    draw::{
        Area, Face, Item, Rect,
        pen::welcome::{EMPTY_GAP, EMPTY_KEYS, KEY_COLUMN_GAP, KEY_ROW, KEY_ROW_GAP, QUIET_LOGO},
    },
    keys::KeyAction,
    picture::{Picture, shrink},
    text::{UiText, t},
};

/// Места частей пустого редактора от угла его области.
pub struct EmptyLayout {
    pub logo: Rect,
    title: (f32, i32),
    /// Кнопки действий: место кнопки, верх строки в ней, подпись, действие.
    rows: [(Rect, i32, &'static str, KeyAction); EMPTY_KEYS.len()],
    /// Левый край подписей и правый край клавиш.
    edges: (f32, f32),
}

/// Точки значка серыми и на треть видимыми, как в макете: `filter: grayscale(1); opacity: .35`.
fn quiet(pixel: u32) -> u32 {
    let channel = |shift: u32| (pixel >> shift) & 0xff;
    let gray = (channel(16) * 2126 + channel(8) * 7152 + channel(0) * 722) / 10_000;

    ((channel(24) * 35 / 100) << 24) | (gray * 0x01_0101)
}

impl EmptyLayout {
    /// Посередине области `area`.
    pub fn new(pen: &Pen, area: Area) -> Self {
        let scale = pen.look.scale;
        let gap = pen.scaled(EMPTY_GAP);
        let (row, row_gap) = (scale.size(KEY_ROW), pen.scaled(KEY_ROW_GAP));
        let side = scale.size(QUIET_LOGO);
        let title_height = scale.line(Face::Title) as f32;
        let keys_height = EMPTY_KEYS.len() as f32 * (row as f32 + row_gap) - row_gap;
        let total = side as f32 + gap + title_height + gap + keys_height;
        let top = ((area.height as f32 - total) / 2.0).max(0.0);
        let center = area.width as f32 / 2.0;
        let logo = Rect {
            left: center - side as f32 / 2.0,
            top: top as i32,
            width: side as f32,
            height: side,
        };
        let mut y = top + side as f32 + gap;
        let title = pen.width(Face::Title, t(UiText::NoOpenFiles));
        let title = (center - title / 2.0, y as i32);
        y += title_height + gap;
        let widest = |widths: [f32; EMPTY_KEYS.len()]| widths.into_iter().fold(0.0, f32::max);
        let labels = widest(EMPTY_KEYS.map(|(_, label, _)| pen.width(Face::Body, label)));
        let keys = widest(EMPTY_KEYS.map(|(.., act)| pen.kbd_width(act)));
        let between = pen.scaled(KEY_COLUMN_GAP);
        let left = center - (labels + between + keys) / 2.0;
        let right = left + labels + between + keys;
        let pad = row_gap / 2.0;
        let rows = EMPTY_KEYS.map(|(_, label, act)| {
            let top = y as i32;
            y += row as f32 + row_gap;
            let rect = Rect {
                left: left - 2.0 * pad,
                top: top - pad as i32,
                width: right - left + 4.0 * pad,
                height: row + 2 * pad as usize,
            };

            (rect, top, label, act)
        });

        EmptyLayout {
            logo,
            title,
            rows,
            edges: (left, right),
        }
    }

    /// Действие кнопки под точкой области.
    pub fn under(&self, at: (f64, f64)) -> Option<KeyAction> {
        let row = self.rows.iter().find(|(rect, ..)| rect.contains(at));

        row.map(|(.., act)| *act)
    }

    /// `lit` - действие кнопки под указателем, `logo` - значок и не под указателем ли он.
    pub fn paint(&self, pen: &mut Pen, lit: Option<KeyAction>, logo: Option<(&Picture, bool)>) {
        let theme = &pen.look.theme;
        if let Some((picture, calm)) = logo {
            let side = self.logo.height;
            let mut pixels = shrink(picture, (side, side));
            if calm {
                pixels.iter_mut().for_each(|pixel| *pixel = quiet(*pixel));
            }
            pen.out.push(Item::Picture {
                pixels: pixels.into(),
                width: side,
                at: (self.logo.left as usize, self.logo.top as usize),
            });
        }
        pen.write(Face::Title, t(UiText::NoOpenFiles), self.title, theme.text);
        let tall = pen.look.scale.size(KEY_ROW);
        for (rect, top, label, act) in self.rows {
            let ghost = GhostButton {
                rect,
                radius: 4.0,
                surface: theme.background,
                hovered: lit == Some(act),
                is_on: false,
                disabled: false,
            };
            let color = pen.ghost(ghost, theme.muted);
            let at = (self.edges.0, pen.look.scale.centered(Face::Body, top, tall));
            pen.write(Face::Body, label, at, color);
            let left = self.edges.1 - pen.kbd_width(act);
            pen.kbd(act, (left, top, tall), None);
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn buttons_of_the_empty_editor_are_found_by_a_point() {
        let (mut out, fonts) = (crate::draw::DrawList::default(), crate::draw::Fonts::new());
        let pen = Pen {
            out: &mut out,
            look: &crate::draw::USUAL,
            fonts: &fonts,
        };
        let place = EmptyLayout::new(
            &pen,
            Area {
                left: 0,
                top: 0,
                width: 400,
                height: 300,
            },
        );
        let middle = |at: usize| {
            let rect = place.rows[at].0;
            let (x, y) = (
                rect.left + rect.width / 2.0,
                rect.top + rect.height as i32 / 2,
            );

            (f64::from(x), f64::from(y))
        };
        assert_eq!(place.under(middle(0)), Some(KeyAction::FindFile));
        assert_eq!(place.under(middle(1)), Some(KeyAction::FindProject));
        assert_eq!(place.under((1.0, 1.0)), None);
    }
}
