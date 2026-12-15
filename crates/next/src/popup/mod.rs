//! Окошки вопросов и меню.

pub mod msg;
pub mod view;

use std::{collections::VecDeque, path::PathBuf, time::Instant};

use pepe_ui::draw::{Display, Face, Look};

use crate::{
    exec::{
        AskId, Asker, Component, Cx, Family, KeyRef, Part, Reader, Reply, Seen, Service, Tracked,
        View, feeds,
        input::{Act, Button, Context, Cursor, Input, K, Source, Under},
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, Keys, Origin, Place, PlaceId, PlaceView,
            Point, Rect, Slide, Standing, StandingId, Window,
        },
    },
    panes::view::Shown,
    texts::view::beneath,
};
use msg::{PopupMsg, Question};
use view::{Dialog, DialogView};

/// Открытое окошко вопроса.
struct Modal {
    question: Question,
    chosen: usize,
    asker: Asker<Popup>,
}

struct Menu {
    origin: Origin,
    /// Область, у которой меню открыто.
    at: AreaRef,
    anchor: Option<(PathBuf, (usize, usize))>,
    chosen: usize,
}

/// Окошко стоящего вопроса: своего в нём - выбранная кнопка; `None` - основная.
#[derive(Default)]
struct Stand {
    chosen: Option<usize>,
}

#[derive(Default)]
pub struct Popup {
    modal: Tracked<Modal>,
    waiting: VecDeque<Modal>,
    menu: Tracked<Menu>,
    stands: Tracked<Stand>,
}

/// Строки меню.
const ROWS: [K; 2] = [K::EditUndo, K::FindInFile];

const ACTS: &[K] = &[
    K::ChoicePrev,
    K::ListUp,
    K::FocusPrev,
    K::ChoiceNext,
    K::ListDown,
    K::FocusNext,
    K::ListAccept,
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
        Dialog(AreaId::Menu),
        Area(AreaRef { part: Part::Popup, area: AreaId::Menu }),
        Place(PlaceId { area: AreaRef { part: Part::Popup, area: AreaId::Menu }, .. })
            = PlaceId::own(own(AreaId::Menu)),
    }
    stands: Stand[key: StandingId] => {
        Dialog(AreaId::Standing(key)),
        Area(AreaRef { part: Part::Popup, area: AreaId::Standing(key) }),
        Place(PlaceId { area: AreaRef { part: Part::Popup, area: AreaId::Standing(key) }, .. })
            = PlaceId::own(own(AreaId::Standing(key))),
    }
} }

/// Окошко посередине окна на `rows` строк.
fn middle(rows: usize, seen: &mut Reader) -> PlaceView {
    let line = seen.look().line() as f64;
    let window = seen.see::<Window>(&());
    let window = window.map_or(Rect::default(), |it| {
        Rect::new(0.0, 0.0, it.width, it.height)
    });

    window.middle(window.width / 2.0, rows as f64 * line).into()
}

fn overlay(context: Context, dismiss: bool, passes: bool) -> AreaView {
    AreaView {
        keys: Some(Keys {
            context,
            text: false,
        }),
        acts: ACTS,
        ..AreaView::plain(AreaKind::Overlay { dismiss, passes })
    }
}

impl View<Dialog> for Modal {
    fn view(&self, (): &(), _: &mut Reader) -> DialogView {
        let Question { title, options, .. } = self.question.clone();

        DialogView {
            title,
            options,
            chosen: self.chosen,
        }
    }
}

impl View<Area> for Modal {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        overlay(Context::Modal, false, false)
    }
}

impl View<Place> for Modal {
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        middle(self.question.options.len() + 1, seen)
    }
}

impl View<Dialog> for Menu {
    fn view(&self, (): &(), _: &mut Reader) -> DialogView {
        let options = ROWS.map(|act| act.name().to_owned()).into();

        DialogView {
            title: String::new(),
            options,
            chosen: self.chosen,
        }
    }
}

impl View<Area> for Menu {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            origin: Some(self.origin.clone()),
            ..overlay(Context::Menu, true, true)
        }
    }
}

impl View<Place> for Menu {
    /// Под своим местом текста, пока оно видно, и едет с ним; без места - под рамкой окна.
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        let (look, fonts) = (seen.look(), seen.fonts());
        let line = look.line() as f64;
        let corner = Point { x: 0.0, y: line };
        let (at, slide) = match &self.anchor {
            None => (corner, Slide::default()),
            Some((path, at)) => match beneath(path, *at, seen) {
                Some(found) => found,
                None => return PlaceView::default(),
            },
        };
        let (width, height) = (
            12.0 * f64::from(fonts.cell(look.scale)),
            (ROWS.len() + 1) as f64 * line,
        );

        PlaceView {
            rect: Rect::new(at.x, at.y, width, height),
            slide,
            over: false,
        }
    }
}

impl View<Dialog> for Stand {
    fn view(&self, key: &StandingId, seen: &mut Reader) -> DialogView {
        let Some(asked) = seen.see::<Standing>(key) else {
            return DialogView {
                title: String::new(),
                options: Vec::new(),
                chosen: 0,
            };
        };
        let (title, options) = (asked.title.clone(), asked.options.clone());

        DialogView {
            title,
            options,
            chosen: self.chosen.unwrap_or(asked.primary),
        }
    }
}

impl View<Area> for Stand {
    fn view(&self, _: &StandingId, _: &mut Reader) -> AreaView {
        overlay(Context::Question, false, true)
    }
}

impl View<Place> for Stand {
    /// Спрятано, пока файл вопроса не показан в активной панели.
    fn view(&self, key: &StandingId, seen: &mut Reader) -> PlaceView {
        let Some(asked) = seen.see::<Standing>(key) else {
            return PlaceView::default();
        };
        let active = seen.see::<Shown>(&()).and_then(|shown| shown.active());
        if active != Some(&asked.shown) {
            return PlaceView::default();
        }

        middle(asked.options.len() + 1, seen)
    }
}

impl Service for Popup {
    type Question = Question;
    type Reply = usize;

    fn asked(question: Question, asker: Asker<Popup>) -> PopupMsg {
        PopupMsg::Ask(question, asker)
    }

    fn withdrawn(id: AskId) -> PopupMsg {
        PopupMsg::Withdrawn(id)
    }
}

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
                self.menu.remove(&(), cx);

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
            self.modal.insert((), modal, cx);
        }

        done
    }

    /// Вариант `choice` окошка `area`.
    fn choose(&mut self, area: &AreaId, choice: usize, cx: &mut Cx<Self>) {
        match area {
            AreaId::Modal => {
                if let Some(modal) = self.next(cx) {
                    cx.answer(modal.asker, Reply::Answered(choice));
                }
            }
            AreaId::Menu => {
                if let Some(menu) = self.menu.remove(&(), cx) {
                    cx.act(Act::Key(ROWS[choice]), Source::Row(choice), menu.at);
                }
            }
            AreaId::Standing(key) => cx.choose(key.clone(), choice),
            _ => {}
        }
    }

    fn act(&mut self, area: &AreaId, act: K, cx: &mut Cx<Self>) {
        let Some(dialog) = cx.see::<Dialog>(area) else {
            return;
        };
        let (len, chosen) = (dialog.options.len(), dialog.chosen);
        let moved = match act {
            K::ChoicePrev | K::ListUp | K::FocusPrev => (chosen + len - 1) % len,
            K::ChoiceNext | K::ListDown | K::FocusNext => (chosen + 1) % len,
            K::ListAccept | K::ButtonPress => return self.choose(area, chosen, cx),
            _ => return self.cancel(area, cx),
        };
        match area {
            AreaId::Modal => {
                if let Some(modal) = self.modal.get_mut(&(), cx) {
                    modal.chosen = moved;
                }
            }
            AreaId::Menu => {
                if let Some(menu) = self.menu.get_mut(&(), cx) {
                    menu.chosen = moved;
                }
            }
            AreaId::Standing(key) => {
                if let Some(stand) = self.stands.get_mut(key, cx) {
                    stand.chosen = Some(moved);
                }
            }
            _ => {}
        }
    }

    /// Esc: у окошка - его вариант отказа, меню закрыто, вопрос о файле остаётся.
    fn cancel(&mut self, area: &AreaId, cx: &mut Cx<Self>) {
        match area {
            AreaId::Modal => {
                if let Some(cancel) = self.modal.get(&()).map(|modal| modal.question.cancel) {
                    self.choose(area, cancel, cx);
                }
            }
            AreaId::Menu => _ = self.menu.remove(&(), cx),
            _ => {}
        }
    }
}

/// Вариант окошка под точкой: первая строка - заголовок.
fn option_at(area: &AreaId, at: Point, now: Instant, seen: &Seen) -> Option<usize> {
    let (_, place) = seen.place(&own(area.clone()))?;
    let row = ((at.y - place.at(now).y) / seen.look().line() as f64) as usize;
    let options = seen.see::<Dialog>(area)?.options.len();

    row.checked_sub(1).filter(|&row| row < options)
}

impl Component for Popup {
    const PART: Part = Part::Popup;
    const WATCHES: &'static [Family] = &[Family::Standing];
    type Msg = PopupMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: PopupMsg, cx: &mut Cx<Self>) {
        match msg {
            PopupMsg::Ask(question, asker) => {
                let chosen = question.primary;
                self.ask(
                    Modal {
                        question,
                        chosen,
                        asker,
                    },
                    cx,
                );
            }
            PopupMsg::Withdrawn(id) => {
                self.waiting.retain(|modal| modal.asker.id() != id);
                if self
                    .modal
                    .get(&())
                    .is_some_and(|modal| modal.asker.id() == id)
                {
                    self.next(cx);
                }
            }
            PopupMsg::Menu { origin, at, anchor } => {
                let menu = Menu {
                    origin,
                    at,
                    anchor,
                    chosen: 0,
                };
                self.menu.insert((), menu, cx);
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
                self.stands.insert(key.clone(), Stand::default(), cx);
            }
            Some(_) => {}
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Act(act, _) => self.act(area, act, cx),
            Input::Pointer {
                at,
                button: Button::Left,
                ..
            } => {
                if let Some(choice) = option_at(area, at, cx.now, &cx.seen()) {
                    self.choose(area, choice, cx);
                }
            }
            Input::Close => self.cancel(area, cx),
            _ => {}
        }
    }

    fn under(&self, area: &AreaId, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        let Some(choice) = option_at(area, at, now, seen) else {
            return Some(Under::default());
        };

        Some(Under {
            source: Source::Choice(choice),
            cursor: Cursor::Pointer,
            ..Under::default()
        })
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        _: Instant,
        look: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        let Some(dialog) = seen.see::<Dialog>(area) else {
            return;
        };
        let texts = std::iter::once(&dialog.title).chain(&dialog.options);
        out.part(rect.area(), |out| {
            out.fill(
                (0.0, rect.width as f32),
                0,
                rect.area().height,
                look.theme.raised,
            );
            for (row, text) in texts.enumerate() {
                let line = seen.fonts().lay(Face::Code, text, look.scale);
                let color = match row.checked_sub(1) == Some(dialog.chosen) {
                    true => look.theme.accent,
                    false => look.theme.text,
                };
                out.text(&line, (0.0, (row * look.line()) as i32), color);
            }
        });
    }

    /// Окошки стоящих вопросов выводятся из опубликованного заново.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Popup::default();
    }
}
