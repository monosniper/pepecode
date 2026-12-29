//! Пустой редактор проекта: приглушённый значок приложения, надпись "Нет открытых файлов" и кнопки
//! поиска с их сочетаниями.

use std::sync::Arc;

use super::{GhostButton, Painter};
use crate::{
    draw::{
        Face, Item, Line, PixelRect, Rect,
        parts::welcome::{EMPTY_GAP, EMPTY_KEYS, KEY_COLUMN_GAP, KEY_ROW, KEY_ROW_GAP, QUIET_LOGO},
    },
    keys::KeyAction,
    picture::{Picture, shrink},
    text::{UiText, t},
};

/// Места частей пустого редактора от угла его области. Того, что в тесную область не помещается, в
/// раскладке нет.
pub struct NoFilesLayout {
    pub logo: Option<Rect>,
    title: Option<(Arc<Line>, (f32, i32))>,
    /// Кнопки действий: место кнопки, верх строки в ней, подпись, действие.
    rows: Vec<(Rect, i32, UiText, KeyAction)>,
    /// Левый край подписей и правый край строк.
    edges: (f32, f32),
    /// Помещаются ли в строках клавиши.
    has_keys: bool,
}

/// Серая и на две трети прозрачная точка значка, как в макете: `filter: grayscale(1); opacity:
/// .35`.
fn pale_gray(pixel: u32) -> u32 {
    let channel = |shift: u32| (pixel >> shift) & 0xff;
    let gray = (channel(16) * 2126 + channel(8) * 7152 + channel(0) * 722) / 10_000;

    ((channel(24) * 35 / 100) << 24) | (gray * 0x01_0101)
}

impl NoFilesLayout {
    /// Раскладывает всё посередине области `area`.
    pub fn new(painter: &Painter, area: PixelRect) -> Self {
        let scale = painter.style.scale;
        let gap = painter.scaled(EMPTY_GAP);
        let (row_height, row_gap) = (scale.size(KEY_ROW), painter.scaled(KEY_ROW_GAP));
        let logo_side = scale.size(QUIET_LOGO);
        let title_height = scale.line(Face::Title) as f32;
        let (area_width, area_height) = (area.width as f32, area.height as f32);
        let keys_height = EMPTY_KEYS.len() as f32 * (row_height as f32 + row_gap) - row_gap;
        let text_height = title_height + gap + keys_height;
        let has_logo =
            logo_side as f32 + gap + text_height <= area_height && logo_side <= area.width;
        let logo_height = if has_logo {
            logo_side as f32 + gap
        } else {
            0.0
        };
        let top = ((area_height - logo_height - text_height) / 2.0).max(0.0);
        let center = area_width / 2.0;
        let logo = has_logo.then(|| Rect {
            left: center - logo_side as f32 / 2.0,
            top: top as i32,
            width: logo_side as f32,
            height: logo_side,
        });
        let mut next_top = top + logo_height;
        let title = (painter.fonts).fit(Face::Title, t(UiText::NoOpenFiles), area_width, scale);
        let title_at = (center - title.width() / 2.0, next_top as i32);
        let title = (next_top + title_height <= area_height).then_some((title, title_at));
        next_top += title_height + gap;
        let max_width = |widths: [f32; EMPTY_KEYS.len()]| widths.into_iter().fold(0.0, f32::max);
        let labels_width =
            max_width(EMPTY_KEYS.map(|(_, label, _)| painter.width(Face::Body, t(label))));
        let keys_width = max_width(EMPTY_KEYS.map(|(.., action)| painter.kbd_width(action)));
        let column_gap = painter.scaled(KEY_COLUMN_GAP);
        let padding = row_gap / 2.0;
        let max_row_width = (area_width - 4.0 * padding).max(0.0);
        let has_keys = labels_width + column_gap + keys_width <= max_row_width;
        let row_width = match has_keys {
            true => labels_width + column_gap + keys_width,
            false => labels_width.min(max_row_width),
        };
        let left = center - row_width / 2.0;
        let right = left + row_width;
        let rows = EMPTY_KEYS.map(|(_, label, action)| {
            let top = next_top as i32;
            next_top += row_height as f32 + row_gap;
            let rect = Rect {
                left: left - 2.0 * padding,
                top: top - padding as i32,
                width: right - left + 4.0 * padding,
                height: row_height + 2 * padding as usize,
            };

            (rect, top, label, action)
        });

        let fits_height = |rect: &Rect| rect.top + rect.height as i32 <= area.height as i32;

        NoFilesLayout {
            logo,
            title,
            rows: (rows.into_iter())
                .filter(|(rect, ..)| fits_height(rect))
                .collect(),
            edges: (left, right),
            has_keys,
        }
    }

    /// Действие кнопки под точкой области.
    pub fn under(&self, at: (f64, f64)) -> Option<KeyAction> {
        let row = self.rows.iter().find(|(rect, ..)| rect.contains(at));

        row.map(|(.., action)| *action)
    }

    /// Рисует пустой редактор. `hovered` - действие кнопки под указателем, `logo` - значок и
    /// рисовать ли его серым.
    pub fn paint(
        &self,
        painter: &mut Painter,
        hovered: Option<KeyAction>,
        logo: Option<(&Picture, bool)>,
    ) {
        let theme = &painter.style.theme;
        if let Some((rect, (picture, is_gray))) = self.logo.zip(logo) {
            let logo_side = rect.height;
            let mut pixels = shrink(picture, (logo_side, logo_side));
            if is_gray {
                pixels
                    .iter_mut()
                    .for_each(|pixel| *pixel = pale_gray(*pixel));
            }
            painter.out.push(Item::Picture {
                pixels: pixels.into(),
                width: logo_side,
                at: (rect.left as usize, rect.top as usize),
            });
        }
        if let Some((title, at)) = &self.title {
            painter.out.text(title, *at, theme.text);
        }
        let scale = painter.style.scale;
        let row_height = scale.size(KEY_ROW);
        for &(rect, top, label, action) in &self.rows {
            let ghost = GhostButton {
                rect,
                radius: 4.0,
                surface: theme.background,
                hovered: hovered == Some(action),
                is_on: false,
                disabled: false,
            };
            let color = painter.ghost(ghost, theme.muted);
            let at = (self.edges.0, scale.centered(Face::Body, top, row_height));
            let max_width = self.edges.1 - self.edges.0;
            let label = (painter.fonts).fit(Face::Body, t(label), max_width, scale);
            painter.out.text(&label, at, color);
            if self.has_keys {
                let left = self.edges.1 - painter.kbd_width(action);
                painter.kbd(action, (left, top, row_height), None);
            }
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn buttons_of_the_empty_editor_are_found_by_a_point() {
        let (mut out, fonts) = (crate::draw::DrawList::default(), crate::draw::Fonts::new());
        let painter = Painter {
            out: &mut out,
            style: &crate::draw::DEFAULT_STYLE,
            fonts: &fonts,
        };
        let layout = NoFilesLayout::new(
            &painter,
            PixelRect {
                left: 0,
                top: 0,
                width: 400,
                height: 300,
            },
        );
        let row_center = |row_index: usize| {
            let rect = layout.rows[row_index].0;
            let (x, y) = (
                rect.left + rect.width / 2.0,
                rect.top + rect.height as i32 / 2,
            );

            (f64::from(x), f64::from(y))
        };
        assert_eq!(layout.under(row_center(0)), Some(KeyAction::FindFile));
        assert_eq!(layout.under(row_center(1)), Some(KeyAction::FindProject));
        assert_eq!(layout.under((1.0, 1.0)), None);
    }
}
