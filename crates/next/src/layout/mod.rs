//! Раскладка окна: корень, рамка и места детей корня.

pub mod msg;
mod title;
pub mod view;

use std::{sync::Arc, time::Instant};

use pepe_ui::{
    draw::{self, Display, Item, Look},
    paint::{self, Button, Heading},
    picture::Picture,
};

use crate::exec::{
    Component, Cx, Family, Part, Reader, Seen, Tracked, View, feeds,
    input::{Act, Cursor, Source, Under},
    view::{
        Area, AreaId, AreaKind, AreaRef, AreaView, EDITOR, Place, PlaceId, PlaceView, Point,
        Project, ROOT, Rect, Wants, Window,
    },
};
use crate::{
    panes::view::{Shown, islands},
    status::view::STATUS,
};
use msg::LayoutMsg;
use title::Head;
use view::{EDGES, FRAME, Favicon, FaviconView, PROMPT};

/// Ширина панели файлов до масштабирования.
const PANEL: f32 = 272.0;

/// Значок приложения.
struct Icon(Arc<Picture>);

/// Своя область.
struct Zone {
    view: AreaView,
}

/// Место ребёнка корня.
struct Slot;

pub struct Layout {
    favicon: Tracked<Icon>,
    zones: Tracked<Zone>,
    slots: Tracked<Slot>,
}

feeds! { Layout {
    favicon: Icon[id: ()] => { Favicon(id) }
    zones: Zone[id: AreaId] => { Area(AreaRef { part: Part::Layout, area: id }) }
    slots: Slot[id: AreaRef] => { Place(PlaceId { area: id, by: ROOT }) }
} }

impl View<Favicon> for Icon {
    fn view(&self, (): &(), _: &mut Reader) -> FaviconView {
        FaviconView(Arc::clone(&self.0))
    }
}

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
        let scale = seen.look().scale;
        let (width, height) = (window.width, window.height);
        let head = paint::title_height(scale.ui) as f64;
        let line = seen.see::<Wants>(&PROMPT).copied().unwrap_or(0.0);
        let (_, (left, room)) = paint::room(width as usize, scale.ui, PANEL);
        let (left, room) = (left as f64, room as f64);
        let status = (scale.size(paint::STATUS) as f64).min((height - head).max(0.0));
        // Между заголовком и строкой статуса.
        let middle = (height - head - status).max(0.0);
        let rect = match area {
            area if *area == ROOT => Rect::new(0.0, 0.0, width, height),
            area if *area == FRAME => Rect::new(0.0, 0.0, width, head),
            area if *area == PROMPT => Rect::new(left, head, room, line),
            area if *area == STATUS => Rect::new(0.0, height - status, width, status),
            area if *area == EDGES => Rect::new(0.0, head, width, middle),
            _ => Rect::new(left, head + line, room, (middle - line).max(0.0)),
        };

        rect.into()
    }
}

impl Default for Layout {
    fn default() -> Self {
        let root = AreaView::plain(AreaKind::Pane);
        let frame = AreaView::plain(AreaKind::Frame);
        let edges = AreaView::plain(AreaKind::Cover);

        Layout {
            zones: Tracked::starting([
                (AreaId::Root, Zone { view: root }),
                (AreaId::Frame, Zone { view: frame }),
                (AreaId::Edges, Zone { view: edges }),
            ]),
            favicon: Tracked::default(),
            slots: Tracked::starting(
                [ROOT, FRAME, PROMPT, EDITOR, EDGES, STATUS].map(|area| (area, Slot)),
            ),
        }
    }
}

impl Component for Layout {
    const PART: Part = Part::Layout;
    const WATCHES: &'static [Family] = &[];
    type Msg = LayoutMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: LayoutMsg, cx: &mut Cx<Self>) {
        let LayoutMsg::Favicon(picture) = msg;
        self.favicon.insert((), Icon(picture.into()), cx);
    }

    fn under(&self, area: &AreaId, at: Point, _: Instant, seen: &Seen) -> Under {
        let button = |act, source| Under {
            act,
            source,
            cursor: Cursor::Hand,
            menu: None,
        };
        let AreaId::Frame = area else {
            return Under::default();
        };
        let name = project(seen);
        let Some(head) = head(&name, seen) else {
            return Under::default();
        };
        match head.under((at.x as f32, at.y as f32)) {
            Some(Button::Project) => button(Some(Act::MainMenu), Source::MenuButton),
            Some(Button::Close) => button(Some(Act::Quit), Source::CloseButton),
            Some(_) => button(None, Under::default().source),
            None => Under::default(),
        }
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        _: Instant,
        look: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        let theme = &look.theme;
        match area {
            AreaId::Root => {
                let draw::Area { width, height, .. } = rect.area();
                out.fill((0.0, width as f32), 0, height, theme.chrome);
                for sheet in sheets(seen) {
                    let edges = (sheet.left as f32, (sheet.left + sheet.width) as f32);
                    out.fill(edges, sheet.top as i32, sheet.height, theme.background);
                }
            }
            AreaId::Frame => {
                let name = project(seen);
                if let Some(head) = head(&name, seen) {
                    let icon = self.favicon.get(&());
                    head.paint(icon.map(|icon| &*icon.0), out);
                }
            }
            // Нижние углы листов скруглены рамой.
            AreaId::Edges => {
                let radius = paint::SHEET_RADIUS * look.scale.ui;
                for sheet in sheets(seen) {
                    let (left, right) = (sheet.left as f32, (sheet.left + sheet.width) as f32);
                    let bottom = (sheet.top + sheet.height) as f32 - radius;
                    for (x, across) in [(left + radius, -1.0), (right - radius, 1.0)] {
                        out.push(Item::Fillet {
                            center: (x, bottom),
                            radius,
                            toward: (across, 1.0),
                            color: theme.chrome,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    /// Значок приложения остаётся: второй раз его не прочтут.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Layout {
            favicon: std::mem::take(&mut self.favicon),
            ..Layout::default()
        };
    }
}

/// Имя открытого проекта.
fn project(seen: &Seen) -> String {
    let name = seen.see::<Project>(&()).and_then(|root| root.file_name());

    name.map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Заголовок с именем проекта `project`; окна нет - нет и его.
fn head<'a>(project: &'a str, seen: &Seen<'a>) -> Option<Head<'a>> {
    let (_, place) = seen.place(&FRAME)?;

    Some(Head {
        heading: Heading {
            project,
            branch: "",
            checkout: true,
        },
        maximized: seen.see::<Window>(&())?.maximized,
        area: place.rect.area(),
        look: seen.look(),
        fonts: seen.fonts(),
    })
}

/// Листы редактора: по листу на панель.
fn sheets(seen: &Seen) -> Vec<draw::Area> {
    let Some((_, place)) = seen.place(&EDITOR) else {
        return Vec::new();
    };
    let islands = islands(place.rect.area(), seen.see::<Shown>(&()), seen.look().scale);

    islands.into_iter().flatten().map(|it| it.sheet).collect()
}
