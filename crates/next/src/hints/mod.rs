//! Подсказка о слове под указателем.

pub mod msg;
pub mod view;

use std::{path::PathBuf, time::Instant};

use crate::{
    exec::{
        Component, Cx, Display, Event, Family, KeyRef, Part, Reader, Reply, Seen, Tracked, View,
        feeds,
        view::{Area, AreaId, AreaKind, AreaRef, AreaView, Place, PlaceId, PlaceView, Rect},
        work::{Answer, Slot},
    },
    follow,
    servers::{
        Servers,
        msg::{Kind, Question},
    },
    texts::{
        msg::TextsEvent,
        view::{Journal, Text, Viewport, beneath},
    },
};
use msg::{HintsMsg, Word};
use view::{Hover, HoverView};

/// Место вопроса о слове.
const ASKED: Slot = Slot::new("слово под указателем");

const TIP: AreaRef = AreaRef {
    part: Part::Hints,
    area: AreaId::Tip,
};

#[derive(Default)]
pub struct Hints {
    /// Слово под указателем.
    word: Option<Word>,
    tip: Tracked<Tip>,
}

struct Tip {
    view: HoverView,
    /// Ревизия текста и версия видимого, при которых подсказка показана.
    shown: (Option<u64>, Option<u64>),
}

/// Нынешние ревизия текста и версия видимого файла `path`.
fn current(path: &PathBuf, cx: &Cx<Hints>) -> (Option<u64>, Option<u64>) {
    let revision = cx.see::<Text>(path).map(|text| text.revision());

    (revision, cx.seen().version::<Viewport>(path))
}

feeds! { Hints {
    tip: Tip[id: ()] => {
        Hover(id),
        Area(TIP),
        Place(PlaceId { area: TIP, by: TIP }),
    }
} }

impl View<Hover> for Tip {
    fn view(&self, (): &(), _: &mut Reader) -> HoverView {
        self.view.clone()
    }
}

impl View<Area> for Tip {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView::plain(AreaKind::Tip)
    }
}

impl View<Place> for Tip {
    /// Под словом, пока оно видно. Прокрутка подсказку снимает: с текстом она не едет.
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        let Some((at, _)) = beneath(&self.view.path, self.view.at, seen) else {
            return PlaceView::default();
        };
        let fonts = seen.fonts();
        let width = self.view.text.chars().count() as f64 * fonts.cell;

        Rect::new(at.x, at.y, width, fonts.line).into()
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
        let Some(word) = word else {
            return self.clear(cx);
        };
        self.tip.remove(&(), cx);
        self.word = Some(word.clone());
        let question = Question {
            path: word.path.clone(),
            revision: word.revision,
            kind: Kind::Hover((word.line, word.column)),
        };
        cx.ask::<Servers>(question, ASKED, move |answer| {
            HintsMsg::Answered(word.clone(), answer)
        });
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
        let HintsMsg::Answered(word, Reply::Answered(answer)) = msg else {
            return;
        };
        let (Answer::Cached(reply) | Answer::Fresh(reply)) = answer else {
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
                let shown = current(&view.path, cx);
                self.tip.insert((), Tip { view, shown }, cx);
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
        let now = current(path, cx);
        if now.0.is_none() && self.word.as_ref().is_some_and(|word| word.path == *path) {
            self.clear(cx);
        }
        let stale = |tip: &Tip| tip.view.path == *path && tip.shown != now;
        if self.tip.get(&()).is_some_and(stale) {
            self.tip.remove(&(), cx);
            self.word = None;
        }
    }

    fn paint(&self, _: &AreaId, rect: Rect, _: Instant, _: &Seen, out: &mut Display) {
        if let Some(tip) = self.tip.get(&()) {
            out.push((rect, tip.view.text.clone()));
        }
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Hints::default();
    }
}
