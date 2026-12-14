//! Экран настроек и вкладка "Клавиши" (`Setup`): разделы и строки, протяжка шапки, поле узла
//! GitLab по вопросу `Prompt`, отчёт о подключениях своим потоком, вкладка "Клавиши" (C22) с
//! буфером обмена и окошком сброса; место, открывшее открытое (до Т21г).

mod commands;
mod connections;
pub(crate) mod keys_commands;
pub(crate) mod msg;
mod setting_change;
pub(crate) mod settings_dialog;
mod setup_commands;
pub(crate) mod toggle_buttons;

use pepe_ui::keys::{Act, Mods};
use winit::dpi::PhysicalPosition;

use crate::app::ask::{Never, Pending, Ticket};
use crate::app::{Answer, Cx, Fact, Fx};
use crate::chrome::{
    notice::msg::NoticeMsg,
    popup::{modal::RESET_KEYS, msg::PopupAnswer},
    setup::msg::SetupMsg,
    setup::settings_dialog::Dialog,
    setup::toggle_buttons::{OpenOverlay, Source},
};
use crate::config::msg::ConfigMsg;
use crate::editor::board::msg::BoardAnswer;
use crate::editor::pointer::Clicks;
use crate::keymap::msg::Press;
use crate::paint::{Part, Spot};
use crate::text::{Text, t};

/// Вопрос вкладки "Клавиши": `Board` о поле поиска или `Popup` о сбросе всех сочетаний.
#[derive(Debug)]
enum Asked {
    /// Выделенное - в буфер; `cut` - вырезание: стирается после записи.
    Copy {
        cut: bool,
    },
    Paste,
    ResetKeys,
}

#[derive(Debug)]
pub(crate) struct Setup {
    /// Экран настроек.
    pub(super) dialog: Dialog,
    /// Нажимаемое место, открывшее то, что открыто сейчас: повторное нажатие закрывает.
    pub(super) opener: Option<(Source, OpenOverlay)>,
    /// Прошлая точка указателя, пока экран настроек тянут за шапку.
    pub(super) moving: Option<PhysicalPosition<f64>>,
    /// Нажатия по шапке экрана настроек: двойное возвращает его на место.
    pub(super) head_clicks: Clicks<()>,
    /// Вопросы вкладки "Клавиши": буфер обмена и окошко сброса.
    asked: Pending<Asked>,
    /// Зажатые модификаторы по `Fact::Modifiers`: подпись записи сочетания.
    mods: Mods,
    /// Вопрос `Prompt` о поле узла GitLab и набранное в нём по последнему `Typing`.
    pub(super) editing: Pending<String>,
    /// Идёт поток отчёта о подключениях.
    pub(super) connecting: bool,
}

impl Setup {
    pub(crate) fn new() -> Self {
        Self {
            dialog: Dialog::default(),
            opener: None,
            moving: None,
            head_clicks: Clicks::default(),
            asked: Pending::default(),
            mods: Mods::NONE,
            editing: Pending::default(),
            connecting: false,
        }
    }

    /// Открыт экран настроек.
    pub(crate) fn setup_shown(&self) -> bool {
        self.dialog.shown.is_some()
    }

    /// Раздел и строка открытого экрана настроек.
    pub(crate) fn setup_place(&self) -> Option<(usize, usize)> {
        self.dialog.shown
    }

    #[cfg(test)]
    pub(crate) fn set_setup(&mut self, shown: Option<(usize, usize)>) {
        self.dialog.shown = shown;
    }

    /// Верхняя строка прокрутки экрана настроек.
    pub(crate) fn setup_top(&self) -> f64 {
        self.dialog.scroll.top()
    }

    /// Сдвиг окна настроек от места посреди.
    pub(crate) fn setup_shift(&self) -> (f32, f32) {
        self.dialog.shift
    }

    /// Окно настроек нарисовано со сдвигом `shift`, подправленным под окно.
    pub(crate) fn setup_drawn(&mut self, shift: (f32, f32)) {
        self.dialog.shift = shift;
    }

    /// Закрылось открытое `closed`: открывшее его место забывается.
    pub(crate) fn forget_opener(&mut self, closed: OpenOverlay) {
        self.opener.take_if(|(_, opened)| *opened == closed);
    }

    pub(crate) fn opener(&self) -> Option<(Source, OpenOverlay)> {
        self.opener
    }

    #[cfg(test)]
    pub(crate) fn set_opener(&mut self, source: Source, opened: OpenOverlay) {
        self.opener = Some((source, opened));
    }

    /// Экран настроек тянут за шапку.
    pub(crate) fn moving(&self) -> bool {
        self.moving.is_some()
    }

    /// Кнопку мыши отпустили: экран настроек больше не тянут. `true` - тянули.
    pub(crate) fn stop_moving(&mut self) -> bool {
        self.moving.take().is_some()
    }
}

impl Setup {
    /// Ответ на вопрос вкладки "Клавиши" (C22 шаги 5, 7): отказ вставке - "буфер занят" (копии -
    /// молча); вырезанное стирается после записи; прочитанное встаёт в поле, если вкладка
    /// показана; "Сбросить" в окошке удаляет строки `key.*`.
    fn keys_answered(&mut self, ticket: Ticket, answer: Answer, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(asked) = self.asked.take(ticket) else {
            return;
        };
        match (answer, asked) {
            (Answer::Board(answer), asked) => match (*answer, asked) {
                (BoardAnswer::Refused, Asked::Paste) => {
                    fx.to(NoticeMsg::Show(t(Text::ClipboardBusy).into()));
                }
                (BoardAnswer::Copied, Asked::Copy { cut: true }) => {
                    self.keys_cut();
                    fx.redraw();
                }
                (
                    BoardAnswer::Pasted {
                        text: Some(text), ..
                    },
                    Asked::Paste,
                ) if self.keys_paste(&text) => {
                    fx.redraw();
                }
                _ => {}
            },
            (Answer::Popup(answer), Asked::ResetKeys) => {
                if let PopupAnswer::Pressed {
                    button: RESET_KEYS, ..
                } = *answer
                {
                    fx.to(ConfigMsg::Store(self.keys_reset_all(&cx.settings)));
                }
            }
            _ => {}
        }
    }
}

impl Setup {
    /// Клавиша слоя `Setup` (C21 шаг 9): влево - значение выбранной строки на шаг назад,
    /// вправо, Enter и пробел - вперёд или её действие (шаг 10); выбор строки, разделы и
    /// закрытие - старым путём (Т15в).
    fn setup_key(&mut self, pressed: &Press, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(place) = self.dialog.shown else {
            return;
        };
        let step = match pressed.act {
            Some(Act::ChoicePrev) => -1,
            Some(Act::ChoiceNext) => 1,
            _ => return,
        };
        self.change(place, (step, None), cx, fx);
    }

    /// Щелчок по строке `row` (C21 шаг 13): строка выбрана, "−" - значение на шаг назад, "+"
    /// и сама строка - вперёд, карточка - её значение (шаг 10).
    fn row_click(&mut self, row: usize, part: Option<Part>, cx: &Cx, fx: &mut Fx<Self>) {
        let Some((section, _)) = self.dialog.shown else {
            return;
        };
        self.dialog.shown = Some((section, row));
        let change = match part {
            Some(Part::Less) => (-1, None),
            Some(Part::More) | None => (1, None),
            Some(Part::Pick(card)) => (1, Some(card)),
        };
        self.change((section, row), change, cx, fx);
        fx.redraw();
    }
}

impl crate::app::Component for Setup {
    const PART: crate::app::Part = crate::app::Part::Setup;
    type Msg = SetupMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            SetupMsg::Key(pressed) if self.keys_shown() => self.keys_key(&pressed, cx, fx),
            SetupMsg::Key(pressed) => self.setup_key(&pressed, cx, fx),
            SetupMsg::Click(Spot::Keys(spot)) => self.keys_spot(spot, cx, fx),
            SetupMsg::Click(Spot::Row(row, part)) => self.row_click(row, part, cx, fx),
            SetupMsg::Click(_) => {}
            SetupMsg::FieldPress { at, clicks, extend } => {
                if self.keys_field_press(at, clicks, extend) {
                    fx.redraw();
                }
            }
            SetupMsg::FieldPull { at } => {
                if self.keys_field_pull(at) {
                    fx.redraw();
                }
            }
            SetupMsg::Answered(ticket, Answer::Prompt(answer)) => self.typed(ticket, *answer, fx),
            SetupMsg::Answered(ticket, answer) => self.keys_answered(ticket, answer, cx, fx),
            SetupMsg::Connections(report) => self.reported(report, fx),
        }
    }

    /// Новые настройки - карточки стилей показанного экрана, новые сочетания - на вкладке
    /// "Клавиши"; зажатые модификаторы - там же; потеря фокуса прерывает запись сочетания;
    /// сброшенные `Board`, `Popup` и `Prompt` больше не ответят; проект закрывается - экран
    /// настроек закрыт, кнопки списка и настроек ничего не открыли.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Configured(settings, diff) => {
                if self.dialog.shown.is_some() {
                    self.card_styles(settings);
                }
                if diff.keymap && self.keys_shown() {
                    fx.redraw();
                }
            }
            Fact::Focused(false) if self.keys_unfocused() => fx.redraw(),
            Fact::Modifiers(mods) => {
                self.mods = *mods;
                if self.keys_capturing() {
                    fx.redraw();
                }
            }
            Fact::Reset(part) => {
                self.asked.forget(*part);
                self.editing.forget(*part);
            }
            Fact::ProjectClosing => {
                use crate::chrome::setup::toggle_buttons::OpenOverlay;
                self.dialog.keys.leave();
                self.dialog.shown = None;
                self.forget_opener(OpenOverlay::Setup);
                self.forget_opener(OpenOverlay::Listing);
                fx.redraw();
            }
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        use crate::app::{Layer, Layers};
        let mut layers = Layers::default();
        if self.dialog.shown.is_some() {
            layers = layers.with(Layer::Setup);
        }
        if self.keys_shown() {
            let keys = &self.dialog.keys;
            let taking = keys.recording() || keys.by_press().is_some() || keys.popup().is_some();
            layers = layers.with(if taking {
                Layer::KeysRecording
            } else {
                Layer::Keys
            });
        }

        layers
    }

    fn waits_on(&self, part: crate::app::Part) -> bool {
        self.asked.waits_on(part) || self.editing.waits_on(part)
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    fn next_deadline(&self) -> Option<(std::time::Instant, &'static str)> {
        None
    }

    fn on_deadline(
        &mut self,
        _: std::time::Instant,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
    }

    /// Экран настроек закрывается, вопросы `Board`, `Popup` и `Prompt` забываются, ответ идущего
    /// потока отчёта о подключениях отбрасывается.
    fn reset_after_panic(&mut self) {
        (self.opener, self.moving) = (None, None);
        (self.asked, self.editing) = (Pending::default(), Pending::default());
        self.connecting = false;
        self.dialog.shown = None;
        self.dialog.keys.leave();
    }
}
