//! Окошко поиска по файлу в правом верхнем углу редактора, как в IDEA: кнопка строки замены,
//! строка ввода, переключатели, счётчик найденного, кнопки к предыдущему, следующему и
//! закрытия; под ним - строка замены с полем и кнопками "заменить" и "заменить все".

use super::switches::switches_width;
use crate::draw::base::{
    Face, Painter, Rect,
    kit::{
        Area, Canvas, Elevation, FieldSpot, FieldState, Fill, FindButton, Ghost, Icon, Layer, Role,
        Solid, Target,
    },
    size,
};
use crate::keys::Act;
use crate::text::{Phrase, Text, t};

/// Размеры при масштабе 1 (`pc-search.is-floating`): ширина окошка и высота его строки, поля
/// слева и справа, отступ от верха и от полосы прокрутки, кнопка-значок, промежуток.
pub(crate) const WIDTH: f32 = 560.0;
pub(crate) const HEIGHT: f32 = 36.0;
pub(crate) const LEFT: f32 = 6.0;
pub(crate) const RIGHT: f32 = 4.0;
pub(crate) const TOP: f32 = 8.0;
pub(crate) const AWAY: f32 = 22.0;
pub(crate) const BUTTON: f32 = 24.0;
pub(crate) const GAP: f32 = 4.0;
/// Самый широкий счётчик: место под него не зависит от числа найденного.
pub(crate) const WIDEST: &str = t(Text::NoMatchesTitle);

/// Кнопки окошка по порядку и их действия.
pub(crate) const BUTTONS: [(FindButton, Icon, Act); 3] = [
    (FindButton::Previous, Icon::ArrowUp, Act::FindPrev),
    (FindButton::Next, Icon::ArrowDown, Act::FindNext),
    (FindButton::Close, Icon::X, Act::CommonCancel),
];

/// Окошко поиска по файлу для отрисовки.
pub struct FindView<'a> {
    pub input: crate::draw::base::Input<'a>,
    /// Поле замены, если строка замены открыта; клавиши у него, а не у поля поиска - `on_replace`.
    pub replace: Option<crate::draw::base::Input<'a>>,
    pub on_replace: bool,
    /// Клавиши у окошка: у поля с клавишами - кольцо фокуса и курсор.
    pub focus: bool,
    /// Включены ли учёт регистра, целое слово и регулярное выражение.
    pub switches: [bool; 3],
    /// Номер выделенного вхождения от нуля, если оно выделено, и число вхождений; `None` -
    /// искать нечего.
    pub counter: Option<(Option<usize>, usize)>,
    /// Ошибка в выражении - на месте счётчика.
    pub bad: Option<&'a str>,
}

/// Части окошка: оно само, кнопка строки замены, строка ввода (левый край и ширина),
/// переключатели (левый край), счётчик, кнопки и строка замены: поле, кнопки "заменить"
/// и "заменить все".
struct FindbarLayout {
    frame: Rect,
    expand: Rect,
    field: (f32, f32),
    switches: f32,
    counter: (f32, f32),
    buttons: [Rect; 3],
    replace: Option<((f32, f32), [Rect; 2])>,
}

impl Painter {
    /// Части окошка в редакторе `area`; `counter` - надпись на месте счётчика, `replacing` -
    /// открыта строка замены.
    fn findbar_parts(
        &mut self,
        scale: f32,
        area: Area,
        (counter, replacing): (&str, bool),
    ) -> FindbarLayout {
        let width = (WIDTH * scale).min(area.width as f32);
        let row = size(HEIGHT, scale);
        let left = (area.width as f32 - width - AWAY * scale).max(0.0);
        let frame = Rect {
            left,
            top: (TOP * scale) as i32,
            width,
            height: if replacing { 2 * row } else { row },
        };
        let side = size(BUTTON, scale);
        let button_top = frame.top + (row as i32 - side as i32) / 2;
        let square = |left: f32, top: i32| Rect {
            left,
            top,
            width: side as f32,
            height: side,
        };
        let mut right = frame.right() - RIGHT * scale;
        let mut buttons = [frame; 3];
        for button in buttons.iter_mut().rev() {
            right -= side as f32;
            *button = square(right, button_top);
            right -= GAP * scale;
        }
        let widest = self.measure(Face::Small, WIDEST, scale);
        let counter_width = widest.max(self.measure(Face::Small, counter, scale)) + 12.0 * scale;
        let counter = (right - counter_width, counter_width);
        let switches = counter.0 - GAP * scale - switches_width(scale);
        let expand = square(left + LEFT * scale, button_top);
        let field_left = expand.right() + 8.0 * scale;
        let field = (field_left, (switches - 8.0 * scale - field_left).max(0.0));
        let replace = replacing.then(|| {
            let top = frame.top + row as i32 + (row as i32 - side as i32) / 2;
            let mut right = frame.right() - RIGHT * scale;
            let mut solid = [frame; 2];
            for (button, label) in solid.iter_mut().zip([Text::ReplaceAll, Text::Replace]) {
                let width = self.solid_width(scale, BUTTON, (None, t(label), None));
                *button = Rect {
                    left: right - width,
                    top,
                    width,
                    height: side,
                };
                right -= width + GAP * scale;
            }
            let field = (field_left, (right - 8.0 * scale - field_left).max(0.0));

            (field, solid)
        });

        FindbarLayout {
            frame,
            expand,
            field,
            switches,
            counter,
            buttons,
            replace,
        }
    }

    /// Поле поиска (`replace` - поле замены) окошка: от кнопки строки замены до переключателей
    /// (у поля замены - до кнопок) по всей высоте своей строки, без своей рамки.
    fn findbar_field(
        &mut self,
        parts: &FindbarLayout,
        scale: f32,
        replace: bool,
    ) -> Option<FieldSpot> {
        let row = size(HEIGHT, scale);
        let ((left, width), top) = match (replace, parts.replace) {
            (false, _) => (parts.field, parts.frame.top),
            (true, Some((field, _))) => (field, parts.frame.top + row as i32),
            (true, None) => return None,
        };

        Some(FieldSpot {
            rect: Rect {
                left: left - 4.0 * scale,
                top,
                width: width + 4.0 * scale,
                height: row,
            },
            text: (left, width),
            face: Face::Mono,
            frame: None,
        })
    }

    /// Рисует окошко `view`.
    /// В карте попаданий: кнопки окошка - `Target::Find` (`Button`), переключатели -
    /// `Target::Switch` (`Toggle`), поле поиска - полем 0, поле замены - полем 1.
    pub fn findbar(&mut self, canvas: &mut Canvas, scale: f32, view: FindView) {
        let theme = self.theme;
        let counter = view.counter;
        let (text, color) = match (view.bad, counter) {
            (Some(bad), _) => (bad.to_owned(), theme.error),
            (None, None) => (String::new(), theme.dim),
            (None, Some((_, 0))) => (WIDEST.to_owned(), theme.error),
            (None, Some((Some(at), count))) => (
                Phrase::OfTotal {
                    at: at + 1,
                    total: count,
                }
                .to_string(),
                theme.dim,
            ),
            (None, Some((None, count))) => (count.to_string(), theme.dim),
        };
        let parts = self.findbar_parts(scale, canvas.area, (&text, view.replace.is_some()));
        let frame = parts.frame;
        let row = size(HEIGHT, scale);
        let canvas = &mut canvas.above(Layer::Over);
        self.float(canvas, scale, frame, Elevation::Low);
        let ghost = |target, rect| Ghost {
            rect,
            radius: 4.0,
            surface: theme.raised,
            target: Target::Find(target),
            role: Role::Button,
            disabled: false,
        };
        let chevron = match view.replace {
            Some(_) => Icon::ChevronDown,
            None => Icon::ChevronRight,
        };
        let expand = ghost(FindButton::Expand, parts.expand);
        self.icon_button(canvas, scale, (chevron, theme.dim), expand, false);
        self.tip(
            Target::Find(FindButton::Expand),
            crate::draw::base::Tip::Button {
                name: t(Text::ReplaceRow),
                act: Some(crate::keys::Act::ReplaceInFile),
            },
        );
        let fields = [Some(view.input), view.replace];
        for (id, input) in fields.into_iter().enumerate() {
            let (Some(input), Some(spot)) = (input, self.findbar_field(&parts, scale, id == 1))
            else {
                continue;
            };
            let look = FieldState {
                id,
                focus: view.focus && view.on_replace == (id == 1),
                error: false,
            };
            self.input_field(canvas, scale, spot, input, look);
        }
        let place = (parts.switches, frame.top, row);
        self.switches(canvas, scale, place, (theme.raised, view.switches));
        let (from, room) = parts.counter;
        let wide = self.measure(Face::Small, &text, scale);
        let at = (
            from + room - 6.0 * scale - wide,
            Face::Small.centered(frame.top, row, scale),
        );
        self.write(canvas, scale, Face::Small, &text, at, color);
        // Черта между счётчиком и кнопками.
        let ring = size(1.0, scale);
        let rule = from + room + 2.0 * scale;
        let tall = size(24.0, scale);
        let rule_top = frame.top + (row as i32 - tall as i32) / 2;
        canvas.fill(rule, rule + ring as f32, rule_top, tall, self.raised_hair());
        // К соседнему вхождению и к замене - только когда они есть.
        let none = view.bad.is_some() || counter.is_none_or(|(_, count)| count == 0);
        for (&(target, sign, act), &button) in BUTTONS.iter().zip(&parts.buttons) {
            let ghost = Ghost {
                disabled: target != FindButton::Close && none,
                ..ghost(target, button)
            };
            self.icon_button(canvas, scale, (sign, self.theme.dim), ghost, false);
            let name = match target {
                FindButton::Close => t(Text::CloseFind),
                _ => act.name(),
            };
            let act = Some(act);
            self.tip(
                Target::Find(target),
                crate::draw::base::Tip::Button { name, act },
            );
        }
        if let Some((_, solid)) = parts.replace {
            let hair = self.raised_hair();
            let under = frame.top + row as i32;
            canvas.fill(frame.left, frame.right(), under, ring, hair);
            let labels = [
                (FindButton::ReplaceAll, Text::ReplaceAll),
                (FindButton::Replace, Text::Replace),
            ];
            for (rect, (target, label)) in solid.into_iter().zip(labels) {
                let button = Solid {
                    rect,
                    kind: Fill::Secondary,
                    surface: theme.raised,
                    target: Target::Find(target),
                    disabled: none,
                    focus: false,
                    sign: None,
                    label: t(label),
                    key: None,
                };
                self.solid(canvas, scale, button);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findbar_buttons_field_and_surface_are_in_the_map_above_the_editor() {
        let mut painter = Painter::new();
        let (width, height) = (1000, 600);
        let area = Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        let parts = painter.findbar_parts(1.0, area, ("", false));
        let input = crate::draw::base::Input {
            text: "поиск",
            caret: Some(0),
            selection: None,
        };
        let mut pixels = vec![0; width * height];
        let mut canvas = Canvas::new(&mut pixels, width, area);
        painter.zone(
            &canvas,
            crate::draw::base::Zone::Pane,
            crate::draw::base::kit::Role::Text,
        );
        let view = FindView {
            input,
            replace: None,
            on_replace: false,
            focus: true,
            switches: [false; 3],
            counter: None,
            bad: None,
        };
        painter.findbar(&mut canvas, 1.0, view);
        let middle = |rect: Rect| {
            (
                f64::from(rect.left + rect.width / 2.0),
                f64::from(rect.top) + rect.height as f64 / 2.0,
            )
        };
        let at = |painter: &Painter, point| {
            let hit = painter.hits().at(point);
            hit.map(|hit| (hit.target, hit.layer))
        };
        // Без найденного к соседнему вхождению не перейти: эти кнопки отключены.
        for (&(target, _, _), &button) in BUTTONS.iter().zip(&parts.buttons) {
            assert_eq!(
                at(&painter, middle(button)),
                Some((Target::Find(target), Layer::Over))
            );
            let off = (painter.hits().at(middle(button))).is_some_and(|hit| hit.disabled);
            assert_eq!(off, target != FindButton::Close);
        }
        let y = middle(parts.frame).1;
        // В окошке на счётчике - его поверхность, мимо окошка - редактор.
        let counter = f64::from(parts.counter.0 + 2.0);
        let float = Target::Zone(crate::draw::base::Zone::Float);
        assert_eq!(at(&painter, (counter, y)), Some((float, Layer::Over)));
        let pane = Target::Zone(crate::draw::base::Zone::Pane);
        assert_eq!(at(&painter, (5.0, y)), Some((pane, Layer::Base)));
        assert!(parts.frame.right() <= 1000.0 - AWAY);
        let cell = painter.measure(Face::Mono, "п", 1.0);
        let x = f64::from(parts.field.0 + 2.0 * cell);
        assert_eq!(at(&painter, (x, y)), Some((Target::Field(0), Layer::Over)));
        let field = painter.field_spot(0).expect("поле окошка");
        assert_eq!(painter.field_hit(1.0, field, input, (x, y)), Some(2));
    }

    #[test]
    fn replace_row_holds_its_field_and_buttons_and_switches_show_their_state() {
        let mut painter = Painter::new();
        let (width, height) = (1000, 600);
        let area = Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        let input = |text| crate::draw::base::Input {
            text,
            caret: Some(0),
            selection: None,
        };
        let mut pixels = vec![0; width * height];
        let mut canvas = Canvas::new(&mut pixels, width, area);
        let view = FindView {
            input: input("a"),
            replace: Some(input("b")),
            on_replace: true,
            focus: true,
            switches: [true, false, true],
            counter: Some((None, 3)),
            bad: None,
        };
        painter.findbar(&mut canvas, 1.0, view);
        let parts = painter.findbar_parts(1.0, area, ("3", true));
        let ((left, _), solid) = parts.replace.expect("строка замены");
        let y = f64::from(solid[0].top) + 4.0;
        let hit = |x: f32| painter.hits().at((f64::from(x) + 2.0, y)).unwrap();
        assert_eq!(hit(left).target, Target::Field(1));
        assert_eq!(
            hit(solid[0].left).target,
            Target::Find(FindButton::ReplaceAll)
        );
        assert_eq!(hit(solid[1].left).target, Target::Find(FindButton::Replace));
        assert!(!hit(solid[0].left).disabled);
        let switch = (painter.hits())
            .find(Target::Switch(crate::draw::base::SearchToggle::Word))
            .unwrap();
        assert_eq!(switch.role, Role::Toggle);
        assert!(
            painter
                .field_spot(1)
                .is_some_and(|spot| spot.rect.top > parts.frame.top)
        );
    }
}
