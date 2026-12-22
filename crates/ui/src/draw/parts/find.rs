//! Окошко поиска в файле и переключатели поиска: места частей, что под точкой, рисование.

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

/// Нажимаемое в окошке поиска.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindSpot {
    /// Поле поиска (0) или замены (1).
    Field(usize),
    Switch(SearchToggle),
    Button(FindButton),
}

impl FindSpot {
    /// Название и действие кнопки для подсказки; у полей и кнопок с надписью её нет.
    pub fn tip(self) -> Option<(&'static str, Option<KeyAction>)> {
        match self {
            FindSpot::Switch(switch) => {
                let found = SWITCHES.iter().find(|(it, ..)| *it == switch);

                found.map(|&(_, _, name, act)| (t(name), Some(act)))
            }
            FindSpot::Button(FindButton::Expand) => {
                Some((t(UiText::ReplaceRow), Some(KeyAction::ReplaceInFile)))
            }
            FindSpot::Button(button) => {
                let &(_, _, act) = BUTTONS.iter().find(|(it, ..)| *it == button)?;
                let name = match button {
                    FindButton::Close => t(UiText::CloseFind),
                    _ => act.name(),
                };

                Some((name, Some(act)))
            }
            FindSpot::Field(_) => None,
        }
    }
}

/// Места переключателей ряда с левым краем `left` посередине полосы (`top`, `height`).
pub(super) fn switch_rects(
    painter: &Painter,
    (left, top, height): (f32, i32, usize),
) -> [(SearchToggle, Rect); 3] {
    let side = painter.style.scale.size(SIDE);
    let top = top + (height as i32 - side as i32) / 2;
    let mut left = left;

    SWITCHES.map(|(switch, ..)| {
        let rect = Rect {
            left,
            top,
            width: side as f32,
            height: side,
        };
        left += side as f32 + painter.scaled(SWITCH_GAP);

        (switch, rect)
    })
}

/// Окошко поиска в файле в углу редактора; места - от угла его области.
pub struct FindLayout {
    pub rect: Rect,
    expand: Rect,
    field: (f32, f32),
    switches: [(SearchToggle, Rect); 3],
    counter: (f32, f32),
    buttons: [Rect; 3],
    /// Поле замены и кнопки "заменить все", "заменить".
    replace: Option<((f32, f32), [Rect; 2])>,
    row: usize,
    /// К соседнему вхождению и к замене не перейти.
    has_no_matches: bool,
    text: String,
    has_error: bool,
}

impl FindLayout {
    pub fn new(painter: &Painter, view: &FindView, within: PixelRect) -> Self {
        let (text, has_error) = match (view.bad, view.counter) {
            (Some(bad), _) => (bad.to_owned(), true),
            (None, None) => (String::new(), false),
            (None, Some((_, 0))) => (WIDEST.to_owned(), true),
            (None, Some((Some(at), total))) => {
                (Phrase::OfTotal { at: at + 1, total }.to_string(), false)
            }
            (None, Some((None, count))) => (count.to_string(), false),
        };
        let scale = painter.style.scale;
        let width = painter.scaled(WIDTH).min(within.width as f32);
        let row = scale.size(HEIGHT);
        let left = (within.width as f32 - width - painter.scaled(EDGE_GAP)).max(0.0);
        let replacing = view.replace.is_some();
        let rect = Rect {
            left,
            top: painter.scaled(TOP) as i32,
            width,
            height: if replacing { 2 * row } else { row },
        };
        let side = scale.size(BUTTON);
        let middle = |top: i32| top + (row as i32 - side as i32) / 2;
        let square = |left: f32| Rect {
            left,
            top: middle(rect.top),
            width: side as f32,
            height: side,
        };
        let mut right = rect.right() - painter.scaled(RIGHT);
        let mut buttons = [rect; 3];
        for button in buttons.iter_mut().rev() {
            right -= side as f32;
            *button = square(right);
            right -= painter.scaled(GAP);
        }
        let widest = painter.width(Face::Small, WIDEST);
        let room = widest.max(painter.width(Face::Small, &text)) + painter.scaled(12.0);
        let counter = (right - room, room);
        let switches = counter.0 - painter.scaled(GAP) - switches_width(scale.ui);
        let expand = square(left + painter.scaled(LEFT));
        let from = expand.right() + painter.scaled(8.0);
        let field = (from, (switches - painter.scaled(8.0) - from).max(0.0));
        let replace = replacing.then(|| {
            let mut right = rect.right() - painter.scaled(RIGHT);
            let mut solid = [rect; 2];
            for (button, label) in solid.iter_mut().zip([UiText::ReplaceAll, UiText::Replace]) {
                let width = painter.solid_width(BUTTON, (None, t(label), None));
                *button = Rect {
                    left: right - width,
                    top: middle(rect.top + row as i32),
                    width,
                    height: side,
                };
                right -= width + painter.scaled(GAP);
            }

            ((from, (right - painter.scaled(8.0) - from).max(0.0)), solid)
        });

        FindLayout {
            rect,
            expand,
            field,
            switches: switch_rects(painter, (switches, rect.top, row)),
            counter,
            buttons,
            replace,
            row,
            has_no_matches: view.bad.is_some() || view.counter.is_none_or(|(_, count)| count == 0),
            text,
            has_error,
        }
    }

    /// Поле поиска или замены (`replace`).
    pub fn field(&self, painter: &Painter, replace: bool) -> Option<FieldLayout> {
        let ((left, width), top) = match replace {
            false => (self.field, self.rect.top),
            true => (self.replace?.0, self.rect.top + self.row as i32),
        };

        Some(FieldLayout {
            rect: Rect {
                left: left - painter.scaled(4.0),
                top,
                width: width + painter.scaled(4.0),
                height: self.row,
            },
            text: (left, width),
            face: Face::Mono,
            frame: None,
        })
    }

    /// Часть под точкой, её место и отключена ли она.
    pub fn under(&self, painter: &Painter, at: (f64, f64)) -> Option<(FindSpot, Rect, bool)> {
        let button = |(button, rect)| (FindSpot::Button(button), rect, self.is_disabled(button));
        let fields = [false, true].into_iter().filter_map(|replace| {
            let spot = self.field(painter, replace)?;

            Some((FindSpot::Field(usize::from(replace)), spot.rect, false))
        });
        let switches = self.switches.iter();
        let replace = self.replace.iter().flat_map(|(_, solid)| {
            [FindButton::ReplaceAll, FindButton::Replace]
                .into_iter()
                .zip(*solid)
        });
        let mut parts = [(FindButton::Expand, self.expand)]
            .into_iter()
            .chain(BUTTONS.iter().map(|it| it.0).zip(self.buttons))
            .chain(replace)
            .map(button)
            .chain(switches.map(|&(switch, rect)| (FindSpot::Switch(switch), rect, false)))
            .chain(fields);

        parts.find(|(_, rect, _)| rect.contains(at))
    }

    fn is_disabled(&self, button: FindButton) -> bool {
        self.has_no_matches && !matches!(button, FindButton::Expand | FindButton::Close)
    }

    pub fn paint(&self, painter: &mut Painter, view: &FindView, hovered: Option<FindSpot>) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let (rect, row) = (self.rect, self.row);
        painter.float(rect, FloatingShape::Popup);
        let ghost = |button, rect| GhostButton {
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
        painter.icon_button((chevron, theme.dim), ghost(FindButton::Expand, self.expand));
        for (id, input) in [Some(view.input), view.replace].into_iter().enumerate() {
            let replace = id == 1;
            if let Some((input, spot)) = input.zip(self.field(painter, replace)) {
                let style = FieldState {
                    focus: view.focus && view.on_replace == replace,
                    hovered: hovered == Some(FindSpot::Field(id)),
                    is_error: false,
                };
                painter.field(spot, input, style);
            }
        }
        painter.switches(&self.switches, view.switches, hovered);
        let (from, room) = self.counter;
        let at = (
            from + room - painter.scaled(6.0) - painter.width(Face::Small, &self.text),
            scale.centered(Face::Small, rect.top, row),
        );
        let color = if self.has_error {
            theme.error
        } else {
            theme.dim
        };
        painter.write(Face::Small, &self.text, at, color);
        let ring = scale.size(1.0);
        let rule = from + room + painter.scaled(2.0);
        let tall = scale.size(24.0);
        let top = rect.top + (row as i32 - tall as i32) / 2;
        let hair = painter.raised_hair();
        painter
            .out
            .fill((rule, rule + ring as f32), top, tall, hair);
        for (&(button, sign, _), place) in BUTTONS.iter().zip(self.buttons) {
            painter.icon_button((sign, theme.dim), ghost(button, place));
        }
        let Some((_, solid)) = self.replace else {
            return;
        };
        let under = rect.top + row as i32;
        painter
            .out
            .fill((rect.left, rect.right()), under, ring, hair);
        let labels = [
            (FindButton::ReplaceAll, UiText::ReplaceAll),
            (FindButton::Replace, UiText::Replace),
        ];
        for (rect, (button, label)) in solid.into_iter().zip(labels) {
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
    /// Переключатели поиска в окошке; `on` - какие включены.
    pub(super) fn switches(
        &mut self,
        places: &[(SearchToggle, Rect); 3],
        on: [bool; 3],
        hovered: Option<FindSpot>,
    ) {
        let theme = &self.style.theme;
        for ((&(switch, rect), (_, sign, ..)), on) in places.iter().zip(SWITCHES).zip(on) {
            let ghost = GhostButton {
                rect,
                radius: 4.0,
                surface: theme.raised,
                hovered: hovered == Some(FindSpot::Switch(switch)),
                is_on: on,
                disabled: false,
            };
            self.icon_button((sign, theme.dim), ghost);
        }
    }
}

/// Размеры при масштабе 1 (`pc-search.is-floating`): ширина окошка и высота его строки, поля
/// слева и справа, отступ от верха и от полосы прокрутки, кнопка-значок, промежуток.
pub(crate) const WIDTH: f32 = 560.0;
pub(crate) const HEIGHT: f32 = 36.0;
pub(crate) const LEFT: f32 = 6.0;
pub(crate) const RIGHT: f32 = 4.0;
pub(crate) const TOP: f32 = 8.0;
pub(crate) const EDGE_GAP: f32 = 22.0;
pub(crate) const BUTTON: f32 = 24.0;
pub(crate) const GAP: f32 = 4.0;
/// Самый широкий счётчик: место под него не зависит от числа найденного.
pub(crate) const WIDEST: &str = t(UiText::NoMatchesTitle);

/// Кнопки окошка по порядку и их действия.
pub(crate) const BUTTONS: [(FindButton, Icon, KeyAction); 3] = [
    (FindButton::Previous, Icon::ArrowUp, KeyAction::FindPrev),
    (FindButton::Next, Icon::ArrowDown, KeyAction::FindNext),
    (FindButton::Close, Icon::X, KeyAction::CommonCancel),
];

/// Окошко поиска по файлу для отрисовки.
pub struct FindView<'a> {
    pub input: crate::draw::InputView<'a>,
    /// Поле замены, если строка замены открыта; фокус у него, а не у поля поиска - `on_replace`.
    pub replace: Option<crate::draw::InputView<'a>>,
    pub on_replace: bool,
    /// Фокус у окошка: у поля с фокусом - кольцо фокуса и курсор.
    pub focus: bool,
    /// Включены ли учёт регистра, целое слово и регулярное выражение.
    pub switches: [bool; 3],
    /// Номер выделенного вхождения от нуля, если оно выделено, и число вхождений; `None` -
    /// искать нечего.
    pub counter: Option<(Option<usize>, usize)>,
    /// Ошибка в выражении - на месте счётчика.
    pub bad: Option<&'a str>,
}

#[cfg(test)]
pub(super) mod tests {}
