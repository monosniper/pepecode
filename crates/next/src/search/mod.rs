//! Строка поиска над редактором.

pub mod msg;
pub mod view;

use std::time::Instant;

use crate::{
    exec::{
        Component, Cx, Display, Family, Part, Reader, Seen, Tracked, View, feeds,
        input::{Act, Context, Cursor, Input, Under},
        view::{Area, AreaId, AreaKind, AreaRef, AreaView, Keys, Origin, Point, ROOT, Wants},
    },
    layout::PROMPT,
};
use msg::SearchMsg;
use view::{Kind, Prompt, PromptView};

struct Line {
    kind: Kind,
    text: String,
    origin: Origin,
}

#[derive(Default)]
pub struct Search {
    line: Tracked<Line>,
}

feeds! { Search {
    line: Line[id: ()] => {
        Prompt(id),
        Area(AreaRef { part: Part::Search, area: AreaId::Prompt }),
        Wants(AreaRef { part: Part::Search, area: AreaId::Prompt }),
    }
} }

impl View<Prompt> for Line {
    fn view(&self, (): &(), _: &mut Reader) -> PromptView {
        PromptView {
            kind: self.kind,
            text: self.text.clone(),
        }
    }
}

impl View<Area> for Line {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            origin: Some(self.origin.clone()),
            keys: Some(Keys {
                context: Context::Prompt,
                text: true,
            }),
            take: true,
            acts: &[Act::Cancel, Act::Backspace, Act::Find],
            ..AreaView::plain(ROOT, AreaKind::Line)
        }
    }
}

impl View<Wants> for Line {
    fn view(&self, (): &(), seen: &mut Reader) -> f64 {
        seen.fonts().line
    }
}

impl Search {
    fn open(&mut self, kind: Kind, origin: Origin, cx: &mut Cx<Self>) {
        match self.line.get(&()) {
            Some(line) if line.kind == kind => cx.focus(PROMPT),
            _ => {
                _ = self.line.insert(
                    (),
                    Line {
                        kind,
                        text: String::new(),
                        origin,
                    },
                    cx,
                )
            }
        }
    }
}

impl Component for Search {
    const PART: Part = Part::Search;
    const WATCHES: &'static [Family] = &[];
    type Msg = SearchMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: SearchMsg, cx: &mut Cx<Self>) {
        match msg {
            SearchMsg::Find(origin) => self.open(Kind::Find, origin, cx),
            SearchMsg::File(origin) => self.open(Kind::File, origin, cx),
        }
    }

    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Text(text) => {
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.text.push_str(&text);
                }
            }
            Input::Act(Act::Backspace, _) => {
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.text.pop();
                }
            }
            Input::Act(Act::Cancel | Act::Find, _) | Input::Close => {
                self.line.remove(&(), cx);
            }
            _ => {}
        }
    }

    fn under(&self, _: &AreaId, _: Point, _: Instant, _: &Seen) -> Under {
        Under {
            cursor: Cursor::Text,
            ..Under::default()
        }
    }

    fn paint(&self, _: &AreaId, _: Instant, seen: &Seen, out: &mut Display) {
        if let Some((place, line)) = seen.place(&PROMPT).zip(self.line.get(&())) {
            out.push((*place, line.text.clone()));
        }
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Search::default();
    }
}
