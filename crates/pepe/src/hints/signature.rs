//! Подсказка параметров у курсора: вопрос серверу, ответ, перегрузки, её место.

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
    panes::view::text_area,
    servers::{
        Servers,
        msg::{NoAnswerReason, QuestionKind, ServerQuestion, ServerResponse},
    },
    system::ServerAnswer,
    texts::{
        msg::CommandKind,
        view::{Caret, PositionOnScreen, Text, current_text, text_position},
    },
};

/// Место запроса о параметрах.
pub(super) const SIGNATURE_REQUEST: RequestSlot = RequestSlot::new("signature");

/// Подсказка параметров: место, о котором ответ, и сигнатуры.
pub(super) struct SignatureState {
    pub(super) position: SignaturePosition,
    help: SignatureList,
}

impl ComputeView<SignatureHint> for SignatureState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> SignatureHintView {
        signature_hint_view(self)
    }
}

impl ComputeView<Area> for SignatureState {
    /// Esc убирает подсказку, стрелки - перегрузки, если их несколько; прочие клавиши - тексту.
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        const SINGLE_ACTIONS: &[KeyAction] = &[KeyAction::CommonCancel];
        const OVERLOAD_ACTIONS: &[KeyAction] = &[
            KeyAction::CommonCancel,
            KeyAction::SignaturePrev,
            KeyAction::SignatureNext,
        ];
        let acts = match self.help.list.len() > 1 {
            true => OVERLOAD_ACTIONS,
            false => SINGLE_ACTIONS,
        };

        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Signature,
                accepts_text: false,
                sees_unhandled: false,
            }),
            actions: acts,
            ..AreaView::without_keys(AreaKind::Overlay {
                closes_on_outside_click: false,
                click_through: true,
            })
        }
    }
}

impl ComputeView<Place> for SignatureState {
    /// Над строкой места, о котором ответ, у текста с фокусом; сдвигается с текстом.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let path = &self.position.path;
        if current_text(&views.views()) != Some(path) {
            return PlaceView::default();
        }
        let at = (self.position.at.line, self.position.at.column);
        let Some(PositionOnScreen::Visible(at, slide)) = text_position(path, at, views) else {
            return PlaceView::default();
        };
        let Some((_, room)) = views.place(&text_area(path.clone())) else {
            return PlaceView::default();
        };
        let view = ComputeView::<SignatureHint>::compute_view(self, &(), views);
        let (style, fonts) = (views.style(), views.fonts());
        let room = room.rect;
        let within = pepe_ui::draw::PixelRect {
            left: 0,
            top: 0,
            ..room.area()
        };
        let tip = signature_widget(&view);
        let rect = tip.rect((at.x - room.x, at.y - room.y), within, style, fonts);

        PlaceView {
            animation: slide,
            ..window_rect(rect, (room.x, room.y)).into()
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
    /// Курсор текста с фокусом без выделения, поддержанного и с языком.
    fn caret_position(cx: &Cx<Self>) -> Option<SignaturePosition> {
        let views = cx.views();
        let path = current_text(&views)?;
        let text = views.read::<Text>(path).filter(|text| text.supported)?;
        text.parsed_as()?;
        let caret = views
            .read::<Caret>(path)
            .filter(|it| it.selection.is_none())?;

        Some(SignaturePosition {
            path: path.clone(),
            revision: text.revision(),
            at: caret.position,
        })
    }

    /// Вопрос о параметрах у курсора; спросить не о чем - подсказка исчезает.
    pub(super) fn ask_signature(&mut self, call: SignatureTrigger, cx: &mut Cx<Self>) {
        let Some(spot) = Self::caret_position(cx) else {
            cx.cancel(SIGNATURE_REQUEST);
            self.signature.remove(&(), cx);

            return;
        };
        let question = ServerQuestion {
            path: spot.path.clone(),
            revision: spot.revision,
            kind: QuestionKind::Signature(call, spot.at),
        };
        cx.ask::<Servers>(question, SIGNATURE_REQUEST, move |answer| {
            HintsMsg::SignatureAnswered(spot.clone(), answer)
        });
    }

    /// Ответ о параметрах у нынешнего курсора: подсказка, без вызова - никакой; отказ убирает её.
    pub(super) fn signature_answered(
        &mut self,
        spot: SignaturePosition,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(told) = reply else {
            return;
        };
        let help = match told {
            ServerResponse::Cached(said) | ServerResponse::Fresh(said) => match &*said.found {
                ServerAnswer::Signature(help) => help.clone(),
                _ => return,
            },
            ServerResponse::Refused(NoAnswerReason::NotTrigger) => return,
            ServerResponse::Refused(_) => {
                self.signature.remove(&(), cx);

                return;
            }
        };
        if Self::caret_position(cx).as_ref() != Some(&spot) {
            return;
        }
        match help.and_then(SignatureList::of) {
            Some(help) => {
                _ = self.signature.insert(
                    (),
                    SignatureState {
                        position: spot,
                        help,
                    },
                    cx,
                )
            }
            None => _ = self.signature.remove(&(), cx),
        }
    }

    /// Набор в тексте: видимая подсказка его файла спрашивается заново, иначе символ набора в
    /// тексте с языком спрашивает её.
    pub(super) fn handle_typing(
        &mut self,
        path: &std::path::PathBuf,
        did: &CommandKind,
        cx: &mut Cx<Self>,
    ) {
        let shown = self
            .signature
            .get(&())
            .is_some_and(|it| it.position.path == *path);
        let CommandKind::Typed(typed) = did else {
            return;
        };
        let language = cx.read::<Text>(path).and_then(|text| text.language);
        match typed.chars().last().filter(|_| language.is_some()) {
            _ if shown => self.ask_signature(SignatureTrigger::Moved, cx),
            Some(last) => self.ask_signature(SignatureTrigger::Typed(last), cx),
            None => {}
        }
    }

    /// Курсор или текст видимой подсказки сменились: она спрашивается заново; текста нет -
    /// исчезает.
    pub(super) fn recheck_signature(&mut self, path: &std::path::PathBuf, cx: &mut Cx<Self>) {
        let Some(shown) = self
            .signature
            .get(&())
            .filter(|it| it.position.path == *path)
        else {
            return;
        };
        if cx.read::<Text>(path).is_none() {
            cx.cancel(SIGNATURE_REQUEST);
            self.signature.remove(&(), cx);

            return;
        }
        let spot = shown.position.clone();
        let revision = cx.read::<Text>(path).map(|text| text.revision());
        let position = cx.read::<Caret>(path).map(|caret| caret.position);
        if (revision, position) != (Some(spot.revision), Some(spot.at)) {
            self.ask_signature(SignatureTrigger::Moved, cx);
        }
    }

    pub(super) fn switch_overload(&mut self, step: isize, cx: &mut Cx<Self>) {
        if let Some(signature) = self.signature.get_mut(&(), cx) {
            signature.help.next_overload(step);
        }
    }
}

pub(super) fn signature_hint_view(signature: &SignatureState) -> SignatureHintView {
    let (label, active) = signature.help.shown();
    let count = signature.help.list.len();
    let hint = match count > 1 {
        true => Phrase::Overload(signature.help.chosen + 1, count).to_string(),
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
