//! Подсказка параметров у курсора: вопрос серверу, ответ, перегрузки, её место.

use pepe_lib::{hints::signature::Help, lsp::Call};
use pepe_ui::{draw::Signature, keys::Act as K, text::Phrase};

use super::{
    Hints,
    card::placed,
    msg::{HintsMsg, Spot},
    view::{SignatureHint, SignedView},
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
        msg::{Kind, Question, Told, Why},
    },
    system::ServerAnswer,
    texts::{
        msg::Did,
        view::{Beneath, Caret, Text, beneath, facing},
    },
};

/// Место вопроса о параметрах.
pub(super) const SIGNING: RequestSlot = RequestSlot::new("signature");

/// Подсказка параметров: место, о котором ответ, и сигнатуры.
pub(super) struct Sign {
    pub(super) spot: Spot,
    help: Help,
}

impl ComputeView<SignatureHint> for Sign {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> SignedView {
        sign_view(self)
    }
}

impl ComputeView<Area> for Sign {
    /// Esc гасит подсказку, стрелки - перегрузки, если их несколько; прочие клавиши - тексту.
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        const ONE: &[K] = &[K::CommonCancel];
        const MANY: &[K] = &[K::CommonCancel, K::SignaturePrev, K::SignatureNext];
        let acts = match self.help.list.len() > 1 {
            true => MANY,
            false => ONE,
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

impl ComputeView<Place> for Sign {
    /// Над строкой места, о котором ответ, у текста с клавишами; едет с текстом.
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        let path = &self.spot.path;
        if facing(&seen.views()) != Some(path) {
            return PlaceView::default();
        }
        let at = (self.spot.at.line, self.spot.at.column);
        let Some(Beneath::Seen(at, slide)) = beneath(path, at, seen) else {
            return PlaceView::default();
        };
        let Some((_, room)) = seen.place(&text_area(path.clone())) else {
            return PlaceView::default();
        };
        let view = ComputeView::<SignatureHint>::compute_view(self, &(), seen);
        let (look, fonts) = (seen.look(), seen.fonts());
        let room = room.rect;
        let within = pepe_ui::draw::Area {
            left: 0,
            top: 0,
            ..room.area()
        };
        let tip = signature(&view);
        let rect = tip.rect((at.x - room.x, at.y - room.y), within, look, fonts);

        PlaceView {
            slide,
            ..placed(rect, (room.x, room.y)).into()
        }
    }
}

pub(super) fn signature(view: &SignedView) -> Signature<'_> {
    Signature {
        label: &view.label,
        active: view.active.clone(),
        hint: &view.hint,
    }
}

impl Hints {
    /// Курсор текста с клавишами без выделения, поддержанного и с языком.
    fn spot(cx: &Cx<Self>) -> Option<Spot> {
        let seen = cx.views();
        let path = facing(&seen)?;
        let text = seen.read::<Text>(path).filter(|text| text.supported)?;
        text.parsed_as()?;
        let caret = seen
            .read::<Caret>(path)
            .filter(|it| it.selection.is_none())?;

        Some(Spot {
            path: path.clone(),
            revision: text.revision(),
            at: caret.cursor,
        })
    }

    /// Вопрос о параметрах у курсора; спросить не о чем - подсказка гаснет.
    pub(super) fn ask_signature(&mut self, call: Call, cx: &mut Cx<Self>) {
        let Some(spot) = Self::spot(cx) else {
            cx.cancel(SIGNING);
            self.sign.remove(&(), cx);

            return;
        };
        let question = Question {
            path: spot.path.clone(),
            revision: spot.revision,
            kind: Kind::Signature(call, spot.at),
        };
        cx.ask::<Servers>(question, SIGNING, move |answer| {
            HintsMsg::Signed(spot.clone(), answer)
        });
    }

    /// Ответ о параметрах у нынешнего курсора: подсказка, без вызова - никакой; отказ гасит её.
    pub(super) fn signed(&mut self, spot: Spot, reply: Reply<Told>, cx: &mut Cx<Self>) {
        let Reply::Answered(told) = reply else {
            return;
        };
        let help = match told {
            Told::Cached(said) | Told::Fresh(said) => match &*said.found {
                ServerAnswer::Signature(help) => help.clone(),
                _ => return,
            },
            Told::Refused(Why::NotTrigger) => return,
            Told::Refused(_) => {
                self.sign.remove(&(), cx);

                return;
            }
        };
        if Self::spot(cx).as_ref() != Some(&spot) {
            return;
        }
        match help.and_then(Help::of) {
            Some(help) => _ = self.sign.insert((), Sign { spot, help }, cx),
            None => _ = self.sign.remove(&(), cx),
        }
    }

    /// Набор в тексте: видимая подсказка его файла спрашивается заново, иначе знак набора в
    /// тексте с языком спрашивает её.
    pub(super) fn ran(&mut self, path: &std::path::PathBuf, did: &Did, cx: &mut Cx<Self>) {
        let shown = self.sign.get(&()).is_some_and(|it| it.spot.path == *path);
        let Did::Typed(typed) = did else {
            return;
        };
        let language = cx.read::<Text>(path).and_then(|text| text.language);
        match typed.chars().last().filter(|_| language.is_some()) {
            _ if shown => self.ask_signature(Call::Moved, cx),
            Some(last) => self.ask_signature(Call::Typed(last), cx),
            None => {}
        }
    }

    /// Курсор или текст видимой подсказки сменились: она спрашивается заново; текста нет - гаснет.
    pub(super) fn moved(&mut self, path: &std::path::PathBuf, cx: &mut Cx<Self>) {
        let Some(shown) = self.sign.get(&()).filter(|it| it.spot.path == *path) else {
            return;
        };
        if cx.read::<Text>(path).is_none() {
            cx.cancel(SIGNING);
            self.sign.remove(&(), cx);

            return;
        }
        let spot = shown.spot.clone();
        let revision = cx.read::<Text>(path).map(|text| text.revision());
        let cursor = cx.read::<Caret>(path).map(|caret| caret.cursor);
        if (revision, cursor) != (Some(spot.revision), Some(spot.at)) {
            self.ask_signature(Call::Moved, cx);
        }
    }

    pub(super) fn turn(&mut self, step: isize, cx: &mut Cx<Self>) {
        if let Some(sign) = self.sign.get_mut(&(), cx) {
            sign.help.next_overload(step);
        }
    }
}

pub(super) fn sign_view(sign: &Sign) -> SignedView {
    let (label, active) = sign.help.shown();
    let count = sign.help.list.len();
    let hint = match count > 1 {
        true => Phrase::Overload(sign.help.chosen + 1, count).to_string(),
        false => String::new(),
    };

    SignedView {
        path: sign.spot.path.clone(),
        at: sign.spot.at,
        label: label.to_owned(),
        active,
        hint,
        overloads: count > 1,
    }
}
