//! Окошки вопросов: нажатия, клавиши, перетаскивание.

use pepe_ui::keys::KeyAction;

use super::{
    Popup,
    modal::{self, DialogState},
    msg::{PopupAnswer, PopupQuestion},
    view::{Dialog, window},
};
use crate::exec::{
    Cx, Reply,
    input::{HitSpot, PointerCapture},
    view::{AreaId, FileQuestion, Point},
};

/// Окошки вопросов.
impl Popup {
    /// Выбран вариант `option` окошка `area`.
    fn press(&mut self, area: &AreaId, option: usize, cx: &mut Cx<Self>) {
        match area {
            AreaId::Modal => {
                if let Some(modal) = self.next(cx) {
                    let checks = modal.question.checks.iter().map(|(_, on)| *on);
                    let checks = checks.collect();
                    let selected = PopupAnswer::Button { option, checks };
                    cx.answer(modal.responder, Reply::Answered(selected));
                }
            }
            AreaId::FileQuestion(key) => {
                // Вопрос остаётся, пока решение не исполнено: выбрана снова основная.
                if let Some(stand) = self.file_questions.get_mut(key, cx) {
                    stand.reset_focus();
                }
                cx.answer_file_question(key.clone(), option);
            }
            _ => {}
        }
    }

    pub(super) fn dialog_state(
        &mut self,
        area: &AreaId,
        cx: &mut Cx<Self>,
    ) -> Option<&mut DialogState> {
        match area {
            AreaId::Modal => self.modal.get_mut(&(), cx).map(|modal| &mut modal.state),
            AreaId::FileQuestion(key) => self.file_questions.get_mut(key, cx),
            _ => None,
        }
    }

    pub(super) fn act(&mut self, area: &AreaId, act: KeyAction, cx: &mut Cx<Self>) {
        let Some(view) = cx.read::<Dialog>(area) else {
            return;
        };
        let step = match area {
            AreaId::Modal => self.modal.get_mut(&(), cx).map(|modal| {
                let PopupQuestion { cancel, checks, .. } = &mut modal.question;

                modal.state.act(act, (view, *cancel), checks)
            }),
            AreaId::FileQuestion(key) => {
                let cancel = cx.read::<FileQuestion>(key).and_then(|asked| asked.cancel);
                let stand = self.file_questions.get_mut(key, cx);

                stand.map(|stand| stand.act(act, (view, cancel), &mut []))
            }
            _ => None,
        };
        if let Some(modal::DialogOutcome::Press(option)) = step {
            self.press(area, option, cx);
        }
    }

    /// Нажато место `spot` окошка `area`.
    pub(super) fn press_in_dialog(
        &mut self,
        area: &AreaId,
        (at, spot, clicks): (Point, HitSpot, usize),
        cx: &mut Cx<Self>,
    ) {
        match spot {
            HitSpot::DialogButton(option) => self.press(area, option, cx),
            HitSpot::DialogCheckbox(row) => {
                if let Some(modal) = self.modal.get_mut(&(), cx) {
                    modal.question.checks[row].1 ^= true;
                }
            }
            HitSpot::CloseButton => {
                let cancel = self.modal.get(&()).and_then(|modal| modal.question.cancel);
                if let Some(cancel) = cancel {
                    return self.press(area, cancel, cx);
                }
                if let Some(modal) = self.next(cx) {
                    cx.answer(modal.responder, Reply::Withdrawn);
                }
            }
            HitSpot::DragHandle => {
                if let Some(dialogue) = self.dialog_state(area, cx) {
                    dialogue.press_header(at, clicks);
                    cx.capture_pointer(PointerCapture::MoveDialog);
                }
            }
            _ => {}
        }
    }

    pub(super) fn drag_dialog(&mut self, area: &AreaId, at: Point, cx: &mut Cx<Self>) {
        let (view, by) = (cx.read::<Dialog>(area), (cx.style(), cx.fonts()));
        let window = window(&cx.views());
        if let Some((dialogue, view)) = self.dialog_state(area, cx).zip(view) {
            dialogue.drag_to(at, view, by, window);
        }
    }
}
