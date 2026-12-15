//! Раскладка окна: корень, рамка и места детей корня.

pub mod msg;

use std::time::Instant;

use crate::exec::{
    Component, Cx, Family, Part, Reader, Seen, Tracked, View, feeds,
    input::{Act, Cursor, Source, Under},
    view::{
        Area, AreaId, AreaKind, AreaRef, AreaView, EDITOR, Place, PlaceId, PlaceView, Point, ROOT,
        Rect, Wants, Window,
    },
};
use msg::LayoutMsg;

/// Ширина кнопки рамки.
const BUTTON: f64 = 40.0;

pub const FRAME: AreaRef = AreaRef {
    part: Part::Layout,
    area: AreaId::Frame,
};
pub const PROMPT: AreaRef = AreaRef {
    part: Part::Search,
    area: AreaId::Prompt,
};

/// Своя область.
struct Zone {
    view: AreaView,
}

/// Место ребёнка корня.
struct Slot;

pub struct Layout {
    zones: Tracked<Zone>,
    slots: Tracked<Slot>,
}

feeds! { Layout {
    zones: Zone[id: AreaId] => { Area(AreaRef { part: Part::Layout, area: id }) }
    slots: Slot[id: AreaRef] => { Place(PlaceId { area: id, by: ROOT }) }
} }

impl View<Area> for Zone {
    fn view(&self, _: &AreaId, _: &mut Reader) -> AreaView {
        self.view.clone()
    }
}

impl View<Place> for Slot {
    fn view(&self, area: &AreaRef, seen: &mut Reader) -> PlaceView {
        let Some(window) = seen.see::<Window>(&()) else {
            return PlaceView::default();
        };
        let (width, head) = (window.width, seen.fonts().line);
        let line = seen.see::<Wants>(&PROMPT).copied().unwrap_or(0.0);
        let rect = match area {
            area if *area == ROOT => Rect::new(0.0, 0.0, width, window.height),
            area if *area == FRAME => Rect::new(0.0, 0.0, width, head),
            area if *area == PROMPT => Rect::new(0.0, head, width, line),
            _ => Rect::new(0.0, head + line, width, window.height - head - line),
        };

        rect.into()
    }
}

impl Default for Layout {
    fn default() -> Self {
        let root = AreaView::plain(AreaKind::Pane);
        let frame = AreaView::plain(AreaKind::Frame);

        Layout {
            zones: Tracked::starting([
                (AreaId::Root, Zone { view: root }),
                (AreaId::Frame, Zone { view: frame }),
            ]),
            slots: Tracked::starting([ROOT, FRAME, PROMPT, EDITOR].map(|area| (area, Slot))),
        }
    }
}

impl Component for Layout {
    const PART: Part = Part::Layout;
    const WATCHES: &'static [Family] = &[];
    type Msg = LayoutMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: LayoutMsg, _: &mut Cx<Self>) {
        match msg {}
    }

    fn under(&self, area: &AreaId, at: Point, _: Instant, seen: &Seen) -> Under {
        let width = seen.see::<Window>(&()).map_or(0.0, |window| window.width);
        let button = |act, source| Under {
            act: Some(act),
            source,
            cursor: Cursor::Hand,
            menu: None,
        };
        match area {
            AreaId::Frame if at.x < BUTTON => button(Act::MainMenu, Source::MenuButton),
            AreaId::Frame if at.x >= width - BUTTON => button(Act::Quit, Source::CloseButton),
            _ => Under::default(),
        }
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Layout::default();
    }
}
