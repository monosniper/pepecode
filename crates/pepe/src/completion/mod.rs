//! Список дополнения у курсора: варианты сервера языка, без него - слова и фразы файла; выбор
//! встаёт правкой тексту.

pub mod msg;
pub mod view;

use std::{path::PathBuf, sync::Arc, time::Instant};

use pepe_core::{Command, Cursor, Snapshot, is_word};
use pepe_lib::{
    lang::{
        hints::completion::{
            Completing, Item,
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
    draw::base::{POPUP_ROWS, PopupSpot, PopupView},
    draw::{
        Area as Field, Display, Look,
        pen::{Pen, PopupPlace},
    },
    keys::Act as K,
    text::Text as Label,
};

use crate::{
    exec::{
        Component, Cx, Due, Event, Family, Frames, KeyRef, Part, Reader, Reply, Seen, Tracked,
        View, feeds,
        input::{Button, Context, Cursor as Pointer, Input, Source, Under},
        view::{Area, AreaId, AreaKind, AreaRef, AreaView, Hot, Keys, Place, PlaceId, PlaceView},
        view::{Point, Rect},
        work::Slot,
    },
    popup::{
        msg::Anchor,
        view::{Dialog, Listed, lay_list, place_list},
    },
    servers::{
        Servers,
        msg::{Kind, Question, Told, Why},
    },
    texts::{
        msg::{Did, TextsEvent, TextsMsg},
        view::{Caret, Journal, Text, peeked},
    },
    widget::{
        list::{List, Rows},
        measured,
    },
    world::Found,
};
use msg::CompletionMsg;
use view::{Offer, OfferView, Row};

/// Место вопроса о вариантах.
const ASKED: Slot = Slot::new("complete");

/// Срок доезда списка.
const GLIDE_DEADLINE: &str = "доезд дополнения";

const LIST: AreaRef = AreaRef {
    part: Part::Completion,
    area: AreaId::Completion,
};

/// Действия списка; прочие нажатия идут в текст, а список решает по `Input::Passed`.
const ACTS: &[K] = &[
    K::ListUp,
    K::ListDown,
    K::ListPageUp,
    K::ListPageDown,
    K::CompletionInsert,
    K::CommonCancel,
];

/// Список, кэш фраз и вставка до своей правки.
#[derive(Default)]
pub struct Completion {
    open: Tracked<Open>,
    inserting: Option<Inserting>,
    phrasing: PhraseCache,
}

/// Открытый список: варианты у начала слова в тексте `revision`, набранное, сводка и выбор.
struct Open {
    revision: u64,
    completing: Completing,
    typed: String,
    summary: String,
    list: List,
}

/// Вставка в текст `path` с номером `revision`: места курсора после неё.
struct Inserting {
    path: PathBuf,
    revision: u64,
    places: (Cursor, Option<Cursor>),
}

feeds! { Completion {
    open: Open[id: ()] => {
        Offer(id),
        Area(LIST),
        Place(PlaceId { area: LIST, by: LIST }),
    }
} }

impl Completion {
    /// Строка списка под точкой.
    fn spot(&self, _: &AreaId, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        let (look, fonts) = (seen.look(), seen.fonts());
        let rect = seen.place(&LIST)?.1.at(now);
        let found = self.listed((rect, now), (look, seen), |list, place, room| {
            let point = (at.x - room.left as f64, at.y - room.top as f64);

            measured(look, fonts, |pen| place.under(pen, list, point))
        });
        let Some(Some((PopupSpot::Row(row), _))) = found else {
            return Some(Under::default());
        };

        Some(Under {
            source: Source::Row(row),
            cursor: Pointer::Pointer,
            ..Under::default()
        })
    }
}

impl Open {
    fn rows(&self) -> Rows<'static> {
        Rows::Even {
            count: self.completing.items.len(),
            page: POPUP_ROWS,
        }
    }

    fn anchor(&self) -> Anchor {
        let Completing {
            file, line, start, ..
        } = &self.completing;

        Anchor::Text(file.clone(), (*line, *start))
    }
}

/// Строка варианта: буква и цвет вида, пояснение, совпавшие с набранным `typed` буквы.
fn row(item: &Item, typed: &str) -> Row {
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

impl View<Offer> for Open {
    fn view(&self, (): &(), _: &mut Reader) -> OfferView {
        let items = self.completing.items.iter();

        OfferView {
            path: self.completing.file.clone(),
            at: (self.completing.line, self.completing.start),
            rows: items.map(|item| row(item, &self.typed)).collect(),
            picked: self.list.picked(),
            top: self.list.top(),
            typed: self.typed.clone(),
            summary: self.summary.clone(),
        }
    }
}

impl View<Area> for Open {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            keys: Some(Keys {
                context: Context::Completion,
                text: false,
                passing: true,
            }),
            acts: ACTS,
            ..AreaView::plain(AreaKind::Overlay {
                dismiss: true,
                passes: true,
            })
        }
    }
}

impl View<Place> for Open {
    /// У начала слова и едет с текстом.
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        let view = View::<Offer>::view(self, &(), seen);

        place_list(&self.anchor(), &view, seen)
    }
}

/// Набранное слово: список стоит.
fn word(text: &str) -> bool {
    !text.is_empty() && (text.chars()).all(|sign| is_word(sign) || sign == '$')
}

/// Над списком окошко или меню: списку не стоять.
fn covered(cx: &Cx<Completion>) -> bool {
    cx.see::<Listed>(&()).is_some() || cx.see::<Dialog>(&AreaId::Modal).is_some()
}

impl Completion {
    /// Набор или стирание в тексте `path`: список сужается по набранному или снят, затем
    /// вопрос серверу; без языка - слова файла.
    fn typed(&mut self, path: &PathBuf, typed: Option<&str>, cx: &mut Cx<Self>) {
        let (seen, open) = (cx.seen(), self.open.get(&()));
        let (Some(text), Some(caret)) = (seen.see::<Text>(path), seen.see::<Caret>(path)) else {
            return self.close(cx);
        };
        if peeked(&seen) == Some(path) || caret.selection.is_some() || !text.supported {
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
            true => (self.open.get_mut(&(), cx))
                .filter(|open| open.completing.file == *path && open.completing.line == at.line)
                .map(|open| std::mem::take(&mut open.completing.items))
                .unwrap_or_default(),
            false => words::words(&text.snapshot, at.line, &prefix, &mut self.phrasing),
        };
        if self.offer(path, items, cx) && asking {
            let question = Question {
                path: path.clone(),
                revision: text.revision(),
                kind: Kind::Complete(at),
            };
            let path = path.clone();
            cx.ask::<Servers>(question, ASKED, move |reply| {
                CompletionMsg::Answered(path.clone(), reply)
            });
        }
    }

    /// Варианты `items` у слова перед курсором текста `path` и фразы кода перед ними; нет их -
    /// список свёрнут, вопрос остаётся. Под окошком или меню списка нет: `false`.
    fn offer(&mut self, path: &PathBuf, mut items: Vec<Item>, cx: &mut Cx<Self>) -> bool {
        let seen = cx.seen();
        let (Some(text), Some(caret)) = (seen.see::<Text>(path), seen.see::<Caret>(path)) else {
            return false;
        };
        let at = caret.cursor;
        let (before, start, prefix) = typing(&text.snapshot, at);
        narrow(&mut items, &prefix);
        let texts = seen.ids::<Text>().filter_map(|path| seen.see::<Text>(path));
        let texts: Vec<&Snapshot> = texts.map(|text| &text.snapshot).collect();
        let key = (path.clone(), text.revision(), at.line, prefix.clone());
        let found = words::phrases((&texts, path, at.line), &mut self.phrasing, key, &before);
        let items: Vec<Item> = found.into_iter().chain(items).collect();
        if covered(cx) {
            self.close(cx);

            return false;
        }
        if items.is_empty() {
            self.open.remove(&(), cx);

            return true;
        }
        let open = Open {
            revision: text.revision(),
            summary: summary(&items),
            completing: Completing {
                file: path.clone(),
                line: at.line,
                start,
                items,
            },
            typed: prefix,
            list: List::default(),
        };
        self.open.insert((), open, cx);

        true
    }

    /// Список снят, вопрос отменён.
    fn close(&mut self, cx: &mut Cx<Self>) {
        cx.cancel(ASKED);
        self.open.remove(&(), cx);
    }

    /// Ответ о вариантах у курсора текста `path`; о другом тексте - отброшен. Сервера нет или
    /// он не готов - слова файла.
    fn answered(&mut self, path: &PathBuf, told: Told, cx: &mut Cx<Self>) {
        let seen = cx.seen();
        let (Some(text), Some(caret)) = (seen.see::<Text>(path), seen.see::<Caret>(path)) else {
            return;
        };
        let items = match told {
            Told::Cached(said) | Told::Fresh(said) if said.revision == text.revision() => {
                let found = Arc::try_unwrap(said.found).unwrap_or_else(|found| (*found).clone());
                let Found::Completed(result) = found else {
                    return;
                };

                server::items(result)
            }
            Told::Refused(Why::NoServer | Why::NotReady) => {
                let (_, _, prefix) = typing(&text.snapshot, caret.cursor);

                words::words(
                    &text.snapshot,
                    caret.cursor.line,
                    &prefix,
                    &mut self.phrasing,
                )
            }
            _ => return,
        };
        self.offer(path, items, cx);
    }

    /// Вставка варианта `item`: список снят, правка - по номеру текста; текст поправлен мимо
    /// списка - ничего, правка сервера задевает слово - отказ.
    fn insert(&mut self, item: usize, cx: &mut Cx<Self>) {
        cx.cancel(ASKED);
        let Some(open) = self.open.remove(&(), cx) else {
            return;
        };
        let completing = &open.completing;
        let seen = cx.seen();
        let path = &completing.file;
        let (Some(text), Some(caret)) = (seen.see::<Text>(path), seen.see::<Caret>(path)) else {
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
            return cx.refuse(Label::CompletionClash);
        };
        let at = |offset| shifted(word, &put[..byte(&put, offset)]);
        let (from, to) = item.caret.unwrap_or((put.chars().count(), 0));
        let revision = text.revision();
        self.inserting = Some(Inserting {
            path: path.clone(),
            revision,
            places: (at(from), (to > from).then(|| at(to))),
        });
        cx.to(TextsMsg::Edit {
            path: path.clone(),
            revision,
            command: Command::Replace(all),
            reveal: false,
        });
    }

    /// Команда текста `path` исполнена: если это правка вставки, курсор - после вставленного
    /// или выделение.
    fn inserted(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(Inserting {
            path: of,
            revision,
            places: (from, to),
        }) = self.inserting.take()
        else {
            return;
        };
        let changes = cx.see::<Journal>(path).and_then(|it| it.since(revision));
        let first = changes.as_ref().and_then(|changes| changes.first());
        let Some(text) = cx.see::<Text>(path).filter(|_| of == *path) else {
            return;
        };
        if first.is_none_or(|change| change.from != revision) {
            return;
        }
        let revision = text.revision();
        let place = |cursor, select| TextsMsg::Edit {
            path: path.clone(),
            revision,
            command: Command::Place { cursor, select },
            reveal: !select,
        };
        cx.to(place(from, false));
        if let Some(to) = to {
            cx.to(place(to, true));
        }
    }

    fn act(&mut self, act: K, cx: &mut Cx<Self>) {
        let now = cx.now;
        let picked = match self.open.get_mut(&(), cx) {
            Some(open) => match open.list.step(act, open.rows(), false, |_| false) {
                Some(row) => return open.list.choose(row, open.rows(), now),
                None => open.list.picked(),
            },
            None => return,
        };
        match act {
            K::CompletionInsert => self.insert(picked, cx),
            K::CommonCancel => self.close(cx),
            _ => {}
        }
    }

    /// Список с нарисованным верхом в `now` и его место `rect` в окне.
    fn listed<R>(
        &self,
        (rect, now): (Rect, Instant),
        (look, seen): (&Look, &Seen),
        using: impl FnOnce(&PopupView, PopupPlace, Field) -> R,
    ) -> Option<R> {
        let (open, view) = (self.open.get(&())?, seen.see::<Offer>(&())?);
        let scrolled = open.list.drawn(now);

        lay_list(
            (&open.anchor(), view),
            (rect, scrolled),
            (look, seen),
            using,
        )
    }
}

impl Component for Completion {
    const PART: Part = Part::Completion;
    const WATCHES: &'static [Family] = &[Family::Text, Family::Listed, Family::Dialog];
    type Msg = CompletionMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: CompletionMsg, cx: &mut Cx<Self>) {
        let CompletionMsg::Answered(path, reply) = msg;
        if let Reply::Answered(told) = reply {
            self.answered(&path, told, cx);
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        let Event::Texts(TextsEvent::Ran { path, did, .. }) = event else {
            return;
        };
        self.inserted(path, cx);
        match did {
            Did::Typed(typed) => self.typed(path, Some(typed), cx),
            Did::Erased => self.typed(path, None, cx),
            Did::Other => {}
        }
    }

    /// Текст списка закрыт, над списком окошко или меню - список снят.
    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        let Some(open) = self.open.get(&()) else {
            return;
        };
        let gone = match key {
            KeyRef::Text(path) => *path == open.completing.file && cx.see::<Text>(path).is_none(),
            KeyRef::Listed(()) | KeyRef::Dialog(AreaId::Modal) => covered(cx),
            _ => false,
        };
        if gone {
            self.close(cx);
        }
    }

    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let line = cx.look().line();
        match input {
            Input::Act(act, _) => self.act(act, cx),
            // Слово и Backspace сужают список, прочее его снимает.
            Input::Passed { act, text } => {
                if act != Some(K::EditBackspace) && !text.as_deref().is_some_and(word) {
                    self.close(cx);
                }
            }
            Input::Close => self.close(cx),
            Input::Wheel { delta, phase, .. } => {
                let now = cx.now;
                if let Some(open) = self.open.get_mut(&(), cx) {
                    let rows = open.rows();
                    open.list.wheel((delta, phase), line as f64, rows, now);
                }
            }
            Input::Pointer {
                button: Button::Left,
                source: Source::Row(row),
                ..
            } => self.insert(row, cx),
            _ => {}
        }
    }

    /// Короткий список колесом не листается: оно - тексту.
    fn under(&self, area: &AreaId, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        let under = self.spot(area, at, now, seen)?;
        let long =
            (self.open.get(&())).is_some_and(|open| open.completing.items.len() > POPUP_ROWS);

        Some(if long { under } else { under.rolls_text() })
    }

    fn paint(
        &self,
        _: &AreaId,
        rect: Rect,
        now: Instant,
        look: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        let hot = seen.see::<Hot>(&()).and_then(|hot| hot.over.as_ref());
        let lit = hot.and_then(|(over, source)| match source {
            Source::Row(row) if *over == LIST => Some(PopupSpot::Row(*row)),
            _ => None,
        });
        let fonts = seen.fonts();
        let mut pen = Pen { out, look, fonts };
        self.listed((rect, now), (look, seen), |list, place, room| {
            pen.part(room, |pen| place.paint(pen, list, lit));
        });
    }

    fn next_deadline(&self, now: Instant, _: &Seen) -> Option<Due> {
        let at = self.open.get(&())?.list.due(now)?;

        Some(Due {
            at,
            frames: Frames::Until,
            why: GLIDE_DEADLINE,
        })
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Completion::default();
    }
}
