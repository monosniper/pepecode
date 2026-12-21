//! Окошки вопросов: нажатия, клавиши, протяжка.

use pepe_ui::keys::Act as K;

use super::{
    Popup,
    modal::{self, Dialogue},
    msg::{Picked, Question},
    view::{Dialog, window},
};
use crate::exec::{
    Cx, Reply,
    input::{InputSource, PointerCapture},
    view::{AreaId, Point},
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
                    let picked = Picked::Option { option, checks };
                    cx.answer(modal.asker, Reply::Answered(picked));
                }
            }
            AreaId::FileQuestion(key) => {
                // Вопрос стоит, пока решение не исполнено: выбрана снова основная.
                if let Some(stand) = self.stands.get_mut(key, cx) {
                    stand.answered();
                }
                cx.answer_file_question(key.clone(), option);
            }
            _ => {}
        }
    }

    pub(super) fn dialogue(&mut self, area: &AreaId, cx: &mut Cx<Self>) -> Option<&mut Dialogue> {
        match area {
            AreaId::Modal => self.modal.get_mut(&(), cx).map(|modal| &mut modal.of),
            AreaId::FileQuestion(key) => self.stands.get_mut(key, cx),
            _ => None,
        }
    }

    pub(super) fn act(&mut self, area: &AreaId, act: K, cx: &mut Cx<Self>) {
        let Some(view) = cx.read::<Dialog>(area) else {
            return;
        };
        let step = match area {
            AreaId::Modal => self.modal.get_mut(&(), cx).map(|modal| {
                let Question { cancel, checks, .. } = &mut modal.question;

                modal.of.act(act, (view, *cancel), checks)
            }),
            AreaId::FileQuestion(key) => {
                let stand = self.stands.get_mut(key, cx);

                stand.map(|stand| stand.act(act, (view, None), &mut []))
            }
            _ => None,
        };
        if let Some(modal::Step::Press(option)) = step {
            self.press(area, option, cx);
        }
    }

    /// Нажато место `source` окошка `area`.
    pub(super) fn pointed(
        &mut self,
        area: &AreaId,
        (at, source, clicks): (Point, InputSource, usize),
        cx: &mut Cx<Self>,
    ) {
        match source {
            InputSource::DialogButton(option) => self.press(area, option, cx),
            InputSource::DialogCheckbox(row) => {
                if let Some(modal) = self.modal.get_mut(&(), cx) {
                    modal.question.checks[row].1 ^= true;
                }
            }
            InputSource::CloseButton => {
                let cancel = self.modal.get(&()).and_then(|modal| modal.question.cancel);
                if let Some(cancel) = cancel {
                    return self.press(area, cancel, cx);
                }
                if let Some(modal) = self.next(cx) {
                    cx.answer(modal.asker, Reply::Withdrawn);
                }
            }
            InputSource::DragHandle => {
                if let Some(dialogue) = self.dialogue(area, cx) {
                    dialogue.take(at, clicks);
                    cx.capture_pointer(PointerCapture::MoveDialog);
                }
            }
            _ => {}
        }
    }

    pub(super) fn pull(&mut self, area: &AreaId, at: Point, cx: &mut Cx<Self>) {
        let (view, by) = (cx.read::<Dialog>(area), (cx.look(), cx.fonts()));
        let window = window(&cx.views());
        if let Some((dialogue, view)) = self.dialogue(area, cx).zip(view) {
            dialogue.pull(at, view, by, window);
        }
    }
}
