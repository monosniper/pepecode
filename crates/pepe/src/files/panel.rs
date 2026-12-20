//! Панель файлов и полоска вместо спрятанной: что на месте дерева, шапка, подвал.

use pepe_ui::{
    draw::base::{Head, HeadSpot, footer_height},
    draw::{
        self,
        pen::{HeadPlace, Pen, rail_buttons, setup_button},
    },
    keys::Act as K,
    text::{Text, t},
};

use super::view::{Listing, PANEL, RAIL, Segment, SegmentView, TREE, listing};
use crate::exec::{
    Part, Reader, Seen, View,
    input::{Act, Cursor, Source, Tip, TipText, Under},
    view::{Area, AreaKind, AreaRef, AreaView, Place, PlaceView, Point, Rect},
};

/// Списки на месте дерева, открытый последним - последний.
#[derive(Debug, Default)]
pub(super) struct Panel {
    pub(super) lists: Vec<Part>,
}

/// Дерево или список в панели.
pub(super) struct Slot;

pub(super) struct Rail;

impl View<Area> for Panel {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            active: Some(self.lists.last().map_or(TREE, |part| listing(*part))),
            deaf_under_menu: true,
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}

impl View<Area> for Rail {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            deaf_under_menu: true,
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}

impl View<Place> for Slot {
    /// Место между шапкой и подвалом - у выбранного в панели.
    fn view(&self, area: &AreaRef, seen: &mut Reader) -> PlaceView {
        let active = seen.see::<Area>(&PANEL).and_then(|it| it.active.as_ref());
        let panel = seen.place(&PANEL).filter(|_| active == Some(area));
        let side = footer_height(seen.look().scale.ui) as f64;

        panel.map_or(PlaceView::default(), |(_, place)| {
            let Rect {
                x,
                y,
                width,
                height,
            } = place.rect;

            Rect::new(x, y + side, width, (height - 2.0 * side).max(0.0)).into()
        })
    }
}

/// Сегмент владельца без списка; при показанном списке его нет.
pub(super) fn segment<'a>(lists: &[Part], seen: &Seen<'a>) -> Option<&'a SegmentView> {
    if !lists.is_empty() {
        return None;
    }

    seen.ids::<Segment>()
        .find_map(|part| seen.see::<Segment>(part))
}

/// Сегменты шапки: дерево и показанный список или сегмент без списка.
fn segments(lists: &[Part], seen: &Seen) -> Vec<(String, Option<usize>)> {
    let list = lists.last().and_then(|part| seen.see::<Listing>(part));
    let list = list.map(|it| (it.label, it.count));
    let list = list.or_else(|| segment(lists, seen).map(|it| (it.label, it.count)));
    let list = list.map(|(label, count)| (t(label).to_owned(), Some(count)));

    [(t(Text::Files).to_owned(), None)]
        .into_iter()
        .chain(list)
        .collect()
}

impl Panel {
    /// Вызывает `work` с шапкой: кнопка нового файла - над деревом.
    fn head<R>(&self, seen: &Seen, work: impl FnOnce(&Head) -> R) -> R {
        let segments = segments(&self.lists, seen);

        work(&Head {
            segments: &segments,
            on: usize::from(!self.lists.is_empty()),
            add: segments.len() == 1,
        })
    }

    /// Место кнопки шапки `spot` в окне.
    pub(super) fn button(&self, spot: HeadSpot, seen: &Seen) -> Option<Rect> {
        let panel = seen.place(&PANEL)?.1.rect;
        let by = (seen.look(), seen.fonts());
        let place = self.head(seen, |head| HeadPlace::new(by, panel.width as usize, head));

        Some(within(panel, place.rect(spot)?))
    }

    pub(super) fn under(&self, at: Point, seen: &Seen) -> Option<Under> {
        let panel = seen.place(&PANEL)?.1.rect;
        let by = (seen.look(), seen.fonts());
        let point = (at.x - panel.x, at.y - panel.y);
        if setup_button(by, panel.area()).contains(point) {
            return Some(setup(None));
        }
        let place = self.head(seen, |head| HeadPlace::new(by, panel.width as usize, head));
        let Some(spot) = place.under(point) else {
            return Some(Under::default());
        };

        Some(match spot {
            HeadSpot::Add => hand(Some(Act::Menu), Source::Head(spot)),
            _ => hand(None, Source::Head(spot)),
        })
    }

    pub(super) fn paint(&self, panel: draw::Area, seen: &Seen, pen: &mut Pen) {
        let hot = seen.hot(&PANEL);
        let lit = match hot {
            Some(Source::Head(spot)) => Some(spot),
            _ => None,
        };
        pen.part(panel, |pen| {
            self.head(seen, |head| pen.files_head(panel.width, head, lit));
            pen.files_footer(panel, hot == Some(Source::Footer));
        });
    }
}

fn within(area: Rect, rect: draw::Rect) -> Rect {
    Rect::new(
        area.x + f64::from(rect.left),
        area.y + f64::from(rect.top),
        rect.width.into(),
        rect.height as f64,
    )
}

fn hand(act: Option<Act>, source: Source) -> Under {
    Under {
        act,
        source,
        cursor: Cursor::Pointer,
        ..Under::default()
    }
}

/// Кнопка настроек.
fn setup(tip: Option<Tip>) -> Under {
    Under {
        tip,
        ..hand(Some(Act::Key(K::SettingsOpen)), Source::Footer)
    }
}

impl Rail {
    /// Место полоски, считая от её угла.
    fn inside(rail: Rect) -> draw::Area {
        draw::Area {
            left: 0,
            top: 0,
            ..rail.area()
        }
    }

    pub(super) fn under(at: Point, seen: &Seen) -> Option<Under> {
        let rail = seen.place(&RAIL)?.1.rect;
        let buttons = rail_buttons(seen.look(), Self::inside(rail));
        let point = (at.x - rail.x, at.y - rail.y);
        let Some(index) = buttons.iter().position(|rect| rect.contains(point)) else {
            return Some(Under::default());
        };
        let tip = |name, act| Tip {
            text: TipText::Button {
                name: t(name),
                act: Some(act),
            },
            spot: within(rail, buttons[index]),
        };

        Some(match index {
            0 => Under {
                tip: Some(tip(Text::Files, K::PanelFiles)),
                ..hand(Some(Act::Key(K::PanelFiles)), Source::Rail)
            },
            _ => setup(Some(tip(Text::Settings, K::SettingsOpen))),
        })
    }

    pub(super) fn paint(rail: Rect, seen: &Seen, pen: &mut Pen) {
        let lit = match seen.hot(&RAIL) {
            Some(Source::Rail) => Some(0),
            Some(Source::Footer) => Some(1),
            _ => None,
        };
        pen.part(rail.area(), |pen| pen.files_rail(Self::inside(rail), lit));
    }
}
