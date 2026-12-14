//! Мышь (C27): вход - `handle`, таблица "нажатие, протяжка, отпускание -> сообщение владельцу" -
//! `dispatch`, состояние - `state`; колесо и тачпад - `wheel`.

use std::time::{Duration, Instant};

use pepe_core::Cursor;

use crate::app::{Cx, Fx, Layers, Place};
use crate::editor::texts::msg::Edge;
use crate::paint::{ModalSpot, Target};
use msg::{Button, Scroll};
use state::Drag;

pub(crate) mod commands;
mod dispatch;
mod handle;
pub(crate) mod msg;
mod state;
pub(crate) mod wheel;

pub(crate) use state::Mouse;

/// Таблица `dispatch.rs`: только чтение себя и `Cx`, эффекты - через `Fx`.
trait Dispatch {
    fn press(&self, left: Left, layers: Layers, cx: &Cx, fx: &mut Fx<Mouse>);
    fn walk(&self, button: Button, fx: &mut Fx<Mouse>);
    fn pull(&self, pull: Pull, cx: &Cx, fx: &mut Fx<Mouse>);
    fn release(&self, drag: Drag, pull: Pull, fx: &mut Fx<Mouse>);
    fn cancel(&self, drag: Option<Drag>, fx: &mut Fx<Mouse>);
    fn panel(&self, target: Target, layers: Layers, cx: &Cx, fx: &mut Fx<Mouse>);
}

/// Шаг протяжки, разобранный по сетке прошлого кадра: указатель в точке окна, место текста под
/// ним (у протяжки выделения - на крайней целой строке и колонке, если он за краем), символ поля
/// ввода, шаг у края текста.
#[derive(Clone, Copy, Debug)]
struct Pull {
    at: (f64, f64),
    place: Option<(Place, Cursor)>,
    char: Option<usize>,
    edge: Option<Edge>,
}

/// Нажатие левой кнопки, разобранное по карте прошлого кадра и слоям (строки C27).
#[derive(Clone, Copy, Debug)]
enum Left {
    /// Поле ввода `id` (`setup` - вкладки "Клавиши"): символ `at`, нажатие `clicks`-е подряд.
    Field {
        id: usize,
        at: usize,
        clicks: usize,
        setup: bool,
    },
    /// Строка окошка списка или всплывающего списка веток.
    Line(usize),
    /// Текст панели или предпросмотра поиска: место (у второго нажатия - символ под
    /// указателем), нажатие `clicks`-е подряд.
    Text {
        place: Place,
        at: Cursor,
        clicks: usize,
    },
    /// Место открытого окошка (не шапка).
    Modal(ModalSpot),
    /// Шапка окошка в точке окна: окошко тянут.
    Head((f64, f64)),
    /// Полоса прокрутки на высоте от верха области текста: ползунок тянут.
    Thumb(f64),
    /// Кнопка вопроса о файле без окошка.
    Answer(usize),
    /// Знак у строки или отметка замечаний.
    Sign(Target),
    /// Над текстом, но места в нём нет.
    Missed,
    /// Строка, шапка или полоска панели файлов.
    Panel(Target),
    /// Строки, которые таблица ещё не разбирает: старый путь.
    Old,
}

/// Ввод, который таблица `Mouse` ещё не разбирает: старый путь указателя.
#[derive(Clone, Copy, Debug)]
enum Pointer {
    Press(Button),
    Release,
    Moved,
    Wheel(Scroll),
}

/// Старый путь ввода `pointer` (строки C27 задач Т21г, Т21в и шапки экрана настроек Т15в).
fn old(pointer: Pointer, fx: &mut Fx<Mouse>) {
    // мост: Т21в
    fx.legacy("мышь", move |app| match pointer {
        Pointer::Press(Button::Left) => app.toggling(crate::app::App::left_press),
        Pointer::Press(_) => app.right_press(),
        Pointer::Release => app.left_release(),
        Pointer::Moved => app.pointer_moved(),
        Pointer::Wheel(scroll) => app.wheel_event(scroll),
    });
}

/// Наибольшее время между нажатиями двойного клика.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// Нажатия подряд в одно место `T`: второе - двойное, третье - тройное.
#[derive(Debug)]
pub(crate) struct Clicks<T> {
    last: Option<(Instant, T)>,
    count: usize,
}

impl<T> Default for Clicks<T> {
    fn default() -> Self {
        Self {
            last: None,
            count: 0,
        }
    }
}

impl<T: PartialEq> Clicks<T> {
    /// Нажатие в место `place` в момент `now`: которое оно подряд в это место.
    pub(crate) fn press(&mut self, now: Instant, place: T) -> usize {
        let again =
            (self.last.as_ref()).is_some_and(|(at, was)| *was == place && now - *at < DOUBLE_CLICK);
        self.count = if again { self.count + 1 } else { 1 };
        self.last = Some((now, place));

        self.count
    }

    /// Следующее нажатие считается первым.
    pub(crate) fn reset(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_count_presses_in_one_place_within_the_pause() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let mut clicks = Clicks::default();
        assert_eq!(clicks.press(at(0), 5), 1);
        assert_eq!(clicks.press(at(100), 5), 2);
        assert_eq!(clicks.press(at(200), 5), 3);
        assert_eq!(clicks.press(at(300), 6), 1);
        assert_eq!(clicks.press(at(300) + DOUBLE_CLICK, 6), 1);
        clicks.reset();
        assert_eq!(clicks.press(at(5000), 6), 1);
    }

    /// Нажатие в поле строки поиска в файле - курсор в нём, протяжка влево за поле - выделение до
    /// начала; клавиши - полю.
    #[test]
    fn press_and_pull_in_the_find_field_select_up_to_the_pointer() {
        use crate::app::harness::{Button, Harness, Mods, Scene, Target, scenario};
        let pull = |h: &mut Harness| {
            h.key("Ctrl+F");
            for key in ["A", "B", "C"] {
                h.key(key);
            }
            let (x, y) = h.spot(Target::Field(0));
            h.press((x, y), Button::Left, Mods::NONE);
            h.pointer((x - 1000.0, y));
            h.release((x - 1000.0, y));
        };
        let h = scenario!(
            Mouse,
            scene: |s: Scene| s.project(&[("a.txt", "abc")]).open("a.txt"),
            steps: pull,
        );
        let prompt = h.view::<crate::search::prompt::Prompt>();
        let line = prompt.line().expect("строка поиска");
        assert_eq!(line.field.input().selection, Some((0, 3)));
        assert!(prompt.typing());
    }

    #[test]
    fn reset_after_panic_on_press_forgets_presses_and_keeps_the_text() {
        use crate::app::harness::{Button, Harness, Mods, Part, Scene, Step, Target, scenario};
        let fall = |h: &mut Harness| {
            let at = h.spot(Target::Text);
            h.panic_in(Part::Mouse, Step::Msg("Press"));
            h.press(at, Button::Left, Mods::NONE);
            h.press(at, Button::Left, Mods::NONE);
        };
        let h = scenario!(
            Mouse,
            scene: |s: Scene| s.project(&[("a.txt", "один")]).open("a.txt"),
            steps: fall,
        );
        h.copies_agree();
        assert!(h.view::<Mouse>().dragging());
    }
}
