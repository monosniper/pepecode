//! Подсказка о слове под указателем.

pub mod msg;
pub mod view;

use std::{path::PathBuf, time::Instant};

use lsp_types::{HoverContents, MarkedString};
use pepe_core::Cursor;
use pepe_ui::draw::{Display, Face, Look};

use crate::{
    exec::{
        Action, Component, Cx, Event, ExecEvent, Family, KeyRef, Part, Reader, Reply, Seen,
        Tracked, View, feeds,
        view::{Area, AreaId, AreaKind, AreaRef, AreaView, Place, PlaceId, PlaceView, Rect},
        work::Slot,
    },
    servers::{
        Servers,
        msg::{Kind, Question, Told},
    },
    texts::{
        msg::TextsEvent,
        view::{Beneath, Text, Viewport, beneath},
    },
    world::Found,
};
use msg::{HintsMsg, Word};
use view::{Hover, HoverView};

/// Место вопроса о слове.
const ASKED: Slot = Slot::new("hover");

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
        let Some(Beneath::Seen(at, _)) = beneath(&self.view.path, self.view.at, seen) else {
            return PlaceView::default();
        };
        let look = seen.look();
        let width = seen.fonts().width(Face::Code, &self.view.text, look.scale);

        Rect::new(at.x, at.y, width.into(), look.line() as f64).into()
    }
}

/// Текст подсказки: разметка, строка или строки подряд.
fn told(found: &Found) -> Option<String> {
    let part = |marked: &MarkedString| match marked {
        MarkedString::String(text) => text.clone(),
        MarkedString::LanguageString(code) => code.value.clone(),
    };
    let Found::Info(Some(hover)) = found else {
        return None;
    };

    Some(match &hover.contents {
        HoverContents::Markup(markup) => markup.value.clone(),
        HoverContents::Scalar(marked) => part(marked),
        HoverContents::Array(parts) => parts.iter().map(part).collect::<Vec<_>>().join("\n\n"),
    })
}

impl Hints {
    /// Слово под указателем другое: подсказка прежнего снята, о новом - вопрос.
    fn point(&mut self, at: Option<&(PathBuf, (usize, usize))>, cx: &mut Cx<Self>) {
        let word = at.and_then(|(path, (line, column))| {
            let text = cx.see::<Text>(path)?;
            let (start, _) = text.snapshot.word_at(*line, *column)?;
            Some(Word {
                path: path.clone(),
                revision: text.revision(),
                viewport: cx.seen().version::<Viewport>(path),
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
            kind: Kind::Info(Cursor {
                line: word.line,
                column: word.column,
            }),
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

    /// Ответ - только о слове, которое сейчас под указателем.
    fn handle(&mut self, msg: HintsMsg, cx: &mut Cx<Self>) {
        let HintsMsg::Answered(word, answer) = msg;
        let Reply::Answered(Told::Cached(said) | Told::Fresh(said)) = answer else {
            return;
        };
        if self.word.as_ref() != Some(&word) {
            return;
        }
        match told(&said.found) {
            Some(text) => {
                let (path, at) = (word.path, (word.line, word.column));
                let view = HoverView { path, at, text };
                self.tip.insert((), Tip { view }, cx);
            }
            None => _ = self.tip.remove(&(), cx),
        }
    }

    /// Клавиша снимает и подсказку, и вопрос.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Texts(TextsEvent::Pointed(at)) => self.point(at.as_ref(), cx),
            Event::Exec(ExecEvent::Acted(Action::Key)) => self.clear(cx),
            _ => {}
        }
    }

    /// Правка, прокрутка и закрытие снимают и подсказку, и вопрос.
    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        let (KeyRef::Text(path) | KeyRef::Viewport(path)) = key else {
            return;
        };
        let revision = cx.see::<Text>(path).map(|text| text.revision());
        let viewport = cx.seen().version::<Viewport>(path);
        let stale = |word: &Word| {
            word.path == *path && (Some(word.revision), word.viewport) != (revision, viewport)
        };
        if self.word.as_ref().is_some_and(stale) {
            self.clear(cx);
        }
    }

    fn paint(
        &self,
        _: &AreaId,
        rect: Rect,
        _: Instant,
        look: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        if let Some(tip) = self.tip.get(&()) {
            let line = seen.fonts().lay(Face::Code, &tip.view.text, look.scale);
            out.part(rect.area(), |out| {
                out.fill(
                    (0.0, rect.width as f32),
                    0,
                    rect.area().height,
                    look.theme.raised,
                );
                out.text(&line, (0.0, 0), look.theme.text);
            });
        }
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Hints::default();
    }
}
