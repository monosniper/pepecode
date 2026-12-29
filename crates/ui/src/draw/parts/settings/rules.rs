//! Группа "Привязка файлов" раздела "Языки": заголовок с переключателем "для этого проекта / для
//! всех", строки правил с полем шаблона и выбором языков, кнопка нового правила и путь файла, где
//! правила лежат.

use super::{
    row::{SelectLook, paint_select_value},
    view::{RowPart, RuleSelect, RuleSwitch, RuleView},
};
use crate::{
    draw::{
        FILL_HOVER, Face, FieldLayout, Icon, InputView, Rect, Size,
        canvas::blend,
        parts::{
            FieldBorder, FieldState, GhostButton, Painter,
            segments::SegmentState,
            settings::view::{RULE, RULE_PROBLEM},
        },
    },
    text::{UiText, t},
};

/// Размеры при масштабе 1: выступ строки правила за колонку и её поле, скругление, ручка, языки,
/// стрелка, кнопка удаления, промежуток между ними, высота полей.
const OUTSET: f32 = 8.0;
const RADIUS: f32 = 6.0;
const GRIP: f32 = 16.0;
const LANGUAGE: f32 = 168.0;
const RESULT: f32 = 152.0;
/// Какую долю узкой строки, самое большее, занимают выборы языка и результата.
const MAX_LANGUAGE_SHARE: f32 = 0.26;
const MAX_RESULT_SHARE: f32 = 0.22;
const DELETE_COLUMN: f32 = 28.0;
const DELETE: f32 = 24.0;
const GAP: f32 = 8.0;
const CONTROL: f32 = 28.0;
const FIELD_PAD: f32 = 12.0;
/// Строка причины: высота и промежутки над ней и после значка.
const PROBLEM_LINE: f32 = 16.0;
const PROBLEM_GAP: f32 = 4.0;
/// Кнопка "Добавить правило" и её отступ сверху.
const ADD: f32 = 24.0;
const ADD_TOP: f32 = 4.0;
/// Поле нажимаемого пути файла.
const LINK_PAD: f32 = 4.0;

/// Места частей строки правила.
pub(super) struct RuleLayout {
    /// Подложка строки: она шире колонки.
    row: Rect,
    grip: Rect,
    pattern: Rect,
    language: Rect,
    arrow: Rect,
    result: Rect,
    delete: Rect,
}

impl RuleLayout {
    /// Раскладывает строку в колонке `(left, width)` от высоты `top`.
    pub(super) fn new(painter: &Painter, (left, width): (f32, f32), top: i32) -> Self {
        let scale = painter.style.scale;
        let (gap, outset) = (painter.scaled(GAP), painter.scaled(OUTSET));
        let row_height = scale.size(RULE);
        let column = |left: f32, width: f32, height: f32| {
            let height = scale.size(height);

            Rect {
                left,
                top: top + (row_height as i32 - height as i32) / 2,
                width: width.max(0.0),
                height,
            }
        };
        let right = left + width;
        let delete_left = right - painter.scaled(DELETE_COLUMN);
        let result_width = painter.scaled(RESULT).min(width * MAX_RESULT_SHARE);
        let result_left = delete_left - gap - result_width;
        let arrow_left = result_left - gap - painter.scaled(GRIP);
        let language_width = painter.scaled(LANGUAGE).min(width * MAX_LANGUAGE_SHARE);
        let language_left = arrow_left - gap - language_width;
        let pattern_left = left + painter.scaled(GRIP) + gap;
        let delete = column(delete_left, painter.scaled(DELETE), DELETE);

        RuleLayout {
            row: Rect {
                left: left - outset,
                top,
                width: width + 2.0 * outset,
                height: row_height,
            },
            grip: column(left, painter.scaled(GRIP), CONTROL),
            pattern: column(pattern_left, language_left - gap - pattern_left, CONTROL),
            language: column(language_left, language_width, CONTROL),
            arrow: column(arrow_left, painter.scaled(GRIP), CONTROL),
            result: column(result_left, result_width, CONTROL),
            delete,
        }
    }

    /// Место части `part`.
    pub(super) fn part(&self, part: RowPart) -> Option<Rect> {
        match part {
            RowPart::Grip => Some(self.grip),
            RowPart::Language => Some(self.language),
            RowPart::Result => Some(self.result),
            RowPart::Delete => Some(self.delete),
            RowPart::Pick(_) | RowPart::Less | RowPart::More | RowPart::Link | RowPart::Blank => {
                None
            }
        }
    }

    pub(super) fn field(&self, painter: &Painter) -> FieldLayout {
        let padding = painter.scaled(FIELD_PAD);
        let rect = self.pattern;

        FieldLayout {
            rect,
            text: (rect.left + padding, (rect.width - 2.0 * padding).max(0.0)),
            face: Face::Mono,
            frame: Some(FieldBorder {
                radius: RADIUS,
                surface_color: painter.style.theme.background,
            }),
        }
    }

    fn row_with_problem(&self, painter: &Painter, rule: &RuleView) -> Rect {
        let extra = match rule.problem {
            Some(_) => painter.style.scale.size(RULE_PROBLEM),
            None => 0,
        };

        Rect {
            height: self.row.height + extra,
            ..self.row
        }
    }
}

/// Что под точкой строки правила.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum RuleSpot {
    Field,
    Part(RowPart),
}

pub(super) fn rule_under(
    painter: &Painter,
    layout: &RuleLayout,
    rule: &RuleView,
    at: (f64, f64),
) -> Option<RuleSpot> {
    if !layout.row_with_problem(painter, rule).contains(at) {
        return None;
    }
    if layout.pattern.contains(at) {
        return Some(RuleSpot::Field);
    }
    let parts = [
        RowPart::Grip,
        RowPart::Language,
        RowPart::Result,
        RowPart::Delete,
    ];
    let part = parts.into_iter().find(|&part| {
        let is_shown = match part {
            RowPart::Result => rule.result.is_some(),
            RowPart::Grip => rule.is_movable,
            _ => true,
        };

        is_shown && layout.part(part).is_some_and(|rect| rect.contains(at))
    });

    Some(RuleSpot::Part(part.unwrap_or(RowPart::Blank)))
}

/// Что выделено в строке правила: выбрана ли она клавишами, у какой части раскрыт список, есть ли
/// под указателем она и что именно.
#[derive(Clone, Copy)]
pub(super) struct RuleLook<'a> {
    pub(super) is_focused: bool,
    pub(super) open_part: Option<RowPart>,
    pub(super) hovered: Option<RuleSpot>,
    /// Набираемый шаблон.
    pub(super) input: Option<InputView<'a>>,
}

pub(super) fn paint_rule(
    painter: &mut Painter,
    layout: &RuleLayout,
    rule: &RuleView,
    look: RuleLook,
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let row = layout.row_with_problem(painter, rule);
    let is_hovered = look.hovered.is_some() || rule.is_dragged;
    if is_hovered {
        let fill = blend(theme.background, theme.text, FILL_HOVER);
        painter.out.round(
            (row.left, row.right()),
            (row.top, row.height),
            painter.scaled(RADIUS),
            fill,
        );
    }
    if is_hovered && rule.is_movable {
        let grip = (layout.grip.left, layout.grip.top, layout.grip.height);
        let color = match look.hovered == Some(RuleSpot::Part(RowPart::Grip)) || rule.is_dragged {
            true => theme.text,
            false => theme.dim,
        };
        painter.icon(Icon::DotsV, Size::S16, grip, color);
    }
    let state = FieldState {
        // Кольцо фокуса одно: у раскрытого списка или у поля.
        focus: look.open_part.is_none() && (look.input.is_some() || look.is_focused),
        hovered: look.hovered == Some(RuleSpot::Field),
        is_error: rule.problem.is_some(),
    };
    let input = look.input.unwrap_or(InputView {
        text: &rule.pattern,
        caret: None,
        selection: None,
        preedit: None,
    });
    painter.field(layout.field(painter), input, state);
    let select = |part: RowPart, value: &RuleSelect, painter: &mut Painter| {
        let look = SelectLook {
            is_focused: false,
            is_open: look.open_part == Some(part),
            is_hovered: look.hovered == Some(RuleSpot::Part(part)),
        };
        let icon = value.icon.map(|icon| (icon, theme.text));
        let color = match value.is_empty {
            true => theme.dim,
            false => theme.text,
        };
        if let Some(rect) = layout.part(part) {
            paint_select_value(painter, (icon, &value.text, color), rect, look);
        }
    };
    select(RowPart::Language, &rule.language, painter);
    if let Some(result) = &rule.result {
        let arrow = (layout.arrow.left, layout.arrow.top, layout.arrow.height);
        painter.icon(Icon::ArrowRight, Size::S16, arrow, theme.dim);
        select(RowPart::Result, result, painter);
    }
    if is_hovered {
        let ghost = GhostButton {
            rect: layout.delete,
            radius: 4.0,
            surface: blend(theme.background, theme.text, FILL_HOVER),
            hovered: look.hovered == Some(RuleSpot::Part(RowPart::Delete)),
            is_on: false,
            disabled: false,
        };
        painter.icon_button((Icon::Trash, theme.muted), ghost);
    }
    if let Some(problem) = &rule.problem {
        let line = scale.size(PROBLEM_LINE);
        let top = layout.pattern.top + layout.pattern.height as i32 + scale.size(2.0) as i32;
        let left = layout.pattern.left;
        painter.icon(Icon::Error, Size::S16, (left, top, line), theme.error);
        let text_left = left + scale.icon(Size::S16) + painter.scaled(PROBLEM_GAP);
        let room = (layout.delete.right() - text_left).max(0.0);
        let problem = painter.fonts.fit(Face::Caption, problem, room, scale);
        let text_top = scale.centered(Face::Caption, top, line);
        painter
            .out
            .text(&problem, (text_left, text_top), theme.error);
    }
}

/// Черта, куда встанет перетаскиваемое правило: над строкой или под ней.
pub(super) fn paint_drop_line(painter: &mut Painter, layout: &RuleLayout, is_below: bool) {
    let thickness = painter.style.scale.size(2.0);
    let top = match is_below {
        true => layout.row.top + layout.row.height as i32,
        false => layout.row.top - thickness as i32,
    };
    let edges = (layout.row.left, layout.row.right());
    let accent = painter.style.theme.accent;
    painter.out.fill(edges, top, thickness, accent);
}

/// Подписи колонок над правилами.
pub(super) fn paint_heads(painter: &mut Painter, layout: &RuleLayout, (top, height): (i32, usize)) {
    let (scale, color) = (painter.style.scale, painter.style.theme.dim);
    for (rect, label) in [
        (layout.pattern, UiText::PatternColumn),
        (layout.language, UiText::RuleLanguage),
        (layout.result, UiText::ResultLanguage),
    ] {
        let label = painter
            .fonts
            .fit(Face::Caption, t(label), rect.width, scale);
        let at = (rect.left, scale.centered(Face::Caption, top, height));
        painter.out.text(&label, at, color);
    }
}

/// Рамка переключателя группы и его сегменты; переключатель прижат к правому краю `right`.
fn switch_segments(
    painter: &Painter,
    switch: &RuleSwitch,
    (right, top): (f32, i32),
) -> (Rect, [Rect; 2]) {
    let counts = switch.counts.map(|count| count.to_string());
    let items = [
        (t(UiText::ForThisProject), &*counts[0]),
        (t(UiText::ForAllProjects), &*counts[1]),
    ];
    let (frame, _) = painter.segments_at((0.0, top), items);

    painter.segments_at((right - frame.width, top), items)
}

/// Сегмент под точкой `at`.
pub(super) fn switch_under(
    painter: &Painter,
    switch: &RuleSwitch,
    corner: (f32, i32),
    at: (f64, f64),
) -> Option<RowPart> {
    let (_, segments) = switch_segments(painter, switch, corner);
    let index = segments.iter().position(|rect| rect.contains(at))?;

    (index != 0 || switch.has_project).then_some(RowPart::Pick(index))
}

/// Рисует переключатель; возвращает его левый край.
pub(super) fn paint_switch(
    painter: &mut Painter,
    switch: &RuleSwitch,
    corner: (f32, i32),
    (is_focused, hovered): (bool, Option<RowPart>),
) -> f32 {
    let (frame, segments) = switch_segments(painter, switch, corner);
    let surface = painter.style.theme.background;
    if is_focused {
        painter.focus_ring(frame, painter.scaled(RADIUS), surface);
    }
    painter.segments_frame(frame, surface);
    let labels = [UiText::ForThisProject, UiText::ForAllProjects];
    for (index, (label, rect)) in labels.into_iter().zip(segments).enumerate() {
        let state = match () {
            _ if index == switch.chosen => SegmentState::Chosen,
            _ if index == 0 && !switch.has_project => SegmentState::Disabled,
            _ if hovered == Some(RowPart::Pick(index)) => SegmentState::Hovered,
            _ => SegmentState::Plain,
        };
        let count = switch.counts[index].to_string();
        painter.counted_segment(rect, (t(label), &count), state);
    }

    frame.left
}

/// Кнопка нового правила в строке с левым краем `left` и верхом `top`.
pub(super) fn add_button(painter: &Painter, label: &str, (left, top): (f32, i32)) -> Rect {
    let scale = painter.style.scale;

    Rect {
        left: left - painter.scaled(OUTSET),
        top: top + scale.size(ADD_TOP) as i32,
        width: painter.labeled_width(Face::Label, label),
        height: scale.size(ADD),
    }
}

pub(super) fn paint_add_button(
    painter: &mut Painter,
    label: &str,
    rect: Rect,
    (is_focused, hovered): (bool, bool),
) {
    let theme = painter.style.theme;
    if is_focused {
        painter.focus_ring(rect, painter.scaled(4.0), theme.background);
    }
    let ghost = GhostButton {
        rect,
        radius: 4.0,
        surface: theme.background,
        hovered,
        is_on: false,
        disabled: false,
    };
    painter.labeled_button((Icon::Plus, label, Face::Label), ghost, theme.text);
}

/// Нажимаемая часть строки "Хранятся в": путь и значок.
pub(super) fn file_link(
    painter: &Painter,
    path: &str,
    (left, width): (f32, f32),
    top: i32,
) -> Rect {
    let scale = painter.style.scale;
    let label = painter.width(Face::Caption, t(UiText::RulesStoredIn));
    let path_left = left + label + painter.scaled(6.0 - LINK_PAD);
    let icon_room = scale.icon(Size::S16) + painter.scaled(GAP + 2.0 * LINK_PAD);
    let room = (left + width - path_left - icon_room).max(0.0);
    let path_width = painter.width(Face::Mono, path).min(room);

    Rect {
        left: path_left,
        top,
        width: path_width + icon_room,
        height: scale.size(ADD),
    }
}

pub(super) fn paint_file_link(
    painter: &mut Painter,
    path: &str,
    (left, rect): (f32, Rect),
    (is_focused, is_hovered): (bool, bool),
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let label_top = scale.centered(Face::Caption, rect.top, rect.height);
    let label = t(UiText::RulesStoredIn);
    painter.write(Face::Caption, label, (left, label_top), theme.dim);
    if is_focused {
        painter.focus_ring(rect, painter.scaled(4.0), theme.background);
        let edges = (rect.left, rect.right());
        let rows = (rect.top, rect.height);
        painter
            .out
            .round(edges, rows, painter.scaled(4.0), theme.background);
    }
    let path_left = rect.left + painter.scaled(LINK_PAD);
    let icon_left = rect.right() - painter.scaled(LINK_PAD) - scale.icon(Size::S16);
    let room = icon_left - painter.scaled(GAP) - path_left + 0.5;
    let path = painter.fonts.fit(Face::Mono, path, room, scale);
    let path_top = scale.centered(Face::Mono, rect.top, rect.height);
    let icon_color = match is_hovered {
        true => theme.text,
        false => theme.muted,
    };
    painter.out.text(&path, (path_left, path_top), theme.text);
    let icon_row = (icon_left, rect.top, rect.height);
    painter.icon(Icon::External, Size::S16, icon_row, icon_color);
}
