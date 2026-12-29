//! Строки раздела экрана настроек: группы, пояснения, карточки и строки с управлением в рамке.
//! Находит, что в них под указателем, и рисует их.

use std::sync::Arc;

use super::{
    BORDER_ALPHA, Rows, SettingsSpot, is_visible,
    rules::{self, RuleLayout, RuleLook, RuleSpot},
};
use crate::draw::{
    FILL_HOVER, Face, HAIRLINE_ALPHA, Icon, Line, Rect, Size,
    canvas::blend,
    parts::{
        Painter,
        settings::{
            layout::{SettingRowLayout, SettingsColumns, card_grid, setting_row_layouts},
            view::{
                CARD_GAP, CONTROL, CONTROL_PAD, Control, MAX_SELECT_SHARE, ROW_PAD, RowPart,
                SELECT_WIDTH, STEPPER, SWITCH, SelectValue, SettingRow, SettingsPart, SettingsView,
            },
        },
    },
};

/// Промежуток между причиной и переключателем, который ничего не меняет.
const REASON_GAP: f32 = 6.0;
/// Поля выбора из списка: слева, справа и между значками и текстом.
const SELECT_GAP: f32 = 6.0;
const SELECT_RIGHT: f32 = 8.0;
const SELECT_PADS: f32 = CONTROL_PAD + 2.0 * SELECT_GAP + SELECT_RIGHT;

/// Левый и правый край управления, прижатого к `right`.
pub(super) fn control_edges(painter: &Painter, control: &Control, right: f32) -> (f32, f32) {
    let padding = painter.scaled(CONTROL_PAD);
    let width = match control {
        Control::Toggle(_) | Control::Tile(_) => painter.scaled(SWITCH.0),
        Control::LockedToggle(reason) => {
            painter.width(Face::Caption, reason) + painter.scaled(REASON_GAP + SWITCH.0)
        }
        Control::Select(value) if value.is_warning => {
            let icons = 2.0 * painter.style.scale.icon(Size::S16);

            painter.width(Face::Body, &value.text) + icons + painter.scaled(SELECT_PADS)
        }
        Control::Select(_) => painter.scaled(SELECT_WIDTH),
        Control::Button(label) => painter.width(Face::Strong, label) + 2.0 * padding,
        Control::Stepper(..) => painter.scaled(STEPPER),
        Control::StatusIcon(_) => painter.style.scale.icon(Size::S16),
        Control::Segments(items, _) => {
            let items: f32 = (items.iter())
                .map(|item| painter.width(Face::Body, item) + 2.0 * padding)
                .sum();
            items + painter.scaled(4.0)
        }
        _ => 0.0,
    };

    (right - width, right)
}

/// Левый и правый край каждого сегмента, если управление начинается от `left`.
pub(super) fn segment_edges(painter: &Painter, items: &[String], left: f32) -> Vec<(f32, f32)> {
    let padding = painter.scaled(CONTROL_PAD);
    let mut next_left = left + painter.scaled(2.0);
    (items.iter())
        .map(|item| {
            let width = painter.width(Face::Body, item) + 2.0 * padding;
            next_left += width;
            (next_left - width, next_left)
        })
        .collect()
}

/// Места частей строки: её края, верх и высота, левый край подписи, края управления и его верх.
struct RowParts {
    row_left: f32,
    row_width: f32,
    row_top: i32,
    row_height: usize,
    label_left: f32,
    control_left: f32,
    control_right: f32,
    control_top: i32,
}

fn row_parts(
    painter: &Painter,
    frame: SettingsColumns,
    control: &Control,
    (top, layout): (f32, &SettingRowLayout),
) -> RowParts {
    let row_top = top as i32;
    let row_height = layout.height as usize;
    let (row_left, row_width) = (frame.left + layout.left, layout.width);
    let label_left = row_left + painter.scaled(ROW_PAD);
    let content_right = row_left + row_width - painter.scaled(ROW_PAD);
    let (mut control_left, control_right) = control_edges(painter, control, content_right);
    if let Control::Select(_) = control {
        control_left = control_left.max(content_right - row_width * MAX_SELECT_SHARE);
    }
    let control_top = row_top + (row_height as i32 - painter.style.scale.size(CONTROL) as i32) / 2;

    RowParts {
        row_left,
        row_width,
        row_top,
        row_height,
        label_left,
        control_left,
        control_right,
        control_top,
    }
}

/// Место управления строки `index` в колонке строк `rows`.
pub(super) fn control_rect<A>(
    painter: &Painter,
    frame: SettingsColumns,
    (rows, scroll_top): Rows<A>,
    index: usize,
) -> Option<Rect> {
    let (layouts, _) = setting_row_layouts(rows, frame.column, painter.style.scale.ui);
    let (row, layout) = (rows.get(index)?, layouts.get(index)?);
    let parts = row_parts(
        painter,
        frame,
        &row.control,
        (layout.top - scroll_top, layout),
    );

    Some(Rect {
        left: parts.control_left,
        top: parts.control_top,
        width: parts.control_right - parts.control_left,
        height: painter.style.scale.size(CONTROL),
    })
}

/// Раскладка правила в строке `index`; `None` - в ней не правило.
pub(super) fn rule_layout<A>(
    painter: &Painter,
    frame: SettingsColumns,
    (rows, scroll_top): Rows<A>,
    index: usize,
) -> Option<RuleLayout> {
    let (layouts, _) = setting_row_layouts(rows, frame.column, painter.style.scale.ui);
    let (row, layout) = (rows.get(index)?, layouts.get(index)?);
    let columns = (frame.left, layout.width);

    matches!(row.control, Control::Rule(_))
        .then(|| RuleLayout::new(painter, columns, (layout.top - scroll_top) as i32))
}

/// Что под точкой `at` колонки строк `rows`.
pub(super) fn row_spot_at<A>(
    painter: &Painter,
    frame: SettingsColumns,
    (rows, scroll_top): Rows<A>,
    at: (f64, f64),
) -> Option<SettingsSpot> {
    let ui = painter.style.scale.ui;
    let (layouts, _) = setting_row_layouts(rows, frame.column, ui);
    let row_spot =
        |index, segment_index| Some(SettingsSpot::Spot(SettingsPart::Row(index, segment_index)));
    for (index, (row, layout)) in rows.iter().zip(&layouts).enumerate().rev() {
        let top = layout.top - scroll_top;
        match &row.control {
            Control::Group | Control::Note | Control::LockedToggle(_) | Control::RuleHeads => {}
            Control::RuleSwitch(switch) => {
                let corner = (frame.left + layout.width, top as i32);
                if let Some(part) = rules::switch_under(painter, switch, corner, at) {
                    return row_spot(index, Some(part));
                }
            }
            Control::Rule(rule) => {
                let rule_layout = RuleLayout::new(painter, (frame.left, layout.width), top as i32);
                match rules::rule_under(painter, &rule_layout, rule, at) {
                    Some(RuleSpot::Field) => return Some(SettingsSpot::Field(index)),
                    Some(RuleSpot::Part(part)) => return row_spot(index, Some(part)),
                    None => {}
                }
            }
            Control::AddRow => {
                let corner = (frame.left, top as i32);
                if rules::add_button(painter, &row.label, corner).contains(at) {
                    return row_spot(index, None);
                }
            }
            Control::FilePath(path) => {
                let columns = (frame.left, layout.width);
                if rules::file_link(painter, path, columns, top as i32).contains(at) {
                    return row_spot(index, None);
                }
            }
            Control::Cards(cards, _) => {
                let (per_row, (width, height)) = card_grid(cards, frame.column, ui);
                let gap = CARD_GAP * ui;
                for card_index in (0..cards.len()).rev() {
                    let card_left = frame.left + (card_index % per_row) as f32 * (width + gap);
                    let card_top = top + (card_index / per_row) as f32 * (height + gap);
                    let layout = Rect {
                        left: card_left,
                        top: card_top as i32,
                        width,
                        height: height as usize,
                    };
                    if layout.contains(at) {
                        return row_spot(index, Some(RowPart::Pick(card_index)));
                    }
                }
            }
            control => {
                let parts = row_parts(painter, frame, control, (top, layout));
                let control_height = painter.style.scale.size(CONTROL);
                match control {
                    Control::Stepper(_, disabled) => {
                        let button_width = (parts.control_right - parts.control_left) / 2.0;
                        for (button_index, segment_index) in
                            [RowPart::Less, RowPart::More].into_iter().enumerate().rev()
                        {
                            let layout = Rect {
                                left: parts.control_left + button_index as f32 * button_width,
                                top: parts.control_top,
                                width: button_width,
                                height: control_height,
                            };
                            if layout.contains(at) {
                                return match disabled[button_index] {
                                    true => None,
                                    false => row_spot(index, Some(segment_index)),
                                };
                            }
                        }
                    }
                    Control::Segments(items, _) => {
                        let segments = segment_edges(painter, items, parts.control_left);
                        for (segment_index, (left, right)) in segments.into_iter().enumerate().rev()
                        {
                            let layout = Rect {
                                left,
                                top: parts.control_top,
                                width: right - left,
                                height: control_height,
                            };
                            if layout.contains(at) {
                                return row_spot(index, Some(RowPart::Pick(segment_index)));
                            }
                        }
                    }
                    _ => {
                        let layout = Rect {
                            left: parts.row_left,
                            top: parts.row_top,
                            width: parts.row_width,
                            height: parts.row_height,
                        };
                        if layout.contains(at) {
                            return row_spot(index, None);
                        }
                    }
                }
            }
        }
    }

    None
}

/// Рисует строки `rows`, прокрученные на `scroll_top`, в колонке
/// высотой `height`.
pub(super) fn rows<A>(
    painter: &mut Painter,
    (frame, height): (SettingsColumns, usize),
    (form, (rows, scroll_top)): (&SettingsView<A>, Rows<A>),
    hovered: Option<SettingsSpot>,
) {
    let theme = painter.style.theme;
    let ui = painter.style.scale.ui;
    let (layouts, _) = setting_row_layouts(rows, frame.column, ui);
    let mut frame_start: Option<f32> = None;
    for layout in &layouts {
        let top = layout.top - scroll_top;
        if let Some((is_first, is_last)) = layout.frame_edges {
            if is_first {
                frame_start = Some(top);
            }
            if is_last && let Some(frame_top) = frame_start.take() {
                let edges = (frame.left, frame.left + layout.width);
                let frame_height = (top + layout.height - frame_top).round() as usize;
                let border_color = blend(theme.background, theme.text, BORDER_ALPHA);
                painter.bordered_rect(
                    edges,
                    (frame_top.round() as i32, frame_height),
                    (10.0 * ui, ui.max(1.0)),
                    (border_color, theme.background),
                );
            }
        }
    }
    for (index, (row, layout)) in rows.iter().zip(&layouts).enumerate() {
        if !is_visible(layout, scroll_top, height) {
            continue;
        }
        let top = layout.top - scroll_top;
        let is_focused = form.focused() == Some(index);
        if let Control::Rule(rule) = &row.control {
            let rule_layout = RuleLayout::new(painter, (frame.left, layout.width), top as i32);
            let look = RuleLook {
                is_focused,
                open_part: (form.languages.as_ref())
                    .filter(|(open_row, ..)| *open_row == index)
                    .map(|&(_, part, _)| part),
                hovered: match hovered {
                    Some(SettingsSpot::Field(it)) if it == index => Some(RuleSpot::Field),
                    Some(SettingsSpot::Spot(SettingsPart::Row(it, Some(part)))) if it == index => {
                        Some(RuleSpot::Part(part))
                    }
                    _ => None,
                },
                input: form.editing.filter(|_| form.selected == index),
            };
            rules::paint_rule(painter, &rule_layout, rule, look);
            if let Some(is_below) = rule.drop_line {
                rules::paint_drop_line(painter, &rule_layout, is_below);
            }
            continue;
        }
        let hovered_part = match hovered {
            Some(SettingsSpot::Spot(SettingsPart::Row(hovered_index, hovered_part)))
                if hovered_index == index =>
            {
                Some(hovered_part)
            }
            _ => None,
        };
        let is_open = (form.font_list.as_ref()).is_some_and(|list| list.row == index);
        paint_row(
            painter,
            frame,
            (row, top, layout),
            (is_focused, is_open, hovered_part),
        );
    }
}

fn paint_row<A>(
    painter: &mut Painter,
    frame: SettingsColumns,
    (row, top, layout): (&SettingRow<A>, f32, &SettingRowLayout),
    (is_selected, is_open, hovered_part): (bool, bool, Option<Option<RowPart>>),
) {
    let theme = painter.style.theme;
    let (ui, scale) = (painter.style.scale.ui, painter.style.scale);
    let is_hovered = hovered_part.is_some();
    match &row.control {
        Control::Group => {
            let row_top = top as i32;
            let row_left = frame.left;
            let label_width =
                painter.write(Face::Strong, &row.label, (row_left, row_top), theme.text);
            if !row.caption.is_empty() {
                let at = (row_left + label_width + 8.0 * ui, row_top + ui as i32);
                let max_width = frame.column - label_width - 8.0 * ui;
                let caption = (painter.fonts).fit(Face::Caption, &row.caption, max_width, scale);
                painter.out.text(&caption, at, theme.dim);
            }
        }
        Control::Note => {
            let edges = (frame.left, frame.left + frame.column);
            paint_caption(
                painter,
                &row.label,
                edges,
                (top as i32, layout.height as usize),
            );
        }
        Control::RuleSwitch(switch) => {
            let corner = (frame.left + layout.width, top as i32);
            let part = (is_selected, hovered_part.flatten());
            let switch_left = rules::paint_switch(painter, switch, corner, part);
            // Подпись стоит посередине переключателя.
            let height = scale.size(28.0);
            let label_top = scale.centered(Face::Strong, corner.1, height);
            let label_right = switch_left - 8.0 * ui;
            let max_width = label_right - frame.left;
            let label = (painter.fonts).fit(Face::Strong, &row.label, max_width, scale);
            painter
                .out
                .text(&label, (frame.left, label_top), theme.text);
            let edges = (frame.left + label.width() + 8.0 * ui, label_right);
            paint_caption(painter, &row.caption, edges, (corner.1, height));
        }
        Control::RuleHeads => {
            let rows = (top as i32, layout.height as usize);
            let rule_layout = RuleLayout::new(painter, (frame.left, layout.width), rows.0);
            rules::paint_heads(painter, &rule_layout, rows);
        }
        Control::AddRow => {
            let rect = rules::add_button(painter, &row.label, (frame.left, top as i32));
            rules::paint_add_button(painter, &row.label, rect, (is_selected, is_hovered));
        }
        Control::FilePath(path) => {
            let columns = (frame.left, layout.width);
            let rect = rules::file_link(painter, path, columns, top as i32);
            let look = (is_selected, is_hovered);
            rules::paint_file_link(painter, path, (frame.left, rect), look);
        }
        Control::Cards(cards, selected) => {
            let (per_row, (width, height)) = card_grid(cards, frame.column, ui);
            let gap = CARD_GAP * ui;
            for (card_index, card) in cards.iter().enumerate() {
                let card_left = frame.left + (card_index % per_row) as f32 * (width + gap);
                let card_top = top + (card_index / per_row) as f32 * (height + gap);
                let is_card_hovered = hovered_part == Some(Some(RowPart::Pick(card_index)));
                let is_focused = is_selected && card_index == *selected;
                super::card::paint_card(
                    painter,
                    card,
                    (card_left, card_top, width, height),
                    (card_index == *selected, is_card_hovered, is_focused),
                );
            }
        }
        control => {
            let RowParts {
                row_left,
                row_width,
                row_top,
                row_height,
                label_left,
                control_left,
                control_right,
                control_top,
            } = row_parts(painter, frame, control, (top, layout));
            let line_height = scale.size(1.0);
            let content_right = row_left + row_width - ROW_PAD * ui;
            if layout.frame_edges.is_some_and(|(first, _)| !first) {
                let line_color = blend(theme.background, theme.text, HAIRLINE_ALPHA);
                painter.out.fill(
                    (label_left, content_right),
                    row_top,
                    line_height,
                    line_color,
                );
            }
            if layout.frame_edges.is_none() && is_hovered {
                let fill = blend(theme.background, theme.text, FILL_HOVER);
                painter.out.round(
                    (row_left, row_left + row_width),
                    (row_top, row_height),
                    6.0 * ui,
                    fill,
                );
            }
            let max_width = (control_left - label_left - 16.0 * ui).max(0.0);
            if let Control::Select(_) = control {
                let texts = (&*row.label, &*row.caption);
                paint_stacked_texts(
                    painter,
                    texts,
                    (label_left, max_width),
                    (row_top, row_height),
                );
            } else {
                let label = painter.fonts.fit(Face::Body, &row.label, max_width, scale);
                let at = (label_left, scale.centered(Face::Body, row_top, row_height));
                let color = match control {
                    Control::LockedToggle(_) => theme.disabled,
                    _ => theme.text,
                };
                painter.out.text(&label, at, color);
                let caption_left = label_left + label.width() + 8.0 * ui;
                let caption_right = label_left + max_width;
                paint_caption(
                    painter,
                    &row.caption,
                    (caption_left, caption_right),
                    (row_top, row_height),
                );
            }
            if let Control::Select(value) = control {
                let rect = Rect {
                    left: control_left,
                    top: control_top,
                    width: control_right - control_left,
                    height: scale.size(CONTROL),
                };
                paint_select(painter, value, rect, (is_selected, is_open, is_hovered));
                return;
            }
            paint_control(
                painter,
                control,
                (control_left, control_right, control_top),
                (is_selected, is_hovered, hovered_part.flatten()),
            );
        }
    }
}

/// Рисует пояснение `caption` между краями `edges` посередине строки `rows`. Знаки в обратных
/// кавычках написаны шрифтом кода.
fn paint_caption(
    painter: &mut Painter,
    caption: &str,
    (left, right): (f32, f32),
    (row_top, row_height): (i32, usize),
) {
    let (scale, color) = (painter.style.scale, painter.style.theme.dim);
    let mut next_left = left;
    for (index, part) in caption.split('`').enumerate() {
        if part.is_empty() || next_left >= right {
            continue;
        }
        let face = match index % 2 {
            0 => Face::Caption,
            _ => Face::Mono,
        };
        let line = painter.fonts.fit(face, part, right - next_left, scale);
        let at = (next_left, scale.centered(face, row_top, row_height));
        painter.out.text(&line, at, color);
        next_left += line.width();
        if line.text() != part {
            return;
        }
    }
}

/// Рисует подпись, а под ней пояснение не больше чем в две строки.
fn paint_stacked_texts(
    painter: &mut Painter,
    (label, caption): (&str, &str),
    (left, max_width): (f32, f32),
    (row_top, row_height): (i32, usize),
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let label = painter.fonts.fit(Face::Body, label, max_width, scale);
    let lines = caption_lines(painter, caption, max_width);
    let (label_height, line_height) = (scale.line(Face::Body), scale.line(Face::Caption));
    let texts_height = label_height + lines.len() * line_height;
    let mut top = row_top + (row_height as i32 - texts_height as i32) / 2;
    painter.out.text(&label, (left, top), theme.text);
    top += label_height as i32;
    for line in lines {
        painter.out.text(&line, (left, top), theme.dim);
        top += line_height as i32;
    }
}

/// Пояснение, перенесённое по словам; второй строке, в которую не вошёл остаток, ставится
/// многоточие.
fn caption_lines(painter: &Painter, caption: &str, max_width: f32) -> Vec<Arc<Line>> {
    let scale = painter.style.scale;
    let fits = |text: &str| painter.width(Face::Caption, text) <= max_width;
    if fits(caption) {
        return vec![painter.fonts.lay(Face::Caption, caption, scale)];
    }
    let first_end = (caption.match_indices(' '))
        .map(|(space, _)| space)
        .take_while(|&space| fits(&caption[..space]))
        .last();
    let (first, rest) = caption.split_at(first_end.unwrap_or(0));

    [first, rest.trim_start()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .map(|part| painter.fonts.fit(Face::Caption, part, max_width, scale))
        .collect()
}

/// Рисует выбор из списка: `is_selected` - строка выбрана клавишами, `is_open` - список раскрыт.
fn paint_select(
    painter: &mut Painter,
    value: &SelectValue,
    rect: Rect,
    (is_focused, is_open, is_hovered): (bool, bool, bool),
) {
    let theme = painter.style.theme;
    let (icon, color) = match value.is_warning {
        true => (Some((Icon::Warning, theme.warning)), theme.muted),
        false => (None, theme.text),
    };
    let look = SelectLook {
        is_focused,
        is_open,
        is_hovered,
    };
    paint_select_value(painter, (icon, &value.text, color), rect, look);
}

/// Как выглядит выбор из списка: есть ли у него кольцо фокуса, раскрыт ли список, под указателем ли
/// он.
#[derive(Clone, Copy)]
pub(super) struct SelectLook {
    pub(super) is_focused: bool,
    pub(super) is_open: bool,
    pub(super) is_hovered: bool,
}

/// Рисует выбор из списка со значением: значок с его цветом, текст, цвет текста.
pub(super) fn paint_select_value(
    painter: &mut Painter,
    (icon, text, color): (Option<(Icon, u32)>, &str, u32),
    rect: Rect,
    SelectLook {
        is_focused,
        is_open,
        is_hovered,
    }: SelectLook,
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    if is_focused || is_open {
        painter.focus_ring(rect, painter.scaled(6.0), theme.background);
    }
    let fill = match is_hovered {
        true => painter.raised_hover(),
        false => theme.raised,
    };
    let border_color = if is_open { theme.accent } else { theme.control };
    painter.bordered_rect(
        (rect.left, rect.right()),
        (rect.top, rect.height),
        (painter.scaled(6.0), scale.ui.max(1.0)),
        (border_color, fill),
    );
    let icon_width = scale.icon(Size::S16);
    let chevron_left = rect.right() - painter.scaled(SELECT_RIGHT) - icon_width;
    let (chevron, chevron_color) = match is_open {
        true => (Icon::ChevronUp, theme.text),
        false => (Icon::ChevronDown, theme.dim),
    };
    let row = |left| (left, rect.top, rect.height);
    painter.icon(chevron, Size::S16, row(chevron_left), chevron_color);
    let mut text_left = rect.left + painter.scaled(CONTROL_PAD);
    if let Some((icon, icon_color)) = icon {
        painter.icon(icon, Size::S16, row(text_left), icon_color);
        text_left += icon_width + painter.scaled(SELECT_GAP);
    }
    // Ширина посчитана по тексту, и без запаса округление отрезало бы ему конец.
    let room = chevron_left - painter.scaled(SELECT_GAP) - text_left + 0.5;
    let text = painter.fonts.fit(Face::Body, text, room, scale);
    let text_top = scale.centered(Face::Body, rect.top, rect.height);
    painter.out.text(&text, (text_left, text_top), color);
}

/// Рисует управление строки между `left` и `right` с верхом `top`: `is_selected` - строка выбрана
/// клавишами, `is_hovered` - она под указателем, `hovered_part` - какая её часть под указателем.
pub(super) fn paint_control(
    painter: &mut Painter,
    control: &Control,
    (left, right, top): (f32, f32, i32),
    (is_selected, is_hovered, hovered_part): (bool, bool, Option<RowPart>),
) {
    let theme = painter.style.theme;
    let (ui, scale) = (painter.style.scale.ui, painter.style.scale);
    let height = scale.size(CONTROL);
    let border = ui.max(1.0);
    let padding = CONTROL_PAD * ui;
    let radius = 6.0 * ui;
    if is_selected
        && !matches!(
            control,
            Control::Toggle(_) | Control::Tile(_) | Control::StatusIcon(_)
        )
    {
        let rect = Rect {
            left,
            top,
            width: right - left,
            height,
        };
        painter.focus_ring(rect, radius, theme.background);
    }
    let border_color = theme.control;
    match control {
        Control::LockedToggle(reason) => {
            let reason_top = scale.centered(Face::Caption, top, height);
            painter.write(Face::Caption, reason, (left, reason_top), theme.dim);
            let (switch_width, switch_height) = (SWITCH.0 * ui, scale.size(SWITCH.1));
            let switch_top = top + (height as i32 - switch_height as i32) / 2;
            let switch_left = right - switch_width;
            let track_color = blend(theme.background, theme.text, FILL_HOVER);
            let switch_border = blend(theme.background, theme.text, HAIRLINE_ALPHA);
            painter.bordered_rect(
                (switch_left, right),
                (switch_top, switch_height),
                (switch_height as f32 / 2.0, border),
                (switch_border, track_color),
            );
            let inset = scale.size(3.0);
            let knob_height = switch_height - 2 * inset;
            let (knob_left, knob_size) = (switch_left + inset as f32, knob_height as f32);
            painter.out.round(
                (knob_left, knob_left + knob_size),
                (switch_top + inset as i32, knob_height),
                knob_size / 2.0,
                theme.disabled,
            );
        }
        Control::Toggle(is_on) | Control::Tile(is_on) => {
            let (switch_width, switch_height) = (SWITCH.0 * ui, scale.size(SWITCH.1));
            let switch_top = top + (height as i32 - switch_height as i32) / 2;
            if is_selected {
                let rect = Rect {
                    left,
                    top: switch_top,
                    width: switch_width,
                    height: switch_height,
                };
                painter.focus_ring(rect, switch_height as f32 / 2.0, theme.background);
            }
            let (track_color, knob_color) = match is_on {
                true => (theme.accent, theme.background),
                false => (
                    theme.inset,
                    if is_hovered { theme.text } else { theme.muted },
                ),
            };
            let switch_border_color = if *is_on {
                theme.accent
            } else if is_hovered {
                theme.dim
            } else {
                theme.control
            };
            painter.bordered_rect(
                (left, left + switch_width),
                (switch_top, switch_height),
                (switch_height as f32 / 2.0, border),
                (switch_border_color, track_color),
            );
            let inset = scale.size(3.0);
            let knob_height = switch_height - 2 * inset;
            let knob_size = knob_height as f32;
            let knob_left = match is_on {
                true => left + switch_width - inset as f32 - knob_size,
                false => left + inset as f32,
            };
            painter.out.round(
                (knob_left, knob_left + knob_size),
                (switch_top + inset as i32, knob_height),
                knob_size / 2.0,
                knob_color,
            );
        }
        Control::Button(label) => {
            let fill = if is_hovered {
                painter.raised_hover()
            } else {
                theme.raised
            };
            painter.bordered_rect(
                (left, right),
                (top, height),
                (radius, border),
                (border_color, fill),
            );
            let text_top = scale.centered(Face::Strong, top, height);
            painter.write(Face::Strong, label, (left + padding, text_top), theme.text);
        }
        Control::Stepper(value, disabled) => {
            painter.bordered_rect(
                (left, right),
                (top, height),
                (radius, border),
                (border_color, theme.inset),
            );
            let center = (left + right) / 2.0;
            let button_width = (right - left) / 2.0;
            let steps = [(Icon::Minus, RowPart::Less), (Icon::Plus, RowPart::More)];
            for (index, (icon, button_part)) in steps.into_iter().enumerate() {
                let button_left = left + index as f32 * button_width;
                let is_button_hovered = is_hovered && hovered_part == Some(button_part);
                if is_button_hovered {
                    let fill = blend(theme.inset, theme.text, FILL_HOVER);
                    painter.out.round(
                        (
                            button_left + 2.0 * ui,
                            button_left + button_width - 2.0 * ui,
                        ),
                        (top + 2 * border as i32, height - 4 * border as usize),
                        4.0 * ui,
                        fill,
                    );
                }
                let icon_left = if index == 0 {
                    button_left + 6.0 * ui
                } else {
                    right - 6.0 * ui - scale.icon(Size::S16)
                };
                let color = match () {
                    _ if disabled[index] => theme.disabled,
                    _ if is_button_hovered => theme.text,
                    _ => theme.dim,
                };
                painter.icon(icon, Size::S16, (icon_left, top, height), color);
            }
            let value_width = painter.width(Face::Mono, value);
            let text_top = scale.centered(Face::Mono, top, height);
            painter.write(
                Face::Mono,
                value,
                (center - value_width / 2.0, text_top),
                theme.text,
            );
        }
        Control::Segments(items, chosen_index) => {
            let segments_border_color = blend(theme.background, theme.text, HAIRLINE_ALPHA);
            painter.bordered_rect(
                (left, right),
                (top, height),
                (radius, border),
                (segments_border_color, theme.inset),
            );
            let segments = segment_edges(painter, items, left);
            let segment_inset = scale.size(2.0);
            let segment_height = height - 2 * segment_inset;
            for (index, (item, (segment_left, segment_right))) in
                items.iter().zip(segments).enumerate()
            {
                let segment_top = top + segment_inset as i32;
                let is_segment_hovered = is_hovered && hovered_part == Some(RowPart::Pick(index));
                let color = match () {
                    _ if index == *chosen_index => {
                        let chosen_border_color = blend(theme.raised, theme.text, BORDER_ALPHA);
                        painter.bordered_rect(
                            (segment_left, segment_right),
                            (segment_top, segment_height),
                            (4.0 * ui, border),
                            (chosen_border_color, theme.raised),
                        );
                        theme.text
                    }
                    _ if is_segment_hovered => {
                        let fill = blend(theme.inset, theme.text, FILL_HOVER);
                        painter.out.round(
                            (segment_left, segment_right),
                            (segment_top, segment_height),
                            4.0 * ui,
                            fill,
                        );
                        theme.text
                    }
                    _ => theme.muted,
                };
                let text_top = scale.centered(Face::Body, top, height);
                painter.write(
                    Face::Body,
                    item,
                    (segment_left + CONTROL_PAD * ui, text_top),
                    color,
                );
            }
        }
        Control::StatusIcon(is_on) => {
            let (icon, color) = match is_on {
                true => (Icon::Check, theme.success),
                false => (Icon::Warning, theme.warning),
            };
            painter.icon(icon, Size::S16, (left, top, height), color);
        }
        Control::Group
        | Control::Note
        | Control::Cards(..)
        | Control::Select(_)
        | Control::RuleSwitch(_)
        | Control::RuleHeads
        | Control::Rule(_)
        | Control::AddRow
        | Control::FilePath(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts, Item};

    /// Скруглённые прямоугольники управления `control`: верх и высота.
    fn rounds(control: &Control, scale: f32) -> Vec<(i32, usize)> {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        let mut style = DEFAULT_STYLE.clone();
        style.scale.ui = scale;
        let mut painter = Painter {
            out: &mut out,
            style: &style,
            fonts: &fonts,
        };
        paint_control(
            &mut painter,
            control,
            (10.0, 300.0, 10),
            (false, false, None),
        );
        let items = out.items().iter().filter_map(|item| match item {
            Item::Round { top, height, .. } => Some((*top, *height)),
            _ => None,
        });

        items.collect()
    }

    /// Ручка стоит посередине дорожки, а выбранный сегмент - посередине рамки при любом масштабе.
    #[test]
    fn inner_parts_are_centered_at_any_scale() {
        let controls = [
            Control::Toggle(true),
            Control::Segments(vec!["а".into(), "б".into()], 0),
        ];
        for control in controls {
            for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
                let rounds = rounds(&control, scale);
                let (outer, inner) = (rounds[0], rounds[2]);
                let top_gap = inner.0 - outer.0;
                let bottom_gap = outer.0 + outer.1 as i32 - inner.0 - inner.1 as i32;
                assert_eq!(top_gap, bottom_gap, "{scale}");
            }
        }
    }
}
