//! Пустой редактор проекта: приглушённый знак, "Нет открытых файлов", сочетания поиска.

use super::{Ghost, Pen};
use crate::{
    draw::base::{
        Rect,
        chrome::welcome::{
            EMPTY_GAP, EMPTY_KEYS, KEY_COLUMN_GAP, KEY_ROW, KEY_ROW_GAP, QUIET_LOGO,
        },
    },
    draw::{Area, Face, Item},
    keys::Act,
    picture::{Picture, shrink},
    text::{Text, t},
};

/// Места частей пустого редактора от угла его области.
pub struct EmptyPlace {
    pub logo: Rect,
    title: (f32, i32),
    /// Кнопки действий: место кнопки, верх строки в ней, подпись, действие.
    rows: [(Rect, i32, &'static str, Act); EMPTY_KEYS.len()],
    /// Левый край подписей и правый край клавиш.
    edges: (f32, f32),
}

/// Точки знака серыми и на треть видимыми, как в макете: `filter: grayscale(1); opacity: .35`.
fn quiet(pixel: u32) -> u32 {
    let channel = |shift: u32| (pixel >> shift) & 0xff;
    let gray = (channel(16) * 2126 + channel(8) * 7152 + channel(0) * 722) / 10_000;

    ((channel(24) * 35 / 100) << 24) | (gray * 0x01_0101)
}

impl EmptyPlace {
    /// Посередине области `area`.
    pub fn new(pen: &Pen, area: Area) -> Self {
        let scale = pen.look.scale;
        let gap = pen.ui(EMPTY_GAP);
        let (row, row_gap) = (scale.size(KEY_ROW), pen.ui(KEY_ROW_GAP));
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
        let title = pen.width(Face::Title, t(Text::NoOpenFiles));
        let title = (center - title / 2.0, y as i32);
        y += title_height + gap;
        let widest = |widths: [f32; EMPTY_KEYS.len()]| widths.into_iter().fold(0.0, f32::max);
        let labels = widest(EMPTY_KEYS.map(|(_, label, _)| pen.width(Face::Body, label)));
        let keys = widest(EMPTY_KEYS.map(|(.., act)| pen.kbd_width(act)));
        let between = pen.ui(KEY_COLUMN_GAP);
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

        EmptyPlace {
            logo,
            title,
            rows,
            edges: (left, right),
        }
    }

    /// Действие кнопки под точкой области.
    pub fn under(&self, at: (f64, f64)) -> Option<Act> {
        let row = self.rows.iter().find(|(rect, ..)| rect.contains(at));

        row.map(|(.., act)| *act)
    }

    /// `lit` - действие кнопки под указателем, `logo` - знак и не под указателем ли он.
    pub fn paint(&self, pen: &mut Pen, lit: Option<Act>, logo: Option<(&Picture, bool)>) {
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
        pen.write(Face::Title, t(Text::NoOpenFiles), self.title, theme.text);
        let tall = pen.look.scale.size(KEY_ROW);
        for (rect, top, label, act) in self.rows {
            let ghost = Ghost {
                rect,
                radius: 4.0,
                surface: theme.background,
                lit: lit == Some(act),
                on: false,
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
    use super::super::tests::{SIZE, same};
    use super::*;
    use crate::draw::base::{EmptyItem, Target};

    #[test]
    fn empty_editor_is_drawn_as_by_the_painter() {
        let picture = || Picture {
            width: 64,
            height: 64,
            pixels: (0..64 * 64u32)
                .map(|at| at.wrapping_mul(0x0103_0705) | 0x4000_0000)
                .collect(),
            frames: Vec::new(),
        };
        let icon = picture();
        let (width, height) = SIZE;
        let area = Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        for (hover, lit, calm) in [
            (Target::Nothing, None, true),
            (Target::Logo, None, false),
            (Target::Empty(EmptyItem::File), Some(Act::FindFile), true),
            (Target::Empty(EmptyItem::Grep), Some(Act::FindProject), true),
        ] {
            same(
                |painter, canvas, ui| {
                    painter.favicon(picture());
                    painter.hover(hover);
                    painter.empty_editor(canvas, ui);
                },
                |pen| EmptyPlace::new(pen, area).paint(pen, lit, Some((&icon, calm))),
            );
        }
    }

    #[test]
    fn buttons_of_the_empty_editor_are_found_by_a_point() {
        let (mut out, fonts) = (crate::draw::Display::default(), crate::draw::Fonts::new());
        let pen = Pen {
            out: &mut out,
            look: &crate::draw::USUAL,
            fonts: &fonts,
        };
        let place = EmptyPlace::new(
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
        assert_eq!(place.under(middle(0)), Some(Act::FindFile));
        assert_eq!(place.under(middle(1)), Some(Act::FindProject));
        assert_eq!(place.under((1.0, 1.0)), None);
    }
}
