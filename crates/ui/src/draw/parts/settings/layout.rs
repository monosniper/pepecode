//! Раскладка экрана настроек: части экрана, места строк раздела и их рамки, сетка плиток и
//! карточек, высота содержимого.

use crate::draw::{
    PixelRect,
    parts::settings::view::{
        ADD_ROW, BODY_SIDE, BODY_TOP, CARD_GAP, COLUMN, Card, Control, FILE_PATH, GROUP_GAP,
        GROUP_HEAD, HEADER_HEIGHT, MODAL, MODAL_MARGIN, NAV, NOTE, RULE, RULE_GAP, RULE_HEADS,
        RULE_PROBLEM, RULE_SWITCH, SELECT_ROW_HEIGHT, SETTING_ROW_HEIGHT, STYLE_CARD, SettingRow,
        THEME_CARD, TILE, TILE_GAP, TILE_WIDTH, TILES,
    },
};

/// Место строки раздела.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SettingRowLayout {
    /// Сдвиг от левого края содержимого.
    pub(crate) left: f32,
    pub(crate) width: f32,
    pub(crate) top: f32,
    pub(crate) height: f32,
    /// Для строки в рамке: первая ли она и последняя ли в своей рамке.
    pub(crate) frame_edges: Option<(bool, bool)>,
}

/// Части экрана в области шириной `width`.
#[derive(Clone, Copy)]
pub(crate) struct SettingsColumns {
    pub(crate) nav: f32,
    /// Левый край и ширина содержимого и его верх, под шапкой.
    pub(crate) left: f32,
    pub(crate) column: f32,
    pub(crate) body: f32,
}

/// Место экрана настроек посередине окна размером `width` на `height`.
pub fn settings_area((width, height): (usize, usize), scale: f32) -> PixelRect {
    let margins = 2.0 * MODAL_MARGIN * scale;
    let fit_size = |max_size: f32, window_size: usize| {
        (max_size * scale)
            .min(window_size as f32 - margins)
            .max(0.0) as usize
    };
    let (area_width, area_height) = (fit_size(MODAL.0, width), fit_size(MODAL.1, height));

    PixelRect {
        left: (width - area_width) / 2,
        top: (height - area_height) / 2,
        width: area_width,
        height: area_height,
    }
}

pub(crate) fn settings_columns(width: usize, scale: f32) -> SettingsColumns {
    let nav_width = (NAV * scale).min(width as f32 * 0.35);
    let padding = BODY_SIDE * scale;
    let column_width = (width as f32 - nav_width - 2.0 * padding).max(0.0);

    SettingsColumns {
        nav: nav_width,
        left: nav_width + padding,
        column: column_width,
        body: HEADER_HEIGHT * scale,
    }
}

pub(crate) fn has_frame(control: &Control) -> bool {
    !matches!(
        control,
        Control::Group
            | Control::Note
            | Control::Cards(..)
            | Control::Tile(_)
            | Control::RuleSwitch(_)
            | Control::RuleHeads
            | Control::Rule(_)
            | Control::AddRow
            | Control::FilePath(_)
    )
}

/// Строка группы правил: по ширине она как строки в рамке.
fn is_rule_group(control: &Control) -> bool {
    matches!(
        control,
        Control::RuleSwitch(_)
            | Control::RuleHeads
            | Control::Rule(_)
            | Control::AddRow
            | Control::FilePath(_)
    )
}

/// Сколько плиток в ряду и какой ширины плитка в содержимом шириной `column`.
pub(crate) fn tile_grid(column: f32, scale: f32) -> (usize, f32) {
    let (min_width, max_width) = (TILE_WIDTH.0 * scale, TILE_WIDTH.1 * scale);
    let gap = TILE_GAP.0 * scale;
    let per_row = (((column + gap) / (min_width + gap)).floor() as usize).clamp(1, TILES);
    let width = ((column - (per_row - 1) as f32 * gap) / per_row as f32).clamp(0.0, max_width);

    (per_row, width)
}

/// Сколько карточек в ряду и какого размера карточка в содержимом шириной `column`.
pub(crate) fn card_grid(cards: &[Card], column: f32, scale: f32) -> (usize, (f32, f32)) {
    let (width, height) = match cards.first().is_some_and(|card| card.code) {
        true => STYLE_CARD,
        false => THEME_CARD,
    };
    let (width, height, gap) = (width * scale, height * scale, CARD_GAP * scale);
    let width = width.min(column);
    let per_row = (((column + gap) / (width + gap)).floor() as usize).max(1);

    (per_row, (width, height))
}

/// Места строк `rows` в содержимом шириной `column`, считая от его верха, и высота всего
/// содержимого.
pub(crate) fn setting_row_layouts<A>(
    rows: &[SettingRow<A>],
    column: f32,
    scale: f32,
) -> (Vec<SettingRowLayout>, f32) {
    let mut top = BODY_TOP * scale;
    let mut layouts = Vec::with_capacity(rows.len());
    let (per_row, tile_width) = tile_grid(column, scale);
    // Номер первой плитки в текущей сетке и верх этой сетки.
    let mut tiles_start = (0, 0.0);
    for (index, row) in rows.iter().enumerate() {
        if let Control::Tile(_) = row.control {
            let follows_tile = index > 0 && matches!(rows[index - 1].control, Control::Tile(_));
            if !follows_tile {
                tiles_start = (index, top);
            }
            let tile_index = index - tiles_start.0;
            let tile_row = (tile_index / per_row) as f32;
            let layout = SettingRowLayout {
                left: (tile_index % per_row) as f32 * (tile_width + TILE_GAP.0 * scale),
                width: tile_width,
                top: tiles_start.1 + tile_row * (TILE + TILE_GAP.1) * scale,
                height: TILE * scale,
                frame_edges: None,
            };
            top = layout.top + layout.height;
            layouts.push(layout);
            continue;
        }
        let is_framed = has_frame(&row.control);
        let was_framed = index
            .checked_sub(1)
            .map(|previous| has_frame(&rows[previous].control));
        let is_next_framed = rows.get(index + 1).map(|next| has_frame(&next.control));
        if matches!(row.control, Control::Group | Control::RuleSwitch(_)) && index > 0 {
            top += GROUP_GAP * scale;
        }
        let height = match &row.control {
            Control::Group => GROUP_HEAD * scale,
            Control::Note => NOTE * scale,
            Control::Cards(cards, _) => {
                let (per_row, (_, card_height)) = card_grid(cards, column, scale);
                let card_rows = cards.len().div_ceil(per_row).max(1);
                card_rows as f32 * card_height + (card_rows - 1) as f32 * CARD_GAP * scale
            }
            Control::Select(_) => SELECT_ROW_HEIGHT * scale,
            Control::RuleSwitch(_) => RULE_SWITCH * scale,
            Control::RuleHeads => RULE_HEADS * scale,
            Control::Rule(rule) => {
                let problem = rule.problem.as_ref().map_or(0.0, |_| RULE_PROBLEM);

                (RULE + problem + RULE_GAP) * scale
            }
            Control::AddRow => ADD_ROW * scale,
            Control::FilePath(_) => FILE_PATH * scale,
            _ => SETTING_ROW_HEIGHT * scale,
        };
        // Пояснение, которое стоит под рамкой или сеткой плиток, отходит от неё.
        let is_after_tile = index > 0 && matches!(rows[index - 1].control, Control::Tile(_));
        let is_after_button = index > 0 && matches!(rows[index - 1].control, Control::AddRow);
        if matches!(row.control, Control::Note)
            && (was_framed == Some(true) || is_after_tile || is_after_button)
        {
            top += 8.0 * scale;
        }
        let width = match is_framed {
            true => column.min(COLUMN * scale),
            false if is_rule_group(&row.control) => column.min(COLUMN * scale),
            false => column,
        };
        layouts.push(SettingRowLayout {
            left: 0.0,
            width,
            top,
            height,
            frame_edges: is_framed
                .then_some((was_framed != Some(true), is_next_framed != Some(true))),
        });
        top += height;
    }

    (layouts, top + BODY_TOP * scale)
}

#[cfg(test)]
mod tests {
    use super::super::view::tests::row;
    use super::*;

    #[test]
    fn rows_are_framed_in_runs_and_groups_keep_their_gap() {
        let rows = [
            row(Control::Group),
            row(Control::Toggle(true)),
            row(Control::Toggle(false)),
            row(Control::Note),
            row(Control::Group),
            row(Control::Button("Открыть".into())),
        ];
        let (layouts, total_height) = setting_row_layouts(&rows, 760.0, 1.0);
        assert_eq!(layouts[1].frame_edges, Some((true, false)));
        assert_eq!(layouts[2].frame_edges, Some((false, true)));
        assert_eq!(layouts[5].frame_edges, Some((true, true)));
        assert_eq!(layouts[2].top, layouts[1].top + SETTING_ROW_HEIGHT);
        assert_eq!(layouts[4].top, layouts[3].top + NOTE + GROUP_GAP);
        assert_eq!(total_height, layouts[5].top + SETTING_ROW_HEIGHT + BODY_TOP);
    }
}
