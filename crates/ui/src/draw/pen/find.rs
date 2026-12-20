//! Окошко поиска в файле и переключатели поиска: места частей, что под точкой, рисование.

use super::{FieldLook, Fill, Ghost, Pen, Solid};
use crate::{
    draw::base::{
        FindButton, FindView, Rect, SearchToggle,
        search::{
            findbar::{AWAY, BUTTON, BUTTONS, GAP, HEIGHT, LEFT, RIGHT, TOP, WIDEST, WIDTH},
            switches::{GAP as SWITCH_GAP, SIDE, SWITCHES, switches_width},
        },
    },
    draw::{Area, Elevation, Face, FieldSpot, Icon},
    keys::Act,
    text::{Phrase, Text, t},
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
    pub fn tip(self) -> Option<(&'static str, Option<Act>)> {
        match self {
            FindSpot::Switch(switch) => {
                let found = SWITCHES.iter().find(|(it, ..)| *it == switch);

                found.map(|&(_, _, name, act)| (t(name), Some(act)))
            }
            FindSpot::Button(FindButton::Expand) => {
                Some((t(Text::ReplaceRow), Some(Act::ReplaceInFile)))
            }
            FindSpot::Button(button) => {
                let &(_, _, act) = BUTTONS.iter().find(|(it, ..)| *it == button)?;
                let name = match button {
                    FindButton::Close => t(Text::CloseFind),
                    _ => act.name(),
                };

                Some((name, Some(act)))
            }
            FindSpot::Field(_) => None,
        }
    }
}

/// Места переключателей ряда с левым краем `left` посередине полосы (`top`, `height`).
pub(super) fn switch_places(
    pen: &Pen,
    (left, top, height): (f32, i32, usize),
) -> [(SearchToggle, Rect); 3] {
    let side = pen.look.scale.size(SIDE);
    let top = top + (height as i32 - side as i32) / 2;
    let mut left = left;

    SWITCHES.map(|(switch, ..)| {
        let rect = Rect {
            left,
            top,
            width: side as f32,
            height: side,
        };
        left += side as f32 + pen.ui(SWITCH_GAP);

        (switch, rect)
    })
}

/// Окошко поиска в файле в углу редактора; места - от угла его области.
pub struct FindPlace {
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
    none: bool,
    text: String,
    wrong: bool,
}

impl FindPlace {
    pub fn new(pen: &Pen, view: &FindView, area: Area) -> Self {
        let (text, wrong) = match (view.bad, view.counter) {
            (Some(bad), _) => (bad.to_owned(), true),
            (None, None) => (String::new(), false),
            (None, Some((_, 0))) => (WIDEST.to_owned(), true),
            (None, Some((Some(at), total))) => {
                (Phrase::OfTotal { at: at + 1, total }.to_string(), false)
            }
            (None, Some((None, count))) => (count.to_string(), false),
        };
        let scale = pen.look.scale;
        let width = pen.ui(WIDTH).min(area.width as f32);
        let row = scale.size(HEIGHT);
        let left = (area.width as f32 - width - pen.ui(AWAY)).max(0.0);
        let replacing = view.replace.is_some();
        let rect = Rect {
            left,
            top: pen.ui(TOP) as i32,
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
        let mut right = rect.right() - pen.ui(RIGHT);
        let mut buttons = [rect; 3];
        for button in buttons.iter_mut().rev() {
            right -= side as f32;
            *button = square(right);
            right -= pen.ui(GAP);
        }
        let widest = pen.width(Face::Small, WIDEST);
        let room = widest.max(pen.width(Face::Small, &text)) + pen.ui(12.0);
        let counter = (right - room, room);
        let switches = counter.0 - pen.ui(GAP) - switches_width(scale.ui);
        let expand = square(left + pen.ui(LEFT));
        let from = expand.right() + pen.ui(8.0);
        let field = (from, (switches - pen.ui(8.0) - from).max(0.0));
        let replace = replacing.then(|| {
            let mut right = rect.right() - pen.ui(RIGHT);
            let mut solid = [rect; 2];
            for (button, label) in solid.iter_mut().zip([Text::ReplaceAll, Text::Replace]) {
                let width = pen.solid_width(BUTTON, (None, t(label), None));
                *button = Rect {
                    left: right - width,
                    top: middle(rect.top + row as i32),
                    width,
                    height: side,
                };
                right -= width + pen.ui(GAP);
            }

            ((from, (right - pen.ui(8.0) - from).max(0.0)), solid)
        });

        FindPlace {
            rect,
            expand,
            field,
            switches: switch_places(pen, (switches, rect.top, row)),
            counter,
            buttons,
            replace,
            row,
            none: view.bad.is_some() || view.counter.is_none_or(|(_, count)| count == 0),
            text,
            wrong,
        }
    }

    /// Поле поиска или замены (`replace`).
    pub fn field(&self, pen: &Pen, replace: bool) -> Option<FieldSpot> {
        let ((left, width), top) = match replace {
            false => (self.field, self.rect.top),
            true => (self.replace?.0, self.rect.top + self.row as i32),
        };

        Some(FieldSpot {
            rect: Rect {
                left: left - pen.ui(4.0),
                top,
                width: width + pen.ui(4.0),
                height: self.row,
            },
            text: (left, width),
            face: Face::Mono,
            frame: None,
        })
    }

    /// Часть под точкой, её место и отключена ли она.
    pub fn under(&self, pen: &Pen, at: (f64, f64)) -> Option<(FindSpot, Rect, bool)> {
        let button = |(button, rect)| (FindSpot::Button(button), rect, self.off(button));
        let fields = [false, true].into_iter().filter_map(|replace| {
            let spot = self.field(pen, replace)?;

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

    fn off(&self, button: FindButton) -> bool {
        self.none && !matches!(button, FindButton::Expand | FindButton::Close)
    }

    pub fn paint(&self, pen: &mut Pen, view: &FindView, lit: Option<FindSpot>) {
        let (theme, scale) = (&pen.look.theme, pen.look.scale);
        let (rect, row) = (self.rect, self.row);
        pen.float(rect, Elevation::Low);
        let ghost = |button, rect| Ghost {
            rect,
            radius: 4.0,
            surface: theme.raised,
            lit: lit == Some(FindSpot::Button(button)) && !self.off(button),
            on: false,
            disabled: self.off(button),
        };
        let chevron = match view.replace {
            Some(_) => Icon::ChevronDown,
            None => Icon::ChevronRight,
        };
        pen.icon_button((chevron, theme.dim), ghost(FindButton::Expand, self.expand));
        for (id, input) in [Some(view.input), view.replace].into_iter().enumerate() {
            let replace = id == 1;
            if let Some((input, spot)) = input.zip(self.field(pen, replace)) {
                let look = FieldLook {
                    focus: view.focus && view.on_replace == replace,
                    lit: lit == Some(FindSpot::Field(id)),
                    error: false,
                };
                pen.field(spot, input, look);
            }
        }
        pen.switches(&self.switches, view.switches, lit);
        let (from, room) = self.counter;
        let at = (
            from + room - pen.ui(6.0) - pen.width(Face::Small, &self.text),
            scale.centered(Face::Small, rect.top, row),
        );
        let color = if self.wrong { theme.error } else { theme.dim };
        pen.write(Face::Small, &self.text, at, color);
        let ring = scale.size(1.0);
        let rule = from + room + pen.ui(2.0);
        let tall = scale.size(24.0);
        let top = rect.top + (row as i32 - tall as i32) / 2;
        let hair = pen.raised_hair();
        pen.out.fill((rule, rule + ring as f32), top, tall, hair);
        for (&(button, sign, _), place) in BUTTONS.iter().zip(self.buttons) {
            pen.icon_button((sign, theme.dim), ghost(button, place));
        }
        let Some((_, solid)) = self.replace else {
            return;
        };
        let under = rect.top + row as i32;
        pen.out.fill((rect.left, rect.right()), under, ring, hair);
        let labels = [
            (FindButton::ReplaceAll, Text::ReplaceAll),
            (FindButton::Replace, Text::Replace),
        ];
        for (rect, (button, label)) in solid.into_iter().zip(labels) {
            pen.solid(Solid {
                rect,
                kind: Fill::Secondary,
                surface: theme.raised,
                lit: lit == Some(FindSpot::Button(button)) && !self.none,
                disabled: self.none,
                focus: false,
                sign: None,
                label: t(label),
                key: None,
            });
        }
    }
}

impl Pen<'_> {
    /// Переключатели поиска на поднятой поверхности; `on` - какие включены.
    pub(super) fn switches(
        &mut self,
        places: &[(SearchToggle, Rect); 3],
        on: [bool; 3],
        lit: Option<FindSpot>,
    ) {
        let theme = &self.look.theme;
        for ((&(switch, rect), (_, sign, ..)), on) in places.iter().zip(SWITCHES).zip(on) {
            let ghost = Ghost {
                rect,
                radius: 4.0,
                surface: theme.raised,
                lit: lit == Some(FindSpot::Switch(switch)),
                on,
                disabled: false,
            };
            self.icon_button((sign, theme.dim), ghost);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::tests::{SIZE, same};
    use super::*;
    use crate::{
        draw::base::{Target, kit::Layer},
        draw::{Display, Fonts, Input, Look},
    };

    pub(in super::super) const AREA: Area = Area {
        left: 0,
        top: 0,
        width: SIZE.0,
        height: SIZE.1,
    };

    pub(in super::super) fn input(text: &str) -> Input<'_> {
        Input {
            text,
            caret: Some(1),
            selection: None,
        }
    }

    /// Место карты попаданий рабочего редактора.
    pub(in super::super) fn target(spot: FindSpot) -> Target {
        match spot {
            FindSpot::Field(id) => Target::Field(id),
            FindSpot::Switch(switch) => Target::Switch(switch),
            FindSpot::Button(button) => Target::Find(button),
        }
    }

    fn views() -> impl Iterator<Item = (Option<&'static str>, [bool; 3], FindView<'static>)> {
        let counters = [None, Some((None, 0)), Some((None, 12)), Some((Some(2), 5))];

        counters.into_iter().enumerate().map(|(at, counter)| {
            let replace = (at % 2 == 1).then_some("bar");
            let switches = [at == 0, at == 1, at == 2];
            let view = FindView {
                input: input("foo"),
                replace: replace.map(input),
                on_replace: at == 3,
                focus: at != 2,
                switches,
                counter,
                bad: (at == 2).then_some("знак 2: не закрыта ("),
            };

            (replace, switches, view)
        })
    }

    #[test]
    fn find_bar_is_drawn_and_hit_as_by_the_painter() {
        let lights = [
            None,
            Some(FindSpot::Button(FindButton::Next)),
            Some(FindSpot::Button(FindButton::Expand)),
            Some(FindSpot::Button(FindButton::Replace)),
            Some(FindSpot::Switch(SearchToggle::Word)),
        ];
        for lit in lights {
            for at in 0..views().count() {
                let view = || views().nth(at).unwrap().2;
                // Отключённое под указатель не попадает.
                let none = views().nth(at).is_some_and(|(.., view)| {
                    view.bad.is_some() || view.counter.is_none_or(|(_, count)| count == 0)
                });
                let off = [FindButton::Next, FindButton::Replace].map(FindSpot::Button);
                let lit = lit.filter(|spot| !none || !off.contains(spot));
                same(
                    |painter, canvas, ui| {
                        painter.hover(lit.map_or(Target::Nothing, target));
                        painter.findbar(canvas, ui, view());
                    },
                    |pen| FindPlace::new(pen, &view(), AREA).paint(pen, &view(), lit),
                );
            }
        }
        let (look, fonts) = (Look::clone(&crate::draw::USUAL), Fonts::new());
        for (.., view) in views() {
            let (mut painter, mut pixels) =
                (crate::draw::base::Painter::new(), vec![0; SIZE.0 * SIZE.1]);
            let canvas = &mut crate::draw::base::tests::whole(&mut pixels, SIZE.0);
            let out = &mut Display::default();
            let pen = Pen {
                out,
                look: &look,
                fonts: &fonts,
            };
            let place = FindPlace::new(&pen, &view, AREA);
            painter.findbar(canvas, 1.0, view);
            for (x, y) in (0..SIZE.0)
                .step_by(3)
                .flat_map(|x| (0..90).step_by(4).map(move |y| (x, y)))
            {
                let at = (x as f64, y as f64);
                let theirs = painter.hits().at(at).filter(|hit| hit.layer == Layer::Over);
                let theirs = theirs.filter(|hit| !matches!(hit.target, Target::Zone(_)));
                let own = place.under(&pen, at);
                assert_eq!(
                    own.map(|(spot, _, off)| (target(spot), off)),
                    theirs.map(|hit| (hit.target, hit.disabled)),
                    "{at:?}"
                );
            }
        }
    }
}
