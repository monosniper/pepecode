//! Раскладка окна: корень, рамка и места детей корня.

pub mod msg;
mod title;
pub mod view;

use std::{sync::Arc, time::Instant};

use pepe_ui::{
    draw::{self, Chip, Display, Face, Item, Look, splitter},
    paint::{self, BorderDrag, Button, Heading},
    picture::Picture,
    text::Phrase,
};

use crate::exec::{
    Component, Cx, Family, Part, Reader, Seen, Tracked, View, WindowOp, feeds,
    input::{Act, Button as Finger, Cursor, Grab, Input, ResizeDirection, Source, TipText, Under},
    view::{
        Area, AreaId, AreaKind, AreaRef, AreaView, EDITOR, Place, PlaceId, PlaceView, Point,
        Project, ROOT, Rect, Tip, Wants, Window,
    },
};
use crate::{
    panes::view::{Shown, islands},
    status::view::STATUS,
};
use msg::LayoutMsg;
use title::Head;
use view::{EDGES, FRAME, Favicon, FaviconView, LABEL, PROMPT, RIM, Split, SplitView};

/// Ширина панели файлов до масштабирования: при запуске и после двойного щелчка по её границе,
/// наименьшая.
const PANEL: f32 = 272.0;
const PANEL_MIN: f32 = 120.0;

/// Ширина краёв окна, за которые меняют его размер.
const RIM_WIDTH: f32 = 5.0;

/// Значок приложения.
struct Icon(Arc<Picture>);

/// Своя область.
struct Zone {
    view: AreaView,
}

/// Место ребёнка корня.
struct Slot;

/// Хранимая раскладка.
struct Sizes {
    panel: f32,
}

pub struct Layout {
    sizes: Tracked<Sizes>,
    favicon: Tracked<Icon>,
    zones: Tracked<Zone>,
    slots: Tracked<Slot>,
}

feeds! { Layout {
    sizes: Sizes[id: ()] => { Split(id) }
    favicon: Icon[id: ()] => { Favicon(id) }
    zones: Zone[id: AreaId] => { Area(AreaRef { part: Part::Layout, area: id }) }
    slots: Slot[id: AreaRef] => { Place(PlaceId { area: id, by: ROOT }) }
} }

impl View<Favicon> for Icon {
    fn view(&self, (): &(), _: &mut Reader) -> FaviconView {
        FaviconView(Arc::clone(&self.0))
    }
}

impl View<Split> for Sizes {
    fn view(&self, (): &(), _: &mut Reader) -> SplitView {
        SplitView { panel: self.panel }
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
        let panel = seen.see::<Split>(&()).map_or(PANEL, |split| split.panel);
        let (_, (left, room)) = paint::room(width as usize, scale.ui, panel);
        let (left, room) = (left as f64, room as f64);
        let status = (scale.size(paint::STATUS) as f64).min((height - head).max(0.0));
        // Между заголовком и строкой статуса.
        let middle = (height - head - status).max(0.0);
        let rect = match area {
            // Подсказка стоит где угодно в окне.
            area if *area == LABEL && seen.see::<Tip>(&()).is_none_or(Option::is_none) => {
                Rect::default()
            }
            area if [ROOT, RIM, LABEL].contains(area) => Rect::new(0.0, 0.0, width, height),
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
        let label = AreaView::plain(AreaKind::Tip);

        Layout {
            zones: Tracked::starting([
                (AreaId::Root, Zone { view: root }),
                (
                    AreaId::Frame,
                    Zone {
                        view: frame.clone(),
                    },
                ),
                (AreaId::Rim, Zone { view: frame }),
                (AreaId::Edges, Zone { view: edges }),
                (AreaId::Label, Zone { view: label }),
            ]),
            sizes: Tracked::starting([((), Sizes { panel: PANEL })]),
            favicon: Tracked::default(),
            slots: Tracked::starting(
                [ROOT, FRAME, RIM, PROMPT, EDITOR, EDGES, LABEL, STATUS].map(|area| (area, Slot)),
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

    /// Кнопки окна и заголовок, края окна, граница панели файлов.
    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Pointer {
                source,
                clicks,
                button: Finger::Left,
                ..
            } => self.press((area, source), clicks, cx),
            Input::Drag {
                at,
                source: Source::Grip,
                ..
            } => self.pull_panel(at.x, cx),
            _ => {}
        }
    }

    fn under(&self, area: &AreaId, at: Point, _: Instant, seen: &Seen) -> Option<Under> {
        let hand = |act, source| Under {
            act,
            source,
            cursor: Cursor::Pointer,
            ..Under::default()
        };
        match area {
            AreaId::Root => {
                let on_gap = panel_gap(seen).is_some_and(|gap| Rect::from(gap).has(at));

                Some(match on_gap {
                    true => Under {
                        source: Source::Grip,
                        cursor: Cursor::EwResize,
                        ..Under::default()
                    },
                    false => Under::default(),
                })
            }
            AreaId::Frame => {
                let name = project(seen);
                let button = head(&name, seen)?.under((at.x as f32, at.y as f32));

                Some(match button {
                    Some(Button::Project) => hand(Some(Act::MainMenu), Source::MenuButton),
                    Some(Button::Close) => hand(Some(Act::Quit), Source::CloseButton),
                    Some(Button::Minimize) => hand(None, Source::Minimize),
                    Some(Button::Maximize) => hand(None, Source::Maximize),
                    Some(Button::Branch) | None => Under::default(),
                })
            }
            AreaId::Rim => {
                let side = rim(at, seen)?;

                Some(Under {
                    source: Source::Edge(side),
                    cursor: side.into(),
                    ..Under::default()
                })
            }
            _ => None,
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
                    let hot = seen.hot(&FRAME);
                    head.paint(icon.map(|icon| &*icon.0), hot, out);
                }
            }
            AreaId::Label => label(look, seen, out),
            // Нижние углы листов скруглены рамой; граница - над ними.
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
                border(look, seen, out);
            }
            _ => {}
        }
    }

    /// Ширина панели остаётся; значок приложения тоже: второй раз его не прочтут.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Layout {
            sizes: std::mem::take(&mut self.sizes),
            favicon: std::mem::take(&mut self.favicon),
            ..Layout::default()
        };
    }
}

impl Layout {
    /// Нажатие в заголовке, на краю окна или границе: второе подряд в заголовке разворачивает
    /// окно, на границе возвращает ширину по умолчанию.
    fn press(&mut self, (area, source): (&AreaId, Source), clicks: usize, cx: &mut Cx<Self>) {
        match (area, source) {
            (_, Source::Edge(side)) => cx.window(WindowOp::DragResize(side)),
            (_, Source::Minimize) => cx.window(WindowOp::Minimize),
            (_, Source::Maximize) => cx.window(WindowOp::ToggleMaximize),
            (AreaId::Frame, Source::Nowhere) => cx.window(match clicks % 2 {
                0 => WindowOp::ToggleMaximize,
                _ => WindowOp::DragMove,
            }),
            (_, Source::Grip) if clicks > 1 => self.set_panel(PANEL, cx),
            (_, Source::Grip) => cx.grab(Grab::Hold),
            _ => {}
        }
    }

    fn set_panel(&mut self, panel: f32, cx: &mut Cx<Self>) {
        if let Some(sizes) = self.sizes.get_mut(&(), cx) {
            sizes.panel = panel;
        }
    }

    /// Границу панели файлов ведут к точке `x` окна: не дальше его середины.
    fn pull_panel(&mut self, x: f64, cx: &mut Cx<Self>) {
        let scale = cx.look().scale.ui;
        let half = cx.see::<Window>(&()).map_or(0.0, |it| it.width as f32) / scale / 2.0;
        let width = paint::panel_width(x, scale);
        self.set_panel(width.min(half).max(PANEL_MIN), cx);
    }
}

/// Зазор между панелью файлов и островом редактора - граница, за которую её тянут.
fn panel_gap(seen: &Seen) -> Option<draw::Area> {
    let window = seen.see::<Window>(&())?;
    let panel = seen.see::<Split>(&())?.panel;
    let (width, scale) = (window.width as usize, seen.look().scale.ui);
    let (panel, (island, _)) = paint::room(width, scale, panel);
    let (_, edges) = seen.place(&EDGES)?;
    // Без панели перед островом одна рама.
    let (frame, _) = paint::room(width, scale, 0.0).1;
    let left = frame + panel;

    Some(draw::Area {
        left,
        width: island.saturating_sub(left),
        ..edges.rect.area()
    })
}

/// Край окна под точкой; у развёрнутого краёв нет. Углы - поверх сторон.
fn rim(at: Point, seen: &Seen) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    let window = seen.see::<Window>(&()).filter(|it| !it.maximized)?;
    let band = RIM_WIDTH * seen.look().scale.ui;
    let (wide, tall) = (f64::from(band), f64::from(band.ceil()));
    let (west, east) = (at.x < wide, at.x >= window.width - wide);
    let (north, south) = (at.y < tall, at.y >= window.height - tall);

    Some(match (north, south, west, east) {
        (_, true, _, true) => SouthEast,
        (_, true, true, _) => SouthWest,
        (true, _, _, true) => NorthEast,
        (true, _, true, _) => NorthWest,
        (_, _, _, true) => East,
        (_, _, true, _) => West,
        (_, true, ..) => South,
        (true, ..) => North,
        _ => return None,
    })
}

/// Граница панели файлов под указателем или пока её тянут; тогда рядом её ширина.
fn border(look: &Look, seen: &Seen, out: &mut Display) {
    let grip = |source| source == Some(Source::Grip);
    let (hot, held) = (grip(seen.hot(&ROOT)), grip(seen.grabbed(&ROOT)));
    let Some(gap) = panel_gap(seen).filter(|_| hot || held) else {
        return;
    };
    let width = seen.see::<Split>(&()).map_or(PANEL, |split| split.panel);
    let (width, hint) = (
        format!("{} px", width.round()),
        Phrase::SplitTo(PANEL).to_string(),
    );
    let chip = Chip {
        face: Face::Mono,
        text: &width,
        hint: &hint,
    };
    let (grip, chip) = match held {
        true => (BorderDrag::Drag, Some(chip)),
        false => (BorderDrag::Lit, None),
    };
    splitter(out, (look, seen.fonts()), gap, grip, chip);
}

/// Подсказка места под указателем: у кнопки справа, строка - снизу.
fn label(look: &Look, seen: &Seen, out: &mut Display) {
    let Some(tip) = seen.see::<Tip>(&()).and_then(Option::as_ref) else {
        return;
    };
    let window = seen.place(&LABEL).map(|(_, place)| place.rect.area());
    let (spot, fonts) = (tip.spot.area(), seen.fonts());
    let face = Face::Caption;
    match &tip.text {
        TipText::Button { name, act } => {
            let key = act.map_or("", |act| look.keys.get(act));
            let hint = match key {
                "" => String::new(),
                key => format!("· {key}"),
            };
            let chip = Chip {
                face,
                text: name,
                hint: &hint,
            };
            chip.beside(out, look, fonts, spot);
        }
        TipText::Text(text) => {
            let chip = Chip {
                face,
                text,
                hint: "",
            };
            chip.below(out, look, fonts, spot, window.unwrap_or(spot));
        }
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
