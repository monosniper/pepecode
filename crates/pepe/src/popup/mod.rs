//! Окошки вопросов и меню: очередь, что под указателем, клавиши, рисование. Вид окошка - `modal`,
//! строки меню - `menu`.

mod dialog_input;
mod menu;
mod modal;
pub mod msg;
pub mod view;

use std::{collections::VecDeque, path::Path, time::Instant};

use menu::{Menu, MenuPurpose, USAGE_KINDS};
use modal::DialogState;
use msg::{PopupAnswer, PopupMsg, PopupRequest, Question};
use pepe_ui::{
    draw::{
        Area as Field, DrawList, UiStyle,
        pen::{ModalSpot, Pen, PopupLayout, PopupSpot},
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
            Action, Button, Context, Cursor, HitInfo, Input, InputSource, TooltipContent,
            TooltipText, has_handler,
        },
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, FileQuestion, FileQuestionId, HeldModifiers,
            KeyHandling, Place, PlaceId, PlaceView, Point, PointerTarget, Project, Rect, Window,
        },
        views_from_state,
    },
    panes::view::ShownFiles,
    widget::with_measuring_pen,
};

/// Открытое или ждущее окошко вопроса.
struct QuestionDialog {
    question: Question,
    state: DialogState,
    asker: Responder<Popup>,
}

#[derive(Default)]
pub struct Popup {
    modal: TrackedMap<QuestionDialog>,
    waiting: VecDeque<QuestionDialog>,
    menu: TrackedMap<Menu>,
    /// Окошки стоящих вопросов: своего в них - выбранная кнопка и сдвиг.
    file_questions: TrackedMap<DialogState>,
}

/// Срок доезда меню.
const SCROLL_DEADLINE: &str = "доезд меню";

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

fn popup_area(area: AreaId) -> AreaRef {
    AreaRef::new(ComponentId::Popup, area)
}

views_from_state! { Popup {
    modal: QuestionDialog[id: ()] => {
        Dialog(AreaId::Modal),
        Area(AreaRef { component: ComponentId::Popup, area: AreaId::Modal }),
        Place(PlaceId { area: AreaRef { component: ComponentId::Popup, area: AreaId::Modal }, .. })
            = PlaceId::self_placed(popup_area(AreaId::Modal)),
    }
    menu: Menu[id: ()] => {
        OpenMenu(id),
        Area(AreaRef { component: ComponentId::Popup, area: AreaId::Menu }),
        Place(PlaceId { area: AreaRef { component: ComponentId::Popup, area: AreaId::Menu }, .. })
            = PlaceId::self_placed(popup_area(AreaId::Menu)),
    }
    file_questions: DialogState[key: FileQuestionId] => {
        Dialog(AreaId::FileQuestion(key)),
        Area(AreaRef { component: ComponentId::Popup, area: AreaId::FileQuestion(key) }),
        Place(PlaceId { area: AreaRef { component: ComponentId::Popup, area: AreaId::FileQuestion(key) }, .. })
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
fn centered_place(view: &DialogView, seen: &mut TrackingReader) -> PlaceView {
    seen.read::<Window>(&());
    let by = (seen.look(), seen.fonts());

    offset_rect(view.place(by, window(&seen.views())).rect, (0.0, 0.0)).into()
}

impl ComputeView<Dialog> for QuestionDialog {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> DialogView {
        let root = seen.read::<Project>(&()).map_or(Path::new(""), |root| root);

        modal::question_view(&self.question, &self.state, (root, seen.look()))
    }
}

impl ComputeView<Area> for QuestionDialog {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        overlay(Context::Modal, ACTS, (false, false))
    }
}

impl ComputeView<Place> for QuestionDialog {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        let view = ComputeView::<Dialog>::compute_view(self, &(), seen);

        centered_place(&view, seen)
    }
}

impl ComputeView<Dialog> for DialogState {
    fn compute_view(&self, key: &FileQuestionId, seen: &mut TrackingReader) -> DialogView {
        let asked = seen.read::<FileQuestion>(key).cloned().unwrap_or_default();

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
    fn compute_view(&self, key: &FileQuestionId, seen: &mut TrackingReader) -> PlaceView {
        let asked = seen.read::<FileQuestion>(key);
        let active = seen
            .read::<ShownFiles>(&())
            .and_then(|shown| shown.active());
        if asked.is_none_or(|asked| active != Some(&asked.shown)) {
            return PlaceView::default();
        }
        let view = ComputeView::<Dialog>::compute_view(self, key, seen);

        centered_place(&view, seen)
    }
}

impl ComputeView<OpenMenu> for Menu {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> OpenMenuView {
        self.view(|act, at| !has_handler(seen, act, at))
    }
}

impl ComputeView<Area> for Menu {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            origin: self.origin.clone(),
            ..overlay(Context::Menu, menu::ACTS, (true, true))
        }
    }
}

impl ComputeView<Place> for Menu {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        let view = ComputeView::<OpenMenu>::compute_view(self, &(), seen);

        place_list(&self.anchor, &view, seen)
    }
}

impl Service for Popup {
    type Question = PopupRequest;
    type Reply = PopupAnswer;

    fn question_msg(ask: PopupRequest, asker: Responder<Popup>) -> PopupMsg {
        PopupMsg::Ask(ask, asker)
    }

    fn withdrawn_msg(id: QuestionId) -> PopupMsg {
        PopupMsg::Withdrawn(id)
    }
}

/// Открытие и закрытие.
impl Popup {
    /// Вопрос того же спрашивающего заменяет его открытый или ждущий, другого - ждёт.
    fn ask(&mut self, modal: QuestionDialog, cx: &mut Cx<Self>) {
        let same = |it: &QuestionDialog| it.asker.asker() == modal.asker.asker();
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
            cx.answer(modal.asker, Reply::Withdrawn);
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
            && let MenuPurpose::Answer(asker) = menu.purpose
        {
            cx.answer(asker, Reply::Withdrawn);
        }
    }

    fn withdrawn(&mut self, id: QuestionId, cx: &mut Cx<Self>) {
        self.waiting.retain(|modal| modal.asker.id() != id);
        let asked =
            |menu: &Menu| matches!(&menu.purpose, MenuPurpose::Answer(asker) if asker.id() == id);
        if self.menu.get(&()).is_some_and(asked) {
            self.menu.remove(&(), cx);
        }
        if (self.modal.get(&())).is_some_and(|modal| modal.asker.id() == id) {
            self.next(cx);
        }
    }
}

/// Меню.
impl Popup {
    /// Что меню просит сделать после ввода.
    fn apply_menu_outcome(&mut self, step: Option<menu::MenuOutcome>, cx: &mut Cx<Self>) {
        let asker = self.menu.get(&()).map(|menu| &menu.purpose);
        match step {
            None | Some(menu::MenuOutcome::Nothing) => {}
            Some(menu::MenuOutcome::Close) => self.close(cx),
            Some(menu::MenuOutcome::Choose { item, aside }) => self.choose(item, aside, cx),
            Some(menu::MenuOutcome::RemoveItem(item)) => {
                if let Some(MenuPurpose::Answer(asker)) = asker {
                    cx.answer_partially(asker, PopupAnswer::RemoveItem(item));
                }
            }
            Some(menu::MenuOutcome::Filter(bit)) => {
                if let Some(MenuPurpose::Answer(asker)) = asker {
                    cx.answer_partially(asker, PopupAnswer::Filter(bit));
                }
            }
        }
    }

    /// Выбрана строка `item`: меню закрыто, действие - его области, с данными - ответ.
    fn choose(&mut self, item: usize, aside: bool, cx: &mut Cx<Self>) {
        let off = cx
            .read::<OpenMenu>(&())
            .is_some_and(|view| view.is_disabled(item));
        let Some(menu) = self.menu.remove(&(), cx) else {
            return;
        };
        match menu.purpose {
            MenuPurpose::Acts { acts, area: at } => match !off {
                true => cx.act(Action::Key(acts[item]), InputSource::Row(item), at),
                false => cx.refuse(UiText::NotNow),
            },
            MenuPurpose::Answer(asker) => {
                cx.answer(asker, Reply::Answered(PopupAnswer::Item { item, aside }));
            }
        }
    }

    fn menu_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        let shift = cx
            .read::<HeldModifiers>(&())
            .is_some_and(|mods| mods.has(Mods::SHIFT));
        let (line, now) = (cx.look().line(), cx.now);
        let Some(menu) = self.menu.get_mut(&(), cx) else {
            return;
        };
        let step = match input {
            Input::Action(act, _) => menu.act(act, shift, now),
            Input::Text(text) => menu.typed(&text),
            Input::UnhandledKey { .. } => menu.unhandled_key(),
            Input::Close => menu::MenuOutcome::Close,
            Input::Wheel { delta, phase, .. } => {
                menu.wheel((delta, phase), line, now);

                menu::MenuOutcome::Nothing
            }
            Input::Pointer {
                button: Button::Left,
                source,
                ..
            } => match source {
                InputSource::Row(row) => {
                    menu.item(row).map_or(menu::MenuOutcome::Nothing, |item| {
                        menu::MenuOutcome::Choose { item, aside: shift }
                    })
                }
                InputSource::RemoveRow(row) => menu
                    .item(row)
                    .map_or(menu::MenuOutcome::Nothing, menu::MenuOutcome::RemoveItem),
                InputSource::UsageFilter(bit) => menu.filter(bit),
                _ => menu::MenuOutcome::Nothing,
            },
            _ => menu::MenuOutcome::Nothing,
        };
        self.apply_menu_outcome(Some(step), cx);
    }

    /// Список с нарисованным верхом в `now` и его место в `rect` окна.
    fn with_menu_layout<R>(
        &self,
        (rect, now): (Rect, Instant),
        (look, seen): (&UiStyle, &ViewReader),
        using: impl FnOnce(&pepe_ui::draw::pen::PopupView, PopupLayout, Field) -> R,
    ) -> Option<R> {
        let (menu, view) = (self.menu.get(&())?, seen.read::<OpenMenu>(&())?);

        lay_list(
            (&menu.anchor, view),
            (rect, menu.drawn(now)),
            (look, seen),
            using,
        )
    }
}

fn modal_source(spot: ModalSpot) -> InputSource {
    match spot {
        ModalSpot::Button(option) => InputSource::DialogButton(option),
        ModalSpot::Check(row) => InputSource::DialogCheckbox(row),
        ModalSpot::Close => InputSource::CloseButton,
        ModalSpot::Head => InputSource::DragHandle,
    }
}

fn menu_source(spot: PopupSpot) -> InputSource {
    match spot {
        PopupSpot::Row(row) => InputSource::Row(row),
        PopupSpot::Filter(bit) => InputSource::UsageFilter(bit),
        PopupSpot::Forget(row) => InputSource::RemoveRow(row),
        PopupSpot::Name => InputSource::TruncatedName,
    }
}

/// Место области `area` под указателем.
fn hovered(area: &AreaId, seen: &ViewReader) -> Option<InputSource> {
    let (over, source) = seen.read::<PointerTarget>(&())?.hovered.as_ref()?;

    (*over == popup_area(area.clone())).then_some(*source)
}

impl Popup {
    /// Что под точкой окошка и меню.
    fn spot(&self, area: &AreaId, at: Point, now: Instant, seen: &ViewReader) -> Option<HitInfo> {
        let (look, fonts) = (seen.look(), seen.fonts());
        let point = (at.x, at.y);
        if *area != AreaId::Menu {
            let view = seen.read::<Dialog>(area)?;
            let place = view.place((look, fonts), window(seen));
            let spot = view.with(|dialog| {
                with_measuring_pen(look, fonts, |pen| place.under(pen, dialog, point))
            });

            let cursor = match spot {
                None => Cursor::Default,
                Some(ModalSpot::Head) => Cursor::Grab,
                Some(_) => Cursor::Pointer,
            };

            return Some(HitInfo {
                source: spot.map_or(InputSource::Unnamed, modal_source),
                cursor,
                // Нажатия подряд по шапке - свои, а не вместе с кнопками.
                click_group: (usize::from(spot == Some(ModalSpot::Head)), 0),
                ..HitInfo::default()
            });
        }
        let rect = seen.place(&popup_area(AreaId::Menu))?.1.at(now);
        let found = self.with_menu_layout((rect, now), (look, seen), |list, place, room| {
            let corner = (room.left as f64, room.top as f64);
            let point = (point.0 - corner.0, point.1 - corner.1);
            let found = with_measuring_pen(look, fonts, |pen| place.under(pen, list, point));

            found.map(|(found, at)| (found, offset_rect(at, corner)))
        });
        let Some((found, spot)) = found? else {
            return Some(HitInfo::default());
        };
        let name = || {
            seen.read::<OpenMenu>(&())?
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
            source: menu_source(found),
            cursor: match found {
                PopupSpot::Name => Cursor::Default,
                _ => Cursor::Pointer,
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
            PopupMsg::Ask(PopupRequest::Question(question), asker) => {
                let of = DialogState::new(None);
                self.ask(
                    QuestionDialog {
                        question,
                        state: of,
                        asker,
                    },
                    cx,
                );
            }
            PopupMsg::Ask(PopupRequest::Menu(listing), asker) => {
                self.open(Menu::new(listing, MenuPurpose::Answer(asker)), cx);
            }
            PopupMsg::Withdrawn(id) => self.withdrawn(id, cx),
            PopupMsg::Menu {
                origin,
                area: at,
                anchor,
                acts,
                enabled: on,
            } => self.open(Menu::acts((acts, &on), (origin, at), anchor), cx),
            PopupMsg::ReplaceItems { owner, items } => {
                let now = cx.now;
                let asked = |menu: &Menu| matches!(&menu.purpose, MenuPurpose::Answer(asker) if asker.asker() == owner);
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
                source,
                clicks,
            } => self.press_in_dialog(area, (at, source, clicks), cx),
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
        seen: &ViewReader,
    ) -> Option<HitInfo> {
        let under = self.spot(area, at, now, seen)?;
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
        look: &UiStyle,
        seen: &ViewReader,
        out: &mut DrawList,
    ) {
        let (fonts, lit) = (seen.fonts(), hovered(area, seen));
        let mut pen = Pen { out, look, fonts };
        if *area == AreaId::Menu {
            self.with_menu_layout((rect, now), (look, seen), |list, place, room| {
                let rows = (0..list.rows.len()).map(PopupSpot::Row);
                let forgets = (0..list.rows.len()).map(PopupSpot::Forget);
                let mut spots = rows
                    .chain(forgets)
                    .chain((0..USAGE_KINDS.len()).map(PopupSpot::Filter));
                let lit = spots.find(|&spot| Some(menu_source(spot)) == lit);
                pen.part(room, |pen| place.paint(pen, list, lit));
            });
            return;
        }
        let Some(view) = seen.read::<Dialog>(area) else {
            return;
        };
        let place = view.place((look, fonts), window(seen));
        view.with(|dialog| {
            let buttons = (0..dialog.buttons.len()).map(ModalSpot::Button);
            let checks = (0..dialog.checks.len()).map(ModalSpot::Check);
            let mut spots = buttons.chain(checks).chain([ModalSpot::Close]);
            let lit = spots.find(|&spot| Some(modal_source(spot)) == lit);
            place.paint(&mut pen, dialog, lit);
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

    /// Окошки стоящих вопросов выводятся из опубликованного заново.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Popup::default();
    }
}
