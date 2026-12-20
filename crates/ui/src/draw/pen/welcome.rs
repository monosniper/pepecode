//! Стартовый экран: знак и имя, кнопка "Открыть папку", недавние проекты строками.

use std::path::PathBuf;

use super::{Pen, Solid, list::Row};
use crate::{
    draw::base::{
        Rect,
        chrome::welcome::{
            BUTTON, BUTTON_TOP, COLUMN, HEADING_TOP, LOGO, OPEN, OPEN_KEY, ROW, ROWS_TOP, SIDE,
            origin, welcome_fit,
        },
        kit::{Fill, ListSurface, Mark, ROW_BUTTON_ROOM},
    },
    draw::{Area, Face, Icon, Item},
    keys::Act,
    picture::{Picture, shrink},
    text::{Phrase, Text, t},
};

/// Место на стартовом экране.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// Кнопка "Открыть папку".
    Open,
    /// Строка недавнего проекта.
    Recent(usize),
    /// Крестик строки: убрать из недавних.
    Forget(usize),
}

/// Места частей стартового экрана от угла его области.
pub struct WelcomePlace {
    /// Левый край текста колонки и верх экрана.
    origin: (f32, f32),
    button: Rect,
    /// Подложки строк недавних, сколько их видно.
    rows: Vec<Rect>,
    /// Края подложек строк.
    edges: (f32, f32),
}

impl WelcomePlace {
    /// В области `area` с `recent` недавними проектами.
    pub fn new(pen: &Pen, area: Area, recent: usize) -> Self {
        let scale = pen.look.scale.ui;
        let (left, top) = origin(area.width, scale);
        let width = pen.solid_width(BUTTON, (Some(Icon::Folder), OPEN, Some(OPEN_KEY)));
        let button = Rect {
            left,
            top: (top + BUTTON_TOP * scale) as i32,
            width,
            height: pen.look.scale.size(BUTTON),
        };
        let row = pen.look.scale.size(ROW);
        let edges = (
            left - 8.0 * scale,
            left - 8.0 * scale + (COLUMN - 32.0) * scale,
        );
        let rows = (0..recent.min(welcome_fit(area.height, scale)))
            .map(|index| Rect {
                left: edges.0,
                top: (top + ROWS_TOP * scale) as i32 + (index * row) as i32,
                width: edges.1 - edges.0,
                height: row,
            })
            .collect();

        WelcomePlace {
            origin: (left, top),
            button,
            rows,
            edges,
        }
    }

    /// Сколько недавних видно.
    pub fn fit(&self) -> usize {
        self.rows.len()
    }

    /// Место крестика строки `row`.
    fn cross(&self, pen: &Pen, row: Rect) -> Rect {
        pen.row_button_at(row, self.edges.1 - 12.0 * pen.look.scale.ui)
    }

    /// Что под точкой области.
    pub fn under(&self, pen: &Pen, at: (f64, f64)) -> Option<Spot> {
        if self.button.contains(at) {
            return Some(Spot::Open);
        }
        let (index, row) = self
            .rows
            .iter()
            .enumerate()
            .find(|(_, row)| row.contains(at))?;
        match self.cross(pen, *row).contains(at) {
            true => Some(Spot::Forget(index)),
            false => Some(Spot::Recent(index)),
        }
    }

    /// Недавние `recent` (путь и подпись), выбрана строка `picked` (ноль - кнопка), под
    /// указателем `hot`; `logo` - значок приложения.
    pub fn paint(
        &self,
        pen: &mut Pen,
        (recent, picked): (&[(PathBuf, String)], usize),
        hot: Option<Spot>,
        logo: Option<&Picture>,
    ) {
        let theme = pen.look.theme;
        let scale = pen.look.scale.ui;
        let (left, top) = self.origin;
        if let Some(picture) = logo {
            let side = pen.look.scale.size(LOGO);
            pen.out.push(Item::Picture {
                pixels: shrink(picture, (side, side)).into(),
                width: side,
                at: (left as usize, top as usize),
            });
        }
        let name_left = left + (LOGO + 12.0) * scale;
        let name_top = top as i32 + (17.0 * scale) as i32;
        pen.write(Face::Display, "PepeCode", (name_left, name_top), theme.text);
        let version = Phrase::Version(env!("CARGO_PKG_VERSION")).to_string();
        let version_top = top as i32 + (53.0 * scale) as i32;
        pen.write(Face::Small, &version, (name_left, version_top), theme.dim);
        pen.solid(Solid {
            rect: self.button,
            kind: Fill::Primary,
            surface: theme.background,
            lit: hot == Some(Spot::Open),
            disabled: false,
            focus: picked == 0,
            sign: Some(Icon::Folder),
            label: OPEN,
            key: Some(OPEN_KEY),
        });
        if self.rows.is_empty() {
            return;
        }
        let heading_top = (top + HEADING_TOP * scale) as i32;
        let heading = t(Text::RecentProjects);
        pen.write(Face::Title, heading, (left, heading_top), theme.text);
        let hint = Phrase::OpenBy(&pen.look.keys.get(Act::ListAccept)).to_string();
        let right = left + (COLUMN - 2.0 * SIDE) * scale;
        let hint_left = right - pen.width(Face::Caption, &hint);
        let hint_top = heading_top + (2.0 * scale) as i32;
        pen.write(Face::Caption, &hint, (hint_left, hint_top), theme.dim);
        for (index, (rect, (path, label))) in self.rows.iter().zip(recent).enumerate() {
            let mark = match picked == index + 1 {
                true => Mark::Picked,
                false => Mark::Plain,
            };
            let lit = hot == Some(Spot::Recent(index));
            let crossed = hot == Some(Spot::Forget(index));
            let ink = pen.row(Row {
                rect: *rect,
                mark,
                lit,
                under: ListSurface::Ground,
            });
            if mark == Mark::Picked || lit || crossed {
                let cross = self.cross(pen, *rect);
                pen.row_button(Icon::X, cross, (ink.fill, crossed));
            }
            let name = path
                .file_name()
                .map_or_else(|| label.clone(), |name| name.to_string_lossy().into_owned());
            let room = self.edges.1 - self.edges.0 - (16.0 + ROW_BUTTON_ROOM) * scale;
            let y = rect.top;
            let name = pen.fonts.fit(Face::Strong, &name, room, pen.look.scale);
            pen.out
                .text(&name, (left, y + (7.0 * scale) as i32), theme.text);
            let label = pen.fonts.fit(Face::Small, label, room, pen.look.scale);
            pen.out
                .text(&label, (left, y + (29.0 * scale) as i32), ink.faint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::same_in;
    use super::*;
    use crate::draw::base::{Target, WelcomeSpot};

    #[test]
    fn welcome_is_drawn_as_by_the_painter() {
        let picture = || Picture {
            width: 64,
            height: 64,
            pixels: (0..64 * 64u32)
                .map(|at| at.wrapping_mul(0x0103_0705) | 0x4000_0000)
                .collect(),
            frames: Vec::new(),
        };
        let icon = picture();
        let recent: Vec<(PathBuf, String)> = (0..3)
            .map(|index| (format!("/p/проект {index}").into(), format!("~/{index}")))
            .collect();
        let size = (900, 600);
        let area = Area {
            left: 0,
            top: 0,
            width: size.0,
            height: size.1,
        };
        for (hover, hot, picked) in [
            (Target::Nothing, None, 0),
            (Target::Welcome(WelcomeSpot::Open), Some(Spot::Open), 2),
            (
                Target::Welcome(WelcomeSpot::Recent(1)),
                Some(Spot::Recent(1)),
                0,
            ),
            (
                Target::Welcome(WelcomeSpot::Forget(2)),
                Some(Spot::Forget(2)),
                1,
            ),
        ] {
            same_in(
                size,
                |painter, canvas, ui| {
                    painter.favicon(picture());
                    painter.hover(hover);
                    painter.welcome(canvas, ui, &recent, picked);
                },
                |pen| {
                    let place = WelcomePlace::new(pen, area, recent.len());
                    place.paint(pen, (&recent, picked), hot, Some(&icon));
                },
            );
        }
    }

    #[test]
    fn parts_of_the_welcome_are_found_by_a_point() {
        let (mut out, fonts) = (crate::draw::Display::default(), crate::draw::Fonts::new());
        let pen = Pen {
            out: &mut out,
            look: &crate::draw::USUAL,
            fonts: &fonts,
        };
        let area = Area {
            left: 0,
            top: 0,
            width: 1150,
            height: 600,
        };
        let place = WelcomePlace::new(&pen, area, 7);
        assert_eq!(place.fit(), 5);
        let (left, top) = origin(area.width, 1.0);
        let at = |x: f32, y: f32| place.under(&pen, (f64::from(x), f64::from(y)));
        assert_eq!(at(left + 10.0, top + BUTTON_TOP + 10.0), Some(Spot::Open));
        assert_eq!(at(left + 600.0, top + BUTTON_TOP + 10.0), None);
        assert_eq!(at(left + 10.0, top + ROWS_TOP + 5.0), Some(Spot::Recent(0)));
        assert_eq!(
            at(left + 300.0, top + ROWS_TOP + ROW + 5.0),
            Some(Spot::Recent(1))
        );
        assert_eq!(at(left + 10.0, top + ROWS_TOP + 5.0 * ROW + 5.0), None);
        let cross = place.cross(&pen, place.rows[1]);
        let middle = (cross.left + cross.width / 2.0, cross.top as f32 + 5.0);
        assert_eq!(at(middle.0, middle.1), Some(Spot::Forget(1)));
    }
}
