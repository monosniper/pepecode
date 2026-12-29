//! Окошки вопросов и меню: очередь вопросов, ввод и рисование. Как выглядит окошко, решает `modal`,
//! какие строки в меню - `menu`.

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
use pepe_lib::editor::scroll::wheel_of;
use pepe_ui::{
    draw::{
        DrawList, PixelRect, UiStyle,
        parts::{ModalSpot, Painter, PopupLayout, PopupSpot},
    },
    keys::{KeyAction, Mods},
    text::{UiText, t},
};
use view::{Dialog, DialogView, OpenMenu, OpenMenuView, lay_list, offset_rect, place_list};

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

/// Окошко вопроса, открытое или ждущее своей очереди.
struct QuestionDialog {
    question: PopupQuestion,
    state: DialogState,
    responder: Responder<Popup>,
}

#[derive(Default)]
pub struct Popup {
    modal: TrackedMap<QuestionDialog>,
    waiting_dialogs: VecDeque<QuestionDialog>,
    menu: TrackedMap<Menu>,
    /// Окошки вопросов о файлах. Сам вопрос публикует его владелец, а здесь хранятся выбранная
    /// кнопка и сдвиг.
    file_questions: TrackedMap<DialogState>,
}

const SCROLL_DEADLINE: &str = "движение меню";

/// Действия окошка вопроса.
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
    actions: &'static [KeyAction],
    (closes_on_outside_click, click_through): (bool, bool),
) -> AreaView {
    AreaView {
        key_handling: Some(KeyHandling {
            context,
            accepts_text: context == Context::Menu,
            sees_unhandled: context == Context::Menu,
        }),
        actions,
        ..AreaView::without_keys(AreaKind::Overlay {
            closes_on_outside_click,
            click_through,
        })
    }
}

/// Место окошка `view` в окне.
fn centered_place(view: &DialogView, views: &mut TrackingReader) -> PlaceView {
    views.read::<Window>(&());
    let style_and_fonts = (views.style(), views.fonts());

    offset_rect(
        view.layout(style_and_fonts, views.views().window_area())
            .rect,
        (0.0, 0.0),
    )
    .into()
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
    fn compute_view(&self, question_id: &FileQuestionId, views: &mut TrackingReader) -> DialogView {
        let question = views
            .read::<FileQuestion>(question_id)
            .cloned()
            .unwrap_or_default();

        modal::file_question_view(&question, self)
    }
}

impl ComputeView<Area> for DialogState {
    fn compute_view(&self, _: &FileQuestionId, _: &mut TrackingReader) -> AreaView {
        overlay(Context::Question, ACTS, (false, false))
    }
}

impl ComputeView<Place> for DialogState {
    /// Окошко спрятано, пока файл, о котором вопрос, не показан в активной панели.
    fn compute_view(&self, question_id: &FileQuestionId, views: &mut TrackingReader) -> PlaceView {
        let question = views.read::<FileQuestion>(question_id);
        let active = views
            .read::<ShownFiles>(&())
            .and_then(|shown_files| shown_files.active());
        if question.is_none_or(|question| active != Some(&question.shown)) {
            return PlaceView::default();
        }
        let view = ComputeView::<Dialog>::compute_view(self, question_id, views);

        centered_place(&view, views)
    }
}

impl ComputeView<OpenMenu> for Menu {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> OpenMenuView {
        self.view(|action, area| !has_handler(views, action, area))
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

    fn question_msg(request: PopupRequest, responder: Responder<Popup>) -> PopupMsg {
        PopupMsg::Ask(request, responder)
    }

    fn withdrawn_msg(id: QuestionId) -> PopupMsg {
        PopupMsg::Withdrawn(id)
    }
}

/// Очередь вопросов, открытие и закрытие меню.
impl Popup {
    /// Новый вопрос заменяет открытый или ждущий вопрос того же спрашивающего. Если открыт вопрос
    /// другого, он встаёт в очередь.
    fn ask(&mut self, dialog: QuestionDialog, cx: &mut Cx<Self>) {
        let is_same_asker =
            |other: &QuestionDialog| other.responder.component() == dialog.responder.component();
        let replaced_dialog = match self.modal.get(&()) {
            Some(current) if !is_same_asker(current) => {
                match self.waiting_dialogs.iter().position(is_same_asker) {
                    Some(index) => {
                        Some(std::mem::replace(&mut self.waiting_dialogs[index], dialog))
                    }
                    None => {
                        self.waiting_dialogs.push_back(dialog);

                        None
                    }
                }
            }
            _ => {
                self.close(cx);

                self.modal.insert((), dialog, cx)
            }
        };
        if let Some(dialog) = replaced_dialog {
            cx.answer(dialog.responder, Reply::Withdrawn);
        }
    }

    /// Закрывает окошко и открывает следующее из очереди; возвращает закрытое.
    fn open_next(&mut self, cx: &mut Cx<Self>) -> Option<QuestionDialog> {
        let closed = self.modal.remove(&(), cx);
        if let Some(dialog) = self.waiting_dialogs.pop_front() {
            self.close(cx);
            self.modal.insert((), dialog, cx);
        }

        closed
    }

    /// Открывает меню вместо прежнего.
    fn open(&mut self, mut menu: Menu, cx: &mut Cx<Self>) {
        self.close(cx);
        menu.select_checked(menu.page(&cx.views()), cx.now);
        self.menu.insert((), menu, cx);
    }

    /// Закрывает меню без выбора.
    fn close(&mut self, cx: &mut Cx<Self>) {
        if let Some(menu) = self.menu.remove(&(), cx)
            && let MenuPurpose::Answer(responder) = menu.purpose
        {
            cx.answer(responder, Reply::Withdrawn);
        }
    }

    fn withdrawn(&mut self, id: QuestionId, cx: &mut Cx<Self>) {
        self.waiting_dialogs
            .retain(|dialog| dialog.responder.id() != id);
        let asks_this = |menu: &Menu| matches!(&menu.purpose, MenuPurpose::Answer(responder) if responder.id() == id);
        if self.menu.get(&()).is_some_and(asks_this) {
            self.menu.remove(&(), cx);
        }
        if (self.modal.get(&())).is_some_and(|dialog| dialog.responder.id() == id) {
            self.open_next(cx);
        }
    }
}

fn dialog_hit_spot(spot: ModalSpot) -> HitSpot {
    match spot {
        ModalSpot::Button(option) => HitSpot::DialogButton(option),
        ModalSpot::Check(row) => HitSpot::DialogCheckbox(row),
        ModalSpot::Close => HitSpot::CloseButton,
        ModalSpot::Head => HitSpot::DragHandle,
    }
}

/// Сколько строк списка окошка `area` видно сразу.
fn dialog_page(area: &AreaId, views: &ViewReader) -> usize {
    let look = (views.style(), views.fonts());
    let view = views.read::<Dialog>(area);

    view.map_or(0, |view| view.layout(look, views.window_area()).page)
}

fn menu_hit_spot(spot: PopupSpot) -> HitSpot {
    match spot {
        PopupSpot::Row(row) => HitSpot::Row(row),
        PopupSpot::Filter(bit) => HitSpot::UsageFilter(bit),
        PopupSpot::Forget(row) => HitSpot::RemoveRow(row),
        PopupSpot::Name => HitSpot::TruncatedName,
    }
}

/// Место меню, которое подсвечивается, когда указатель на `hovered`.
fn highlighted_menu_spot(hovered: HitSpot) -> Option<PopupSpot> {
    match hovered {
        HitSpot::Row(row) => Some(PopupSpot::Row(row)),
        HitSpot::UsageFilter(bit) => Some(PopupSpot::Filter(bit)),
        HitSpot::RemoveRow(row) => Some(PopupSpot::Forget(row)),
        _ => None,
    }
}

/// Что в области `area` сейчас под указателем.
fn hovered(area: &AreaId, views: &ViewReader) -> Option<HitSpot> {
    let (hovered_area, spot) = views.read::<PointerTarget>(&())?.hovered.as_ref()?;

    (*hovered_area == popup_area(area.clone())).then_some(*spot)
}

impl Popup {
    /// Что под точкой `at` окошка или меню.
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
            let layout = view.layout((style, fonts), views.window_area());
            let (dialog_spot, list_rect) = view.with(|dialog| {
                with_measuring_pen(style, fonts, |painter| {
                    let list_rect = layout.list_rect(painter, dialog);

                    (layout.under(painter, dialog, point), list_rect)
                })
            });
            let is_over_list = view.is_scrollable(layout.page)
                && list_rect.is_some_and(|rect| rect.contains(point));

            let cursor_icon = match dialog_spot {
                None => CursorIcon::Default,
                Some(ModalSpot::Head) => CursorIcon::Grab,
                Some(_) => CursorIcon::Pointer,
            };

            let hit = HitInfo {
                spot: dialog_spot.map_or(HitSpot::Unnamed, dialog_hit_spot),
                cursor_icon,
                // Двойное нажатие по шапке не складывается из нажатий по ней и по кнопкам.
                click_group: (usize::from(dialog_spot == Some(ModalSpot::Head)), 0),
                ..HitInfo::default()
            };

            return Some(match is_over_list {
                true => hit,
                false => hit.with_wheel_to_text(),
            });
        }
        let rect = views.place(&popup_area(AreaId::Menu))?.1.at(now);
        let hit = self.with_menu_layout((rect, now), (style, views), |list, layout, available| {
            let origin = (available.left as f64, available.top as f64);
            let point = (point.0 - origin.0, point.1 - origin.1);
            let hit =
                with_measuring_pen(style, fonts, |painter| layout.under(painter, list, point));

            hit.map(|(popup_spot, rect)| (popup_spot, offset_rect(rect, origin)))
        });
        let Some((popup_spot, spot_rect)) = hit? else {
            return Some(HitInfo::default());
        };
        let name = || {
            views
                .read::<OpenMenu>(&())?
                .places
                .as_ref()
                .map(|it| it.name.as_str().into())
        };
        let text = match popup_spot {
            PopupSpot::Row(_) => None,
            PopupSpot::Name => name().map(TooltipText::Text),
            PopupSpot::Filter(bit) => Some(TooltipText::Button {
                name: t(USAGE_KINDS[bit].1),
                action: None,
            }),
            PopupSpot::Forget(_) => Some(TooltipText::Button {
                name: t(UiText::ForgetRecent),
                action: Some(KeyAction::RecentForget),
            }),
        };

        Some(HitInfo {
            spot: menu_hit_spot(popup_spot),
            cursor_icon: match popup_spot {
                PopupSpot::Name => CursorIcon::Default,
                _ => CursorIcon::Pointer,
            },
            tooltip: text.map(|text| TooltipContent {
                text,
                anchor: spot_rect,
            }),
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
                let state = DialogState::new(None);
                self.ask(
                    QuestionDialog {
                        question,
                        state,
                        responder,
                    },
                    cx,
                );
            }
            PopupMsg::Ask(PopupRequest::Menu(request), responder) => {
                self.open(Menu::new(request, MenuPurpose::Answer(responder)), cx);
            }
            PopupMsg::Withdrawn(id) => self.withdrawn(id, cx),
            PopupMsg::Menu {
                cause,
                area,
                anchor,
                actions,
                enabled,
                labels,
            } => self.open(
                Menu::with_actions((actions, &enabled, labels), (cause, area), anchor),
                cx,
            ),
            PopupMsg::ReplaceItems { owner, items } => {
                let (page, now) = (self.menu_page(cx), cx.now);
                let is_asked_by_owner = |menu: &Menu| matches!(&menu.purpose, MenuPurpose::Answer(responder) if responder.component() == owner);
                if self.menu.get(&()).is_some_and(is_asked_by_owner)
                    && let Some(menu) = self.menu.get_mut(&(), cx)
                {
                    menu.replace_items(items, page, now);
                }
            }
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        let ViewId::FileQuestion(question_id) = view_id else {
            return;
        };
        match cx.read::<FileQuestion>(question_id) {
            None => _ = self.file_questions.remove(question_id, cx),
            Some(_) if self.file_questions.get(question_id).is_none() => {
                self.file_questions
                    .insert(question_id.clone(), DialogState::new(None), cx);
            }
            Some(_) => {}
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        if *area == AreaId::Menu {
            return self.menu_input(input, cx);
        }
        match input {
            Input::Action(action, _) => self.act(area, action, cx),
            Input::Pointer {
                at,
                button: Button::Left,
                spot,
                clicks,
            } => self.press_in_dialog(area, (at, spot, clicks), cx),
            Input::Drag { at, .. } => self.drag_dialog(area, at, cx),
            Input::Wheel { delta, phase, .. } => {
                let wheel = wheel_of(delta, phase, cx.style().line() as f64);
                let count = cx.read::<Dialog>(area).map_or(0, |view| view.row_count());
                let page = dialog_page(area, &cx.views());
                if let Some(state) = self.dialog_state(area, cx) {
                    state.wheel(wheel, count, page);
                }
            }
            Input::Release { .. } | Input::Cancel(_) => {
                if let Some(state) = self.dialog_state(area, cx) {
                    state.release();
                }
            }
            _ => {}
        }
    }

    /// Колесо листает меню, которое не помещается целиком, и длинный список окошка. Остальное оно не
    /// листает и достаётся тексту.
    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let hit = self.hit_info(area, at, now, views)?;
        if *area != AreaId::Menu {
            return Some(hit);
        }
        let menu = self.menu.get(&());

        Some(match menu {
            Some(menu) if menu.is_scrollable(menu.page(views)) => hit,
            _ => hit.with_wheel_to_text(),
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
        let (fonts, hovered_spot) = (views.fonts(), hovered(area, views));
        let mut painter = Painter { out, style, fonts };
        if *area == AreaId::Menu {
            self.with_menu_layout((rect, now), (style, views), |list, layout, available| {
                let popup_spot = hovered_spot.and_then(highlighted_menu_spot);
                // Меню едет за своей строкой, когда текст прокручивается.
                painter.viewport(available, |painter| layout.paint(painter, list, popup_spot));
            });
            return;
        }
        let Some(view) = views.read::<Dialog>(area) else {
            return;
        };
        let layout = view.layout((style, fonts), views.window_area());
        view.with(|dialog| {
            let buttons = (0..dialog.buttons.len()).map(ModalSpot::Button);
            let checks = (0..dialog.checks.len()).map(ModalSpot::Check);
            let mut spots = buttons.chain(checks).chain([ModalSpot::Close]);
            let dialog_spot = (hovered_spot.as_ref())
                .and_then(|hovered| spots.find(|&spot| dialog_hit_spot(spot) == *hovered));
            layout.paint(&mut painter, dialog, dialog_spot);
        });
    }

    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        let at = self.menu.get(&())?.animation_end(now)?;

        Some(Deadline {
            at,
            redraw: RedrawNeed::UntilDeadline,
            name: SCROLL_DEADLINE,
        })
    }

    /// Окошки вопросов о файлах потом появятся снова: вопросы о них остались опубликованы.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Popup::default();
    }
}
