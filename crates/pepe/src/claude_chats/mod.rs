//! Чаты Claude: открывает строку сообщения, запускает для каждой стенограммы процесс чата, задаёт
//! его запросы разрешений и показывает список сохранённых чатов. Сочетаний клавиш и кнопок у чатов
//! нет, строка сообщения открывается по `ClaudeChatsMsg::OpenMessageLine`.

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
    infra::{panics::internal_error, util::path_after_move},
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
use line::{MessageLine, SEND_ACTIONS};
use list::SavedChats;
use msg::ClaudeChatsMsg;
use view::{MESSAGE_LINE, PermissionRequest};

const SCROLL_DEADLINE: &str = "движение списка чатов";

pub struct ClaudeChats {
    chats: TrackedMap<RunningChats>,
    line: TrackedMap<MessageLine>,
    /// Список сохранённых чатов, показанный в панели файлов.
    saved_chats: TrackedMap<SavedChats>,
    /// Новые чаты, чья стенограмма ещё открывается: каталог и первое сообщение.
    pending_chats: BTreeMap<PathBuf, (PathBuf, String)>,
    /// Сколько строк и чатов открыто за всё время. Из счётчика они получают номера, по которым
    /// находят адресата ответа буфера обмена и событий процесса.
    opened_count: u64,
}

impl Default for ClaudeChats {
    fn default() -> Self {
        ClaudeChats {
            chats: TrackedMap::with_initial([((), RunningChats::default())]),
            line: TrackedMap::default(),
            saved_chats: TrackedMap::default(),
            pending_chats: BTreeMap::new(),
            opened_count: 0,
        }
    }
}

/// Идущие чаты и их запросы разрешений.
#[derive(Default)]
struct RunningChats {
    by_transcript: BTreeMap<PathBuf, Chat>,
    pending_permissions: VecDeque<PendingPermission>,
    /// С какого времени хоть один чат отвечает.
    busy_since: Option<Instant>,
}

struct Chat {
    number: u64,
    subscription: Subscription,
    /// На сколько сообщений чат ещё не ответил.
    pending_turns: usize,
}

/// Запрос разрешения от чата стенограммы `transcript`; `input` - входные данные вызова.
struct PendingPermission {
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
    saved_chats: SavedChats[id: ()] => {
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
            can_stop: false,
        })
    }
}

impl ComputeView<PermissionRequest> for RunningChats {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Option<String> {
        let request = self.pending_permissions.front()?;

        Some(Phrase::ClaudeAsks(&request.description).to_string())
    }
}

impl RunningChats {
    fn transcript_by_number(&self, number: u64) -> Option<&PathBuf> {
        let mut chats = self.by_transcript.iter();

        chats.find_map(|(transcript, chat)| (chat.number == number).then_some(transcript))
    }

    /// Значок работы показан, пока хоть один чат отвечает.
    fn update_busy(&mut self, now: Instant) {
        let is_busy = self
            .by_transcript
            .values()
            .any(|chat| chat.pending_turns > 0);
        self.busy_since = match is_busy {
            true => self.busy_since.or(Some(now)),
            false => None,
        };
    }
}

struct ChatSubscription(ChatStart);

impl SubscriptionSource for ChatSubscription {
    type Item = ChatEvent;

    fn open(self, system: &dyn System, feed: SubscriptionSender<ChatEvent>) {
        system.start_chat(self.0, feed);
    }
}

impl ClaudeChats {
    fn open_line(&mut self, cx: &mut Cx<Self>) {
        self.opened_count += 1;
        let line = MessageLine {
            number: self.opened_count,
            field: Field::new(""),
        };
        self.line.insert((), line, cx);
    }

    fn line_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        match action {
            KeyAction::CommonCancel => _ = self.line.remove(&(), cx),
            _ if SEND_ACTIONS.contains(&action) => {
                if let Some(line) = self.line.remove(&(), cx) {
                    self.send_message(line.field.text().to_owned(), cx);
                }
            }
            _ => {
                let Some(line) = self.line.get_mut(&(), cx) else {
                    return;
                };
                let number = line.number;
                let to_msg = move |content| ClaudeChatsMsg::Pasted(number, content);
                line.field.act_with_clipboard(action, to_msg, cx);
            }
        }
    }

    fn paste_clipboard(&mut self, number: u64, clipboard: ClipboardRead, cx: &mut Cx<Self>) {
        match clipboard {
            Ok(Some(content)) if self.line.get(&()).is_some_and(|line| line.number == number) => {
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.field.paste(&content.text);
                }
            }
            Ok(_) => {}
            Err(error) => cx.send(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }
}

impl ClaudeChats {
    /// Запрашивает список сохранённых чатов, если открыт проект.
    fn read_saved_chats(&mut self, cx: &mut Cx<Self>) {
        let (Some(dir), Some(_)) = (chat::transcripts_dir(), cx.read::<Project>(&())) else {
            return;
        };
        let query = Query::new(WorkQueue::Reads, move |system| system.saved_chats(&dir));
        cx.query(
            query.indicator(WorkIndicator::ReadingChats),
            ClaudeChatsMsg::SavedChatsRead,
        );
    }

    /// Показывает прочитанные чаты списком в панели файлов, если она не занята другим списком. Если
    /// чатов нет, сообщает об этом.
    fn saved_chats_read(
        &mut self,
        answer: Answer<Result<Vec<(PathBuf, String)>, String>>,
        cx: &mut Cx<Self>,
    ) {
        let chats = match answer {
            Answer::Cached(Ok(chats)) | Answer::Fresh(Ok(chats)) => chats,
            Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) => {
                return cx.send(StatusMsg::Fail(error));
            }
            Answer::Failed => return cx.send(StatusMsg::Fail(internal_error().into())),
        };
        if chats.is_empty() {
            return cx.send(StatusMsg::Show(t(UiText::NoSavedChats).into()));
        }
        if crate::files::view::is_covered_by_list(&cx.views()) {
            return;
        }
        let rows = chats
            .into_iter()
            .map(|(path, first_message)| (first_message, path))
            .collect();
        let saved_chats = SavedChats {
            rows,
            list: crate::widget::list::List::new(0),
        };
        self.saved_chats.insert((), saved_chats, cx);
    }

    /// Открывает выбранную стенограмму, при `in_other_pane` - в соседней панели. Список остаётся.
    fn open_selected(&mut self, in_other_pane: bool, cx: &mut Cx<Self>) {
        let saved_chats = self.saved_chats.get(&());
        let Some((_, path)) =
            saved_chats.and_then(|saved_chats| saved_chats.rows.get(saved_chats.list.selected()))
        else {
            return;
        };
        let params = OpenParams {
            show: true,
            in_other_pane,
            keep_focus: true,
            ..OpenParams::default()
        };
        cx.send(TextsMsg::Open {
            path: path.clone(),
            at: None,
            params,
        });
    }

    fn list_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let (list_rect, now) = (list::list_rect(&cx.views()), cx.now);
        let style = cx.style();
        match action {
            KeyAction::CommonCancel => _ = self.saved_chats.remove(&(), cx),
            KeyAction::ListAccept | KeyAction::ListOpenAside => {
                self.open_selected(action == KeyAction::ListOpenAside, cx)
            }
            _ => {
                let Some(saved_chats) = self.saved_chats.get_mut(&(), cx) else {
                    return;
                };
                let rows = saved_chats.list_rows(list_rect, style);
                if let Some(row) = saved_chats.list.step(action, rows, true, |_| false) {
                    saved_chats.list.select(row, rows, now);
                }
            }
        }
    }

    /// Прокручивает список чатов колесом; оно может быть и над шапкой или подвалом панели.
    fn list_wheel(
        &mut self,
        wheel: (winit::event::MouseScrollDelta, winit::event::TouchPhase),
        cx: &mut Cx<Self>,
    ) {
        let (list_rect, now, style) = (list::list_rect(&cx.views()), cx.now, cx.style());
        let line_height = style.line() as f64;
        if let Some(saved_chats) = self.saved_chats.get_mut(&(), cx) {
            let rows = saved_chats.list_rows(list_rect, style);
            saved_chats.list.wheel(wheel, line_height, rows, now);
        }
    }

    fn list_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(action, _) => self.list_action(action, cx),
            Input::Pointer {
                button: Button::Left,
                spot: HitSpot::Row(row),
                ..
            } => {
                let held_modifiers = cx.read::<HeldModifiers>(&());
                let is_shift_held =
                    held_modifiers.is_some_and(|held_modifiers| held_modifiers.has(Mods::SHIFT));
                if let Some(saved_chats) = self.saved_chats.get_mut(&(), cx) {
                    saved_chats.list.select_without_scroll(row);
                    self.open_selected(is_shift_held, cx);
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
            ClaudeChatsMsg::Pasted(number, clipboard) => {
                self.paste_clipboard(number, clipboard, cx)
            }
            ClaudeChatsMsg::TranscriptCreated { root, text, answer } => {
                self.transcript_created((root, text), answer, cx)
            }
            ClaudeChatsMsg::ProcessEvent(number, event) => {
                self.handle_process_event(number, event, cx)
            }
            ClaudeChatsMsg::PermissionAnswered(is_allowed) => {
                self.answer_permission(is_allowed, cx)
            }
            ClaudeChatsMsg::List => self.read_saved_chats(cx),
            ClaudeChatsMsg::SavedChatsRead(answer) => self.saved_chats_read(answer, cx),
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        if let Event::FileOps(FileOpsEvent::Moved { old, new }) = event {
            self.transcripts_moved(old, new, cx);
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        if let ViewId::Text(path) = view_id {
            self.text_changed(path, cx);
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        if *area == AreaId::PanelList {
            return self.list_input(input, cx);
        }
        match input {
            Input::Action(action, _) => self.line_action(action, cx),
            Input::Text(text) => {
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.field.insert_typed(&text);
                }
            }
            Input::Close => _ = self.line.remove(&(), cx),
            Input::Pointer {
                at: point,
                button: Button::Left,
                spot: HitSpot::Text,
                clicks,
            } => {
                let held_modifiers = cx.read::<HeldModifiers>(&());
                let is_shift_held =
                    held_modifiers.is_some_and(|held_modifiers| held_modifiers.has(Mods::SHIFT));
                let Some((field_layout, line_rect)) = line::field_and_line(&cx.views()) else {
                    return;
                };
                let fonts_and_scale = (cx.fonts(), cx.style().scale);
                if let Some(line) = self.line.get_mut(&(), cx) {
                    let x = point.x - line_rect.left as f64;
                    line.field
                        .press((x, field_layout), (clicks, is_shift_held), fonts_and_scale);
                    cx.capture_pointer(PointerCapture::FieldSelection);
                }
            }
            Input::Drag {
                at: point,
                spot: HitSpot::Text,
                ..
            } => {
                let Some((field_layout, line_rect)) = line::field_and_line(&cx.views()) else {
                    return;
                };
                let fonts_and_scale = (cx.fonts(), cx.style().scale);
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.field.drag_selection(
                        (point.x - line_rect.left as f64, field_layout),
                        fonts_and_scale,
                    );
                }
            }
            _ => {}
        }
    }

    fn hit_test(
        &self,
        area: &AreaId,
        point: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        match area {
            AreaId::PanelList => Some(self.saved_chats.get(&())?.hit_test(point, now, views)),
            _ => Some(self.line.get(&())?.hit_test(point, views)),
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
                if let Some(saved_chats) = self.saved_chats.get(&()) {
                    saved_chats.paint(now, (style, views), out);
                }
            }
            _ => {
                if let Some(line) = self.line.get(&()) {
                    line.paint((style, views), out);
                }
            }
        }
    }

    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        Some(Deadline {
            at: self.saved_chats.get(&())?.list.animation_end(now)?,
            redraw: RedrawNeed::UntilDeadline,
            name: SCROLL_DEADLINE,
        })
    }

    /// Останавливает процессы чатов, закрывает строку сообщения и список.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = ClaudeChats {
            opened_count: self.opened_count,
            ..ClaudeChats::default()
        };
    }
}
