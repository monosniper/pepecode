//! Стартовый экран: значок и имя, кнопка "Открыть папку", недавние проекты строками.

use std::path::PathBuf;

use super::{FilledButton, Painter, list::RowBackground};
use crate::{
    draw::{
        Face, Icon, Item, PixelRect, Rect,
        buttons::EmptyItem,
        parts::{
            button::FilledButtonKind,
            list::{ROW_BUTTON_ROOM, RowState, Surface},
        },
    },
    keys::KeyAction,
    picture::{Picture, shrink},
    text::{Phrase, UiText, t},
};

/// Место на стартовом экране.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WelcomeSpot {
    /// Кнопка "Открыть папку".
    Open,
    /// Строка недавнего проекта.
    Recent(usize),
    /// Крестик строки: убрать из недавних.
    Forget(usize),
}

/// Места частей стартового экрана от угла его области.
pub struct WelcomeLayout {
    /// Левый край текста колонки и верх экрана.
    origin: (f32, f32),
    button: Rect,
    /// Подложки строк недавних, сколько их видно.
    rows: Vec<Rect>,
    /// Края подложек строк.
    edges: (f32, f32),
}

impl WelcomeLayout {
    /// В области `rect` с `recent` недавними проектами.
    pub fn new(painter: &Painter, rect: PixelRect, recent: usize) -> Self {
        let scale = painter.style.scale.ui;
        let (left, top) = origin(rect.width, scale);
        let width = painter.solid_width(BUTTON, (Some(Icon::Folder), OPEN, Some(OPEN_KEY)));
        let button = Rect {
            left,
            top: (top + BUTTON_TOP * scale) as i32,
            width,
            height: painter.style.scale.size(BUTTON),
        };
        let row = painter.style.scale.size(ROW);
        let edges = (
            left - 8.0 * scale,
            left - 8.0 * scale + (COLUMN - 32.0) * scale,
        );
        let rows = (0..recent.min(welcome_fit(rect.height, scale)))
            .map(|index| Rect {
                left: edges.0,
                top: (top + ROWS_TOP * scale) as i32 + (index * row) as i32,
                width: edges.1 - edges.0,
                height: row,
            })
            .collect();

        WelcomeLayout {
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
    fn cross(&self, painter: &Painter, row: Rect) -> Rect {
        painter.row_button_at(row, self.edges.1 - 12.0 * painter.style.scale.ui)
    }

    /// Что под точкой области.
    pub fn under(&self, painter: &Painter, at: (f64, f64)) -> Option<WelcomeSpot> {
        if self.button.contains(at) {
            return Some(WelcomeSpot::Open);
        }
        let (index, row) = self
            .rows
            .iter()
            .enumerate()
            .find(|(_, row)| row.contains(at))?;
        match self.cross(painter, *row).contains(at) {
            true => Some(WelcomeSpot::Forget(index)),
            false => Some(WelcomeSpot::Recent(index)),
        }
    }

    /// Недавние `recent` (путь и подпись), выбрана строка `selected` (ноль - кнопка), под
    /// указателем `hovered_spot`; `logo` - значок приложения.
    pub fn paint(
        &self,
        painter: &mut Painter,
        (recent, selected): (&[(PathBuf, String)], usize),
        hovered_spot: Option<WelcomeSpot>,
        logo: Option<&Picture>,
    ) {
        let theme = painter.style.theme;
        let scale = painter.style.scale.ui;
        let (left, top) = self.origin;
        if let Some(picture) = logo {
            let side = painter.style.scale.size(LOGO);
            painter.out.push(Item::Picture {
                pixels: shrink(picture, (side, side)).into(),
                width: side,
                at: (left as usize, top as usize),
            });
        }
        let name_left = left + (LOGO + 12.0) * scale;
        let name_top = top as i32 + (17.0 * scale) as i32;
        painter.write(Face::Display, "PepeCode", (name_left, name_top), theme.text);
        let version = Phrase::Version(env!("CARGO_PKG_VERSION")).to_string();
        let version_top = top as i32 + (53.0 * scale) as i32;
        painter.write(Face::Small, &version, (name_left, version_top), theme.dim);
        painter.solid(FilledButton {
            rect: self.button,
            kind: FilledButtonKind::Primary,
            surface: theme.background,
            hovered: hovered_spot == Some(WelcomeSpot::Open),
            disabled: false,
            focus: selected == 0,
            icon: Some(Icon::Folder),
            label: OPEN,
            key: Some(OPEN_KEY),
        });
        if self.rows.is_empty() {
            return;
        }
        let heading_top = (top + HEADING_TOP * scale) as i32;
        let heading = t(UiText::RecentProjects);
        painter.write(Face::Title, heading, (left, heading_top), theme.text);
        let hint = Phrase::OpenBy(&painter.style.keys.get(KeyAction::ListAccept)).to_string();
        let right = left + (COLUMN - 2.0 * SIDE) * scale;
        let hint_left = right - painter.width(Face::Caption, &hint);
        let hint_top = heading_top + (2.0 * scale) as i32;
        painter.write(Face::Caption, &hint, (hint_left, hint_top), theme.dim);
        for (index, (rect, (path, label))) in self.rows.iter().zip(recent).enumerate() {
            let mark = match selected == index + 1 {
                true => RowState::Selected,
                false => RowState::Plain,
            };
            let hovered = hovered_spot == Some(WelcomeSpot::Recent(index));
            let crossed = hovered_spot == Some(WelcomeSpot::Forget(index));
            let ink = painter.row(RowBackground {
                rect: *rect,
                mark,
                hovered,
                surface: Surface::Background,
            });
            if mark == RowState::Selected || hovered || crossed {
                let cross = self.cross(painter, *rect);
                painter.row_button(Icon::X, cross, (ink.fill, crossed));
            }
            let name = path
                .file_name()
                .map_or_else(|| label.clone(), |name| name.to_string_lossy().into_owned());
            let room = self.edges.1 - self.edges.0 - (16.0 + ROW_BUTTON_ROOM) * scale;
            let y = rect.top;
            let name = painter
                .fonts
                .fit(Face::Strong, &name, room, painter.style.scale);
            painter
                .out
                .text(&name, (left, y + (7.0 * scale) as i32), theme.text);
            let label = painter
                .fonts
                .fit(Face::Small, label, room, painter.style.scale);
            painter
                .out
                .text(&label, (left, y + (29.0 * scale) as i32), ink.faint);
        }
    }
}

/// Размеры доски при масштабе 1: колонка 680 с полями 24, отступ сверху 48, значок 88, кнопка
/// 32 через 116 от верха, заголовок списка через 184, строки 52 через 218 (поиска проекта
/// нет), поле снизу 24.
pub(crate) const COLUMN: f32 = 680.0;
pub(crate) const SIDE: f32 = 24.0;
pub(crate) const TOP: f32 = 48.0;
pub(crate) const LOGO: f32 = 88.0;
pub(crate) const BUTTON_TOP: f32 = 116.0;
pub(crate) const BUTTON: f32 = 32.0;
pub(crate) const HEADING_TOP: f32 = 184.0;
pub(crate) const ROWS_TOP: f32 = 218.0;
pub(crate) const ROW: f32 = 52.0;
pub(crate) const BOTTOM: f32 = 24.0;
pub(crate) const OPEN: &str = t(UiText::OpenFolder);
pub(crate) const OPEN_KEY: KeyAction = KeyAction::ProjectOpen;

/// Пустой редактор при масштабе 1: значок 56, промежутки между значком, заголовком и сочетаниями
/// 16, строки сочетаний 18 через 8, колонки через 24.
pub(crate) const QUIET_LOGO: f32 = 56.0;
pub(crate) const EMPTY_GAP: f32 = 16.0;
pub(crate) const KEY_ROW: f32 = 18.0;
pub(crate) const KEY_ROW_GAP: f32 = 8.0;
pub(crate) const KEY_COLUMN_GAP: f32 = 24.0;
/// Сочетания пустого редактора по порядку: пункт, подпись и клавиши.
pub(crate) const EMPTY_KEYS: [(EmptyItem, &str, KeyAction); 2] = [
    (EmptyItem::File, t(UiText::FindFile), KeyAction::FindFile),
    (
        EmptyItem::Grep,
        t(UiText::ProjectSearch),
        KeyAction::FindProject,
    ),
];

/// Левый край текста колонки и верх экрана в области шириной `width`.
pub(crate) fn origin(width: usize, scale: f32) -> (f32, f32) {
    let column = (COLUMN * scale).min(width as f32);

    ((width as f32 - column) / 2.0 + SIDE * scale, TOP * scale)
}

/// Сколько недавних проектов помещается в области высотой `height`.
pub fn welcome_fit(height: usize, scale: f32) -> usize {
    let room = height as f32 - (TOP + ROWS_TOP + BOTTOM) * scale;

    (room / (ROW * scale)).max(0.0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_of_the_welcome_are_found_by_a_point() {
        let (mut out, fonts) = (crate::draw::DrawList::default(), crate::draw::Fonts::new());
        let painter = Painter {
            out: &mut out,
            style: &crate::draw::DEFAULT_STYLE,
            fonts: &fonts,
        };
        let rect = PixelRect {
            left: 0,
            top: 0,
            width: 1150,
            height: 600,
        };
        let place = WelcomeLayout::new(&painter, rect, 7);
        assert_eq!(place.fit(), 5);
        let (left, top) = origin(rect.width, 1.0);
        let at = |x: f32, y: f32| place.under(&painter, (f64::from(x), f64::from(y)));
        assert_eq!(
            at(left + 10.0, top + BUTTON_TOP + 10.0),
            Some(WelcomeSpot::Open)
        );
        assert_eq!(at(left + 600.0, top + BUTTON_TOP + 10.0), None);
        assert_eq!(
            at(left + 10.0, top + ROWS_TOP + 5.0),
            Some(WelcomeSpot::Recent(0))
        );
        assert_eq!(
            at(left + 300.0, top + ROWS_TOP + ROW + 5.0),
            Some(WelcomeSpot::Recent(1))
        );
        assert_eq!(at(left + 10.0, top + ROWS_TOP + 5.0 * ROW + 5.0), None);
        let cross = place.cross(&painter, place.rows[1]);
        let middle = (cross.left + cross.width / 2.0, cross.top as f32 + 5.0);
        assert_eq!(at(middle.0, middle.1), Some(WelcomeSpot::Forget(1)));
    }
}
