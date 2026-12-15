//! Подсказка о слове под указателем.

pub mod msg;
pub mod view;

use std::{path::PathBuf, time::Instant};

use crate::{
    exec::{
        Component, Cx, Display, Event, Family, KeyRef, Part, Reader, Seen, Tracked, View, feeds,
        view::{Area, AreaId, AreaKind, AreaRef, AreaView, EDITOR, Place, ROOT, Rect},
        work::Answer,
    },
    follow,
    panes::text_area,
    servers,
    texts::{
        msg::TextsEvent,
        view::{Journal, Text, Viewport},
    },
};
use msg::{HintsMsg, Word};
use view::{Hover, HoverView};

/// Место вопроса о слове.
const ASKED: &str = "слово под указателем";

#[derive(Default)]
pub struct Hints {
    /// Слово под указателем.
    word: Option<Word>,
    tip: Tracked<Tip>,
}

struct Tip {
    view: HoverView,
}

feeds! { Hints {
    tip: Tip[id: ()] => {
        Hover(id),
        Area(AreaRef { part: Part::Hints, area: AreaId::Tip }),
        Place((Part::Hints, AreaRef { part: Part::Hints, area: AreaId::Tip })),
    }
} }

impl View<Hover> for Tip {
    fn view(&self, (): &(), _: &mut Reader) -> HoverView {
        self.view.clone()
    }
}

impl View<Area> for Tip {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView::plain(ROOT, AreaKind::Tip)
    }
}

impl View<Place> for Tip {
    /// Под словом, пока оно видно.
    fn view(&self, (): &(), seen: &mut Reader) -> Rect {
        let path = &self.view.path;
        let area = seen.see::<Place>(&(EDITOR.part, text_area(path.clone())));
        let row = seen
            .see::<Viewport>(path)
            .and_then(|it| Some((it, it.find(self.view.at)?)));
        let Some((area, (viewport, (row, column)))) = area.zip(row) else {
            return Rect::default();
        };
        let fonts = seen.fonts();
        let (x, y) = (
            column as f64 - viewport.left,
            row as f64 + 1.0 - viewport.top.fract(),
        );
        let width = self.view.text.chars().count() as f64 * fonts.cell;

        Rect::new(
            area.x + x * fonts.cell,
            area.y + y * fonts.line,
            width,
            fonts.line,
        )
    }
}

impl Hints {
    /// Слово под указателем другое: подсказка прежнего снята, о новом - вопрос.
    fn point(&mut self, at: Option<&(PathBuf, (usize, usize))>, cx: &mut Cx<Self>) {
        let word = at.and_then(|(path, (line, column))| {
            let text = cx.see::<Text>(path)?;
            let (start, _) = text.snapshot.word_at(*line, *column)?;
            let (path, revision) = (path.clone(), text.revision());

            Some(Word {
                path,
                revision,
                line: *line,
                column: start,
            })
        });
        if word == self.word {
            return;
        }
        self.clear(cx);
        self.word.clone_from(&word);
        let Some(word) = word else {
            return;
        };
        let at = (word.line, word.column);
        if let Some((query, key)) = servers::view::hover(&cx.seen(), &word.path, at) {
            let reply = move |answer| HintsMsg::Answered(word.clone(), answer);
            cx.query_cached(query.at(ASKED), key, reply);
        }
    }

    fn clear(&mut self, cx: &mut Cx<Self>) {
        cx.cancel(ASKED);
        self.word = None;
        self.tip.remove(&(), cx);
    }
}

impl Component for Hints {
    const PART: Part = Part::Hints;
    const WATCHES: &'static [Family] = &[Family::Text, Family::Viewport];
    type Msg = HintsMsg;
    type Event = crate::exec::Never;

    /// Ответ о слове; текст с вопроса сменился - место сдвинуто по журналу.
    fn handle(&mut self, msg: HintsMsg, cx: &mut Cx<Self>) {
        let HintsMsg::Answered(word, Answer::Cached(reply) | Answer::Fresh(reply)) = msg else {
            return;
        };
        let moves = cx
            .see::<Journal>(&word.path)
            .and_then(|it| it.since(word.revision));
        let at = moves.and_then(|moves| follow::moved((word.line, word.column), &moves));
        match at.zip(reply.0) {
            Some((at, text)) => {
                let view = HoverView {
                    path: word.path,
                    at,
                    text,
                };
                self.tip.insert((), Tip { view }, cx);
            }
            None => _ = self.tip.remove(&(), cx),
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        if let Event::Texts(TextsEvent::Pointed(at)) = event {
            self.point(at.as_ref(), cx);
        }
    }

    /// Правка, прокрутка и закрытие снимают показанную подсказку; вопрос ждёт ответа, пока
    /// файл открыт.
    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        let (KeyRef::Text(path) | KeyRef::Viewport(path)) = key else {
            return;
        };
        let closed = cx.see::<Text>(path).is_none();
        if closed && self.word.as_ref().is_some_and(|word| word.path == *path) {
            self.clear(cx);
        }
        if self.tip.get(&()).is_some_and(|tip| tip.view.path == *path) {
            self.tip.remove(&(), cx);
            self.word = None;
        }
    }

    fn paint(&self, _: &AreaId, _: Instant, seen: &Seen, out: &mut Display) {
        let area = AreaRef::new(Part::Hints, AreaId::Tip);
        if let Some((place, tip)) = seen.place(&area).zip(self.tip.get(&())) {
            out.push((*place, tip.view.text.clone()));
        }
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Hints::default();
    }
}
