//! Ввод окошек вопросов: нажатия, клавиши и перетаскивание.

use pepe_ui::keys::KeyAction;

use super::{
    Popup, dialog_layout,
    modal::{self, DialogState},
    msg::{PopupAnswer, PopupQuestion},
    view::Dialog,
};
use crate::exec::{
    Cx, Reply,
    input::HitSpot,
    view::{AreaId, FileQuestion, Point},
};

impl Popup {
    /// Отвечает на вопрос окошка `area` вариантом `option`.
    fn press(&mut self, area: &AreaId, option: usize, cx: &mut Cx<Self>) {
        match area {
            AreaId::Modal => {
                if let Some(dialog) = self.open_next(cx) {
                    let checks = dialog
                        .question
                        .checks
                        .iter()
                        .map(|(_, is_checked)| *is_checked);
                    let checks = checks.collect();
                    let answer = PopupAnswer::Button { option, checks };
                    cx.answer(dialog.responder, Reply::Answered(answer));
                }
            }
            AreaId::FileQuestion(key) => {
                // Вопрос о файле закроется, только когда ответ исполнят, а до этого снова выбран
                // основной вариант.
                if let Some(state) = self.file_questions.get_mut(key, cx) {
                    state.reset_focus();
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
            AreaId::Modal => self.modal.get_mut(&(), cx).map(|dialog| &mut dialog.state),
            AreaId::FileQuestion(key) => self.file_questions.get_mut(key, cx),
            _ => None,
        }
    }

    pub(super) fn act(&mut self, area: &AreaId, action: KeyAction, cx: &mut Cx<Self>) {
        let Some(view) = cx.read::<Dialog>(area) else {
            return;
        };
        let Some(layout) = dialog_layout(area, &cx.views()) else {
            return;
        };
        let laid_out = (&layout, cx.style().scale);
        let outcome = match area {
            AreaId::Modal => self.modal.get_mut(&(), cx).map(|dialog| {
                let PopupQuestion { cancel, checks, .. } = &mut dialog.question;

                dialog.state.act(action, (view, *cancel), checks, laid_out)
            }),
            AreaId::FileQuestion(key) => {
                let cancel = cx
                    .read::<FileQuestion>(key)
                    .and_then(|question| question.cancel);
                let state = self.file_questions.get_mut(key, cx);

                state.map(|state| state.act(action, (view, cancel), &mut [], laid_out))
            }
            _ => None,
        };
        if let Some(modal::DialogOutcome::Press(option)) = outcome {
            self.press(area, option, cx);
        }
    }

    /// Нажатие в месте `spot` окошка `area`.
    pub(super) fn press_in_dialog(
        &mut self,
        area: &AreaId,
        (at, spot, clicks): (Point, HitSpot, usize),
        cx: &mut Cx<Self>,
    ) {
        match spot {
            HitSpot::DialogButton(option) => self.press(area, option, cx),
            HitSpot::DialogCheckbox(row) => {
                if let Some(dialog) = self.modal.get_mut(&(), cx) {
                    dialog.question.checks[row].1 ^= true;
                }
            }
            HitSpot::CloseButton => {
                let cancel = self
                    .modal
                    .get(&())
                    .and_then(|dialog| dialog.question.cancel);
                if let Some(cancel) = cancel {
                    return self.press(area, cancel, cx);
                }
                if let Some(dialog) = self.open_next(cx) {
                    cx.answer(dialog.responder, Reply::Withdrawn);
                }
            }
            HitSpot::DragHandle => {
                let state = self.dialog_state(area, cx);
                if let Some(capture) = state.and_then(|state| state.press_header(at, clicks)) {
                    cx.capture_pointer(capture);
                }
            }
            _ => {}
        }
    }

    pub(super) fn drag_dialog(&mut self, area: &AreaId, at: Point, cx: &mut Cx<Self>) {
        let (view, style_and_fonts) = (cx.read::<Dialog>(area), (cx.style(), cx.fonts()));
        let window = cx.views().window_area();
        if let Some((state, view)) = self.dialog_state(area, cx).zip(view) {
            state.drag_to(at, view, style_and_fonts, window);
        }
    }
}
