//! Список дополнения у курсора: варианты сервера языка, без него - слова и фразы файла; выбор
//! встаёт правкой тексту.

pub mod msg;
pub mod view;

use std::{path::PathBuf, sync::Arc, time::Instant};

use msg::CompletionMsg;
use pepe_core::{Command, Cursor, Snapshot, is_word};
use pepe_lib::{
    lang::{
        hints::completion::{
            Candidate, CandidateList,
            insert::{Insertion, insertion},
            server, shifted,
            typed::{kind_of, narrow, summary, trigger, typing},
            words::{self, PHRASE, PhraseCache},
        },
        syntax::Language,
    },
    search::fuzzy::{byte, find},
};
use pepe_ui::{
    draw::{
        Area as Field, DrawList, UiStyle,
        pen::{POPUP_ROWS, Pen, PopupLayout, PopupSpot, PopupView},
    },
    keys::KeyAction,
    text::UiText,
};
use view::{CompletionList, CompletionListView, Row};

use crate::{
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, RedrawNeed, Reply, TrackedMap,
        TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{Button, Context, Cursor as Pointer, HitInfo, Input, InputSource},
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, KeyHandling, Place, PlaceId, PlaceView,
            PointerTarget,
        },
        view::{Point, Rect},
        views_from_state,
        work::RequestSlot,
    },
    popup::{
        msg::Anchor,
        view::{Dialog, OpenMenu, lay_list, place_list},
    },
    servers::{
        Servers,
        msg::{NoAnswerReason, Question, QuestionKind, ServerResponse},
    },
    system::ServerAnswer,
    texts::{
        msg::{CommandKind, TextsEvent, TextsMsg},
        view::{Caret, Journal, Text, search_preview_text},
    },
    widget::{
        list::{List, Rows},
        with_measuring_pen,
    },
};

/// Место вопроса о вариантах.
const COMPLETION_REQUEST: RequestSlot = RequestSlot::new("complete");

/// Срок доезда списка.
const SCROLL_DEADLINE: &str = "доезд дополнения";

const LIST: AreaRef = AreaRef {
    component: ComponentId::Completion,
    area: AreaId::Completion,
};

/// Действия списка; прочие нажатия идут в текст, а список решает по `Input::Passed`.
const ACTS: &[KeyAction] = &[
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::CompletionInsert,
    KeyAction::CommonCancel,
];

/// Список, кэш фраз и вставка до своей правки.
#[derive(Default)]
pub struct Completion {
    open_list: TrackedMap<OpenList>,
    pending_insertion: Option<PendingInsertion>,
    phrase_cache: PhraseCache,
}

/// Открытый список: варианты у начала слова в тексте `revision`, набранное, сводка и выбор.
struct OpenList {
    revision: u64,
    completing: CandidateList,
    typed: String,
    summary: String,
    list: List,
}

/// Вставка в текст `path` с номером `revision`: места курсора после неё.
struct PendingInsertion {
    path: PathBuf,
    revision: u64,
    places: (Cursor, Option<Cursor>),
}

views_from_state! { Completion {
    open_list: OpenList[id: ()] => {
        CompletionList(id),
        Area(LIST),
        Place(PlaceId { area: LIST, parent: LIST }),
    }
} }

impl Completion {
    /// Строка списка под точкой.
    fn hit_test(&self, _: &AreaId, at: Point, now: Instant, seen: &ViewReader) -> Option<HitInfo> {
        let (look, fonts) = (seen.look(), seen.fonts());
        let rect = seen.place(&LIST)?.1.at(now);
        let found = self.with_drawn_list((rect, now), (look, seen), |list, place, room| {
            let point = (at.x - room.left as f64, at.y - room.top as f64);

            with_measuring_pen(look, fonts, |pen| place.under(pen, list, point))
        });
        let Some(Some((PopupSpot::Row(row), _))) = found else {
            return Some(HitInfo::default());
        };

        Some(HitInfo {
            source: InputSource::Row(row),
            cursor: Pointer::Pointer,
            ..HitInfo::default()
        })
    }
}

impl OpenList {
    fn rows(&self) -> Rows<'static> {
        Rows::Even {
            count: self.completing.items.len(),
            page: POPUP_ROWS,
        }
    }

    fn anchor(&self) -> Anchor {
        let CandidateList {
            file, line, start, ..
        } = &self.completing;

        Anchor::Text(file.clone(), (*line, *start))
    }
}

/// Строка варианта: буква и цвет вида, пояснение, совпавшие с набранным `typed` буквы.
fn row(item: &Candidate, typed: &str) -> Row {
    let (letter, class, _) = kind_of(item);
    let hint = if item.phrase { PHRASE } else { &item.hint };
    let marks = find(typed, &item.label).map(|found| found.letters());

    Row {
        label: item.label.clone(),
        hint: hint.to_owned(),
        letter,
        class,
        marks: marks.unwrap_or_default(),
    }
}

impl ComputeView<CompletionList> for OpenList {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> CompletionListView {
        let items = self.completing.items.iter();

        CompletionListView {
            path: self.completing.file.clone(),
            at: (self.completing.line, self.completing.start),
            rows: items.map(|item| row(item, &self.typed)).collect(),
            picked: self.list.selected(),
            top: self.list.top(),
            typed: self.typed.clone(),
            summary: self.summary.clone(),
        }
    }
}

impl ComputeView<Area> for OpenList {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Completion,
                accepts_text: false,
                sees_unhandled: true,
            }),
            actions: ACTS,
            ..AreaView::without_keys(AreaKind::Overlay {
                closes_on_outside_click: true,
                click_through: true,
            })
        }
    }
}

impl ComputeView<Place> for OpenList {
    /// У начала слова и едет с текстом.
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        let view = ComputeView::<CompletionList>::compute_view(self, &(), seen);

        place_list(&self.anchor(), &view, seen)
    }
}

/// Набранное слово: список стоит.
fn is_typed_word(text: &str) -> bool {
    !text.is_empty() && (text.chars()).all(|sign| is_word(sign) || sign == '$')
}

/// Над списком окошко или меню: списку не стоять.
fn is_covered(cx: &Cx<Completion>) -> bool {
    cx.read::<OpenMenu>(&()).is_some() || cx.read::<Dialog>(&AreaId::Modal).is_some()
}

impl Completion {
    /// Набор или стирание в тексте `path`: список сужается по набранному или снят, затем
    /// вопрос серверу; без языка - слова файла.
    fn handle_typing(&mut self, path: &PathBuf, typed: Option<&str>, cx: &mut Cx<Self>) {
        let (seen, open) = (cx.views(), self.open_list.get(&()));
        let (Some(text), Some(caret)) = (seen.read::<Text>(path), seen.read::<Caret>(path)) else {
            return self.close(cx);
        };
        if search_preview_text(&seen) == Some(path) || caret.selection.is_some() || !text.supported
        {
            return self.close(cx);
        }
        let at = caret.cursor;
        let (before, _, prefix) = typing(&text.snapshot, at);
        let dot = text.language != Some(Language::Php);
        let triggered = typed.is_some_and(|typed| trigger(&before, typed, dot));
        if prefix.is_empty() && !triggered || typed.is_none() && open.is_none() {
            return self.close(cx);
        }
        let asking = text.parsed_as().is_some();
        let items = match asking {
            // Пока ответа нет, открытый список этой строки сужается по набранному.
            true => (self.open_list.get_mut(&(), cx))
                .filter(|open| open.completing.file == *path && open.completing.line == at.line)
                .map(|open| std::mem::take(&mut open.completing.items))
                .unwrap_or_default(),
            false => words::words(&text.snapshot, at.line, &prefix, &mut self.phrase_cache),
        };
        if self.show_candidates(path, items, cx) && asking {
            let question = Question {
                path: path.clone(),
                revision: text.revision(),
                kind: QuestionKind::Complete(at),
            };
            let path = path.clone();
            cx.ask::<Servers>(question, COMPLETION_REQUEST, move |reply| {
                CompletionMsg::Answered(path.clone(), reply)
            });
        }
    }

    /// Варианты `items` у слова перед курсором текста `path` и фразы кода перед ними; нет их -
    /// список свёрнут, вопрос остаётся. Под окошком или меню списка нет: `false`.
    fn show_candidates(
        &mut self,
        path: &PathBuf,
        mut items: Vec<Candidate>,
        cx: &mut Cx<Self>,
    ) -> bool {
        let seen = cx.views();
        let (Some(text), Some(caret)) = (seen.read::<Text>(path), seen.read::<Caret>(path)) else {
            return false;
        };
        let at = caret.cursor;
        let (before, start, prefix) = typing(&text.snapshot, at);
        narrow(&mut items, &prefix);
        let texts = seen
            .ids::<Text>()
            .filter_map(|path| seen.read::<Text>(path));
        let texts: Vec<&Snapshot> = texts.map(|text| &text.snapshot).collect();
        let key = (path.clone(), text.revision(), at.line, prefix.clone());
        let found = words::phrases(
            (&texts, path, at.line),
            &mut self.phrase_cache,
            key,
            &before,
        );
        let items: Vec<Candidate> = found.into_iter().chain(items).collect();
        if is_covered(cx) {
            self.close(cx);

            return false;
        }
        if items.is_empty() {
            self.open_list.remove(&(), cx);

            return true;
        }
        let open = OpenList {
            revision: text.revision(),
            summary: summary(&items),
            completing: CandidateList {
                file: path.clone(),
                line: at.line,
                start,
                items,
            },
            typed: prefix,
            list: List::default(),
        };
        self.open_list.insert((), open, cx);

        true
    }

    /// Список снят, вопрос отменён.
    fn close(&mut self, cx: &mut Cx<Self>) {
        cx.cancel(COMPLETION_REQUEST);
        self.open_list.remove(&(), cx);
    }

    /// Ответ о вариантах у курсора текста `path`; о другом тексте - отброшен. Сервера нет или
    /// он не готов - слова файла.
    fn answered(&mut self, path: &PathBuf, told: ServerResponse, cx: &mut Cx<Self>) {
        let seen = cx.views();
        let (Some(text), Some(caret)) = (seen.read::<Text>(path), seen.read::<Caret>(path)) else {
            return;
        };
        let items = match told {
            ServerResponse::Cached(said) | ServerResponse::Fresh(said)
                if said.revision == text.revision() =>
            {
                let found = Arc::try_unwrap(said.found).unwrap_or_else(|found| (*found).clone());
                let ServerAnswer::Completions(result) = found else {
                    return;
                };

                server::items(result)
            }
            ServerResponse::Refused(NoAnswerReason::NoServer | NoAnswerReason::NotReady) => {
                let (_, _, prefix) = typing(&text.snapshot, caret.cursor);

                words::words(
                    &text.snapshot,
                    caret.cursor.line,
                    &prefix,
                    &mut self.phrase_cache,
                )
            }
            _ => return,
        };
        self.show_candidates(path, items, cx);
    }

    /// Вставка варианта `item`: список снят, правка - по номеру текста; текст поправлен мимо
    /// списка - ничего, правка сервера задевает слово - отказ.
    fn insert(&mut self, item: usize, cx: &mut Cx<Self>) {
        cx.cancel(COMPLETION_REQUEST);
        let Some(open) = self.open_list.remove(&(), cx) else {
            return;
        };
        let completing = &open.completing;
        let seen = cx.views();
        let path = &completing.file;
        let (Some(text), Some(caret)) = (seen.read::<Text>(path), seen.read::<Caret>(path)) else {
            return;
        };
        let Some(item) = completing
            .items
            .get(item)
            .filter(|_| text.revision() == open.revision)
        else {
            return;
        };
        let Some(insertion) = insertion(&text.snapshot, caret.cursor, completing, item) else {
            return;
        };
        let Ok(Insertion {
            all,
            word,
            text: put,
        }) = insertion
        else {
            return cx.refuse(UiText::CompletionClash);
        };
        let at = |offset| shifted(word, &put[..byte(&put, offset)]);
        let (from, to) = item.caret.unwrap_or((put.chars().count(), 0));
        let revision = text.revision();
        self.pending_insertion = Some(PendingInsertion {
            path: path.clone(),
            revision,
            places: (at(from), (to > from).then(|| at(to))),
        });
        cx.send(TextsMsg::Edit {
            path: path.clone(),
            revision,
            command: Command::Replace(all),
            reveal: false,
        });
    }

    /// Команда текста `path` исполнена: если это правка вставки, курсор - после вставленного
    /// или выделение.
    fn finish_insertion(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(PendingInsertion {
            path: of,
            revision,
            places: (from, to),
        }) = self.pending_insertion.take()
        else {
            return;
        };
        let changes = cx
            .read::<Journal>(path)
            .and_then(|it| it.changes_since(revision));
        let first = changes.as_ref().and_then(|changes| changes.first());
        let Some(text) = cx.read::<Text>(path).filter(|_| of == *path) else {
            return;
        };
        if first.is_none_or(|change| change.from != revision) {
            return;
        }
        let revision = text.revision();
        let place = |cursor, select| TextsMsg::Edit {
            path: path.clone(),
            revision,
            command: Command::SetCaret { cursor, select },
            reveal: !select,
        };
        cx.send(place(from, false));
        if let Some(to) = to {
            cx.send(place(to, true));
        }
    }

    fn act(&mut self, act: KeyAction, cx: &mut Cx<Self>) {
        let now = cx.now;
        let picked = match self.open_list.get_mut(&(), cx) {
            Some(open) => match open.list.step(act, open.rows(), false, |_| false) {
                Some(row) => return open.list.select(row, open.rows(), now),
                None => open.list.selected(),
            },
            None => return,
        };
        match act {
            KeyAction::CompletionInsert => self.insert(picked, cx),
            KeyAction::CommonCancel => self.close(cx),
            _ => {}
        }
    }

    /// Список с нарисованным верхом в `now` и его место `rect` в окне.
    fn with_drawn_list<R>(
        &self,
        (rect, now): (Rect, Instant),
        (look, seen): (&UiStyle, &ViewReader),
        using: impl FnOnce(&PopupView, PopupLayout, Field) -> R,
    ) -> Option<R> {
        let (open, view) = (self.open_list.get(&())?, seen.read::<CompletionList>(&())?);
        let scrolled = open.list.drawn_top(now);

        lay_list(
            (&open.anchor(), view),
            (rect, scrolled),
            (look, seen),
            using,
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
        if let Reply::Answered(told) = reply {
            self.answered(&path, told, cx);
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        let Event::Texts(TextsEvent::CommandDone {
            path,
            command_kind: did,
            ..
        }) = event
        else {
            return;
        };
        self.finish_insertion(path, cx);
        match did {
            CommandKind::Typed(typed) => self.handle_typing(path, Some(typed), cx),
            CommandKind::Erased => self.handle_typing(path, None, cx),
            CommandKind::Other => {}
        }
    }

    /// Текст списка закрыт, над списком окошко или меню - список снят.
    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        let Some(open) = self.open_list.get(&()) else {
            return;
        };
        let gone = match key {
            ViewId::Text(path) => *path == open.completing.file && cx.read::<Text>(path).is_none(),
            ViewId::OpenMenu(()) | ViewId::Dialog(AreaId::Modal) => is_covered(cx),
            _ => false,
        };
        if gone {
            self.close(cx);
        }
    }

    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let line = cx.look().line();
        match input {
            Input::Action(act, _) => self.act(act, cx),
            // Слово и Backspace сужают список, прочее его снимает.
            Input::UnhandledKey { action: act, text } => {
                if act != Some(KeyAction::EditBackspace)
                    && !text.as_deref().is_some_and(is_typed_word)
                {
                    self.close(cx);
                }
            }
            Input::Close => self.close(cx),
            Input::Wheel { delta, phase, .. } => {
                let now = cx.now;
                if let Some(open) = self.open_list.get_mut(&(), cx) {
                    let rows = open.rows();
                    open.list.wheel((delta, phase), line as f64, rows, now);
                }
            }
            Input::Pointer {
                button: Button::Left,
                source: InputSource::Row(row),
                ..
            } => self.insert(row, cx),
            _ => {}
        }
    }

    /// Короткий список колесом не листается: оно - тексту.
    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        seen: &ViewReader,
    ) -> Option<HitInfo> {
        let under = self.hit_test(area, at, now, seen)?;
        let long =
            (self.open_list.get(&())).is_some_and(|open| open.completing.items.len() > POPUP_ROWS);

        Some(if long {
            under
        } else {
            under.with_wheel_to_text()
        })
    }

    fn paint(
        &self,
        _: &AreaId,
        rect: Rect,
        now: Instant,
        look: &UiStyle,
        seen: &ViewReader,
        out: &mut DrawList,
    ) {
        let hot = seen
            .read::<PointerTarget>(&())
            .and_then(|hot| hot.hovered.as_ref());
        let lit = hot.and_then(|(over, source)| match source {
            InputSource::Row(row) if *over == LIST => Some(PopupSpot::Row(*row)),
            _ => None,
        });
        let fonts = seen.fonts();
        let mut pen = Pen { out, look, fonts };
        self.with_drawn_list((rect, now), (look, seen), |list, place, room| {
            pen.part(room, |pen| place.paint(pen, list, lit));
        });
    }

    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        let at = self.open_list.get(&())?.list.animation_end(now)?;

        Some(Deadline {
            at,
            redraw: RedrawNeed::UntilDeadline,
            name: SCROLL_DEADLINE,
        })
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Completion::default();
    }
}
