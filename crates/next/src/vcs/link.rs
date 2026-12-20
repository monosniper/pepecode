//! Строка ввода ссылки на запрос на слияние на месте строки статуса (Ctrl+Shift+M в окне
//! проекта): Enter - просмотр запроса в новом окне. Подпись и поле рисует `Status`.

use pepe_lib::vcs::{branch_review::Target, git};
use pepe_ui::{
    draw::{
        FieldSpot, Fonts, Scale,
        pen::{field_at, status_field},
    },
    keys::Mods,
    text::{Phrase, Text as Words, t},
};

use super::{Vcs, msg::VcsMsg};
use crate::{
    exec::{
        Cx, Part, Reader, Seen, View,
        input::{Button, Context, Cursor, Grab, Input, K, Under},
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, Held, Keys, Place, PlaceView, Point, Rect,
        },
    },
    status::{
        msg::StatusMsg,
        view::{Asking, AskingView, STATUS},
    },
    widget::{
        field::{self, Field},
        joined,
    },
    world::Pasted,
};

pub(super) const LINK: AreaRef = AreaRef {
    part: Part::Vcs,
    area: AreaId::Status,
};

const OWN: &[K] = &[K::CommonCancel, K::ListAccept, K::GitReview];
const ACTS: &[K] = &joined::<{ OWN.len() + field::ACTS.len() }>(&[OWN, field::ACTS]);

/// Открытая строка ссылки.
pub(super) struct Link {
    /// Которая это строка с начала работы: прочитанное из буфера - той, что просила.
    number: u64,
    field: Field,
}

fn label() -> String {
    format!("{}: ", t(Words::AskReview))
}

impl View<Asking> for Link {
    fn view(&self, (): &(), _: &mut Reader) -> AskingView {
        let input = self.field.input();

        AskingView {
            label: t(Words::AskReview).into(),
            text: self.field.text().to_owned(),
            caret: input.caret,
            selection: input.selection,
        }
    }
}

impl View<Area> for Link {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            keys: Some(Keys {
                context: Context::Prompt,
                text: true,
                passing: false,
            }),
            take: true,
            acts: ACTS,
            ..AreaView::plain(AreaKind::Line {
                dismiss: false,
                keeps: true,
                high: false,
            })
        }
    }
}

impl View<Place> for Link {
    /// Поле - в строке статуса после подписи.
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        let Some((_, status)) = seen.place(&STATUS) else {
            return PlaceView::default();
        };
        let status = status.rect;
        let spot = spot(&seen.seen(), status);

        Rect::new(
            status.x + f64::from(spot.rect.left),
            status.y + f64::from(spot.rect.top),
            f64::from(spot.rect.width),
            spot.rect.height as f64,
        )
        .into()
    }
}

/// Поле в строке статуса на месте `status`, от его угла.
fn spot(seen: &Seen, status: Rect) -> FieldSpot {
    status_field((seen.look(), seen.fonts()), status.width as usize, &label())
}

impl Vcs {
    /// Ctrl+Shift+M в окне проекта: строка ссылки; открытую закрывает. Без проекта ничего.
    pub(super) fn ask_link(&mut self, cx: &mut Cx<Self>) {
        if self.link.remove(&(), cx).is_some() || !self.has_project() {
            return;
        }
        self.opened += 1;
        let link = Link {
            number: self.opened,
            field: Field::new(""),
        };
        self.link.insert((), link, cx);
    }

    fn link_act(&mut self, act: K, cx: &mut Cx<Self>) {
        let Some(number) = self.link.get(&()).map(|it| it.number) else {
            return;
        };
        match act {
            K::CommonCancel | K::GitReview => _ = self.link.remove(&(), cx),
            K::ListAccept => self.submit_link(cx),
            _ => {
                if let Some(link) = self.link.get_mut(&(), cx) {
                    link.field
                        .serve(act, move |pasted| VcsMsg::Linked(number, pasted), cx);
                }
            }
        }
    }

    /// Enter: строка закрыта; ссылка - просмотр запроса, иначе так и сказано.
    fn submit_link(&mut self, cx: &mut Cx<Self>) {
        let Some(link) = self.link.remove(&(), cx) else {
            return;
        };
        match git::review(link.field.text()) {
            Some(review) => self.view(Target::Review(review), cx),
            None => cx.to(StatusMsg::Show(t(Words::NotReviewLink).into())),
        }
    }

    pub(super) fn linked(&mut self, number: u64, pasted: Pasted, cx: &mut Cx<Self>) {
        match pasted {
            Ok(Some(clip)) if self.link.get(&()).is_some_and(|it| it.number == number) => {
                if let Some(link) = self.link.get_mut(&(), cx) {
                    link.field.paste(&clip.text);
                }
            }
            Ok(_) => {}
            Err(error) => cx.to(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }

    /// Указатель в точке `at` - полю.
    fn aim_link(
        &mut self,
        at: Point,
        cx: &mut Cx<Self>,
        give: impl FnOnce(&mut Field, (f64, FieldSpot), (&Fonts, Scale)),
    ) {
        let Some((_, status)) = cx.seen().place(&STATUS) else {
            return;
        };
        let status = status.rect;
        let spot = spot(&cx.seen(), status);
        let (fonts, scale) = (cx.fonts(), cx.look().scale);
        if let Some(link) = self.link.get_mut(&(), cx) {
            give(&mut link.field, (at.x - status.x, spot), (fonts, scale));
        }
    }

    pub(super) fn link_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Act(act, _) => self.link_act(act, cx),
            Input::Text(text) => {
                if let Some(link) = self.link.get_mut(&(), cx) {
                    link.field.typed(&text);
                }
            }
            Input::Close => _ = self.link.remove(&(), cx),
            Input::Pointer {
                at,
                button: Button::Left,
                clicks,
                ..
            } => {
                let shift = cx
                    .see::<Held>(&())
                    .is_some_and(|held| held.has(Mods::SHIFT));
                self.aim_link(at, cx, |field, at, by| {
                    field.press(at, (clicks, shift), by);
                });
                cx.grab(Grab::Field);
            }
            Input::Drag { at, .. } => self.aim_link(at, cx, Field::pull),
            _ => {}
        }
    }

    /// Нажатия подряд считаются в один символ поля.
    pub(super) fn link_under(&self, at: Point, seen: &Seen) -> Option<Under> {
        let link = self.link.get(&())?;
        let status = seen.place(&STATUS)?.1.rect;
        let by = (seen.fonts(), seen.look().scale);
        let spot = spot(seen, status);

        Some(Under {
            cursor: Cursor::Text,
            spot: (0, field_at(by, spot, link.field.input(), at.x - status.x)),
            ..Under::default()
        })
    }
}
