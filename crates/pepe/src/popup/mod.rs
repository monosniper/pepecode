//! Окошки вопросов и меню: очередь, что под указателем, клавиши, рисование. Вид окошка - `modal`,
//! строки меню - `menu`.

mod dialog_input;
mod menu;
mod menu_input;
mod modal;
pub mod msg;
pub mod view;

use std::{collections::VecDeque, path::Path, time::Instant};

use menu::{Menu, MenuPurpose, USAGE_KINDS};
use modal::DialogState;
use msg::{PopupAnswer, PopupMsg, PopupQuestion, PopupRequest};
use pepe_ui::{
    draw::{
        DrawList, PixelRect, UiStyle,
        parts::{ModalSpot, Painter, PopupLayout, PopupSpot},
    },
    keys::{KeyAction, Mods},
    text::{UiText, t},
};
use view::{Dialog, DialogView, OpenMenu, OpenMenuView, lay_list, offset_rect, place_list, window};

use crate::{
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, QuestionId, RedrawNeed, Reply,
        Responder, Service, TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{
            Action, Button, Context, CursorIcon, HitInfo, HitSpot, Input, TooltipContent,
            TooltipText, has_handler,
        },
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, FileQuestion, FileQuestionId, HeldModifiers,
            KeyHandling, Place, PlaceId, PlaceView, Point, PointerTarget, Project, Rect, Window,
        },
        views_from_state,
    },
    panes::view::ShownFiles,
    widget::with_measuring_pen,
};

/// Открытое или ждущее окошко вопроса.
struct QuestionDialog {
    question: PopupQuestion,
    state: DialogState,
    responder: Responder<Popup>,
}

#[derive(Default)]
pub struct Popup {
    modal: TrackedMap<QuestionDialog>,
    waiting: VecDeque<QuestionDialog>,
    menu: TrackedMap<Menu>,
    /// Окошки вопросов о файлах: своего в них - выбранная кнопка и сдвиг.
    file_questions: TrackedMap<DialogState>,
}

/// Срок плавной прокрутки меню.
const SCROLL_DEADLINE: &str = "движение меню";

/// Действия окошка.
const ACTS: &[KeyAction] = &[
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListFirst,
    KeyAction::ListLast,
    KeyAction::ListAccept,
    KeyAction::ChoicePrev,
    KeyAction::ChoiceNext,
    KeyAction::FocusPrev,
    KeyAction::FocusNext,
    KeyAction::ButtonPress,
    KeyAction::CommonCancel,
];

fn popup_area(area: AreaId) -> AreaKey {
    AreaKey::new(ComponentId::Popup, area)
}

views_from_state! { Popup {
    modal: QuestionDialog[id: ()] => {
        Dialog(AreaId::Modal),
        Area(AreaKey { component: ComponentId::Popup, area: AreaId::Modal }),
        Place(PlaceId { area: AreaKey { component: ComponentId::Popup, area: AreaId::Modal }, .. })
            = PlaceId::self_placed(popup_area(AreaId::Modal)),
    }
    menu: Menu[id: ()] => {
        OpenMenu(id),
        Area(AreaKey { component: ComponentId::Popup, area: AreaId::Menu }),
        Place(PlaceId { area: AreaKey { component: ComponentId::Popup, area: AreaId::Menu }, .. })
            = PlaceId::self_placed(popup_area(AreaId::Menu)),
    }
    file_questions: DialogState[key: FileQuestionId] => {
        Dialog(AreaId::FileQuestion(key)),
        Area(AreaKey { component: ComponentId::Popup, area: AreaId::FileQuestion(key) }),
        Place(PlaceId { area: AreaKey { component: ComponentId::Popup, area: AreaId::FileQuestion(key) }, .. })
            = PlaceId::self_placed(popup_area(AreaId::FileQuestion(key))),
    }
} }

fn overlay(
    context: Context,
    acts: &'static [KeyAction],
    (dismiss, passes): (bool, bool),
) -> AreaView {
    AreaView {
        key_handling: Some(KeyHandling {
            context,
            accepts_text: context == Context::Menu,
            sees_unhandled: context == Context::Menu,
        }),
        actions: acts,
        ..AreaView::without_keys(AreaKind::Overlay {
            closes_on_outside_click: dismiss,
            click_through: passes,
        })
    }
}

/// Место окошка `view` в окне.
fn centered_place(view: &DialogView, views: &mut TrackingReader) -> PlaceView {
    views.read::<Window>(&());
    let by = (views.style(), views.fonts());

    offset_rect(view.layout(by, window(&views.views())).rect, (0.0, 0.0)).into()
}

impl ComputeView<Dialog> for QuestionDialog {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> DialogView {
        let root = views
            .read::<Project>(&())
            .map_or(Path::new(""), |root| root);

        modal::question_view(&self.question, &self.state, (root, views.style()))
    }
}

impl ComputeView<Area> for QuestionDialog {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        overlay(Context::Modal, ACTS, (false, false))
    }
}

impl ComputeView<Place> for QuestionDialog {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let view = ComputeView::<Dialog>::compute_view(self, &(), views);

        centered_place(&view, views)
    }
}

impl ComputeView<Dialog> for DialogState {
    fn compute_view(&self, key: &FileQuestionId, views: &mut TrackingReader) -> DialogView {
        let asked = views.read::<FileQuestion>(key).cloned().unwrap_or_default();

        modal::file_question_view(&asked, self)
    }
}

impl ComputeView<Area> for DialogState {
    fn compute_view(&self, _: &FileQuestionId, _: &mut TrackingReader) -> AreaView {
        overlay(Context::Question, ACTS, (false, false))
    }
}

impl ComputeView<Place> for DialogState {
    /// Спрятано, пока файл вопроса не показан в активной панели.
    fn compute_view(&self, key: &FileQuestionId, views: &mut TrackingReader) -> PlaceView {
        let asked = views.read::<FileQuestion>(key);
        let active = views
            .read::<ShownFiles>(&())
            .and_then(|shown| shown.active());
        if asked.is_none_or(|asked| active != Some(&asked.shown)) {
            return PlaceView::default();
        }
        let view = ComputeView::<Dialog>::compute_view(self, key, views);

        centered_place(&view, views)
    }
}

impl ComputeView<OpenMenu> for Menu {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> OpenMenuView {
        self.view(|act, at| !has_handler(views, act, at))
    }
}

impl ComputeView<Area> for Menu {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            cause: self.cause.clone(),
            ..overlay(Context::Menu, menu::ACTS, (true, true))
        }
    }
}

impl ComputeView<Place> for Menu {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let view = ComputeView::<OpenMenu>::compute_view(self, &(), views);

        place_list(&self.anchor, &view, views)
    }
}

impl Service for Popup {
    type Question = PopupRequest;
    type Reply = PopupAnswer;

    fn question_msg(ask: PopupRequest, responder: Responder<Popup>) -> PopupMsg {
        PopupMsg::Ask(ask, responder)
    }

    fn withdrawn_msg(id: QuestionId) -> PopupMsg {
        PopupMsg::Withdrawn(id)
    }
}

/// Открытие и закрытие.
impl Popup {
    /// Вопрос того же спрашивающего заменяет его открытый или ждущий, другого - ждёт.
    fn ask(&mut self, modal: QuestionDialog, cx: &mut Cx<Self>) {
        let same = |it: &QuestionDialog| it.responder.component() == modal.responder.component();
        let replaced = match self.modal.get(&()) {
            Some(open) if !same(open) => match self.waiting.iter().position(same) {
                Some(at) => Some(std::mem::replace(&mut self.waiting[at], modal)),
                None => {
                    self.waiting.push_back(modal);

                    None
                }
            },
            _ => {
                self.close(cx);

                self.modal.insert((), modal, cx)
            }
        };
        if let Some(modal) = replaced {
            cx.answer(modal.responder, Reply::Withdrawn);
        }
    }

    /// Открытое окошко кончено: открыто следующее ждущее.
    fn next(&mut self, cx: &mut Cx<Self>) -> Option<QuestionDialog> {
        let done = self.modal.remove(&(), cx);
        if let Some(modal) = self.waiting.pop_front() {
            self.close(cx);
            self.modal.insert((), modal, cx);
        }

        done
    }

    /// Меню вместо открытого.
    fn open(&mut self, mut menu: Menu, cx: &mut Cx<Self>) {
        self.close(cx);
        menu.opened(cx.now);
        self.menu.insert((), menu, cx);
    }

    /// Меню закрыто без выбора.
    fn close(&mut self, cx: &mut Cx<Self>) {
        if let Some(menu) = self.menu.remove(&(), cx)
            && let MenuPurpose::Answer(responder) = menu.purpose
        {
            cx.answer(responder, Reply::Withdrawn);
        }
    }

    fn withdrawn(&mut self, id: QuestionId, cx: &mut Cx<Self>) {
        self.waiting.retain(|modal| modal.responder.id() != id);
        let asked = |menu: &Menu| matches!(&menu.purpose, MenuPurpose::Answer(responder) if responder.id() == id);
        if self.menu.get(&()).is_some_and(asked) {
            self.menu.remove(&(), cx);
        }
        if (self.modal.get(&())).is_some_and(|modal| modal.responder.id() == id) {
            self.next(cx);
        }
    }
}

fn modal_source(spot: ModalSpot) -> HitSpot {
    match spot {
        ModalSpot::Button(option) => HitSpot::DialogButton(option),
        ModalSpot::Check(row) => HitSpot::DialogCheckbox(row),
        ModalSpot::Close => HitSpot::CloseButton,
        ModalSpot::Head => HitSpot::DragHandle,
    }
}

fn menu_source(spot: PopupSpot) -> HitSpot {
    match spot {
        PopupSpot::Row(row) => HitSpot::Row(row),
        PopupSpot::Filter(bit) => HitSpot::UsageFilter(bit),
        PopupSpot::Forget(row) => HitSpot::RemoveRow(row),
        PopupSpot::Name => HitSpot::TruncatedName,
    }
}

/// Место области `area` под указателем.
fn hovered(area: &AreaId, views: &ViewReader) -> Option<HitSpot> {
    let (over, spot) = views.read::<PointerTarget>(&())?.hovered.as_ref()?;

    (*over == popup_area(area.clone())).then_some(*spot)
}

impl Popup {
    /// Что под точкой окошка и меню.
    fn hit_info(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let (style, fonts) = (views.style(), views.fonts());
        let point = (at.x, at.y);
        if *area != AreaId::Menu {
            let view = views.read::<Dialog>(area)?;
            let place = view.layout((style, fonts), window(views));
            let spot = view.with(|dialog| {
                with_measuring_pen(style, fonts, |painter| place.under(painter, dialog, point))
            });

            let cursor_icon = match spot {
                None => CursorIcon::Default,
                Some(ModalSpot::Head) => CursorIcon::Grab,
                Some(_) => CursorIcon::Pointer,
            };

            return Some(HitInfo {
                spot: spot.map_or(HitSpot::Unnamed, modal_source),
                cursor_icon,
                // Нажатия подряд по шапке - свои, а не вместе с кнопками.
                click_group: (usize::from(spot == Some(ModalSpot::Head)), 0),
                ..HitInfo::default()
            });
        }
        let rect = views.place(&popup_area(AreaId::Menu))?.1.at(now);
        let found = self.with_menu_layout((rect, now), (style, views), |list, place, room| {
            let corner = (room.left as f64, room.top as f64);
            let point = (point.0 - corner.0, point.1 - corner.1);
            let found =
                with_measuring_pen(style, fonts, |painter| place.under(painter, list, point));

            found.map(|(found, at)| (found, offset_rect(at, corner)))
        });
        let Some((found, spot)) = found? else {
            return Some(HitInfo::default());
        };
        let name = || {
            views
                .read::<OpenMenu>(&())?
                .places
                .as_ref()
                .map(|it| it.name.as_str().into())
        };
        let text = match found {
            PopupSpot::Row(_) => None,
            PopupSpot::Name => name().map(TooltipText::Text),
            PopupSpot::Filter(bit) => Some(TooltipText::Button {
                name: USAGE_KINDS[bit].1,
                action: None,
            }),
            PopupSpot::Forget(_) => Some(TooltipText::Button {
                name: t(UiText::ForgetRecent),
                action: Some(KeyAction::RecentForget),
            }),
        };

        Some(HitInfo {
            spot: menu_source(found),
            cursor_icon: match found {
                PopupSpot::Name => CursorIcon::Default,
                _ => CursorIcon::Pointer,
            },
            tooltip: text.map(|text| TooltipContent { text, anchor: spot }),
            ..HitInfo::default()
        })
    }
}

impl Component for Popup {
    const ID: ComponentId = ComponentId::Popup;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::FileQuestion];
    type Msg = PopupMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: PopupMsg, cx: &mut Cx<Self>) {
        match msg {
            PopupMsg::Ask(PopupRequest::Question(question), responder) => {
                let of = DialogState::new(None);
                self.ask(
                    QuestionDialog {
                        question,
                        state: of,
                        responder,
                    },
                    cx,
                );
            }
            PopupMsg::Ask(PopupRequest::Menu(listing), responder) => {
                self.open(Menu::new(listing, MenuPurpose::Answer(responder)), cx);
            }
            PopupMsg::Withdrawn(id) => self.withdrawn(id, cx),
            PopupMsg::Menu {
                cause,
                area: at,
                anchor,
                acts,
                enabled: on,
            } => self.open(Menu::acts((acts, &on), (cause, at), anchor), cx),
            PopupMsg::ReplaceItems { owner, items } => {
                let now = cx.now;
                let asked = |menu: &Menu| matches!(&menu.purpose, MenuPurpose::Answer(responder) if responder.component() == owner);
                if self.menu.get(&()).is_some_and(asked)
                    && let Some(menu) = self.menu.get_mut(&(), cx)
                {
                    menu.replace_items(items, now);
                }
            }
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        let ViewId::FileQuestion(key) = key else {
            return;
        };
        match cx.read::<FileQuestion>(key) {
            None => _ = self.file_questions.remove(key, cx),
            Some(_) if self.file_questions.get(key).is_none() => {
                self.file_questions
                    .insert(key.clone(), DialogState::new(None), cx);
            }
            Some(_) => {}
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        if *area == AreaId::Menu {
            return self.menu_input(input, cx);
        }
        match input {
            Input::Action(act, _) => self.act(area, act, cx),
            Input::Pointer {
                at,
                button: Button::Left,
                spot,
                clicks,
            } => self.press_in_dialog(area, (at, spot, clicks), cx),
            Input::Drag { at, .. } => self.drag_dialog(area, at, cx),
            Input::Release { .. } | Input::Cancel(_) => {
                if let Some(dialogue) = self.dialog_state(area, cx) {
                    dialogue.release();
                }
            }
            _ => {}
        }
    }

    /// Окошко и короткое меню колесом не листаются: оно - тексту.
    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let under = self.hit_info(area, at, now, views)?;
        let menu = (*area == AreaId::Menu)
            .then(|| self.menu.get(&()))
            .flatten();

        Some(match menu {
            Some(menu) if menu.is_scrollable() => under,
            _ => under.with_wheel_to_text(),
        })
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        let (fonts, hovered) = (views.fonts(), hovered(area, views));
        let mut painter = Painter { out, style, fonts };
        if *area == AreaId::Menu {
            self.with_menu_layout((rect, now), (style, views), |list, place, room| {
                let rows = (0..list.rows.len()).map(PopupSpot::Row);
                let forgets = (0..list.rows.len()).map(PopupSpot::Forget);
                let mut spots = rows
                    .chain(forgets)
                    .chain((0..USAGE_KINDS.len()).map(PopupSpot::Filter));
                let hovered_spot = spots.find(|&spot| Some(menu_source(spot)) == hovered);
                painter.part(room, |painter| place.paint(painter, list, hovered_spot));
            });
            return;
        }
        let Some(view) = views.read::<Dialog>(area) else {
            return;
        };
        let place = view.layout((style, fonts), window(views));
        view.with(|dialog| {
            let buttons = (0..dialog.buttons.len()).map(ModalSpot::Button);
            let checks = (0..dialog.checks.len()).map(ModalSpot::Check);
            let mut spots = buttons.chain(checks).chain([ModalSpot::Close]);
            let hovered = spots.find(|&spot| Some(modal_source(spot)) == hovered);
            place.paint(&mut painter, dialog, hovered);
        });
    }

    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        let at = self.menu.get(&())?.due(now)?;

        Some(Deadline {
            at,
            redraw: RedrawNeed::UntilDeadline,
            name: SCROLL_DEADLINE,
        })
    }

    /// Окошки вопросов о файлах выводятся из опубликованного заново.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Popup::default();
    }
}
