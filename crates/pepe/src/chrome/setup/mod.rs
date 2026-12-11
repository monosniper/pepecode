//! Экран настроек и вкладка "Клавиши" (`Setup`): разделы и строки, протяжка шапки, поле узла
//! GitLab по вопросу `Prompt`, отчёт о подключениях своим потоком, поле поиска вкладки "Клавиши"
//! и буфер обмена; место, открывшее открытое (до Т21г).

mod commands;
mod connections;
pub(crate) mod keys_commands;
pub(crate) mod msg;
pub(crate) mod setting_change;
pub(crate) mod settings_dialog;
mod setup_commands;
pub(crate) mod toggle_buttons;

use winit::dpi::PhysicalPosition;

use crate::app::ask::{Never, Pending, Ticket};
use crate::app::{Answer, Fx};
use crate::chrome::{
    notice::msg::NoticeMsg,
    setup::msg::SetupMsg,
    setup::settings_dialog::Dialog,
    setup::toggle_buttons::{OpenOverlay, Source},
};
use crate::editor::board::msg::BoardAnswer;
use crate::editor::pointer::Clicks;
use crate::text::{Text, t};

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
    /// Вопросы `Board` о поле поиска вкладки "Клавиши": копия (`Some(cut)`, `cut` -
    /// вырезание) или вставка (`None`).
    pub(super) clips: Pending<Option<bool>>,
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
            clips: Pending::default(),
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
    /// Ответ `Board` о поле поиска: отказ вставке - "буфер занят" (копии - молча); вырезанное
    /// стирается после записи; прочитанное встаёт в поле, если вкладка показана.
    fn clipped(&mut self, ticket: Ticket, answer: Answer, fx: &mut Fx<Self>) {
        let (Answer::Board(answer), Some(cut)) = (answer, self.clips.take(ticket)) else {
            return;
        };
        match (*answer, cut) {
            (BoardAnswer::Refused, None) => {
                fx.to(NoticeMsg::Show(t(Text::ClipboardBusy).into()));
            }
            (BoardAnswer::Copied, Some(true)) => {
                self.keys_cut();
                fx.redraw();
            }
            (
                BoardAnswer::Pasted {
                    text: Some(text), ..
                },
                None,
            ) if self.keys_paste(&text) => {
                fx.redraw();
            }
            _ => {}
        }
    }
}

impl crate::app::Component for Setup {
    const PART: crate::app::Part = crate::app::Part::Setup;
    type Msg = SetupMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, fx: &mut Fx<Self>) {
        match msg {
            SetupMsg::Answered(ticket, answer @ Answer::Board(_)) => {
                self.clipped(ticket, answer, fx);
            }
            SetupMsg::Answered(ticket, Answer::Prompt(answer)) => self.typed(ticket, *answer, fx),
            SetupMsg::Answered(..) => {}
            SetupMsg::Connections(report) => self.reported(report, fx),
        }
    }

    /// Сброшенные `Board` и `Prompt` больше не ответят: их билеты забыты. Проект закрывается:
    /// экран настроек закрыт, кнопки списка и настроек ничего не открыли.
    fn on_fact(&mut self, fact: &crate::app::Fact, _: &mut crate::app::Cx, fx: &mut Fx<Self>) {
        use crate::chrome::setup::toggle_buttons::OpenOverlay;
        match fact {
            crate::app::Fact::Reset(part) => {
                self.clips.forget(*part);
                self.editing.forget(*part);
            }
            crate::app::Fact::ProjectClosing => {
                self.close_setup();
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
        self.clips.waits_on(part) || self.editing.waits_on(part)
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

    /// Экран настроек закрывается, вопросы `Board` и `Prompt` забываются, ответ идущего потока
    /// отчёта о подключениях отбрасывается.
    fn reset_after_panic(&mut self) {
        (self.opener, self.moving) = (None, None);
        (self.clips, self.editing) = (Pending::default(), Pending::default());
        self.connecting = false;
        self.dialog.shown = None;
        self.dialog.keys.leave();
    }
}
