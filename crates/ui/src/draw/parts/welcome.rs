//! Стартовый экран: значок и имя редактора, кнопка "Открыть директорию" и список недавних проектов.

use std::path::PathBuf;

use pepe_core::visible_path;

use super::{FilledButton, Painter, list::RowBackground};
use crate::{
    draw::{
        Face, Fit, Icon, Item, PixelRect, Rect,
        buttons::EmptyItem,
        parts::{
            button::FilledButtonKind,
            list::{ROW_BUTTON_ROOM, RowState, Surface},
        },
    },
    keys::KeyAction,
    picture::{Picture, shrink},
    text::{Phrase, UiText, shown, t},
};

/// Что на стартовом экране под указателем.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WelcomeSpot {
    /// Кнопка "Открыть директорию".
    Open,
    /// Строка недавнего проекта.
    Recent(usize),
    /// Крестик строки: убирает проект из недавних.
    Forget(usize),
}

/// Раскладка стартового экрана. Места отсчитываются от угла его области.
pub struct WelcomeLayout {
    /// Левый край текста колонки и верх экрана.
    origin: (f32, f32),
    button: Rect,
    /// Подложки тех строк недавних проектов, которые помещаются.
    rows: Vec<Rect>,
    /// Левый и правый край подложек строк.
    edges: (f32, f32),
}

impl WelcomeLayout {
    /// Раскладывает экран в области `rect`, если недавних проектов `recent_count`.
    pub fn new(painter: &Painter, rect: PixelRect, recent_count: usize) -> Self {
        let scale = painter.style.scale.ui;
        let (left, top) = origin(rect.width, scale);
        let width = painter.solid_width(BUTTON, (Some(Icon::Folder), t(OPEN), Some(OPEN_KEY)));
        let width = width.min(rect.width as f32 - left - SIDE * scale).max(1.0);
        let button = Rect {
            left,
            top: (top + BUTTON_TOP * scale) as i32,
            width,
            height: painter.style.scale.size(BUTTON),
        };
        let row_height = painter.style.scale.size(ROW);
        let edges_left = left - 8.0 * scale;
        let max_right = rect.width as f32 - (SIDE - 8.0) * scale;
        let edges = (
            edges_left,
            (edges_left + (COLUMN - 32.0) * scale).min(max_right),
        );
        let rows = (0..recent_count.min(welcome_fit(rect.height, scale)))
            .map(|index| Rect {
                left: edges.0,
                top: (top + ROWS_TOP * scale) as i32 + (index * row_height) as i32,
                width: edges.1 - edges.0,
                height: row_height,
            })
            .collect();

        WelcomeLayout {
            origin: (left, top),
            button,
            rows,
            edges,
        }
    }

    /// Сколько недавних проектов помещается на экране.
    pub fn fit(&self) -> usize {
        self.rows.len()
    }

    /// Место крестика строки с номером `index`, от угла области.
    pub fn forget_rect(&self, painter: &Painter, index: usize) -> Rect {
        self.forget_button(painter, self.rows[index])
    }

    /// Место крестика строки `row`.
    fn forget_button(&self, painter: &Painter, row: Rect) -> Rect {
        painter.row_button_at(row, self.edges.1 - 12.0 * painter.style.scale.ui)
    }

    pub fn under(&self, painter: &Painter, at: (f64, f64)) -> Option<WelcomeSpot> {
        if self.button.contains(at) {
            return Some(WelcomeSpot::Open);
        }
        let (index, row) = self
            .rows
            .iter()
            .enumerate()
            .find(|(_, row)| row.contains(at))?;
        match self.forget_button(painter, *row).contains(at) {
            true => Some(WelcomeSpot::Forget(index)),
            false => Some(WelcomeSpot::Recent(index)),
        }
    }

    /// Рисует стартовый экран. `recent` - недавние проекты (путь и подпись), `selected` - выбранная
    /// строка (ноль - кнопка), `hovered_spot` - что под указателем, `logo` - значок приложения,
    /// `version` - версия редактора.
    pub fn paint(
        &self,
        painter: &mut Painter,
        (recent, selected): (&[(PathBuf, String)], usize),
        hovered_spot: Option<WelcomeSpot>,
        logo: Option<&Picture>,
        version: &str,
    ) {
        let theme = painter.style.theme;
        let scale = painter.style.scale.ui;
        let (left, top) = self.origin;
        if let Some(picture) = logo {
            let logo_side = painter.style.scale.size(LOGO);
            painter.out.push(Item::Picture {
                pixels: shrink(picture, (logo_side, logo_side)).into(),
                width: logo_side,
                at: (left as usize, top as usize),
            });
        }
        let name_left = left + (LOGO + 12.0) * scale;
        let name_top = top as i32 + (16.0 * scale) as i32;
        let right = self.edges.1;
        let text_row = |face, left, top| ((left, right), top, painter.style.scale.line(face));
        let name = (Face::Display, "PepeCode");
        let name_row = text_row(name.0, name_left, name_top);
        painter.write_row(name, name_row, Fit::CutEnd, theme.text);
        let version = Phrase::Version(shown(version)).to_string();
        let version_top = top as i32 + (53.0 * scale) as i32;
        let version_row = text_row(Face::Small, name_left, version_top);
        painter.write_row((Face::Small, &version), version_row, Fit::CutEnd, theme.dim);
        painter.solid(FilledButton {
            rect: self.button,
            kind: FilledButtonKind::Primary,
            surface: theme.background,
            hovered: hovered_spot == Some(WelcomeSpot::Open),
            disabled: false,
            focus: selected == 0,
            icon: Some(Icon::Folder),
            label: t(OPEN),
            key: Some(OPEN_KEY),
        });
        if self.rows.is_empty() {
            return;
        }
        let heading_top = (top + HEADING_TOP * scale) as i32;
        let heading = t(UiText::RecentProjects);
        let hint = Phrase::OpenBy(shown(painter.style.keys.get(KeyAction::ListAccept))).to_string();
        let hint_top = heading_top + (2.0 * scale) as i32;
        let hint_row = (
            (left, right - 16.0 * scale),
            hint_top,
            painter.style.scale.line(Face::Caption),
        );
        let hint_left = painter.row_aside((Face::Caption, &hint), hint_row, theme.dim);
        let heading_row = (
            (left, hint_left - 8.0 * scale),
            heading_top,
            painter.style.scale.line(Face::Title),
        );
        painter.write_row((Face::Title, heading), heading_row, Fit::CutEnd, theme.text);
        for (index, (rect, (path, label))) in self.rows.iter().zip(recent).enumerate() {
            let row_state = match selected == index + 1 {
                true => RowState::Selected,
                false => RowState::Plain,
            };
            let is_hovered = hovered_spot == Some(WelcomeSpot::Recent(index));
            let is_forget_hovered = hovered_spot == Some(WelcomeSpot::Forget(index));
            let row_colors = painter.row(RowBackground {
                rect: *rect,
                mark: row_state,
                hovered: is_hovered,
                surface: Surface::Background,
            });
            if row_state == RowState::Selected || is_hovered || is_forget_hovered {
                let forget_button = self.forget_button(painter, *rect);
                painter.row_button(Icon::X, forget_button, (row_colors.fill, is_forget_hovered));
            }
            let name = match path.file_name() {
                Some(name) => visible_path(name).text,
                None => label.into(),
            };
            let text_right = left + self.edges.1 - self.edges.0 - (16.0 + ROW_BUTTON_ROOM) * scale;
            for (run, offset, color) in [
                ((Face::Strong, &*name), 7.0, theme.text),
                ((Face::Small, &**label), 29.0, row_colors.faint),
            ] {
                let line_top = rect.top + (offset * scale) as i32;
                let height = painter.style.scale.line(run.0);
                let row = ((left, text_right), line_top, height);
                painter.write_row(run, row, Fit::CutEnd, color);
            }
        }
    }
}

/// Размеры экрана при масштабе 1: колонка 680 с полями 24, отступ сверху 48, значок 88, кнопка 32
/// на 116 от верха, заголовок списка на 184, строки 52 на 218, поле снизу 24.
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
pub(crate) const OPEN: UiText = UiText::OpenFolder;
pub(crate) const OPEN_KEY: KeyAction = KeyAction::ProjectOpen;

/// Размеры пустого редактора при масштабе 1: значок 56, промежутки между значком, заголовком и
/// сочетаниями 16, строки сочетаний 18 через 8, колонки через 24.
pub(crate) const QUIET_LOGO: f32 = 56.0;
pub(crate) const EMPTY_GAP: f32 = 16.0;
pub(crate) const KEY_ROW: f32 = 18.0;
pub(crate) const KEY_ROW_GAP: f32 = 8.0;
pub(crate) const KEY_COLUMN_GAP: f32 = 24.0;
/// Строки пустого редактора по порядку: пункт, подпись и действие, сочетание которого показано.
pub(crate) const EMPTY_KEYS: [(EmptyItem, UiText, KeyAction); 2] = [
    (EmptyItem::File, UiText::FindFile, KeyAction::FindFile),
    (
        EmptyItem::Grep,
        UiText::ProjectSearch,
        KeyAction::FindProject,
    ),
];

/// Левый край текста колонки и верх экрана, если ширина области - `width`.
pub(crate) fn origin(width: usize, scale: f32) -> (f32, f32) {
    let column = (COLUMN * scale).min(width as f32);

    ((width as f32 - column) / 2.0 + SIDE * scale, TOP * scale)
}

/// Сколько недавних проектов помещается в области высотой `height`.
pub fn welcome_fit(height: usize, scale: f32) -> usize {
    let list_height = height as f32 - (TOP + ROWS_TOP + BOTTOM) * scale;

    (list_height / (ROW * scale)).max(0.0) as usize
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
        let layout = WelcomeLayout::new(&painter, rect, 7);
        assert_eq!(layout.fit(), 5);
        let (left, top) = origin(rect.width, 1.0);
        let spot_at = |x: f32, y: f32| layout.under(&painter, (f64::from(x), f64::from(y)));
        assert_eq!(
            spot_at(left + 10.0, top + BUTTON_TOP + 10.0),
            Some(WelcomeSpot::Open)
        );
        assert_eq!(spot_at(left + 600.0, top + BUTTON_TOP + 10.0), None);
        assert_eq!(
            spot_at(left + 10.0, top + ROWS_TOP + 5.0),
            Some(WelcomeSpot::Recent(0))
        );
        assert_eq!(
            spot_at(left + 300.0, top + ROWS_TOP + ROW + 5.0),
            Some(WelcomeSpot::Recent(1))
        );
        assert_eq!(spot_at(left + 10.0, top + ROWS_TOP + 5.0 * ROW + 5.0), None);
        let forget_button = layout.forget_button(&painter, layout.rows[1]);
        let button_center = (
            forget_button.left + forget_button.width / 2.0,
            forget_button.top as f32 + 5.0,
        );
        assert_eq!(
            spot_at(button_center.0, button_center.1),
            Some(WelcomeSpot::Forget(1))
        );
    }
}
