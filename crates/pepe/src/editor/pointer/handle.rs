//! Вход `Mouse` (C27): нажатие, отпускание, движение и колесо от цикла, отмена протяжки от
//! `Keymap`. Что под указателем - по карте прошлого кадра, место текста - `Cx.measure.locate`;
//! счёт нажатий, протяжка и её шаг у края текста - здесь, сообщения владельцам - таблица
//! `dispatch.rs`.

use std::time::{Duration, Instant};

use pepe_core::Cursor;
use winit::dpi::PhysicalPosition;

use super::msg::{Button, MouseMsg};
use super::state::{Drag, Mouse};
use super::{Dispatch, Left, Pointer, Pull, old};
use crate::app::{Component, Cx, Fact, Fx, InputKind, Layer, Layers, Part, Place, ask::Never};
use crate::editor::texts::msg::Edge;
use crate::keymap::msg::Gesture;
use crate::paint::{self, ModalSpot, Target, Zone};

/// Имена сроков в трассе.
const TIP_DEADLINE: &str = "подсказка под указателем";
const EDGE_DEADLINE: &str = "протяжка у края";
/// Шаг протяжки выделения, пока указатель за краем текста.
const EDGE_STEP: Duration = Duration::from_millis(16);
/// Наибольший учитываемый промежуток между шагами у края, в секундах.
const EDGE_MOST: f64 = 0.05;

impl Mouse {
    /// Указатель в точке окна `at`: часть окна, цель, вид и подсказка по карте прошлого кадра,
    /// место от левого верха редактора.
    fn aim(&mut self, at: (f64, f64), cx: &Cx) {
        let hits = cx.measure.hits();
        let zone = hits.zone(at).unwrap_or(Zone::Pane);
        let paint::PointerHit { hot, icon, tip, .. } = hits.pointer_hit(at);
        let pane = cx.geometry.pane.0;
        let local = (at.0 - f64::from(pane.left), at.1 - f64::from(pane.top));
        self.window = PhysicalPosition::new(at.0, at.1);
        self.place(
            (zone, PhysicalPosition::new(local.0, local.1)),
            (icon, tip, hot),
        );
    }

    /// Левая кнопка в точке `at` (C27 шаг 0): строка по карте и слоям, счёт нажатий и начатая
    /// протяжка.
    fn left(&mut self, at: (f64, f64), layers: Layers, cx: &mut Cx) -> Left {
        (self.drag, self.edge) = (None, None);
        let keys = layers.has(Layer::Keys) || layers.has(Layer::KeysRecording);
        match self.hot {
            Target::Field(id) => {
                let Some(char) = cx.measure.field(id, at) else {
                    return Left::Old;
                };
                let clicks = self.input_clicks.press(cx.now, char);
                if clicks == 1 {
                    self.drag = Some(Drag::Field { id, setup: keys });
                }
                return Left::Field {
                    id,
                    at: char,
                    clicks,
                    setup: keys,
                };
            }
            Target::Line(row) if !layers.has(Layer::Peek) => return Left::Line(row),
            Target::Peek if layers.has(Layer::Peek) => return self.text(at, cx),
            Target::Modal(ModalSpot::Head) => {
                self.drag = Some(Drag::Head);
                return Left::Head(at);
            }
            Target::Modal(spot) if layers.has(Layer::Modal) => return Left::Modal(spot),
            Target::Modal(ModalSpot::Button(button)) if layers.has(Layer::Question) => {
                return Left::Answer(button);
            }
            _ => {}
        }
        if matches!(self.zone, Zone::Panel | Zone::Rail)
            && matches!(self.hot, Target::Row(_) | Target::Head(_) | Target::Rail)
        {
            let pressed = !layers.has(Layer::PromptList) && !layers.has(Layer::Menu);
            if pressed && matches!(self.hot, Target::Row(_)) {
                self.drag = Some(Drag::Tree);
            }
            return Left::Panel(self.hot);
        }
        let pane = self.zone == Zone::Pane && !layers.has(Layer::Setup);
        match self.hot {
            _ if !pane || layers.has(Layer::Welcome) => Left::Old,
            Target::Sign(_)
            | Target::Contract(..)
            | Target::Fold(..)
            | Target::Plate(..)
            | Target::Doc(_)
            | Target::Mark(_) => {
                self.clicks.reset();
                Left::Sign(self.hot)
            }
            Target::Scrollbar => {
                (self.drag, self.hovered) = (Some(Drag::Thumb), true);
                self.clicks.reset();
                Left::Thumb(at.1 - f64::from(cx.geometry.pane.0.top))
            }
            Target::Text => self.text(at, cx),
            _ => Left::Old,
        }
    }

    /// Указатель в точке окна `at` при протяжке: символ поля, место текста; у протяжки выделения
    /// точка за краем текста встаёт на крайнюю целую строку и колонку, шаг у края заводится или
    /// снимается.
    fn pull_at(&mut self, at: (f64, f64), cx: &mut Cx) -> Pull {
        let mut pull = Pull {
            at,
            place: None,
            char: None,
            edge: None,
        };
        match self.drag {
            Some(Drag::Field { id, .. }) => pull.char = cx.measure.field(id, at),
            Some(Drag::Peek) => {
                pull.place = cx
                    .measure
                    .locate(at)
                    .filter(|(place, _)| *place == Place::Peek);
            }
            Some(Drag::Text) => {
                pull.place = self.inside(at, cx);
                let beyond = self.beyond(at, cx);
                self.edge = match beyond {
                    true => self.edge.or(Some(cx.now)),
                    false => None,
                };
            }
            _ => {}
        }

        pull
    }

    /// Место текста панели с клавишами у точки окна `at`, сдвинутой внутрь области текста.
    fn inside(&self, at: (f64, f64), cx: &Cx) -> Option<(Place, Cursor)> {
        let pane = cx.geometry.pane.0;
        let (left, top) = (f64::from(pane.left), f64::from(pane.top));
        let x = at.0.clamp(left, (f64::from(pane.right()) - 1.0).max(left));
        let y = at.1.clamp(top, (top + pane.height as f64 - 1.0).max(top));

        cx.measure
            .locate((x, y))
            .filter(|(place, _)| *place == Place::Pane(false))
    }

    /// Указатель в точке окна `at` за краем текста панели с клавишами: выше или ниже области,
    /// правее начала полосы прокрутки, левее первой колонки текста (место у точки - то же, что у
    /// левого края области).
    fn beyond(&self, at: (f64, f64), cx: &mut Cx) -> bool {
        let pane = cx.geometry.pane.0;
        let (x, y) = (at.0 - f64::from(pane.left), at.1 - f64::from(pane.top));
        let width = (pane.right() - pane.left) as usize;
        let bar = paint::bar_left(width, cx.geometry.scale as f32) as f64;
        if y < 0.0 || y > pane.height as f64 || x > bar {
            return true;
        }
        let first = self.inside((f64::from(pane.left), at.1), cx);

        x < 0.0 || first.is_some() && self.inside(at, cx) == first
    }

    /// Шаг протяжки выделения у края к `now`: указатель всё ещё за краем - шаг с прокруткой,
    /// иначе шаги кончились.
    fn edge_step(&mut self, now: Instant, cx: &mut Cx, fx: &mut Fx<Self>) {
        let Some(before) = self.edge.take() else {
            return;
        };
        let at = (self.window.x, self.window.y);
        if self.drag != Some(Drag::Text) || !self.beyond(at, cx) {
            return;
        }
        self.edge = Some(now);
        let pane = cx.geometry.pane.0;
        let edge = Edge {
            at: (at.0 - f64::from(pane.left), at.1 - f64::from(pane.top)),
            seconds: (now - before).as_secs_f64().min(EDGE_MOST),
        };
        let pull = Pull {
            at,
            place: self.inside(at, cx),
            char: None,
            edge: Some(edge),
        };
        self.pull(pull, cx, fx);
    }

    /// Нажатие в текст в точке `at`: место по сетке прошлого кадра; одиночное без Alt и Ctrl
    /// начинает протяжку выделения.
    fn text(&mut self, at: (f64, f64), cx: &mut Cx) -> Left {
        let Some((place, cursor)) = cx.measure.locate(at) else {
            self.clicks.reset();
            return Left::Missed;
        };
        let clicks = self.clicks.press(cx.now, (place, cursor));
        let plain = !Gesture::AddCaret.held(self.mods) && !Gesture::Jump.held(self.mods);
        if clicks == 1 && plain {
            self.drag = Some(match place {
                Place::Peek => Drag::Peek,
                Place::Pane(_) => Drag::Text,
            });
        }
        let at = match clicks {
            2 => letter(at, cursor, cx),
            _ => cursor,
        };

        Left::Text { place, at, clicks }
    }
}

/// Символ под точкой `at` у границы `cursor`: граница на полсимвола левее точки.
fn letter(at: (f64, f64), cursor: Cursor, cx: &mut Cx) -> Cursor {
    let cell = f64::from(cx.measure.cell_width(cx.geometry.scale as f32));
    let left = cx.measure.locate((at.0 - cell / 2.0, at.1));

    left.map(|(_, left)| left)
        .filter(|left| left.line == cursor.line)
        .unwrap_or(cursor)
}

impl Component for Mouse {
    const PART: Part = Part::Mouse;
    type Msg = MouseMsg;
    type Answer = Never;

    fn handle(&mut self, msg: MouseMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            MouseMsg::Press { button, at, layers } => {
                self.aim(at, cx);
                match button {
                    Button::Left => {
                        let left = self.left(at, layers, cx);
                        self.press(left, layers, cx, fx);
                    }
                    Button::Back | Button::Forward => self.walk(button, fx),
                    Button::Right => old(Pointer::Press(button), fx),
                    Button::Middle => {}
                }
            }
            MouseMsg::Release {
                button: Button::Left,
                at,
            } => {
                let edged = self.edge.take().is_some();
                let pull = self.pull_at(at, cx);
                self.edge = None;
                if let Some(drag) = self.drag.take() {
                    let place = pull.place.filter(|_| edged);
                    self.release(drag, Pull { place, ..pull }, fx);
                }
                old(Pointer::Release, fx);
            }
            MouseMsg::Release { .. } => {}
            MouseMsg::Moved { at, .. } => {
                self.window = PhysicalPosition::new(at.0, at.1);
                old(Pointer::Moved, fx);
                let pull = self.pull_at(at, cx);
                self.pull(pull, cx, fx);
            }
            MouseMsg::Wheel { delta, .. } => old(Pointer::Wheel(delta), fx),
            MouseMsg::CancelDrag => {
                let drag =
                    (self.drag).take_if(|drag| matches!(drag, Drag::Tab { .. } | Drag::Tree));
                self.cancel(drag, fx);
            }
        }
    }

    /// Клавиша между нажатиями мыши рвёт счёт нажатий подряд; курсор показанного текста сменили
    /// набор или команда - начатая протяжка текста прервана: продолженная, она выделила бы не
    /// то, что тянули; показан другой файл - протяжки и счёт нажатий забыты; смена проекта -
    /// открывшее открытое забыто.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, _: &mut Fx<Self>) {
        use crate::editor::texts::msg::CaretCause;
        match fact {
            Fact::Acted {
                input: InputKind::Key,
            } => self.clicks.reset(),
            Fact::Caret(caret)
                if matches!(caret.cause, CaretCause::Typed(_) | CaretCause::Command) =>
            {
                self.stop_dragging();
            }
            Fact::Shown { .. } => self.shown_changed(),
            Fact::Modifiers(mods) => self.mods = *mods,
            // Открытое прежним проектом закрыто: открывшее его место забыто.
            Fact::ProjectClosing => self.opener = None,
            _ => {}
        }
    }

    /// Нажатую вкладку тянут: Esc отменяет протяжку.
    fn layers(&self) -> Layers {
        let tab = matches!(self.drag, Some(Drag::Tab { .. }));

        Layers::default().when(tab, Layer::Drag)
    }

    fn waits_on(&self, _: Part) -> bool {
        false
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    /// Кадр с подсказкой под указателем, ждущей своей задержки; шаг протяжки выделения у края.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        let tip = self.tip_due.map(|at| (at, TIP_DEADLINE));
        let edge = self.edge.map(|at| (at + EDGE_STEP, EDGE_DEADLINE));

        tip.into_iter().chain(edge).min_by_key(|(at, _)| *at)
    }

    fn on_deadline(&mut self, now: Instant, cx: &mut Cx, fx: &mut Fx<Self>) {
        if self.tip_due.is_some_and(|due| due <= now) {
            self.tip_due = None;
            fx.redraw();
        }
        if self.edge.is_some_and(|at| at + EDGE_STEP <= now) {
            self.edge_step(now, cx, fx);
        }
    }

    /// Протяжки и нажатия подряд забываются: указатель ничего не тянет.
    fn reset_after_panic(&mut self) {
        *self = Mouse {
            window: self.window,
            at: self.at,
            zone: self.zone,
            icon: self.icon,
            mods: self.mods,
            ..Mouse::default()
        };
    }
}
