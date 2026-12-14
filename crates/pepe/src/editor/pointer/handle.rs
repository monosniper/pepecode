//! Вход `Mouse` (C27): нажатие, отпускание, движение и колесо от цикла, отмена протяжки от
//! `Keymap`. Что под указателем - по карте прошлого кадра, место текста - `Cx.measure.locate`;
//! счёт нажатий и начатая протяжка - здесь, сообщения владельцам - таблица `dispatch.rs`.

use std::time::Instant;

use pepe_core::Cursor;
use winit::dpi::PhysicalPosition;

use super::msg::{Button, MouseMsg};
use super::state::{Drag, Mouse};
use super::{Dispatch, Left, Pointer, old};
use crate::app::{Component, Cx, Fact, Fx, InputKind, Layer, Layers, Part, Place, ask::Never};
use crate::keymap::msg::Gesture;
use crate::paint::{self, ModalSpot, Target, Zone};

/// Имя срока в трассе.
const TIP_DEADLINE: &str = "подсказка под указателем";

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
        self.drag = None;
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
            Target::Modal(ModalSpot::Head) => return Left::Old,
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
            Target::Text => self.text(at, cx),
            _ => Left::Old,
        }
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
                ..
            } => {
                self.drag = None;
                old(Pointer::Release, fx);
            }
            MouseMsg::Release { .. } => {}
            MouseMsg::Moved { at, .. } => {
                if let Some(Drag::Field { id, setup }) = self.drag
                    && let Some(char) = cx.measure.field(id, at)
                {
                    self.pull(id, setup, char, fx);
                }
                if self.drag == Some(Drag::Tree) {
                    self.pull_tree(at, cx, fx);
                }
                old(Pointer::Moved(at), fx);
            }
            MouseMsg::Wheel { delta, .. } => old(Pointer::Wheel(delta), fx),
            MouseMsg::CancelDrag => match self.tab.take() {
                Some(_) => self.cancel_tab(fx),
                None => {
                    self.drag = None;
                    self.cancel_tree(fx);
                }
            },
        }
    }

    /// Клавиша между нажатиями мыши рвёт счёт нажатий подряд; курсор показанного текста сменили
    /// набор или команда - начатая протяжка текста прервана: продолженная, она выделила бы не
    /// то, что тянули; показан другой файл - протяжки и счёт нажатий забыты.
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
            _ => {}
        }
    }

    /// Нажатую вкладку тянут: Esc отменяет протяжку.
    fn layers(&self) -> Layers {
        Layers::default().when(self.tab.is_some(), Layer::Drag)
    }

    fn waits_on(&self, _: Part) -> bool {
        false
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    /// Кадр с подсказкой под указателем, ждущей своей задержки.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.tip_due.map(|at| (at, TIP_DEADLINE))
    }

    fn on_deadline(&mut self, _: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
        self.tip_due = None;
        fx.redraw();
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
