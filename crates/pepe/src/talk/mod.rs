//! Чаты Claude: строка сообщения, процесс чата у стенограммы, запросы разрешений. Сочетаний и
//! кнопок у чатов нет, как в main: вход - `TalkMsg::Ask`.

mod chats;
mod line;
mod list;
pub mod msg;
pub mod view;

use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_lib::{
    chat::{self, ChatUpdate},
    infra::{guard::NOTICE, util::moved},
};
use pepe_ui::{
    draw::{Display, Look},
    keys::Mods,
    text::{Phrase, Text as Words, t},
};
use serde_json::Value;

use crate::{
    config::view::Tools,
    disk::msg::DiskMsg,
    exec::{
        Component, Cx, Due, Event, Family, Frames, KeyRef, Part, Reader, Reply, Seen, Tracked,
        View, feeds,
        input::{Button, Grab, Input, K, Source, Under},
        view::{
            Activity, ActivityView, Area, AreaId, AreaRef, Held, Place, PlaceId, Point, Project,
            Rect, Sign,
        },
        work::{Answer, Feed, Lane, Query, Slot, Stream, Sub, Touch},
    },
    file_ops::msg::FileOpsEvent,
    files::view::Listing,
    need::{
        Need,
        msg::{self as need, Purpose, Question},
    },
    panes::view::Shown,
    status::msg::StatusMsg,
    texts::{
        msg::{How, TextsMsg},
        view::Text,
    },
    widget::field::Field,
    world::{ChatSignal, ChatStart, Pasted, World},
};
use line::{Line, SEND};
use list::Listed;
use msg::TalkMsg;
use view::{LINE, Permit};

const GLIDE_DEADLINE: &str = "доезд списка чатов";

pub struct Talk {
    chats: Tracked<Chats>,
    line: Tracked<Line>,
    /// Сохранённые чаты списком в панели.
    listed: Tracked<Listed>,
    /// Новые чаты, ждущие открытия своей стенограммы: каталог и первое сообщение.
    waiting: BTreeMap<PathBuf, (PathBuf, String)>,
    /// Сколько строк и чатов открыто за всё время: прочитанное из буфера и сказанное процессом -
    /// тому, кому оно.
    opened: u64,
}

impl Default for Talk {
    fn default() -> Self {
        Talk {
            chats: Tracked::starting([((), Chats::default())]),
            line: Tracked::default(),
            listed: Tracked::default(),
            waiting: BTreeMap::new(),
            opened: 0,
        }
    }
}

/// Чаты по путям стенограмм и их запросы разрешений.
#[derive(Default)]
struct Chats {
    by: BTreeMap<PathBuf, Chat>,
    asks: VecDeque<Ask>,
    /// С какого времени хоть один чат занят ходом.
    since: Option<Instant>,
}

/// Процесс чата и сколько ходов он не кончил.
struct Chat {
    number: u64,
    sub: Sub,
    turns: usize,
}

/// Запрос разрешения от чата стенограммы `script`: номер, вопрос, входные данные вызова.
struct Ask {
    script: PathBuf,
    id: String,
    about: String,
    input: Value,
}

feeds! { Talk {
    chats: Chats[id: ()] => { Activity(Part::Talk), Permit(id) }
    line: Line[id: ()] => {
        Area(LINE),
        Place(PlaceId { area: LINE, by: LINE }),
    }
    listed: Listed[id: ()] => {
        Listing(Part::Talk),
        Area(AreaRef { part: Part::Talk, area: AreaId::Listing }),
    }
} }

impl View<Activity> for Chats {
    fn view(&self, (): &(), _: &mut Reader) -> Option<ActivityView> {
        Some(ActivityView {
            sign: Sign::Chatting,
            since: self.since?,
            percent: None,
        })
    }
}

impl View<Permit> for Chats {
    fn view(&self, (): &(), _: &mut Reader) -> Option<String> {
        let ask = self.asks.front()?;

        Some(Phrase::ClaudeAsks(&ask.about).to_string())
    }
}

impl Chats {
    fn number(&self, number: u64) -> Option<&PathBuf> {
        let mut chats = self.by.iter();

        chats.find_map(|(script, chat)| (chat.number == number).then_some(script))
    }

    /// Знак горит, пока хоть один чат занят ходом.
    fn busy(&mut self, now: Instant) {
        let busy = self.by.values().any(|chat| chat.turns > 0);
        self.since = match busy {
            true => self.since.or(Some(now)),
            false => None,
        };
    }
}

/// Процесс чата у края.
struct Converse(ChatStart);

impl Stream for Converse {
    type Item = ChatSignal;

    fn open(self, world: &dyn World, feed: Feed<ChatSignal>) {
        world.chat(self.0, feed);
    }
}

/// Строка сообщения.
impl Talk {
    fn open_line(&mut self, cx: &mut Cx<Self>) {
        self.opened += 1;
        let line = Line {
            number: self.opened,
            field: Field::new(""),
        };
        self.line.insert((), line, cx);
    }

    fn act(&mut self, act: K, cx: &mut Cx<Self>) {
        match act {
            K::CommonCancel => _ = self.line.remove(&(), cx),
            _ if SEND.contains(&act) => {
                if let Some(line) = self.line.remove(&(), cx) {
                    self.tell(line.field.text().to_owned(), cx);
                }
            }
            _ => {
                let Some(line) = self.line.get_mut(&(), cx) else {
                    return;
                };
                let number = line.number;
                let pasted = move |pasted| TalkMsg::Pasted(number, pasted);
                line.field.serve(act, pasted, cx);
            }
        }
    }

    fn pasted(&mut self, number: u64, pasted: Pasted, cx: &mut Cx<Self>) {
        match pasted {
            Ok(Some(clip)) if self.line.get(&()).is_some_and(|it| it.number == number) => {
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.field.paste(&clip.text);
                }
            }
            Ok(_) => {}
            Err(error) => cx.to(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }
}

/// Сохранённые чаты.
impl Talk {
    /// Сохранённые чаты читаются, свежие сверху; без проекта - ничего.
    fn list(&mut self, cx: &mut Cx<Self>) {
        let (Some(home), Some(_)) = (chat::home(), cx.see::<Project>(&())) else {
            return;
        };
        let read = Query::new(Lane::Reads, move |world| world.chats(&home));
        cx.query(read.sign(Sign::Searching), TalkMsg::Chats);
    }

    /// Сохранённые чаты прочитаны: пусто - так и сказано, иначе список в панели файлов; при строке
    /// со своим списком - ничего.
    fn listed(&mut self, answer: Answer<Vec<(PathBuf, String)>>, cx: &mut Cx<Self>) {
        let chats = match answer {
            Answer::Cached(chats) | Answer::Fresh(chats) => chats,
            Answer::Failed => Vec::new(),
        };
        if chats.is_empty() {
            return cx.to(StatusMsg::Show(t(Words::NoSavedChats).into()));
        }
        if crate::files::view::covered(&cx.seen()) {
            return;
        }
        let rows = chats
            .into_iter()
            .map(|(path, first)| (first, path))
            .collect();
        let listed = Listed {
            rows,
            list: crate::widget::list::List::new(0),
        };
        self.listed.insert((), listed, cx);
    }

    /// Выбранная стенограмма открыта, с `aside` - в соседней панели; список остаётся.
    fn pick(&mut self, aside: bool, cx: &mut Cx<Self>) {
        let listed = self.listed.get(&());
        let Some((_, path)) = listed.and_then(|it| it.rows.get(it.list.picked())) else {
            return;
        };
        let how = How {
            show: true,
            aside,
            stay: true,
            ..How::default()
        };
        cx.to(TextsMsg::Open {
            path: path.clone(),
            at: None,
            how,
        });
    }

    fn list_act(&mut self, act: K, cx: &mut Cx<Self>) {
        let (area, now) = (list::area(&cx.seen()), cx.now);
        let look = cx.look();
        match act {
            K::CommonCancel => _ = self.listed.remove(&(), cx),
            K::ListAccept | K::ListOpenAside => self.pick(act == K::ListOpenAside, cx),
            _ => {
                let Some(listed) = self.listed.get_mut(&(), cx) else {
                    return;
                };
                let rows = listed.shape(area, look);
                if let Some(row) = listed.list.step(act, rows, true, |_| false) {
                    listed.list.choose(row, rows, now);
                }
            }
        }
    }

    /// Колесо над списком чатов или над шапкой и подвалом панели при нём.
    fn list_wheel(
        &mut self,
        wheel: (winit::event::MouseScrollDelta, winit::event::TouchPhase),
        cx: &mut Cx<Self>,
    ) {
        let (area, now, look) = (list::area(&cx.seen()), cx.now, cx.look());
        let line = look.line() as f64;
        if let Some(listed) = self.listed.get_mut(&(), cx) {
            let rows = listed.shape(area, look);
            listed.list.wheel(wheel, line, rows, now);
        }
    }

    fn list_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Act(act, _) => self.list_act(act, cx),
            Input::Pointer {
                button: Button::Left,
                source: Source::Row(row),
                ..
            } => {
                let held = cx.see::<Held>(&());
                let shift = held.is_some_and(|held| held.has(Mods::SHIFT));
                if let Some(listed) = self.listed.get_mut(&(), cx) {
                    listed.list.mark(row);
                    self.pick(shift, cx);
                }
            }
            Input::Wheel { delta, phase, .. } => self.list_wheel((delta, phase), cx),
            _ => {}
        }
    }
}

impl Component for Talk {
    const PART: Part = Part::Talk;
    const WATCHES: &'static [Family] = &[Family::Text];
    type Msg = TalkMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: TalkMsg, cx: &mut Cx<Self>) {
        match msg {
            TalkMsg::Wheel(wheel) => self.list_wheel(wheel, cx),
            TalkMsg::Ask => {
                let question = Question::Programs {
                    programs: vec!["claude"],
                    purpose: Purpose::Chat,
                };
                cx.ask::<Need>(question, Slot::new("claude"), TalkMsg::Present);
            }
            TalkMsg::Present(Reply::Answered(need::Answer::Present | need::Answer::Installed)) => {
                self.open_line(cx);
            }
            TalkMsg::Present(_) => {}
            TalkMsg::Pasted(number, pasted) => self.pasted(number, pasted, cx),
            TalkMsg::Made { root, text, answer } => self.made((root, text), answer, cx),
            TalkMsg::Said(number, signal) => self.said(number, signal, cx),
            TalkMsg::Permit(allowed) => self.permit(allowed, cx),
            TalkMsg::List => self.list(cx),
            TalkMsg::Chats(answer) => self.listed(answer, cx),
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        if let Event::FileOps(FileOpsEvent::Moved { old, new }) = event {
            self.moved(old, new, cx);
        }
    }

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        if let KeyRef::Text(path) = key {
            self.text_changed(path, cx);
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        if *area == AreaId::Listing {
            return self.list_input(input, cx);
        }
        match input {
            Input::Act(act, _) => self.act(act, cx),
            Input::Text(text) => {
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.field.typed(&text);
                }
            }
            Input::Close => _ = self.line.remove(&(), cx),
            Input::Pointer {
                at,
                button: Button::Left,
                source: Source::Text,
                clicks,
            } => {
                let held = cx.see::<Held>(&());
                let shift = held.is_some_and(|held| held.has(Mods::SHIFT));
                let Some((spot, area)) = line::spot(&cx.seen()) else {
                    return;
                };
                let by = (cx.fonts(), cx.look().scale);
                if let Some(line) = self.line.get_mut(&(), cx) {
                    let x = at.x - area.left as f64;
                    line.field.press((x, spot), (clicks, shift), by);
                    cx.grab(Grab::Field);
                }
            }
            Input::Drag {
                at,
                source: Source::Text,
                ..
            } => {
                let Some((spot, area)) = line::spot(&cx.seen()) else {
                    return;
                };
                let by = (cx.fonts(), cx.look().scale);
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.field.pull((at.x - area.left as f64, spot), by);
                }
            }
            _ => {}
        }
    }

    fn under(&self, area: &AreaId, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        match area {
            AreaId::Listing => Some(self.listed.get(&())?.under(at, now, seen)),
            _ => Some(self.line.get(&())?.under(at, seen)),
        }
    }

    fn paint(
        &self,
        area: &AreaId,
        _: Rect,
        now: Instant,
        look: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        match area {
            AreaId::Listing => {
                if let Some(listed) = self.listed.get(&()) {
                    listed.paint(now, (look, seen), out);
                }
            }
            _ => {
                if let Some(line) = self.line.get(&()) {
                    line.paint((look, seen), out);
                }
            }
        }
    }

    /// Список едет - кадры.
    fn next_deadline(&self, now: Instant, _: &Seen) -> Option<Due> {
        Some(Due {
            at: self.listed.get(&())?.list.due(now)?,
            frames: Frames::Until,
            why: GLIDE_DEADLINE,
        })
    }

    /// Чаты гаснут с процессами, строка закрыта, ждавшие забыты.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Talk {
            opened: self.opened,
            ..Talk::default()
        };
    }
}
