//! Чаты Claude: строка сообщения, процесс чата у стенограммы, запросы разрешений. Сочетаний и
//! кнопок у чатов нет: вход - `ClaudeChatsMsg::OpenMessageLine`.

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
    infra::{panics::NOTICE, util::path_after_move},
};
use pepe_ui::{
    draw::{DrawList, UiStyle},
    keys::Mods,
    text::{Phrase, UiText, t},
};
use serde_json::Value;

use crate::{
    config::view::ToolCommands,
    disk::msg::DiskMsg,
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, RedrawNeed, Reply, TrackedMap,
        TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{Button, HitInfo, HitSpot, Input, KeyAction, PointerCapture},
        view::{
            Activity, ActivityView, Area, AreaId, AreaKey, HeldModifiers, Place, PlaceId, Point,
            Project, Rect, WorkIndicator,
        },
        views_from_state,
        work::{
            Answer, Invalidation, Query, RequestSlot, Subscription, SubscriptionSender,
            SubscriptionSource, WorkQueue,
        },
    },
    file_ops::msg::FileOpsEvent,
    files::view::PanelList,
    panes::view::ShownFiles,
    requirements::{
        Requirements,
        msg::{Purpose, RequirementAnswer, RequirementQuestion},
    },
    status::msg::StatusMsg,
    system::{ChatEvent, ChatStart, ClipboardRead, System},
    texts::{
        msg::{OpenParams, TextsMsg},
        view::Text,
    },
    widget::field::Field,
};
use line::{MessageLine, SEND};
use list::SavedChats;
use msg::ClaudeChatsMsg;
use view::{MESSAGE_LINE, PermissionRequest};

const SCROLL_DEADLINE: &str = "движение списка чатов";

pub struct ClaudeChats {
    chats: TrackedMap<RunningChats>,
    line: TrackedMap<MessageLine>,
    /// Сохранённые чаты списком в панели.
    listed: TrackedMap<SavedChats>,
    /// Новые чаты, ждущие открытия своей стенограммы: каталог и первое сообщение.
    pending_chats: BTreeMap<PathBuf, (PathBuf, String)>,
    /// Сколько строк и чатов открыто за всё время: прочитанное из буфера и сказанное процессом -
    /// тому, кому оно.
    opened: u64,
}

impl Default for ClaudeChats {
    fn default() -> Self {
        ClaudeChats {
            chats: TrackedMap::with_initial([((), RunningChats::default())]),
            line: TrackedMap::default(),
            listed: TrackedMap::default(),
            pending_chats: BTreeMap::new(),
            opened: 0,
        }
    }
}

/// Чаты по путям стенограмм и их запросы разрешений.
#[derive(Default)]
struct RunningChats {
    by_transcript: BTreeMap<PathBuf, Chat>,
    permission_asks: VecDeque<PermissionAsk>,
    /// С какого времени хоть один чат занят ходом.
    busy_since: Option<Instant>,
}

/// Процесс чата и сколько ходов он не кончил.
struct Chat {
    number: u64,
    sub: Subscription,
    pending_turns: usize,
}

/// Запрос разрешения от чата стенограммы `transcript`: номер, вопрос, входные данные вызова.
struct PermissionAsk {
    transcript: PathBuf,
    id: String,
    description: String,
    input: Value,
}

views_from_state! { ClaudeChats {
    chats: RunningChats[id: ()] => { Activity(ComponentId::ClaudeChats), PermissionRequest(id) }
    line: MessageLine[id: ()] => {
        Area(MESSAGE_LINE),
        Place(PlaceId { area: MESSAGE_LINE, parent: MESSAGE_LINE }),
    }
    listed: SavedChats[id: ()] => {
        PanelList(ComponentId::ClaudeChats),
        Area(AreaKey { component: ComponentId::ClaudeChats, area: AreaId::PanelList }),
    }
} }

impl ComputeView<Activity> for RunningChats {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Option<ActivityView> {
        Some(ActivityView {
            indicator: WorkIndicator::Chatting,
            since: self.busy_since?,
            percent: None,
        })
    }
}

impl ComputeView<PermissionRequest> for RunningChats {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Option<String> {
        let ask = self.permission_asks.front()?;

        Some(Phrase::ClaudeAsks(&ask.description).to_string())
    }
}

impl RunningChats {
    fn transcript_by_number(&self, number: u64) -> Option<&PathBuf> {
        let mut chats = self.by_transcript.iter();

        chats.find_map(|(transcript, chat)| (chat.number == number).then_some(transcript))
    }

    /// Значок работы показан, пока хоть один чат занят ходом.
    fn update_busy(&mut self, now: Instant) {
        let busy = self
            .by_transcript
            .values()
            .any(|chat| chat.pending_turns > 0);
        self.busy_since = match busy {
            true => self.busy_since.or(Some(now)),
            false => None,
        };
    }
}

/// Процесс чата, запущенный системой.
struct ChatSubscription(ChatStart);

impl SubscriptionSource for ChatSubscription {
    type Item = ChatEvent;

    fn open(self, system: &dyn System, feed: SubscriptionSender<ChatEvent>) {
        system.start_chat(self.0, feed);
    }
}

/// Строка сообщения.
impl ClaudeChats {
    fn open_line(&mut self, cx: &mut Cx<Self>) {
        self.opened += 1;
        let line = MessageLine {
            number: self.opened,
            field: Field::new(""),
        };
        self.line.insert((), line, cx);
    }

    fn act(&mut self, act: KeyAction, cx: &mut Cx<Self>) {
        match act {
            KeyAction::CommonCancel => _ = self.line.remove(&(), cx),
            _ if SEND.contains(&act) => {
                if let Some(line) = self.line.remove(&(), cx) {
                    self.send_message(line.field.text().to_owned(), cx);
                }
            }
            _ => {
                let Some(line) = self.line.get_mut(&(), cx) else {
                    return;
                };
                let number = line.number;
                let pasted = move |pasted| ClaudeChatsMsg::Pasted(number, pasted);
                line.field.act_with_clipboard(act, pasted, cx);
            }
        }
    }

    fn pasted(&mut self, number: u64, pasted: ClipboardRead, cx: &mut Cx<Self>) {
        match pasted {
            Ok(Some(clip)) if self.line.get(&()).is_some_and(|it| it.number == number) => {
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.field.paste(&clip.text);
                }
            }
            Ok(_) => {}
            Err(error) => cx.send(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }
}

/// Сохранённые чаты.
impl ClaudeChats {
    /// Сохранённые чаты читаются, свежие сверху; без проекта - ничего.
    fn list(&mut self, cx: &mut Cx<Self>) {
        let (Some(home), Some(_)) = (chat::transcripts_dir(), cx.read::<Project>(&())) else {
            return;
        };
        let read = Query::new(WorkQueue::Reads, move |system| system.saved_chats(&home));
        cx.query(
            read.indicator(WorkIndicator::ReadingChats),
            ClaudeChatsMsg::SavedChatsRead,
        );
    }

    /// Сохранённые чаты прочитаны: пусто - так и сказано, иначе список в панели файлов; при строке
    /// со своим списком - ничего.
    fn saved_chats_read(&mut self, answer: Answer<Vec<(PathBuf, String)>>, cx: &mut Cx<Self>) {
        let chats = match answer {
            Answer::Cached(chats) | Answer::Fresh(chats) => chats,
            Answer::Failed => Vec::new(),
        };
        if chats.is_empty() {
            return cx.send(StatusMsg::Show(t(UiText::NoSavedChats).into()));
        }
        if crate::files::view::is_covered_by_list(&cx.views()) {
            return;
        }
        let rows = chats
            .into_iter()
            .map(|(path, first)| (first, path))
            .collect();
        let listed = SavedChats {
            rows,
            list: crate::widget::list::List::new(0),
        };
        self.listed.insert((), listed, cx);
    }

    /// Выбранная стенограмма открыта, с `aside` - в соседней панели; список остаётся.
    fn open_selected(&mut self, aside: bool, cx: &mut Cx<Self>) {
        let listed = self.listed.get(&());
        let Some((_, path)) = listed.and_then(|it| it.rows.get(it.list.selected())) else {
            return;
        };
        let how = OpenParams {
            show: true,
            in_other_pane: aside,
            keep_focus: true,
            ..OpenParams::default()
        };
        cx.send(TextsMsg::Open {
            path: path.clone(),
            at: None,
            how,
        });
    }

    fn list_act(&mut self, act: KeyAction, cx: &mut Cx<Self>) {
        let (area, now) = (list::area(&cx.views()), cx.now);
        let style = cx.style();
        match act {
            KeyAction::CommonCancel => _ = self.listed.remove(&(), cx),
            KeyAction::ListAccept | KeyAction::ListOpenAside => {
                self.open_selected(act == KeyAction::ListOpenAside, cx)
            }
            _ => {
                let Some(listed) = self.listed.get_mut(&(), cx) else {
                    return;
                };
                let rows = listed.shape(area, style);
                if let Some(row) = listed.list.step(act, rows, true, |_| false) {
                    listed.list.select(row, rows, now);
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
        let (area, now, style) = (list::area(&cx.views()), cx.now, cx.style());
        let line = style.line() as f64;
        if let Some(listed) = self.listed.get_mut(&(), cx) {
            let rows = listed.shape(area, style);
            listed.list.wheel(wheel, line, rows, now);
        }
    }

    fn list_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(act, _) => self.list_act(act, cx),
            Input::Pointer {
                button: Button::Left,
                spot: HitSpot::Row(row),
                ..
            } => {
                let held = cx.read::<HeldModifiers>(&());
                let shift = held.is_some_and(|held| held.has(Mods::SHIFT));
                if let Some(listed) = self.listed.get_mut(&(), cx) {
                    listed.list.select_without_scroll(row);
                    self.open_selected(shift, cx);
                }
            }
            Input::Wheel { delta, phase, .. } => self.list_wheel((delta, phase), cx),
            _ => {}
        }
    }
}

impl Component for ClaudeChats {
    const ID: ComponentId = ComponentId::ClaudeChats;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::Text];
    type Msg = ClaudeChatsMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: ClaudeChatsMsg, cx: &mut Cx<Self>) {
        match msg {
            ClaudeChatsMsg::Wheel(wheel) => self.list_wheel(wheel, cx),
            ClaudeChatsMsg::OpenMessageLine => {
                let question = RequirementQuestion::Programs {
                    programs: vec!["claude"],
                    purpose: Purpose::Chat,
                };
                cx.ask::<Requirements>(
                    question,
                    RequestSlot::new("claude"),
                    ClaudeChatsMsg::RequirementAnswered,
                );
            }
            ClaudeChatsMsg::RequirementAnswered(Reply::Answered(
                RequirementAnswer::Present | RequirementAnswer::Installed,
            )) => {
                self.open_line(cx);
            }
            ClaudeChatsMsg::RequirementAnswered(_) => {}
            ClaudeChatsMsg::Pasted(number, pasted) => self.pasted(number, pasted, cx),
            ClaudeChatsMsg::TranscriptCreated { root, text, answer } => {
                self.transcript_created((root, text), answer, cx)
            }
            ClaudeChatsMsg::ProcessEvent(number, signal) => self.handle_signal(number, signal, cx),
            ClaudeChatsMsg::PermissionAnswered(allowed) => self.answer_permission(allowed, cx),
            ClaudeChatsMsg::List => self.list(cx),
            ClaudeChatsMsg::SavedChatsRead(answer) => self.saved_chats_read(answer, cx),
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        if let Event::FileOps(FileOpsEvent::Moved { old, new }) = event {
            self.moved(old, new, cx);
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        if let ViewId::Text(path) = key {
            self.text_changed(path, cx);
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        if *area == AreaId::PanelList {
            return self.list_input(input, cx);
        }
        match input {
            Input::Action(act, _) => self.act(act, cx),
            Input::Text(text) => {
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.field.insert_typed(&text);
                }
            }
            Input::Close => _ = self.line.remove(&(), cx),
            Input::Pointer {
                at,
                button: Button::Left,
                spot: HitSpot::Text,
                clicks,
            } => {
                let held = cx.read::<HeldModifiers>(&());
                let shift = held.is_some_and(|held| held.has(Mods::SHIFT));
                let Some((spot, area)) = line::field_and_line(&cx.views()) else {
                    return;
                };
                let by = (cx.fonts(), cx.style().scale);
                if let Some(line) = self.line.get_mut(&(), cx) {
                    let x = at.x - area.left as f64;
                    line.field.press((x, spot), (clicks, shift), by);
                    cx.capture_pointer(PointerCapture::FieldSelection);
                }
            }
            Input::Drag {
                at,
                spot: HitSpot::Text,
                ..
            } => {
                let Some((spot, area)) = line::field_and_line(&cx.views()) else {
                    return;
                };
                let by = (cx.fonts(), cx.style().scale);
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.field
                        .drag_selection((at.x - area.left as f64, spot), by);
                }
            }
            _ => {}
        }
    }

    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        match area {
            AreaId::PanelList => Some(self.listed.get(&())?.under(at, now, views)),
            _ => Some(self.line.get(&())?.under(at, views)),
        }
    }

    fn paint(
        &self,
        area: &AreaId,
        _: Rect,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        match area {
            AreaId::PanelList => {
                if let Some(listed) = self.listed.get(&()) {
                    listed.paint(now, (style, views), out);
                }
            }
            _ => {
                if let Some(line) = self.line.get(&()) {
                    line.paint((style, views), out);
                }
            }
        }
    }

    /// Плавная прокрутка списка - кадры.
    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        Some(Deadline {
            at: self.listed.get(&())?.list.animation_end(now)?,
            redraw: RedrawNeed::UntilDeadline,
            name: SCROLL_DEADLINE,
        })
    }

    /// Чаты останавливаются вместе с процессами, строка закрыта, ждавшие забыты.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = ClaudeChats {
            opened: self.opened,
            ..ClaudeChats::default()
        };
    }
}
