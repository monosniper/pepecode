//! Чаты Claude: строка сообщения, процесс чата у стенограммы, запросы разрешений. Сочетаний и
//! кнопок у чатов нет, как в main: вход - `TalkMsg::Ask`.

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

/// Чаты.
impl Talk {
    /// Сообщение `text` в показанную стенограмму уходит её чату: идущему либо запущенному заново
    /// с той же сессией. Из любой другой вкладки начинается новый чат в каталоге проекта: его
    /// стенограмма создаётся и открывается вкладкой, и только когда она открыта, чат
    /// запускается - всё, что он напишет, дописывается к уже прочитанному тексту.
    fn tell(&mut self, text: String, cx: &mut Cx<Self>) {
        let Some(home) = chat::home().filter(|_| !text.trim().is_empty()) else {
            return;
        };
        let root = cx.see::<Project>(&()).cloned().unwrap_or_default();
        let shown = cx.see::<Shown>(&()).and_then(|it| it.active());
        if let Some(script) = shown.filter(|path| path.starts_with(&home)).cloned() {
            let text_view = cx.see::<Text>(&script);
            let first = text_view.map(|it| it.snapshot.line(0));
            let named = first.and_then(|first| {
                let named = first.trim_end().strip_prefix(chat::TITLE)?;

                Some(PathBuf::from(named))
            });
            return self.say(script, named.unwrap_or(root), &text, cx);
        }
        let title = format!("{}{}\n", chat::TITLE, root.display());
        let made = Query::new(Lane::Files, move |world| world.script(&home, &title));
        cx.query(made, move |answer| TalkMsg::Made {
            root: root.clone(),
            text: text.clone(),
            answer,
        });
    }

    /// Стенограмма нового чата создана: она открывается, чат ждёт её текста.
    fn made(
        &mut self,
        (root, text): (PathBuf, String),
        answer: Answer<Result<PathBuf, String>>,
        cx: &mut Cx<Self>,
    ) {
        let script = match answer {
            Answer::Cached(made) | Answer::Fresh(made) => made,
            Answer::Failed => Err(NOTICE.into()),
        };
        match script {
            Ok(script) => {
                self.waiting.insert(script.clone(), (root, text));
                let how = How {
                    show: true,
                    ..How::default()
                };
                cx.to(TextsMsg::Open {
                    path: script,
                    at: None,
                    how,
                });
            }
            Err(error) => cx.to(StatusMsg::Fail(error)),
        }
    }

    /// Сообщение `text` чату стенограммы `script`; чата нет - он запускается командой из
    /// настроек в каталоге `root`.
    fn say(&mut self, script: PathBuf, root: PathBuf, text: &str, cx: &mut Cx<Self>) {
        let text = text.trim().to_owned();
        let now = cx.now;
        let running = self.chats.get(&()).and_then(|chats| chats.by.get(&script));
        let sub = match running {
            Some(_) => None,
            None => {
                self.opened += 1;
                let number = self.opened;
                let command = cx.see::<Tools>(&()).map(|it| it.claude.clone());
                let session = (script.file_stem().unwrap_or_default())
                    .to_string_lossy()
                    .into_owned();
                let start = ChatStart {
                    command: command.unwrap_or_default(),
                    root,
                    session,
                    script: script.clone(),
                };
                let said = move |signal| TalkMsg::Said(number, signal);
                Some((number, cx.subscribe(Converse(start), said)))
            }
        };
        let Some(chats) = self.chats.get_mut(&(), cx) else {
            return;
        };
        if let Some((number, sub)) = sub {
            let chat = Chat {
                number,
                sub,
                turns: 0,
            };
            chats.by.insert(script.clone(), chat);
            cx.to(DiskMsg::Live {
                path: script.clone(),
                live: true,
            });
        }
        let Some(chat) = chats.by.get_mut(&script) else {
            return;
        };
        let id = chat.sub.id();
        cx.tell(&chat.sub, Touch::Nothing, move |world| world.say(id, &text));
        chat.turns += 1;
        chats.busy(now);
    }

    /// Процесс чата `number` сказал; чата нет - устаревшее, отброшено.
    fn said(&mut self, number: u64, signal: ChatSignal, cx: &mut Cx<Self>) {
        let chats = self.chats.get(&());
        let Some(script) = chats.and_then(|it| it.number(number)).cloned() else {
            return;
        };
        let update = match signal {
            ChatSignal::Launched(Ok(())) => return log!("чат Claude: {}", script.display()),
            ChatSignal::Launched(Err(error)) => {
                cx.to(StatusMsg::Fail(error));
                return self.stop(&script, cx);
            }
            ChatSignal::Update(update) => update,
        };
        match update {
            ChatUpdate::Appended(text) => cx.to(TextsMsg::Append { path: script, text }),
            ChatUpdate::FileEdited(path) => cx.to(DiskMsg::Recheck(path)),
            ChatUpdate::PermissionAsked(id, about, input) => {
                log!("Claude просит разрешения: {about}");
                if let Some(chats) = self.chats.get_mut(&(), cx) {
                    let ask = Ask {
                        script,
                        id,
                        about,
                        input,
                    };
                    chats.asks.push_back(ask);
                }
            }
            ChatUpdate::Done => {
                let now = cx.now;
                if let Some(chats) = self.chats.get_mut(&(), cx) {
                    if let Some(chat) = chats.by.get_mut(&script) {
                        chat.turns = chat.turns.saturating_sub(1);
                    }
                    chats.busy(now);
                }
            }
            ChatUpdate::Ended => {
                cx.to(StatusMsg::Show(t(Words::ChatEnded).into()));
                self.stop(&script, cx);
            }
        }
    }

    /// Чат стенограммы `script` останавливается: процесс гаснет с ним, его запросы разрешений
    /// снимаются, стенограмма снова сверяется с диском.
    fn stop(&mut self, script: &Path, cx: &mut Cx<Self>) {
        let now = cx.now;
        let has = self
            .chats
            .get(&())
            .is_some_and(|it| it.by.contains_key(script));
        let Some(chats) = self.chats.get_mut(&(), cx).filter(|_| has) else {
            return;
        };
        chats.by.remove(script);
        chats.asks.retain(|ask| ask.script != script);
        chats.busy(now);
        cx.to(DiskMsg::Live {
            path: script.to_owned(),
            live: false,
        });
    }

    /// Ответ на первый в очереди запрос разрешения.
    fn permit(&mut self, allowed: bool, cx: &mut Cx<Self>) {
        let Some(chats) = self.chats.get_mut(&(), cx) else {
            return;
        };
        let Some(ask) = chats.asks.pop_front() else {
            return;
        };
        log!(
            "разрешение Claude ({}): {}",
            ask.about,
            if allowed { "да" } else { "нет" }
        );
        if let Some(chat) = chats.by.get(&ask.script) {
            let (sub, id) = (chat.sub.id(), ask.id);
            let input = allowed.then_some(ask.input);
            cx.tell(&chat.sub, Touch::Nothing, move |world| {
                world.permit(sub, &id, input);
            });
        }
    }

    /// Путь `old` переехал в `new`: чаты и запросы стенограмм под ним - по новому пути.
    fn moved(&mut self, old: &Path, new: &Path, cx: &mut Cx<Self>) {
        let to = |path: &Path| moved(path, old, new);
        let waits: Vec<PathBuf> = self
            .waiting
            .keys()
            .filter_map(|it| to(it).map(|_| it.clone()))
            .collect();
        for from in waits {
            if let (Some(wait), Some(to)) = (self.waiting.remove(&from), to(&from)) {
                self.waiting.insert(to, wait);
            }
        }
        let under = |chats: &Chats| chats.by.keys().any(|it| to(it).is_some());
        if !self.chats.get(&()).is_some_and(under) {
            return;
        }
        let Some(chats) = self.chats.get_mut(&(), cx) else {
            return;
        };
        let froms: Vec<PathBuf> = chats
            .by
            .keys()
            .filter(|it| to(it).is_some())
            .cloned()
            .collect();
        for from in froms {
            let (Some(chat), Some(to)) = (chats.by.remove(&from), to(&from)) else {
                continue;
            };
            chats.by.insert(to.clone(), chat);
            cx.to(DiskMsg::Live {
                path: from,
                live: false,
            });
            cx.to(DiskMsg::Live {
                path: to,
                live: true,
            });
        }
        for ask in &mut chats.asks {
            if let Some(to) = to(&ask.script) {
                ask.script = to;
            }
        }
    }

    /// Текст стенограммы открылся - ждавший её чат запускается; закрылся - его чат
    /// останавливается, ждавший не начнётся.
    fn text_changed(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if cx.see::<Text>(path).is_none() {
            self.waiting.remove(path);
            return self.stop(path, cx);
        }
        if let Some((root, text)) = self.waiting.remove(path) {
            self.say(path.clone(), root, &text, cx);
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
