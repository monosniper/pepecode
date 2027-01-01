//! Подсказка параметров вызова у курсора: спрашивает сервер, показывает ответ и переключает
//! перегрузки.

use pepe_lib::{hints::signature::SignatureList, lsp::SignatureTrigger};
use pepe_ui::{draw::Signature, keys::KeyAction, text::Phrase};

use super::{
    Hints,
    card::window_rect,
    msg::{HintsMsg, SignaturePosition},
    view::{SignatureHint, SignatureHintView},
};
use crate::{
    exec::{
        ComputeView, Cx, Reply, TrackingReader,
        input::Context,
        view::{Area, AreaKind, AreaView, KeyHandling, Place, PlaceView},
        work::RequestSlot,
    },
    panes::view::current_text,
    panes::view::text_area,
    servers::{
        Servers,
        msg::{NoAnswerReason, QuestionKind, ServerQuestion, ServerResponse},
    },
    system::ServerAnswer,
    texts::{
        msg::CommandKind,
        view::{Caret, PositionOnScreen, Text, text_position},
    },
};

pub(super) const SIGNATURE_REQUEST: RequestSlot = RequestSlot::new("signature");

/// Подсказка параметров: место, о котором ответил сервер, и сигнатуры.
pub(super) struct SignatureState {
    pub(super) position: SignaturePosition,
    signatures: SignatureList,
}

impl ComputeView<SignatureHint> for SignatureState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> SignatureHintView {
        signature_hint_view(self)
    }
}

impl ComputeView<Area> for SignatureState {
    /// Esc убирает подсказку, стрелки переключают перегрузки, если их несколько; прочие клавиши
    /// получает текст.
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        const SINGLE_ACTIONS: &[KeyAction] = &[KeyAction::CommonCancel];
        const OVERLOAD_ACTIONS: &[KeyAction] = &[
            KeyAction::CommonCancel,
            KeyAction::SignaturePrev,
            KeyAction::SignatureNext,
        ];
        let actions = match self.signatures.list.len() > 1 {
            true => OVERLOAD_ACTIONS,
            false => SINGLE_ACTIONS,
        };

        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Signature,
                accepts_text: false,
                sees_unhandled: false,
            }),
            actions,
            ..AreaView::without_keys(AreaKind::Overlay {
                closes_on_outside_click: false,
                click_through: true,
            })
        }
    }
}

impl ComputeView<Place> for SignatureState {
    /// Подсказка стоит над строкой, о которой ответил сервер, пока её текст с фокусом, и
    /// прокручивается вместе с ним.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let path = &self.position.path;
        if current_text(&views.views()) != Some(path) {
            return PlaceView::default();
        }
        let caret = (self.position.at.line, self.position.at.column);
        let Some(PositionOnScreen::Visible(point, animation)) = text_position(path, caret, views)
        else {
            return PlaceView::default();
        };
        let Some((_, text_place)) = views.place(&text_area(path.clone())) else {
            return PlaceView::default();
        };
        let view = ComputeView::<SignatureHint>::compute_view(self, &(), views);
        let (style, fonts) = (views.style(), views.fonts());
        let text_rect = text_place.rect;
        let bounds = pepe_ui::draw::PixelRect {
            left: 0,
            top: 0,
            ..text_rect.area()
        };
        let widget = signature_widget(&view);
        let rect = widget.rect(
            (point.x - text_rect.x, point.y - text_rect.y),
            bounds,
            style,
            fonts,
        );

        PlaceView {
            animation,
            ..window_rect(rect, (text_rect.x, text_rect.y)).into()
        }
    }
}

pub(super) fn signature_widget(view: &SignatureHintView) -> Signature<'_> {
    Signature {
        label: &view.label,
        active: view.active.clone(),
        hint: &view.hint,
    }
}

impl Hints {
    /// Курсор текста с фокусом, если у текста есть язык и ничего не выделено.
    fn caret_position(cx: &Cx<Self>) -> Option<SignaturePosition> {
        let views = cx.views();
        let path = current_text(&views)?;
        let text = views.read::<Text>(path).filter(|text| text.is_supported)?;
        text.served_as()?;
        let caret = views
            .read::<Caret>(path)
            .filter(|caret| caret.selection.is_none())?;

        Some(SignaturePosition {
            path: path.clone(),
            revision: text.revision(),
            at: caret.position,
        })
    }

    /// Спрашивает о параметрах у курсора; если спрашивать не о чем, убирает подсказку.
    pub(super) fn ask_signature(&mut self, trigger: SignatureTrigger, cx: &mut Cx<Self>) {
        let Some(position) = Self::caret_position(cx) else {
            cx.cancel(SIGNATURE_REQUEST);
            self.signature_question = None;
            self.signature.remove(&(), cx);

            return;
        };
        self.signature_question = Some((position.path.clone(), trigger.clone()));
        let question = ServerQuestion {
            path: position.path.clone(),
            revision: position.revision,
            kind: QuestionKind::Signature(trigger, position.at),
        };
        cx.ask::<Servers>(question, SIGNATURE_REQUEST, move |answer| {
            HintsMsg::SignatureAnswered(position.clone(), answer)
        });
    }

    /// Показывает ответ о параметрах, если курсор на прежнем месте. Если вызова там нет или сервер
    /// отказал, подсказка убирается.
    pub(super) fn signature_answered(
        &mut self,
        position: SignaturePosition,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        self.signature_question = None;
        let Reply::Answered(response) = reply else {
            return;
        };
        let signature_help = match response {
            ServerResponse::Cached(answer) | ServerResponse::Fresh(answer) => {
                match &*answer.answer {
                    ServerAnswer::Signature(signature_help) => signature_help.clone(),
                    _ => return,
                }
            }
            ServerResponse::Refused(NoAnswerReason::NotTrigger) => return,
            ServerResponse::Refused(_) => {
                self.signature.remove(&(), cx);

                return;
            }
        };
        if Self::caret_position(cx).as_ref() != Some(&position) {
            return;
        }
        match signature_help.and_then(SignatureList::of) {
            Some(mut signatures) => {
                if let Some(shown_signature) = self.signature.get(&()) {
                    signatures.keep_choice(&shown_signature.signatures);
                }
                _ = self.signature.insert(
                    (),
                    SignatureState {
                        position,
                        signatures,
                    },
                    cx,
                )
            }
            None => _ = self.signature.remove(&(), cx),
        }
    }

    /// После набора обновляет видимую подсказку этого файла, а если её нет, спрашивает сервер, не
    /// начинает ли набранный символ вызов.
    pub(super) fn handle_typing(
        &mut self,
        path: &std::path::PathBuf,
        command_kind: &CommandKind,
        cx: &mut Cx<Self>,
    ) {
        let is_shown = self
            .signature
            .get(&())
            .is_some_and(|signature| signature.position.path == *path);
        let CommandKind::Typed(typed_text) = command_kind else {
            return;
        };
        let language = cx.read::<Text>(path).and_then(|text| text.language());
        let Some(last_char) = typed_text.chars().last().filter(|_| language.is_some()) else {
            return;
        };
        // Новый вопрос отменяет прежний. Если на тот ещё не ответили, его причина остаётся: иначе
        // буква, набранная сразу за скобкой, оставила бы вызов без подсказки.
        let unanswered =
            (self.signature_question.take()).filter(|(question_path, _)| question_path == path);
        let trigger = match unanswered {
            _ if is_shown => SignatureTrigger::Moved,
            Some((_, SignatureTrigger::Manual)) => SignatureTrigger::Manual,
            Some((_, SignatureTrigger::Typed(text))) => {
                SignatureTrigger::Typed(format!("{text}{last_char}").into())
            }
            Some((_, SignatureTrigger::Moved)) | None => {
                SignatureTrigger::Typed(last_char.to_string().into())
            }
        };
        self.ask_signature(trigger, cx);
    }

    /// Если у видимой подсказки сменились курсор или текст, спрашивает её заново; если текст
    /// закрыт, убирает её.
    pub(super) fn update_signature(&mut self, path: &std::path::PathBuf, cx: &mut Cx<Self>) {
        let Some(signature) = self
            .signature
            .get(&())
            .filter(|signature| signature.position.path == *path)
        else {
            return;
        };
        if cx.read::<Text>(path).is_none() {
            cx.cancel(SIGNATURE_REQUEST);
            self.signature_question = None;
            self.signature.remove(&(), cx);

            return;
        }
        let position = signature.position.clone();
        let revision = cx.read::<Text>(path).map(|text| text.revision());
        let caret_position = cx.read::<Caret>(path).map(|caret| caret.position);
        if (revision, caret_position) != (Some(position.revision), Some(position.at)) {
            self.ask_signature(SignatureTrigger::Moved, cx);
        }
    }

    pub(super) fn switch_overload(&mut self, step: isize, cx: &mut Cx<Self>) {
        if let Some(signature) = self.signature.get_mut(&(), cx) {
            signature.signatures.next_overload(step);
        }
    }
}

pub(super) fn signature_hint_view(signature: &SignatureState) -> SignatureHintView {
    let (label, active) = signature.signatures.chosen_label();
    let count = signature.signatures.list.len();
    let hint = match count > 1 {
        true => {
            let number = signature.signatures.chosen_index + 1;

            Phrase::Overload {
                number,
                total: count,
            }
            .to_string()
        }
        false => String::new(),
    };

    SignatureHintView {
        path: signature.position.path.clone(),
        at: signature.position.at,
        label: label.to_owned(),
        active,
        hint,
        overloads: count > 1,
    }
}
