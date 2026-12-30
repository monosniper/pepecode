//! Окошко поиска в файле и переключатели поиска: раскладка, что под точкой и рисование.

pub(crate) mod switches;

use super::{FieldState, FilledButton, FilledButtonKind, GhostButton, Painter};
use crate::{
    draw::{
        Face, FieldLayout, FloatingShape, Icon, PixelRect, Rect,
        buttons::{FindButton, SearchToggle},
        parts::find::switches::{SIDE, SWITCH_GAP, SWITCHES, switches_width},
    },
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

/// Кнопки замены справа налево и их надписи.
const REPLACE_BUTTONS: [(FindButton, UiText); 2] = [
    (FindButton::ReplaceAll, UiText::ReplaceAll),
    (FindButton::Replace, UiText::Replace),
];

/// Номера полей поиска и замены.
pub const QUERY_FIELD: usize = 0;
pub const REPLACE_FIELD: usize = 1;

/// На что можно нажать в окошке поиска.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindSpot {
    /// Поле поиска `QUERY_FIELD` или замены `REPLACE_FIELD`.
    Field(usize),
    Switch(SearchToggle),
    Button(FindButton),
}

impl FindSpot {
    /// Название и действие кнопки для подсказки. У полей и кнопок с надписью подсказки нет.
    pub fn tip(self) -> Option<(&'static str, Option<KeyAction>)> {
        match self {
            FindSpot::Switch(switch) => {
                let entry = SWITCHES.iter().find(|(candidate, ..)| *candidate == switch);

                entry.map(|&(_, _, action)| (action.name(), Some(action)))
            }
            FindSpot::Button(FindButton::Expand) => {
                Some((t(UiText::ReplaceRow), Some(KeyAction::ReplaceInFile)))
            }
            FindSpot::Button(button) => {
                let &(_, _, action) = BUTTONS
                    .iter()
                    .find(|(candidate, ..)| *candidate == button)?;
                let name = match button {
                    FindButton::Close => t(UiText::CloseFind),
                    _ => action.name(),
                };

                Some((name, Some(action)))
            }
            FindSpot::Field(_) => None,
        }
    }
}

/// Места переключателей в ряду: он начинается от `left` и стоит посередине полосы (`top`,
/// `height`).
pub(super) fn switch_rects(
    painter: &Painter,
    (left, top, height): (f32, i32, usize),
) -> [(SearchToggle, Rect); 3] {
    let button_side = painter.style.scale.size(SIDE);
    let top = top + (height as i32 - button_side as i32) / 2;
    let mut left = left;

    SWITCHES.map(|(switch, ..)| {
        let rect = Rect {
            left,
            top,
            width: button_side as f32,
            height: button_side,
        };
        left += button_side as f32 + painter.scaled(SWITCH_GAP);

        (switch, rect)
    })
}

/// Раскладка окошка поиска в углу редактора. Места отсчитываются от угла его области.
pub struct FindLayout {
    pub rect: Rect,
    expand: Rect,
    field: (f32, f32),
    switches: [(SearchToggle, Rect); 3],
    counter: (f32, f32),
    buttons: [Rect; 3],
    /// Место поля замены и кнопок "заменить все" и "заменить".
    replace: Option<((f32, f32), [Rect; 2])>,
    row_height: usize,
    /// Вхождений нет: перейти к соседнему или заменить нечего.
    has_no_matches: bool,
    text: String,
    has_error: bool,
}

impl FindLayout {
    pub fn new(painter: &Painter, view: &FindView, area: PixelRect) -> Self {
        let (text, has_error) = match (view.bad, view.counter) {
            (Some(error), _) => (error.to_owned(), true),
            (None, None) => (String::new(), false),
            (None, Some((_, 0))) => (t(UiText::NoMatchesTitle).to_owned(), true),
            (None, Some((Some(index), total))) => (
                Phrase::OfTotal {
                    at: index + 1,
                    total,
                }
                .to_string(),
                false,
            ),
            (None, Some((None, count))) => (count.to_string(), false),
        };
        let scale = painter.style.scale;
        let width = painter.scaled(WIDTH).min(area.width as f32);
        let row_height = scale.size(HEIGHT);
        let left = (area.width as f32 - width - painter.scaled(EDGE_GAP)).max(0.0);
        let has_replace_row = view.replace.is_some();
        let rect = Rect {
            left,
            top: painter.scaled(TOP) as i32,
            width,
            height: if has_replace_row {
                2 * row_height
            } else {
                row_height
            },
        };
        let button_side = scale.size(BUTTON);
        let button_top = |top: i32| top + (row_height as i32 - button_side as i32) / 2;
        let button_at = |left: f32| Rect {
            left,
            top: button_top(rect.top),
            width: button_side as f32,
            height: button_side,
        };
        let mut right = rect.right() - painter.scaled(RIGHT);
        let mut buttons = [rect; 3];
        for button in buttons.iter_mut().rev() {
            right -= button_side as f32;
            *button = button_at(right);
            right -= painter.scaled(GAP);
        }
        let expand = button_at(left + painter.scaled(LEFT));
        let field_left = expand.right() + painter.scaled(FIELD_GAP);
        let counter_padding = painter.scaled(12.0);
        let min_counter_width = painter.width(Face::Small, t(MIN_COUNTER_TEXT)) + counter_padding;
        let text_width = painter.width(Face::Small, &text) + counter_padding;
        // Ошибка длиннее обычного счётчика уступает место полю и переключателям.
        let fixed_width = painter.scaled(MIN_FIELD + FIELD_GAP + GAP) + switches_width(scale);
        let max_counter_width = (right - field_left - fixed_width).max(min_counter_width);
        let counter_width = (min_counter_width.max(text_width))
            .min(max_counter_width)
            .min(right - expand.right())
            .max(0.0);
        let counter = (right - counter_width, counter_width);
        let switches_left = counter.0 - painter.scaled(GAP) - switches_width(scale);
        let field = (
            field_left,
            (switches_left - painter.scaled(FIELD_GAP) - field_left).max(0.0),
        );
        let replace = has_replace_row.then(|| {
            let mut right = rect.right() - painter.scaled(RIGHT);
            let mut replace_buttons = [rect; 2];
            for (button, (_, label)) in replace_buttons.iter_mut().zip(REPLACE_BUTTONS) {
                let width = painter.solid_width(BUTTON, (None, t(label), None));
                *button = Rect {
                    left: right - width,
                    top: button_top(rect.top + row_height as i32),
                    width,
                    height: button_side,
                };
                right -= width + painter.scaled(GAP);
            }
            // В узкой области кнопка, которой не хватило места, пропадает.
            for button in &mut replace_buttons {
                if button.left < expand.right() {
                    (button.width, button.height) = (0.0, 0);
                }
            }

            (
                (
                    field_left,
                    (right - painter.scaled(FIELD_GAP) - field_left).max(0.0),
                ),
                replace_buttons,
            )
        });

        FindLayout {
            rect,
            expand,
            field,
            switches: switch_rects(painter, (switches_left, rect.top, row_height)),
            counter,
            buttons,
            replace,
            row_height,
            has_no_matches: view.bad.is_some() || view.counter.is_none_or(|(_, count)| count == 0),
            text,
            has_error,
        }
    }

    /// Поле поиска, а при `replace` - поле замены.
    pub fn field(&self, painter: &Painter, replace: bool) -> Option<FieldLayout> {
        let ((left, width), top) = match replace {
            false => (self.field, self.rect.top),
            true => (self.replace?.0, self.rect.top + self.row_height as i32),
        };

        Some(FieldLayout {
            rect: Rect {
                left: left - painter.scaled(4.0),
                top,
                width: width + painter.scaled(4.0),
                height: self.row_height,
            },
            text: (left, width),
            face: Face::Mono,
            frame: None,
        })
    }

    /// Что под точкой, место этой части и отключена ли она.
    pub fn under(&self, painter: &Painter, at: (f64, f64)) -> Option<(FindSpot, Rect, bool)> {
        let button_part = |(button_part, rect)| {
            (
                FindSpot::Button(button_part),
                rect,
                self.is_disabled(button_part),
            )
        };
        let fields = [false, true].into_iter().filter_map(|replace| {
            let layout = self.field(painter, replace)?;

            Some((FindSpot::Field(usize::from(replace)), layout.rect, false))
        });
        let switches = self.switches.iter();
        let replace = self.replace.iter().flat_map(|(_, buttons)| {
            (REPLACE_BUTTONS.map(|(button, _)| button).into_iter()).zip(*buttons)
        });
        let mut parts = [(FindButton::Expand, self.expand)]
            .into_iter()
            .chain(BUTTONS.iter().map(|entry| entry.0).zip(self.buttons))
            .chain(replace)
            .map(button_part)
            .chain(switches.map(|&(switch, rect)| (FindSpot::Switch(switch), rect, false)))
            .chain(fields);

        parts.find(|(_, rect, _)| rect.contains(at))
    }

    fn is_disabled(&self, button: FindButton) -> bool {
        self.has_no_matches && !matches!(button, FindButton::Expand | FindButton::Close)
    }

    pub fn paint(&self, painter: &mut Painter, view: &FindView, hovered: Option<FindSpot>) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let (rect, row_height) = (self.rect, self.row_height);
        painter.float(rect, FloatingShape::Popup);
        let ghost_button = |button, rect| GhostButton {
            rect,
            radius: 4.0,
            surface: theme.raised,
            hovered: hovered == Some(FindSpot::Button(button)) && !self.is_disabled(button),
            is_on: false,
            disabled: self.is_disabled(button),
        };
        let chevron = match view.replace {
            Some(_) => Icon::ChevronDown,
            None => Icon::ChevronRight,
        };
        painter.icon_button(
            (chevron, theme.dim),
            ghost_button(FindButton::Expand, self.expand),
        );
        for (index, input) in [Some(view.input), view.replace].into_iter().enumerate() {
            let is_replace = index == 1;
            if let Some((input, layout)) = input.zip(self.field(painter, is_replace)) {
                let state = FieldState {
                    focus: view.focus && view.on_replace == is_replace,
                    hovered: hovered == Some(FindSpot::Field(index)),
                    is_error: false,
                };
                painter.field(layout, input, state);
            }
        }
        painter.switches(&self.switches, view.switches, hovered);
        let (counter_left, counter_width) = self.counter;
        let color = if self.has_error {
            theme.error
        } else {
            theme.dim
        };
        let edges = (
            counter_left + painter.scaled(6.0),
            counter_left + counter_width - painter.scaled(6.0),
        );
        painter.row_aside(
            (Face::Small, &self.text),
            (edges, rect.top, row_height),
            color,
        );
        let border = scale.size(1.0);
        let divider_left = counter_left + counter_width + painter.scaled(2.0);
        let divider_height = scale.size(24.0);
        let top = rect.top + (row_height as i32 - divider_height as i32) / 2;
        let border_color = painter.raised_hair();
        painter.out.fill(
            (divider_left, divider_left + border as f32),
            top,
            divider_height,
            border_color,
        );
        for (&(button, icon, _), rect) in BUTTONS.iter().zip(self.buttons) {
            painter.icon_button((icon, theme.dim), ghost_button(button, rect));
        }
        let Some((_, replace_buttons)) = self.replace else {
            return;
        };
        let second_row_top = rect.top + row_height as i32;
        painter.out.fill(
            (rect.left, rect.right()),
            second_row_top,
            border,
            border_color,
        );
        for (rect, (button, label)) in replace_buttons.into_iter().zip(REPLACE_BUTTONS) {
            if rect.height == 0 {
                continue;
            }
            painter.solid(FilledButton {
                rect,
                kind: FilledButtonKind::Secondary,
                surface: theme.raised,
                hovered: hovered == Some(FindSpot::Button(button)) && !self.has_no_matches,
                disabled: self.has_no_matches,
                focus: false,
                icon: None,
                label: t(label),
                key: None,
            });
        }
    }
}

impl Painter<'_> {
    /// Рисует переключатели поиска; `states` - какие включены (`switch_states`).
    pub(super) fn switches(
        &mut self,
        rects: &[(SearchToggle, Rect); 3],
        states: [bool; 3],
        hovered: Option<FindSpot>,
    ) {
        let theme = &self.style.theme;
        for ((&(switch, rect), (_, icon, ..)), is_on) in rects.iter().zip(SWITCHES).zip(states) {
            let ghost = GhostButton {
                rect,
                radius: 4.0,
                surface: theme.raised,
                hovered: hovered == Some(FindSpot::Switch(switch)),
                is_on,
                disabled: false,
            };
            self.icon_button((icon, theme.dim), ghost);
        }
    }
}

/// Размеры окошка при масштабе 1 (`pc-search.is-floating`): ширина, высота строки, поля слева и
/// справа, отступы от верха и от полосы прокрутки, сторона кнопки-значка, промежуток.
pub(crate) const WIDTH: f32 = 560.0;
pub(crate) const HEIGHT: f32 = 36.0;
pub(crate) const LEFT: f32 = 6.0;
pub(crate) const RIGHT: f32 = 4.0;
pub(crate) const TOP: f32 = 8.0;
pub(crate) const EDGE_GAP: f32 = 22.0;
pub(crate) const BUTTON: f32 = 24.0;
pub(crate) const GAP: f32 = 4.0;
/// Ширина поля, которую в узкой области не занимает счётчик.
/// Промежуток между полем и соседними кнопками.
const FIELD_GAP: f32 = 8.0;
const MIN_FIELD: f32 = 60.0;
/// Надпись, по которой меряется наименьшее место счётчика: от числа найденного оно почти не
/// меняется.
pub(crate) const MIN_COUNTER_TEXT: UiText = UiText::NoMatchesTitle;

/// Кнопки окошка по порядку и их действия.
pub(crate) const BUTTONS: [(FindButton, Icon, KeyAction); 3] = [
    (FindButton::Previous, Icon::ArrowUp, KeyAction::FindPrev),
    (FindButton::Next, Icon::ArrowDown, KeyAction::FindNext),
    (FindButton::Close, Icon::X, KeyAction::CommonCancel),
];

/// Что показывает окошко поиска по файлу.
pub struct FindView<'a> {
    pub input: crate::draw::InputView<'a>,
    /// Поле замены, если строка замены открыта. При `on_replace` фокус у него, а не у поля поиска.
    pub replace: Option<crate::draw::InputView<'a>>,
    pub on_replace: bool,
    /// У окошка фокус: у поля с фокусом рисуются кольцо фокуса и курсор.
    pub focus: bool,
    /// Включены ли учёт регистра, целое слово и регулярное выражение.
    pub switches: [bool; 3],
    /// Номер выделенного вхождения от нуля, если оно выделено, и число вхождений; `None` - искать
    /// нечего.
    pub counter: Option<(Option<usize>, usize)>,
    /// Ошибка в выражении: показывается на месте счётчика.
    pub bad: Option<&'a str>,
}

#[cfg(test)]
pub(super) mod tests {}
