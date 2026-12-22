//! Раскладка строк раздела: части экрана, рамки строк, сетка плиток и карточек, высота содержимого.

use crate::draw::{
    PixelRect,
    parts::settings::view::{
        BODY_SIDE, BODY_TOP, CARD_GAP, COLUMN, Card, Control, GROUP_GAP, GROUP_HEAD, HEADER_HEIGHT,
        MODAL, MODAL_MARGIN, NAV, NOTE, SETTING_ROW_HEIGHT, STYLE_CARD, SettingRow, THEME_CARD,
        TILE, TILE_GAP, TILE_WIDTH, TILES,
    },
};

/// Место части экрана: где строка раздела и что в ней.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SettingRowLayout {
    /// Сдвиг от левого края содержимого.
    pub(crate) left: f32,
    pub(crate) width: f32,
    pub(crate) top: f32,
    pub(crate) height: f32,
    /// Строка в рамке: первая и последняя в своей рамке.
    pub(crate) framed: Option<(bool, bool)>,
}

/// Части экрана в области шириной `width`.
#[derive(Clone, Copy)]
pub(crate) struct SettingsColumns {
    pub(crate) nav: f32,
    /// Левый край и ширина содержимого, верх содержимого (под шапкой).
    pub(crate) left: f32,
    pub(crate) column: f32,
    pub(crate) body: f32,
}

/// Место экрана настроек в окне размером `width` на `height`: посередине.
pub fn settings_area((width, height): (usize, usize), scale: f32) -> PixelRect {
    let margin = 2.0 * MODAL_MARGIN * scale;
    let fit = |most: f32, room: usize| (most * scale).min(room as f32 - margin).max(0.0) as usize;
    let (inner_width, inner_height) = (fit(MODAL.0, width), fit(MODAL.1, height));

    PixelRect {
        left: (width - inner_width) / 2,
        top: (height - inner_height) / 2,
        width: inner_width,
        height: inner_height,
    }
}

pub(crate) fn settings_columns(width: usize, scale: f32) -> SettingsColumns {
    let nav = (NAV * scale).min(width as f32 * 0.35);
    let side = BODY_SIDE * scale;
    let column = (width as f32 - nav - 2.0 * side).max(0.0);

    SettingsColumns {
        nav,
        left: nav + side,
        column,
        body: HEADER_HEIGHT * scale,
    }
}

pub(crate) fn framed(control: &Control) -> bool {
    !matches!(
        control,
        Control::Group | Control::Note | Control::Cards(..) | Control::Tile(_)
    )
}

/// Колонок сетки пунктов и ширина пункта в содержимом шириной `column`.
pub(crate) fn tiles(column: f32, scale: f32) -> (usize, f32) {
    let (least, most) = (TILE_WIDTH.0 * scale, TILE_WIDTH.1 * scale);
    let gap = TILE_GAP.0 * scale;
    let per = (((column + gap) / (least + gap)).floor() as usize).clamp(1, TILES);
    let width = ((column - (per - 1) as f32 * gap) / per as f32).clamp(0.0, most);

    (per, width)
}

/// Карточек в ряду и размер карточки для колонки шириной `column`.
pub(crate) fn grid(cards: &[Card], column: f32, scale: f32) -> (usize, (f32, f32)) {
    let (width, height) = match cards.first().is_some_and(|card| card.code) {
        true => STYLE_CARD,
        false => THEME_CARD,
    };
    let (width, height, gap) = (width * scale, height * scale, CARD_GAP * scale);
    let per = (((column + gap) / (width + gap)).floor() as usize).max(1);

    (per, (width, height))
}

/// Места строк `rows` в содержимом шириной `column` от его верха и высота всего содержимого.
pub(crate) fn setting_row_layouts<A>(
    rows: &[SettingRow<A>],
    column: f32,
    scale: f32,
) -> (Vec<SettingRowLayout>, f32) {
    let mut top = BODY_TOP * scale;
    let mut placed = Vec::with_capacity(rows.len());
    let (per, tile) = tiles(column, scale);
    // Первый пункт идущей сетки и её верх.
    let mut run = (0, 0.0);
    for (index, row) in rows.iter().enumerate() {
        if let Control::Tile(_) = row.control {
            let after_tile = index > 0 && matches!(rows[index - 1].control, Control::Tile(_));
            if !after_tile {
                run = (index, top);
            }
            let at = index - run.0;
            let line = (at / per) as f32;
            let place = SettingRowLayout {
                left: (at % per) as f32 * (tile + TILE_GAP.0 * scale),
                width: tile,
                top: run.1 + line * (TILE + TILE_GAP.1) * scale,
                height: TILE * scale,
                framed: None,
            };
            top = place.top + place.height;
            placed.push(place);
            continue;
        }
        let framed_here = framed(&row.control);
        let before = index.checked_sub(1).map(|at| framed(&rows[at].control));
        let after = rows.get(index + 1).map(|next| framed(&next.control));
        if matches!(row.control, Control::Group) && index > 0 {
            top += GROUP_GAP * scale;
        }
        let height = match &row.control {
            Control::Group => GROUP_HEAD * scale,
            Control::Note => NOTE * scale,
            Control::Cards(cards, _) => {
                let (per, (_, tall)) = grid(cards, column, scale);
                let lines = cards.len().div_ceil(per).max(1);
                lines as f32 * tall + (lines - 1) as f32 * CARD_GAP * scale
            }
            _ => SETTING_ROW_HEIGHT * scale,
        };
        // Пояснение под рамкой или сеткой отходит от неё.
        let under = index > 0 && matches!(rows[index - 1].control, Control::Tile(_));
        if matches!(row.control, Control::Note) && (before == Some(true) || under) {
            top += 8.0 * scale;
        }
        let width = match framed_here {
            true => column.min(COLUMN * scale),
            false => column,
        };
        placed.push(SettingRowLayout {
            left: 0.0,
            width,
            top,
            height,
            framed: framed_here.then_some((before != Some(true), after != Some(true))),
        });
        top += height;
    }

    (placed, top + BODY_TOP * scale)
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
        let (placed, total) = setting_row_layouts(&rows, 760.0, 1.0);
        assert_eq!(placed[1].framed, Some((true, false)));
        assert_eq!(placed[2].framed, Some((false, true)));
        assert_eq!(placed[5].framed, Some((true, true)));
        assert_eq!(placed[2].top, placed[1].top + SETTING_ROW_HEIGHT);
        assert_eq!(placed[4].top, placed[3].top + NOTE + GROUP_GAP);
        assert_eq!(total, placed[5].top + SETTING_ROW_HEIGHT + BODY_TOP);
    }
}
