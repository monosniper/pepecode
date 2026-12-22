//! Строка ввода ссылки на запрос на слияние на месте строки статуса (Ctrl+Shift+M в окне
//! проекта): Enter - просмотр запроса в новом окне. Подпись и поле рисует `Status`.

use pepe_lib::vcs::{branch_review::ReviewTarget, git};
use pepe_ui::{
    draw::{
        FieldLayout, Fonts, Scale,
        parts::{char_at_x, status_field},
    },
    keys::Mods,
    text::{Phrase, UiText, t},
};

use super::{Vcs, msg::VcsMsg};
use crate::{
    exec::{
        ComponentId, ComputeView, Cx, TrackingReader, ViewReader,
        input::{Button, Context, CursorIcon, HitInfo, Input, KeyAction, PointerCapture},
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, HeldModifiers, KeyHandling, Place,
            PlaceView, Point, Rect,
        },
    },
    status::{
        msg::StatusMsg,
        view::{STATUS_AREA, StatusInput, StatusInputView},
    },
    system::ClipboardRead,
    widget::{
        concat_actions,
        field::{self, Field},
    },
};

pub(super) const REVIEW_LINK_AREA: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::Status,
};

const OWN: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::ListAccept,
    KeyAction::GitReview,
];
const ACTS: &[KeyAction] =
    &concat_actions::<{ OWN.len() + field::ACTS.len() }>(&[OWN, field::ACTS]);

/// Открытая строка ссылки.
pub(super) struct ReviewLinkLine {
    /// Которая это строка с начала работы: прочитанное из буфера - той, что просила.
    number: u64,
    field: Field,
}

fn label() -> String {
    format!("{}: ", t(UiText::AskReview))
}

impl ComputeView<StatusInput> for ReviewLinkLine {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> StatusInputView {
        let input = self.field.input();

        StatusInputView {
            label: t(UiText::AskReview).into(),
            text: self.field.text().to_owned(),
            caret: input.caret,
            selection: input.selection,
        }
    }
}

impl ComputeView<Area> for ReviewLinkLine {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Prompt,
                accepts_text: true,
                sees_unhandled: false,
            }),
            takes_focus: true,
            actions: ACTS,
            ..AreaView::without_keys(AreaKind::InputLine {
                closes_on_outside_click: false,
                keeps_focus: true,
                above_backdrop: false,
            })
        }
    }
}

impl ComputeView<Place> for ReviewLinkLine {
    /// Поле - в строке статуса после подписи.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let Some((_, status)) = views.place(&STATUS_AREA) else {
            return PlaceView::default();
        };
        let status = status.rect;
        let spot = field_layout(&views.views(), status);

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
fn field_layout(views: &ViewReader, status: Rect) -> FieldLayout {
    status_field(
        (views.style(), views.fonts()),
        status.width as usize,
        &label(),
    )
}

impl Vcs {
    /// Ctrl+Shift+M в окне проекта: строка ссылки; открытую закрывает. Без проекта ничего.
    pub(super) fn ask_link(&mut self, cx: &mut Cx<Self>) {
        if self.link.remove(&(), cx).is_some() || !self.has_project() {
            return;
        }
        self.opened += 1;
        let link = ReviewLinkLine {
            number: self.opened,
            field: Field::new(""),
        };
        self.link.insert((), link, cx);
    }

    fn link_act(&mut self, act: KeyAction, cx: &mut Cx<Self>) {
        let Some(number) = self.link.get(&()).map(|it| it.number) else {
            return;
        };
        match act {
            KeyAction::CommonCancel | KeyAction::GitReview => _ = self.link.remove(&(), cx),
            KeyAction::ListAccept => self.submit_link(cx),
            _ => {
                if let Some(link) = self.link.get_mut(&(), cx) {
                    link.field.act_with_clipboard(
                        act,
                        move |pasted| VcsMsg::LinkPasted(number, pasted),
                        cx,
                    );
                }
            }
        }
    }

    /// Enter: строка закрыта; ссылка - просмотр запроса, иначе так и сказано.
    fn submit_link(&mut self, cx: &mut Cx<Self>) {
        let Some(link) = self.link.remove(&(), cx) else {
            return;
        };
        match git::parse_merge_request(link.field.text()) {
            Some(review) => self.start_review(ReviewTarget::Review(review), cx),
            None => cx.send(StatusMsg::Show(t(UiText::NotReviewLink).into())),
        }
    }

    pub(super) fn linked(&mut self, number: u64, pasted: ClipboardRead, cx: &mut Cx<Self>) {
        match pasted {
            Ok(Some(clip)) if self.link.get(&()).is_some_and(|it| it.number == number) => {
                if let Some(link) = self.link.get_mut(&(), cx) {
                    link.field.paste(&clip.text);
                }
            }
            Ok(_) => {}
            Err(error) => cx.send(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }

    /// Указатель в точке `at` - полю.
    fn aim_link(
        &mut self,
        at: Point,
        cx: &mut Cx<Self>,
        give: impl FnOnce(&mut Field, (f64, FieldLayout), (&Fonts, Scale)),
    ) {
        let Some((_, status)) = cx.views().place(&STATUS_AREA) else {
            return;
        };
        let status = status.rect;
        let spot = field_layout(&cx.views(), status);
        let (fonts, scale) = (cx.fonts(), cx.style().scale);
        if let Some(link) = self.link.get_mut(&(), cx) {
            give(&mut link.field, (at.x - status.x, spot), (fonts, scale));
        }
    }

    pub(super) fn link_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(act, _) => self.link_act(act, cx),
            Input::Text(text) => {
                if let Some(link) = self.link.get_mut(&(), cx) {
                    link.field.insert_typed(&text);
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
                    .read::<HeldModifiers>(&())
                    .is_some_and(|held| held.has(Mods::SHIFT));
                self.aim_link(at, cx, |field, at, by| {
                    field.press(at, (clicks, shift), by);
                });
                cx.capture_pointer(PointerCapture::FieldSelection);
            }
            Input::Drag { at, .. } => self.aim_link(at, cx, Field::drag_selection),
            _ => {}
        }
    }

    /// Нажатия подряд считаются в один символ поля.
    pub(super) fn link_under(&self, at: Point, views: &ViewReader) -> Option<HitInfo> {
        let link = self.link.get(&())?;
        let status = views.place(&STATUS_AREA)?.1.rect;
        let by = (views.fonts(), views.style().scale);
        let spot = field_layout(views, status);

        Some(HitInfo {
            cursor_icon: CursorIcon::Text,
            click_group: (0, char_at_x(by, spot, link.field.input(), at.x - status.x)),
            ..HitInfo::default()
        })
    }
}
