//! Список дополнения у курсора: варианты берёт у сервера языка, а без него - из слов файла, и
//! вставляет выбранный в текст.

mod list_views;
pub mod msg;
pub mod view;

use std::{path::PathBuf, sync::Arc, time::Instant};

use msg::CompletionMsg;
use pepe_core::{Command, Snapshot, TextPosition, is_word};
use pepe_lib::{
    lang::{
        completion::{
            Candidate, CandidateList,
            insert::{Insertion, insertion},
            position_after_text, server,
            typed::{is_member_access, kind_of, narrow, summary, typing},
            words::{self, PHRASE, PhraseCache},
        },
        syntax::Language,
    },
    search::fuzzy::find,
};
use pepe_ui::{
    draw::{
        DrawList, PixelRect, UiStyle,
        parts::{Painter, PopupKind, PopupLayout, PopupSpot, PopupView},
    },
    keys::KeyAction,
    text::{UiText, t},
    util::byte,
};
use view::{CompletionList, CompletionListView, Row};

use crate::{
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, RedrawNeed, Reply, TrackedMap,
        TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{Button, Context, CursorIcon, HitInfo, HitSpot, Input},
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, KeyHandling, Place, PlaceId, PlaceView,
            PointerTarget,
        },
        view::{Point, Rect},
        views_from_state,
        work::RequestSlot,
    },
    panes::view::search_preview_text,
    popup::{
        msg::Anchor,
        view::{Dialog, OpenMenu, lay_list, page_at, place_list},
    },
    servers::{
        Servers,
        msg::{NoAnswerReason, QuestionKind, ServerQuestion, ServerResponse},
    },
    system::ServerAnswer,
    texts::{
        msg::{CommandKind, TextsEvent, TextsMsg},
        view::{Caret, Journal, Text},
    },
    widget::{
        list::{List, Rows},
        with_measuring_pen,
    },
};

const COMPLETION_REQUEST: RequestSlot = RequestSlot::new("complete");

const SCROLL_DEADLINE: &str = "движение дополнения";

const LIST: AreaKey = AreaKey {
    component: ComponentId::Completion,
    area: AreaId::Completion,
};

/// Действия списка; прочие нажатия идут в текст, а список узнаёт о них из `Input::UnhandledKey`.
const ACTIONS: &[KeyAction] = &[
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::CompletionInsert,
    KeyAction::CommonCancel,
];

#[derive(Default)]
pub struct Completion {
    open_list: TrackedMap<OpenList>,
    /// Вставка, правка которой ещё не выполнена.
    pending_insertion: Option<PendingInsertion>,
    phrase_cache: PhraseCache,
}

/// Открытый список вариантов для слова в тексте `revision`.
struct OpenList {
    revision: u64,
    candidates: CandidateList,
    typed_text: String,
    summary: String,
    list: List,
}

/// Вставка в текст `path` ревизии `revision` и место курсора после неё; если второе место есть, до
/// него выделяется текст.
struct PendingInsertion {
    path: PathBuf,
    revision: u64,
    caret_positions: (TextPosition, Option<TextPosition>),
}

views_from_state! { Completion {
    open_list: OpenList[id: ()] => {
        CompletionList(id),
        Area(LIST),
        Place(PlaceId { area: LIST, parent: LIST }),
    }
} }

impl Completion {
    /// Строка списка под точкой `point`.
    fn list_hit_test(
        &self,
        _: &AreaId,
        point: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let (style, fonts) = (views.style(), views.fonts());
        let rect = views.place(&LIST)?.1.at(now);
        let hit = self.with_drawn_list((rect, now), (style, views), |popup_view, layout, area| {
            let list_point = (point.x - area.left as f64, point.y - area.top as f64);

            with_measuring_pen(style, fonts, |painter| {
                layout.under(painter, popup_view, list_point)
            })
        });
        let Some(Some((PopupSpot::Row(row), _))) = hit else {
            return Some(HitInfo::default());
        };

        Some(HitInfo {
            spot: HitSpot::Row(row),
            cursor_icon: CursorIcon::Pointer,
            ..HitInfo::default()
        })
    }
}

impl OpenList {
    fn rows(&self, views: &ViewReader) -> Rows<'static> {
        let kind = PopupKind::Completion { summary: "" };

        Rows::Even {
            count: self.candidates.items.len(),
            page: page_at(&self.anchor(), kind, views),
        }
    }

    fn anchor(&self) -> Anchor {
        let CandidateList {
            file, line, start, ..
        } = &self.candidates;

        Anchor::Text(file.clone(), (*line, *start))
    }
}

/// Состоит ли `text` из букв слова: такой набор список не закрывает.
fn is_typed_word(text: &str) -> bool {
    !text.is_empty() && (text.chars()).all(|character| is_word(character) || character == '$')
}

/// Открыто ли окошко или меню, под которым списка быть не должно.
fn is_covered(cx: &Cx<Completion>) -> bool {
    cx.read::<OpenMenu>(&()).is_some() || cx.read::<Dialog>(&AreaId::Modal).is_some()
}

impl Completion {
    /// После набора или стирания сужает список по набранному или закрывает его и спрашивает сервер
    /// о вариантах. В тексте без языка предлагает слова файла.
    fn handle_typing(&mut self, path: &PathBuf, typed_text: Option<&str>, cx: &mut Cx<Self>) {
        let (views, open_list) = (cx.views(), self.open_list.get(&()));
        let (Some(text), Some(caret)) = (views.read::<Text>(path), views.read::<Caret>(path))
        else {
            return self.close(cx);
        };
        if search_preview_text(&views) == Some(path)
            || caret.selection.is_some()
            || !text.is_supported
        {
            return self.close(cx);
        }
        let position = caret.position;
        let (text_before, _, prefix) = typing(&text.snapshot, position);
        let is_dot_trigger = text.language() != Some(Language::Php);
        let is_triggered = typed_text
            .is_some_and(|typed_text| is_member_access(&text_before, typed_text, is_dot_trigger));
        if prefix.is_empty() && !is_triggered || typed_text.is_none() && open_list.is_none() {
            return self.close(cx);
        }
        let has_language = text.served_as().is_some();
        let items = match has_language {
            // Пока сервер не ответил, показываем прежние варианты этой строки.
            true => (self.open_list.get_mut(&(), cx))
                .filter(|open_list| {
                    open_list.candidates.file == *path && open_list.candidates.line == position.line
                })
                .map(|open_list| std::mem::take(&mut open_list.candidates.items))
                .unwrap_or_default(),
            false => words::words(
                &text.snapshot,
                position.line,
                &prefix,
                &mut self.phrase_cache,
            ),
        };
        if self.try_show_candidates(path, items, cx) && has_language {
            let question = ServerQuestion {
                path: path.clone(),
                revision: text.revision(),
                kind: QuestionKind::Complete(position),
            };
            let path = path.clone();
            cx.ask::<Servers>(question, COMPLETION_REQUEST, move |reply| {
                CompletionMsg::Answered(path.clone(), reply)
            });
        }
    }

    /// Показывает фразы кода и варианты `items` для слова перед курсором; если их нет, убирает
    /// список. Возвращает `false`, если список показывать нельзя: текст закрыт или открыто окошко
    /// либо меню.
    fn try_show_candidates(
        &mut self,
        path: &PathBuf,
        mut items: Vec<Candidate>,
        cx: &mut Cx<Self>,
    ) -> bool {
        let views = cx.views();
        let (Some(text), Some(caret)) = (views.read::<Text>(path), views.read::<Caret>(path))
        else {
            return false;
        };
        let position = caret.position;
        let (text_before, start, prefix) = typing(&text.snapshot, position);
        narrow(&mut items, &prefix);
        let texts = views
            .ids::<Text>()
            .filter_map(|path| views.read::<Text>(path));
        let texts: Vec<&Snapshot> = texts.map(|text| &text.snapshot).collect();
        let key = (path.clone(), text.revision(), position.line, prefix.clone());
        let phrases = words::phrases(
            (&texts, path, position.line),
            &mut self.phrase_cache,
            key,
            &text_before,
        );
        let items: Vec<Candidate> = phrases.into_iter().chain(items).collect();
        if is_covered(cx) {
            self.close(cx);

            return false;
        }
        if items.is_empty() {
            self.open_list.remove(&(), cx);

            return true;
        }
        let open_list = OpenList {
            revision: text.revision(),
            summary: summary(&items),
            candidates: CandidateList {
                file: path.clone(),
                line: position.line,
                start,
                items,
            },
            typed_text: prefix,
            list: List::default(),
        };
        self.open_list.insert((), open_list, cx);

        true
    }

    /// Закрывает список и отменяет вопрос серверу.
    fn close(&mut self, cx: &mut Cx<Self>) {
        cx.cancel(COMPLETION_REQUEST);
        self.open_list.remove(&(), cx);
    }

    /// Показывает варианты из ответа, если текст с тех пор не менялся. Если сервера нет или он не
    /// готов, предлагает слова файла.
    fn server_answered(&mut self, path: &PathBuf, response: ServerResponse, cx: &mut Cx<Self>) {
        let views = cx.views();
        let (Some(text), Some(caret)) = (views.read::<Text>(path), views.read::<Caret>(path))
        else {
            return;
        };
        let items = match response {
            ServerResponse::Cached(answer) | ServerResponse::Fresh(answer)
                if answer.revision == text.revision() =>
            {
                let server_answer = Arc::try_unwrap(answer.answer)
                    .unwrap_or_else(|server_answer| (*server_answer).clone());
                let ServerAnswer::Completions(mut items) = server_answer else {
                    return;
                };
                let position = caret.position;
                let line = text.snapshot.line(position.line);
                server::measure_tails(&mut items, &line, position.column);

                items
            }
            ServerResponse::Refused(
                NoAnswerReason::NoServer | NoAnswerReason::NoProject | NoAnswerReason::NotReady,
            ) => {
                let (_, _, prefix) = typing(&text.snapshot, caret.position);

                words::words(
                    &text.snapshot,
                    caret.position.line,
                    &prefix,
                    &mut self.phrase_cache,
                )
            }
            _ => return,
        };
        self.try_show_candidates(path, items, cx);
    }

    /// Закрывает список и вставляет вариант `index`, если текст не менялся мимо списка. Когда
    /// правка сервера задевает набираемое слово, отказывает.
    fn insert(&mut self, index: usize, cx: &mut Cx<Self>) {
        cx.cancel(COMPLETION_REQUEST);
        let Some(open_list) = self.open_list.remove(&(), cx) else {
            return;
        };
        let candidates = &open_list.candidates;
        let views = cx.views();
        let path = &candidates.file;
        let (Some(text), Some(caret)) = (views.read::<Text>(path), views.read::<Caret>(path))
        else {
            return;
        };
        let Some(item) = candidates
            .items
            .get(index)
            .filter(|_| text.revision() == open_list.revision)
        else {
            return;
        };
        let Some(insertion) = insertion(&text.snapshot, caret.position, candidates, item) else {
            return;
        };
        let Ok(Insertion {
            all: changes,
            word,
            text: inserted_text,
        }) = insertion
        else {
            return cx.refuse(UiText::CompletionClash);
        };
        let position_at =
            |offset| position_after_text(word, &inserted_text[..byte(&inserted_text, offset)]);
        let (start, end) = item.caret.unwrap_or((inserted_text.chars().count(), 0));
        let revision = text.revision();
        self.pending_insertion = Some(PendingInsertion {
            path: path.clone(),
            revision,
            caret_positions: (position_at(start), (end > start).then(|| position_at(end))),
        });
        cx.send(TextsMsg::Edit {
            path: path.clone(),
            revision,
            command: Command::Replace(changes),
            reveal: false,
        });
    }

    /// Если выполненная команда - правка вставки, ставит курсор после вставленного или выделяет его
    /// часть.
    fn finish_insertion(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(PendingInsertion {
            path: edited_path,
            revision,
            caret_positions: (caret, selection_end),
        }) = self.pending_insertion.take()
        else {
            return;
        };
        let changes = cx
            .read::<Journal>(path)
            .and_then(|journal| journal.changes_since(revision));
        let first_change = changes.as_ref().and_then(|changes| changes.first());
        let Some(text) = cx.read::<Text>(path).filter(|_| edited_path == *path) else {
            return;
        };
        if first_change.is_none_or(|change| change.from != revision) {
            return;
        }
        let revision = text.revision();
        let set_caret = |caret_position, select| TextsMsg::Edit {
            path: path.clone(),
            revision,
            command: Command::SetCaret {
                caret_position,
                select,
            },
            reveal: !select,
        };
        cx.send(set_caret(caret, false));
        if let Some(selection_end) = selection_end {
            cx.send(set_caret(selection_end, true));
        }
    }

    /// Закрывает список, если текст `path` изменили мимо него: по прежнему месту слова не вставить
    /// ничего.
    fn close_outdated(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let revision = cx.read::<Text>(path).map(|text| text.revision());
        let is_outdated = |open_list: &OpenList| {
            open_list.candidates.file == *path && Some(open_list.revision) != revision
        };
        if self.open_list.get(&()).is_some_and(is_outdated) {
            self.close(cx);
        }
    }

    /// Строки открытого списка.
    fn rows(&self, cx: &Cx<Self>) -> Option<Rows<'static>> {
        Some(self.open_list.get(&())?.rows(&cx.views()))
    }

    fn handle_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let now = cx.now;
        let Some(rows) = self.rows(cx) else {
            return;
        };
        let selected = match self.open_list.get_mut(&(), cx) {
            Some(open_list) => match open_list.list.step(action, rows, false, |_| false) {
                Some(row) => return open_list.list.select(row, rows, now),
                None => open_list.list.selected(),
            },
            None => return,
        };
        match action {
            KeyAction::CompletionInsert => self.insert(selected, cx),
            KeyAction::CommonCancel => self.close(cx),
            _ => {}
        }
    }

    /// Вызывает `callback` со списком, каким он нарисован в момент `now` в прямоугольнике `rect`.
    fn with_drawn_list<R>(
        &self,
        (rect, now): (Rect, Instant),
        (style, views): (&UiStyle, &ViewReader),
        callback: impl FnOnce(&PopupView, PopupLayout, PixelRect) -> R,
    ) -> Option<R> {
        let (open_list, view) = (self.open_list.get(&())?, views.read::<CompletionList>(&())?);
        let drawn_top = open_list.list.drawn_top(now);

        lay_list(
            (&open_list.anchor(), view),
            (rect, drawn_top),
            (style, views),
            callback,
        )
    }
}

impl Component for Completion {
    const ID: ComponentId = ComponentId::Completion;
    const WATCHES: &'static [ViewTypeId] =
        &[ViewTypeId::Text, ViewTypeId::OpenMenu, ViewTypeId::Dialog];
    type Msg = CompletionMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: CompletionMsg, cx: &mut Cx<Self>) {
        let CompletionMsg::Answered(path, reply) = msg;
        if let Reply::Answered(response) = reply {
            self.server_answered(&path, response, cx);
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        let Event::Texts(TextsEvent::CommandDone {
            path, command_kind, ..
        }) = event
        else {
            return;
        };
        self.finish_insertion(path, cx);
        match command_kind {
            CommandKind::Typed(typed_text) => self.handle_typing(path, Some(typed_text), cx),
            CommandKind::Erased => self.handle_typing(path, None, cx),
            CommandKind::Other => self.close_outdated(path, cx),
        }
    }

    /// Закрывает список, если его текст закрыт или перечитан с диска либо открылось окошко или меню.
    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        let Some(open_list) = self.open_list.get(&()) else {
            return;
        };
        let must_close = match view_id {
            ViewId::Text(path) => {
                *path == open_list.candidates.file
                    && (cx.read::<Text>(path))
                        .is_none_or(|text| text.history_start > open_list.revision)
            }
            ViewId::OpenMenu(()) | ViewId::Dialog(AreaId::Modal) => is_covered(cx),
            _ => false,
        };
        if must_close {
            self.close(cx);
        }
    }

    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let line_height = cx.style().line();
        match input {
            Input::Action(action, _) => self.handle_action(action, cx),
            // Буквы слова и Backspace сужают список, прочие клавиши его закрывают.
            Input::UnhandledKey { action, text } => {
                if action != Some(KeyAction::EditBackspace)
                    && !text.as_deref().is_some_and(is_typed_word)
                {
                    self.close(cx);
                }
            }
            Input::Close => self.close(cx),
            Input::Wheel { delta, phase, .. } => {
                let (now, rows) = (cx.now, self.rows(cx));
                if let Some(rows) = rows
                    && let Some(open_list) = self.open_list.get_mut(&(), cx)
                {
                    open_list
                        .list
                        .wheel((delta, phase), line_height as f64, rows, now);
                }
            }
            Input::Pointer {
                button: Button::Left,
                spot: HitSpot::Row(row),
                ..
            } => self.insert(row, cx),
            _ => {}
        }
    }

    /// Над коротким списком, который не прокручивается, колесо прокручивает текст.
    fn hit_test(
        &self,
        area: &AreaId,
        point: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let hit_info = self.list_hit_test(area, point, now, views)?;
        let is_scrollable = (self.open_list.get(&()))
            .map(|open_list| open_list.rows(views))
            .is_some_and(|rows| rows.is_scrollable());

        Some(if is_scrollable {
            hit_info
        } else {
            hit_info.with_wheel_to_text()
        })
    }

    fn paint(
        &self,
        _: &AreaId,
        rect: Rect,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        let hovered_spot = views
            .read::<PointerTarget>(&())
            .and_then(|target| target.hovered.as_ref());
        let hovered = hovered_spot.and_then(|(area_key, spot)| match spot {
            HitSpot::Row(row) if *area_key == LIST => Some(PopupSpot::Row(*row)),
            _ => None,
        });
        let fonts = views.fonts();
        let mut painter = Painter { out, style, fonts };
        self.with_drawn_list((rect, now), (style, views), |popup_view, layout, area| {
            // Список едет за своей строкой, когда текст прокручивается.
            painter.viewport(area, |painter| layout.paint(painter, popup_view, hovered));
        });
    }

    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        let deadline = self.open_list.get(&())?.list.animation_end(now)?;

        Some(Deadline {
            at: deadline,
            redraw: RedrawNeed::UntilDeadline,
            name: SCROLL_DEADLINE,
        })
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Completion::default();
    }
}
