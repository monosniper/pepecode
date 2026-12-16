//! Окошки вопросов и меню: очередь, что под указателем, клавиши, рисование. Вид окошка - `modal`,
//! строки меню - `menu`.

mod menu;
mod modal;
pub mod msg;
pub mod view;

use std::{collections::VecDeque, path::Path, time::Instant};

use pepe_ui::{
    draw::{
        self, Area as Field, Display, Fonts, Look,
        pen::{Pen, PopupPlace},
    },
    keys::{Act as K, Mods},
    paint::{ModalSpot, PopupSpot},
    text::{Text, t},
};

use crate::{
    exec::{
        AskId, Asker, Component, Cx, Due, Family, Frames, KeyRef, Part, Reader, Reply, Seen,
        Service, Tracked, View, feeds,
        input::{Act, Button, Context, Cursor, Grab, Input, Source, Tip, TipText, Under, offers},
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, Held, Hot, Keys, Pinned, Place, PlaceId,
            PlaceView, Point, Project, Rect, Slide, Standing, StandingId, Window,
        },
    },
    panes::view::{Shown, text_area},
    texts::view::{Beneath, beneath},
};
use menu::{Kind, Menu, USAGES};
use modal::Dialogue;
use msg::{Anchor, Ask, Picked, PopupMsg, Question};
use view::{Dialog, DialogView, Listed, MenuView};

/// Открытое или ждущее окошко вопроса.
struct Modal {
    question: Question,
    of: Dialogue,
    asker: Asker<Popup>,
}

#[derive(Default)]
pub struct Popup {
    modal: Tracked<Modal>,
    waiting: VecDeque<Modal>,
    menu: Tracked<Menu>,
    /// Окошки стоящих вопросов: своего в них - выбранная кнопка и сдвиг.
    stands: Tracked<Dialogue>,
}

/// Срок доезда меню.
const GLIDE_DEADLINE: &str = "доезд меню";

/// Действия окошка.
const ACTS: &[K] = &[
    K::ListUp,
    K::ListDown,
    K::ListPageUp,
    K::ListPageDown,
    K::ListFirst,
    K::ListLast,
    K::ListAccept,
    K::ChoicePrev,
    K::ChoiceNext,
    K::FocusPrev,
    K::FocusNext,
    K::ButtonPress,
    K::CommonCancel,
];

fn own(area: AreaId) -> AreaRef {
    AreaRef::new(Part::Popup, area)
}

feeds! { Popup {
    modal: Modal[id: ()] => {
        Dialog(AreaId::Modal),
        Area(AreaRef { part: Part::Popup, area: AreaId::Modal }),
        Place(PlaceId { area: AreaRef { part: Part::Popup, area: AreaId::Modal }, .. })
            = PlaceId::own(own(AreaId::Modal)),
    }
    menu: Menu[id: ()] => {
        Listed(id),
        Area(AreaRef { part: Part::Popup, area: AreaId::Menu }),
        Place(PlaceId { area: AreaRef { part: Part::Popup, area: AreaId::Menu }, .. })
            = PlaceId::own(own(AreaId::Menu)),
    }
    stands: Dialogue[key: StandingId] => {
        Dialog(AreaId::Standing(key)),
        Area(AreaRef { part: Part::Popup, area: AreaId::Standing(key) }),
        Place(PlaceId { area: AreaRef { part: Part::Popup, area: AreaId::Standing(key) }, .. })
            = PlaceId::own(own(AreaId::Standing(key))),
    }
} }

fn overlay(context: Context, acts: &'static [K], (dismiss, passes): (bool, bool)) -> AreaView {
    AreaView {
        keys: Some(Keys {
            context,
            text: context == Context::Menu,
            passing: context == Context::Menu,
        }),
        acts,
        ..AreaView::plain(AreaKind::Overlay { dismiss, passes })
    }
}

/// Окно целиком.
fn window(seen: &Seen) -> Field {
    let window = seen.see::<Window>(&());

    let window = window.map_or(Rect::default(), |it| {
        Rect::new(0.0, 0.0, it.width, it.height)
    });

    window.area()
}

fn spot(rect: draw::Rect, (x, y): (f64, f64)) -> Rect {
    let (left, top) = (f64::from(rect.left), f64::from(rect.top));

    Rect::new(x + left, y + top, f64::from(rect.width), rect.height as f64)
}

/// Место окошка `view` в окне.
fn middle(view: &DialogView, seen: &mut Reader) -> PlaceView {
    seen.see::<Window>(&());
    let by = (seen.look(), seen.fonts());

    spot(view.lay(by, window(&seen.seen())).rect, (0.0, 0.0)).into()
}

impl View<Dialog> for Modal {
    fn view(&self, (): &(), seen: &mut Reader) -> DialogView {
        let root = seen.see::<Project>(&()).map_or(Path::new(""), |root| root);

        modal::question(&self.question, &self.of, (root, seen.look()))
    }
}

impl View<Area> for Modal {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        overlay(Context::Modal, ACTS, (false, false))
    }
}

impl View<Place> for Modal {
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        let view = View::<Dialog>::view(self, &(), seen);

        middle(&view, seen)
    }
}

impl View<Dialog> for Dialogue {
    fn view(&self, key: &StandingId, seen: &mut Reader) -> DialogView {
        let asked = seen.see::<Standing>(key).cloned().unwrap_or_default();

        modal::standing(&asked, self)
    }
}

impl View<Area> for Dialogue {
    fn view(&self, _: &StandingId, _: &mut Reader) -> AreaView {
        overlay(Context::Question, ACTS, (false, false))
    }
}

impl View<Place> for Dialogue {
    /// Спрятано, пока файл вопроса не показан в активной панели.
    fn view(&self, key: &StandingId, seen: &mut Reader) -> PlaceView {
        let asked = seen.see::<Standing>(key);
        let active = seen.see::<Shown>(&()).and_then(|shown| shown.active());
        if asked.is_none_or(|asked| active != Some(&asked.shown)) {
            return PlaceView::default();
        }
        let view = View::<Dialog>::view(self, key, seen);

        middle(&view, seen)
    }
}

impl View<Listed> for Menu {
    fn view(&self, (): &(), seen: &mut Reader) -> MenuView {
        self.view(|act, at| !offers(seen, act, at))
    }
}

impl View<Area> for Menu {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            origin: self.origin.clone(),
            ..overlay(Context::Menu, menu::ACTS, (true, true))
        }
    }
}

/// Область, в которой стоит меню: у места текста - его, иначе всё окно.
fn room(anchor: &Anchor, seen: &Seen) -> Option<Field> {
    match anchor {
        Anchor::Point(_) => Some(window(seen)),
        Anchor::Text(path, _) => {
            let (_, place) = seen.place(&text_area(path.clone()))?;

            Some(place.rect.area())
        }
    }
}

impl View<Place> for Menu {
    /// Под своим местом текста и едет с ним; место за краем - у края текста.
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        let (at, slide) = match &self.anchor {
            Anchor::Point(at) => {
                seen.see::<Window>(&());
                (*at, Slide::default())
            }
            Anchor::Text(path, at) => match beneath(path, *at, seen) {
                Some(Beneath::Seen(at, slide)) => (at, slide),
                Some(Beneath::Beyond(at)) => (at, Slide::default()),
                None => return PlaceView::default(),
            },
        };
        let Some(room) = room(&self.anchor, &seen.seen()) else {
            return PlaceView::default();
        };
        let view = View::<Listed>::view(self, &(), seen);
        let by = (seen.look(), seen.fonts());
        let corner = (room.left as f64, room.top as f64);
        let at = (at.x - corner.0, at.y - corner.1);
        let place = view.with((at, 0.0), by.0, |it| PopupPlace::new(by, it, room));

        let mut rect = spot(place.rect, corner);
        rect.y += at.1.fract();
        let last = (corner.0 + room.width as f64 - rect.width).max(corner.0);

        PlaceView {
            slide,
            pinned: Some(Pinned {
                left: corner.0 + at.0,
                within: (corner.0, last),
            }),
            ..rect.into()
        }
    }
}

impl Service for Popup {
    type Question = Ask;
    type Reply = Picked;

    fn asked(ask: Ask, asker: Asker<Popup>) -> PopupMsg {
        PopupMsg::Ask(ask, asker)
    }

    fn withdrawn(id: AskId) -> PopupMsg {
        PopupMsg::Withdrawn(id)
    }
}

/// Открытие и закрытие.
impl Popup {
    /// Вопрос того же спрашивающего заменяет его открытый или ждущий, другого - ждёт.
    fn ask(&mut self, modal: Modal, cx: &mut Cx<Self>) {
        let same = |it: &Modal| it.asker.owner() == modal.asker.owner();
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
    fn next(&mut self, cx: &mut Cx<Self>) -> Option<Modal> {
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
            && let Kind::Asked(asker) = menu.kind
        {
            cx.answer(asker, Reply::Withdrawn);
        }
    }

    fn withdrawn(&mut self, id: AskId, cx: &mut Cx<Self>) {
        self.waiting.retain(|modal| modal.asker.id() != id);
        let asked = |menu: &Menu| matches!(&menu.kind, Kind::Asked(asker) if asker.id() == id);
        if self.menu.get(&()).is_some_and(asked) {
            self.menu.remove(&(), cx);
        }
        if (self.modal.get(&())).is_some_and(|modal| modal.asker.id() == id) {
            self.next(cx);
        }
    }
}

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
            AreaId::Standing(key) => {
                // Вопрос стоит, пока решение не исполнено: выбрана снова основная.
                if let Some(stand) = self.stands.get_mut(key, cx) {
                    stand.answered();
                }
                cx.choose(key.clone(), option);
            }
            _ => {}
        }
    }

    fn dialogue(&mut self, area: &AreaId, cx: &mut Cx<Self>) -> Option<&mut Dialogue> {
        match area {
            AreaId::Modal => self.modal.get_mut(&(), cx).map(|modal| &mut modal.of),
            AreaId::Standing(key) => self.stands.get_mut(key, cx),
            _ => None,
        }
    }

    fn act(&mut self, area: &AreaId, act: K, cx: &mut Cx<Self>) {
        let Some(view) = cx.see::<Dialog>(area) else {
            return;
        };
        let step = match area {
            AreaId::Modal => self.modal.get_mut(&(), cx).map(|modal| {
                let Question { cancel, checks, .. } = &mut modal.question;

                modal.of.act(act, (view, *cancel), checks)
            }),
            AreaId::Standing(key) => {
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
    fn pointed(
        &mut self,
        area: &AreaId,
        (at, source, clicks): (Point, Source, usize),
        cx: &mut Cx<Self>,
    ) {
        match source {
            Source::Choice(option) => self.press(area, option, cx),
            Source::Check(row) => {
                if let Some(modal) = self.modal.get_mut(&(), cx) {
                    modal.question.checks[row].1 ^= true;
                }
            }
            Source::CloseButton => {
                let cancel = self.modal.get(&()).and_then(|modal| modal.question.cancel);
                if let Some(cancel) = cancel {
                    return self.press(area, cancel, cx);
                }
                if let Some(modal) = self.next(cx) {
                    cx.answer(modal.asker, Reply::Withdrawn);
                }
            }
            Source::Grip => {
                if let Some(dialogue) = self.dialogue(area, cx) {
                    dialogue.take(at, clicks);
                    cx.grab(Grab::Shove);
                }
            }
            _ => {}
        }
    }

    fn pull(&mut self, area: &AreaId, at: Point, cx: &mut Cx<Self>) {
        let (view, by) = (cx.see::<Dialog>(area), (cx.look(), cx.fonts()));
        let window = window(&cx.seen());
        if let Some((dialogue, view)) = self.dialogue(area, cx).zip(view) {
            dialogue.pull(at, view, by, window);
        }
    }
}

/// Меню.
impl Popup {
    /// Что меню просит сделать после ввода.
    fn step(&mut self, step: Option<menu::Step>, cx: &mut Cx<Self>) {
        let asker = self.menu.get(&()).map(|menu| &menu.kind);
        match step {
            None | Some(menu::Step::Stay) => {}
            Some(menu::Step::Close) => self.close(cx),
            Some(menu::Step::Choose { item, aside }) => self.choose(item, aside, cx),
            Some(menu::Step::Forget(item)) => {
                if let Some(Kind::Asked(asker)) = asker {
                    cx.update(asker, Picked::Forget(item));
                }
            }
            Some(menu::Step::Filter(bit)) => {
                if let Some(Kind::Asked(asker)) = asker {
                    cx.update(asker, Picked::Filter(bit));
                }
            }
        }
    }

    /// Выбрана строка `item`: меню закрыто, действие - его области, с данными - ответ.
    fn choose(&mut self, item: usize, aside: bool, cx: &mut Cx<Self>) {
        let off = cx.see::<Listed>(&()).is_some_and(|view| view.is_off(item));
        let Some(menu) = self.menu.remove(&(), cx) else {
            return;
        };
        match menu.kind {
            Kind::Acts { acts, at } => match !off {
                true => cx.act(Act::Key(acts[item]), Source::Row(item), at),
                false => cx.refuse(Text::NotNow),
            },
            Kind::Asked(asker) => {
                cx.answer(asker, Reply::Answered(Picked::Item { item, aside }));
            }
        }
    }

    fn menu_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        let shift = cx
            .see::<Held>(&())
            .is_some_and(|mods| mods.has(Mods::SHIFT));
        let (line, now) = (cx.look().line(), cx.now);
        let Some(menu) = self.menu.get_mut(&(), cx) else {
            return;
        };
        let step = match input {
            Input::Act(act, _) => menu.act(act, shift, now),
            Input::Text(text) => menu.typed(&text),
            Input::Passed { .. } => menu.passed(),
            Input::Close => menu::Step::Close,
            Input::Wheel { delta, phase, .. } => {
                menu.wheel((delta, phase), line, now);

                menu::Step::Stay
            }
            Input::Pointer {
                button: Button::Left,
                source,
                ..
            } => match source {
                Source::Row(row) => {
                    menu.item(row)
                        .map_or(menu::Step::Stay, |item| menu::Step::Choose {
                            item,
                            aside: shift,
                        })
                }
                Source::Forget(row) => menu.item(row).map_or(menu::Step::Stay, menu::Step::Forget),
                Source::Filter(bit) => menu.filter(bit),
                _ => menu::Step::Stay,
            },
            _ => menu::Step::Stay,
        };
        self.step(Some(step), cx);
    }

    /// Список с нарисованным верхом в `now` и его место в `rect` окна.
    fn listed<R>(
        &self,
        (rect, now): (Rect, Instant),
        (look, seen): (&Look, &Seen),
        using: impl FnOnce(&pepe_ui::paint::PopupView, PopupPlace, Field) -> R,
    ) -> Option<R> {
        let (menu, view) = (self.menu.get(&())?, seen.see::<Listed>(&())?);
        let room = room(&menu.anchor, seen)?;
        let at = (rect.x - room.left as f64, rect.y - room.top as f64);

        Some(view.with((at, menu.drawn(now)), look, |list| {
            let mut place = PopupPlace::new((look, seen.fonts()), list, room);
            place.rect.left = at.0 as f32;
            place.rect.top = (at.1 - 0.5).ceil() as i32;

            using(list, place, room)
        }))
    }
}

/// Чем нарисовано: мерка без рисунка.
fn measured<R>(look: &Look, fonts: &Fonts, using: impl FnOnce(&Pen) -> R) -> R {
    let out = &mut Display::default();

    using(&Pen { out, look, fonts })
}

fn modal_source(spot: ModalSpot) -> Source {
    match spot {
        ModalSpot::Button(option) => Source::Choice(option),
        ModalSpot::Check(row) => Source::Check(row),
        ModalSpot::Close => Source::CloseButton,
        ModalSpot::Head => Source::Grip,
    }
}

fn menu_source(spot: PopupSpot) -> Source {
    match spot {
        PopupSpot::Row(row) => Source::Row(row),
        PopupSpot::Filter(bit) => Source::Filter(bit),
        PopupSpot::Forget(row) => Source::Forget(row),
        PopupSpot::Name => Source::Name,
    }
}

/// Место области `area` под указателем.
fn lit(area: &AreaId, seen: &Seen) -> Option<Source> {
    let (over, source) = seen.see::<Hot>(&())?.over.as_ref()?;

    (*over == own(area.clone())).then_some(*source)
}

impl Component for Popup {
    const PART: Part = Part::Popup;
    const WATCHES: &'static [Family] = &[Family::Standing];
    type Msg = PopupMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: PopupMsg, cx: &mut Cx<Self>) {
        match msg {
            PopupMsg::Ask(Ask::Question(question), asker) => {
                let of = Dialogue::new(None);
                self.ask(
                    Modal {
                        question,
                        of,
                        asker,
                    },
                    cx,
                );
            }
            PopupMsg::Ask(Ask::Menu(listing), asker) => {
                self.open(Menu::new(listing, Kind::Asked(asker)), cx);
            }
            PopupMsg::Withdrawn(id) => self.withdrawn(id, cx),
            PopupMsg::Menu {
                origin,
                at,
                anchor,
                acts,
                on,
            } => self.open(Menu::acts((acts, &on), (origin, at), anchor), cx),
            PopupMsg::Reload { owner, items } => {
                let now = cx.now;
                let asked = |menu: &Menu| matches!(&menu.kind, Kind::Asked(asker) if asker.owner() == owner);
                if self.menu.get(&()).is_some_and(asked)
                    && let Some(menu) = self.menu.get_mut(&(), cx)
                {
                    menu.reload(items, now);
                }
            }
        }
    }

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        let KeyRef::Standing(key) = key else {
            return;
        };
        match cx.see::<Standing>(key) {
            None => _ = self.stands.remove(key, cx),
            Some(_) if self.stands.get(key).is_none() => {
                self.stands.insert(key.clone(), Dialogue::new(None), cx);
            }
            Some(_) => {}
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        if *area == AreaId::Menu {
            return self.menu_input(input, cx);
        }
        match input {
            Input::Act(act, _) => self.act(area, act, cx),
            Input::Pointer {
                at,
                button: Button::Left,
                source,
                clicks,
            } => self.pointed(area, (at, source, clicks), cx),
            Input::Drag { at, .. } => self.pull(area, at, cx),
            Input::Drop { .. } | Input::Cancel(_) => {
                if let Some(dialogue) = self.dialogue(area, cx) {
                    dialogue.drop();
                }
            }
            _ => {}
        }
    }

    fn under(&self, area: &AreaId, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        let (look, fonts) = (seen.look(), seen.fonts());
        let point = (at.x, at.y);
        if *area != AreaId::Menu {
            let view = seen.see::<Dialog>(area)?;
            let place = view.lay((look, fonts), window(seen));
            let spot =
                view.with(|dialog| measured(look, fonts, |pen| place.under(pen, dialog, point)));

            let cursor = match spot {
                None => Cursor::Default,
                Some(ModalSpot::Head) => Cursor::Grab,
                Some(_) => Cursor::Pointer,
            };

            return Some(Under {
                source: spot.map_or(Source::Nowhere, modal_source),
                cursor,
                // Нажатия подряд по шапке - свои, а не вместе с кнопками.
                spot: (usize::from(spot == Some(ModalSpot::Head)), 0),
                ..Under::default()
            });
        }
        let rect = seen.place(&own(AreaId::Menu))?.1.at(now);
        let found = self.listed((rect, now), (look, seen), |list, place, room| {
            let corner = (room.left as f64, room.top as f64);
            let point = (point.0 - corner.0, point.1 - corner.1);
            let found = measured(look, fonts, |pen| place.under(pen, list, point));

            found.map(|(found, at)| (found, spot(at, corner)))
        });
        let Some((found, spot)) = found? else {
            return Some(Under::default());
        };
        let name = || {
            seen.see::<Listed>(&())?
                .places
                .as_ref()
                .map(|it| it.name.as_str().into())
        };
        let text = match found {
            PopupSpot::Row(_) => None,
            PopupSpot::Name => name().map(TipText::Text),
            PopupSpot::Filter(bit) => Some(TipText::Button {
                name: USAGES[bit].1,
                act: None,
            }),
            PopupSpot::Forget(_) => Some(TipText::Button {
                name: t(Text::ForgetRecent),
                act: Some(K::RecentForget),
            }),
        };

        Some(Under {
            source: menu_source(found),
            cursor: match found {
                PopupSpot::Name => Cursor::Default,
                _ => Cursor::Pointer,
            },
            tip: text.map(|text| Tip { text, spot }),
            ..Under::default()
        })
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        now: Instant,
        look: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        let (fonts, lit) = (seen.fonts(), lit(area, seen));
        let mut pen = Pen { out, look, fonts };
        if *area == AreaId::Menu {
            self.listed((rect, now), (look, seen), |list, place, room| {
                let rows = (0..list.rows.len()).map(PopupSpot::Row);
                let forgets = (0..list.rows.len()).map(PopupSpot::Forget);
                let mut spots = rows
                    .chain(forgets)
                    .chain((0..USAGES.len()).map(PopupSpot::Filter));
                let lit = spots.find(|&spot| Some(menu_source(spot)) == lit);
                pen.part(room, |pen| place.paint(pen, list, lit));
            });
            return;
        }
        let Some(view) = seen.see::<Dialog>(area) else {
            return;
        };
        let place = view.lay((look, fonts), window(seen));
        view.with(|dialog| {
            let buttons = (0..dialog.buttons.len()).map(ModalSpot::Button);
            let checks = (0..dialog.checks.len()).map(ModalSpot::Check);
            let mut spots = buttons.chain(checks).chain([ModalSpot::Close]);
            let lit = spots.find(|&spot| Some(modal_source(spot)) == lit);
            place.paint(&mut pen, dialog, lit);
        });
    }

    fn next_deadline(&self, now: Instant, _: &Seen) -> Option<Due> {
        let at = self.menu.get(&())?.due(now)?;

        Some(Due {
            at,
            frames: Frames::Until,
            why: GLIDE_DEADLINE,
        })
    }

    /// Окошки стоящих вопросов выводятся из опубликованного заново.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Popup::default();
    }
}
