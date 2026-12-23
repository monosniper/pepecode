//! Строка ввода ссылки на запрос на слияние; занимает место строки статуса (Ctrl+Shift+M в окне
//! проекта). Enter открывает просмотр запроса в новом окне. Подпись и поле рисует `Status`.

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

const OWN_ACTIONS: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::ListAccept,
    KeyAction::GitReview,
];
const ACTIONS: &[KeyAction] =
    &concat_actions::<{ OWN_ACTIONS.len() + field::ACTS.len() }>(&[OWN_ACTIONS, field::ACTS]);

pub(super) struct ReviewLinkLine {
    /// Номер строки: по нему прочитанное из буфера обмена попадает в ту строку, что его просила.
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
            text: input.text.to_owned(),
            caret: input.caret,
            selection: input.selection,
            preedit: input.preedit,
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
            actions: ACTIONS,
            ..AreaView::without_keys(AreaKind::InputLine {
                closes_on_outside_click: false,
                keeps_focus: true,
                above_backdrop: false,
            })
        }
    }
}

impl ComputeView<Place> for ReviewLinkLine {
    /// Поле стоит в строке статуса после подписи.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let Some((_, status_place)) = views.place(&STATUS_AREA) else {
            return PlaceView::default();
        };
        let status_rect = status_place.rect;
        let layout = field_layout(&views.views(), status_rect);

        Rect::new(
            status_rect.x + f64::from(layout.rect.left),
            status_rect.y + f64::from(layout.rect.top),
            f64::from(layout.rect.width),
            layout.rect.height as f64,
        )
        .into()
    }
}

/// Раскладка поля внутри строки статуса `status`, от её угла.
fn field_layout(views: &ViewReader, status: Rect) -> FieldLayout {
    status_field(
        (views.style(), views.fonts()),
        status.width as usize,
        &label(),
    )
}

impl Vcs {
    /// Открывает строку ссылки, а открытую закрывает. Без проекта ничего не делает.
    pub(super) fn toggle_link(&mut self, cx: &mut Cx<Self>) {
        if self.link.remove(&(), cx).is_some() || !self.has_project() {
            return;
        }
        self.opened_count += 1;
        let link = ReviewLinkLine {
            number: self.opened_count,
            field: Field::new(""),
        };
        self.link.insert((), link, cx);
    }

    fn link_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let Some(number) = self.link.get(&()).map(|it| it.number) else {
            return;
        };
        match action {
            KeyAction::CommonCancel | KeyAction::GitReview => _ = self.link.remove(&(), cx),
            KeyAction::ListAccept => self.submit_link(cx),
            _ => {
                if let Some(link) = self.link.get_mut(&(), cx) {
                    link.field.act_with_clipboard(
                        action,
                        move |pasted| VcsMsg::LinkPasted(number, pasted),
                        cx,
                    );
                }
            }
        }
    }

    /// Enter закрывает строку и открывает просмотр запроса; не ссылка - сообщение в строке статуса.
    fn submit_link(&mut self, cx: &mut Cx<Self>) {
        let Some(link) = self.link.remove(&(), cx) else {
            return;
        };
        match git::parse_merge_request(link.field.text()) {
            Some(review) => self.start_review(ReviewTarget::Review(review), cx),
            None => cx.send(StatusMsg::Show(t(UiText::NotReviewLink).into())),
        }
    }

    pub(super) fn link_pasted(&mut self, number: u64, clipboard: ClipboardRead, cx: &mut Cx<Self>) {
        match clipboard {
            Ok(Some(clip)) if self.link.get(&()).is_some_and(|it| it.number == number) => {
                if let Some(link) = self.link.get_mut(&(), cx) {
                    link.field.paste(&clip.text);
                }
            }
            Ok(_) => {}
            Err(error) => cx.send(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }

    /// Вызывает `apply` с полем строки ссылки, точкой в нём и шрифтами, если строка открыта.
    fn with_link_field(
        &mut self,
        at: Point,
        cx: &mut Cx<Self>,
        apply: impl FnOnce(&mut Field, (f64, FieldLayout), (&Fonts, Scale)),
    ) {
        let Some((_, status_place)) = cx.views().place(&STATUS_AREA) else {
            return;
        };
        let status_rect = status_place.rect;
        let layout = field_layout(&cx.views(), status_rect);
        let (fonts, scale) = (cx.fonts(), cx.style().scale);
        if let Some(link) = self.link.get_mut(&(), cx) {
            apply(
                &mut link.field,
                (at.x - status_rect.x, layout),
                (fonts, scale),
            );
        }
    }

    pub(super) fn link_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(action, _) => self.link_action(action, cx),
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
                let is_shift_held = cx
                    .read::<HeldModifiers>(&())
                    .is_some_and(|modifiers| modifiers.has(Mods::SHIFT));
                self.with_link_field(at, cx, |field, pointer, font_metrics| {
                    field.press(pointer, (clicks, is_shift_held), font_metrics);
                });
                cx.capture_pointer(PointerCapture::FieldSelection);
            }
            Input::Drag { at, .. } => self.with_link_field(at, cx, Field::drag_selection),
            _ => {}
        }
    }

    pub(super) fn link_hit_test(&self, at: Point, views: &ViewReader) -> Option<HitInfo> {
        let link = self.link.get(&())?;
        let status_rect = views.place(&STATUS_AREA)?.1.rect;
        let font_metrics = (views.fonts(), views.style().scale);
        let layout = field_layout(views, status_rect);

        Some(HitInfo {
            cursor_icon: CursorIcon::Text,
            click_group: (
                0,
                char_at_x(
                    font_metrics,
                    layout,
                    link.field.input(),
                    at.x - status_rect.x,
                ),
            ),
            ..HitInfo::default()
        })
    }
}
