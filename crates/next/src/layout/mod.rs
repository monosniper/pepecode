//! Раскладка окна: корень, рамка и места детей корня.

pub mod msg;
mod title;
pub mod view;

use std::{path::PathBuf, sync::Arc, time::Instant};

use pepe_ui::{
    draw::{self, Chip, Display, Face, Item, Look, code::FILL_SELECTED, splitter},
    paint::{self, BorderDrag, Button, Heading, PaneSplit},
    picture::Picture,
    text::{Phrase, Text, t},
};

use crate::exec::{
    Component, Cx, Family, Part, Reader, Seen, Tracked, View, WindowOp, feeds,
    input::{
        Act, Button as Finger, Cursor, Grab, Input, K, ResizeDirection, Source, TipText, Under,
    },
    view::{
        Area, AreaId, AreaKind, AreaRef, AreaView, EDITOR, Place, PlaceId, PlaceView, Point,
        Project, ROOT, Rect, Tip, Window,
    },
};
use crate::{
    files::view::{PANEL, RAIL},
    panes::view::{Islands, Landing, Shown},
    status::view::STATUS,
    vcs::view::Heading as Branch,
};
use msg::LayoutMsg;
use title::Head;
use view::{EDGES, FRAME, Favicon, FaviconView, LABEL, RIM, Rooms, RoomsView, Split, SplitView};

/// Ширина панели файлов до масштабирования: при запуске и после двойного щелчка по её границе,
/// наименьшая.
const WIDTH: f32 = 272.0;
const PANEL_MIN: f32 = 120.0;

/// Доля левой панели редактора после двойного щелчка по границе и ближайшая к краю.
const SHARE: f32 = 0.5;
const SHARE_MIN: f32 = 0.15;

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
    /// Ширина панели файлов; у спрятанной - та, с которой она вернётся.
    panel: f32,
    hidden: bool,
    share: f32,
}

impl Default for Sizes {
    fn default() -> Self {
        Sizes {
            panel: WIDTH,
            hidden: false,
            share: SHARE,
        }
    }
}

pub struct Layout {
    sizes: Tracked<Sizes>,
    favicon: Tracked<Icon>,
    zones: Tracked<Zone>,
    slots: Tracked<Slot>,
}

feeds! { Layout {
    sizes: Sizes[id: ()] => { Split(id), Rooms(id) }
    favicon: Icon[id: ()] => { Favicon(id) }
    zones: Zone[id: AreaId] => { Area(AreaRef { part: Part::Layout, area: id }) }
    slots: Slot[id: AreaRef] => { Place(PlaceId { area: id, by: ROOT }) }
} }

impl View<Favicon> for Icon {
    fn view(&self, (): &(), _: &mut Reader) -> FaviconView {
        FaviconView(Arc::clone(&self.0))
    }
}

/// Открыт ли проект.
fn opened(root: Option<&PathBuf>) -> bool {
    root.is_some_and(|root| !root.as_os_str().is_empty())
}

impl View<Split> for Sizes {
    fn view(&self, (): &(), seen: &mut Reader) -> SplitView {
        let there = !self.hidden && opened(seen.see::<Project>(&()));

        SplitView {
            panel: if there { self.panel } else { 0.0 },
            share: self.share,
        }
    }
}

impl View<Rooms> for Sizes {
    fn view(&self, (): &(), seen: &mut Reader) -> RoomsView {
        let window = seen.see::<Window>(&());
        let Some((window, split)) = window.zip(seen.see::<Split>(&())) else {
            return RoomsView::default();
        };
        let shown = seen.see::<Shown>(&());
        let (share, right) = (split.share, false);
        let halves = shown.is_some_and(|it| it.shown[1].is_some());
        let layout = paint::layout(
            window.width as usize,
            window.height as usize,
            seen.look().scale.ui,
            split.panel,
            opened(seen.see::<Project>(&())),
            1,
            0.0,
            0.0,
            halves.then_some(PaneSplit { share, right }),
        );
        let gap = |gap: Option<(usize, usize)>| {
            gap.map(|(left, width)| draw::Area {
                left,
                width,
                ..layout.panel
            })
        };

        RoomsView {
            panel: layout.panel,
            rail: layout.rail,
            columns: [layout.own, layout.other],
            gaps: [
                gap(paint::panel_gap(&layout)),
                gap(paint::pane_gap(&layout)),
            ],
        }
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
        let rooms = seen.see::<Rooms>(&()).copied().unwrap_or_default();
        let [own, other] = rooms.columns;
        let right = if other.width > 0 { other } else { own };
        let (left, room) = (own.left as f64, (right.right() - own.left) as f64);
        let status = (scale.size(paint::STATUS) as f64).min((height - head).max(0.0));
        // Между заголовком и строкой статуса.
        let middle = (height - head - status).max(0.0);
        let rect = match area {
            area if *area == PANEL => rooms.panel.into(),
            area if *area == RAIL => rooms.rail.into(),
            // Подсказка стоит где угодно в окне.
            area if *area == LABEL && seen.see::<Tip>(&()).is_none_or(Option::is_none) => {
                Rect::default()
            }
            area if [ROOT, RIM, LABEL].contains(area) => Rect::new(0.0, 0.0, width, height),
            area if *area == FRAME => Rect::new(0.0, 0.0, width, head),
            area if *area == STATUS => Rect::new(0.0, height - status, width, status),
            area if *area == EDGES => Rect::new(0.0, head, width, middle),
            _ => Rect::new(left, head, room, middle),
        };

        rect.into()
    }
}

impl Default for Layout {
    fn default() -> Self {
        let root = AreaView::plain(AreaKind::Pane);
        let frame = AreaView::plain(AreaKind::Frame);
        let rim = AreaView::plain(AreaKind::Rim);
        let edges = AreaView::plain(AreaKind::Cover);
        let label = AreaView::plain(AreaKind::Tip);

        Layout {
            zones: Tracked::starting([
                (AreaId::Root, Zone { view: root }),
                (AreaId::Frame, Zone { view: frame }),
                (AreaId::Rim, Zone { view: rim }),
                (AreaId::Edges, Zone { view: edges }),
                (AreaId::Label, Zone { view: label }),
            ]),
            sizes: Tracked::starting([((), Sizes::default())]),
            favicon: Tracked::default(),
            slots: Tracked::starting(
                [ROOT, FRAME, RIM, PANEL, RAIL, EDITOR, EDGES, LABEL, STATUS]
                    .map(|area| (area, Slot)),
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
        match msg {
            LayoutMsg::Favicon(picture) => {
                self.favicon.insert((), Icon(picture.into()), cx);
            }
            LayoutMsg::FlipPanel => self.resize(cx, |sizes| sizes.hidden = !sizes.hidden),
            LayoutMsg::ShowPanel => self.resize(cx, |sizes| sizes.hidden = false),
            LayoutMsg::HidePanel => self.resize(cx, |sizes| sizes.hidden = true),
            LayoutMsg::Share(share) => {
                self.resize(cx, |sizes| {
                    sizes.share = share.clamp(SHARE_MIN, 1.0 - SHARE_MIN)
                });
            }
        }
    }

    /// Кнопки окна и заголовок, края окна, границы панелей.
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
            Input::Drag {
                at,
                source: Source::PaneGrip,
                ..
            } => self.pull_panes(at.x, cx),
            _ => {}
        }
    }

    /// Рамка, края окна и границы панелей колесом не листаются: оно - тексту.
    fn under(&self, area: &AreaId, at: Point, _: Instant, seen: &Seen) -> Option<Under> {
        self.spot(area, at, seen).map(Under::rolls_text)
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
                let sheets = sheets(seen);
                for (edges, top, height) in around(&sheets, (width, height)) {
                    out.fill(edges, top as i32, height, theme.chrome);
                }
                for sheet in sheets {
                    let edges = (sheet.left as f32, sheet.right() as f32);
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
                if let Some(landing) = seen.see::<Landing>(&()).copied().flatten() {
                    let draw::Area {
                        left,
                        top,
                        width,
                        height,
                    } = landing.area();
                    out.push(Item::Veil {
                        edges: (left, left + width),
                        top,
                        height,
                        color: theme.accent,
                        alpha: FILL_SELECTED,
                    });
                }
                let radius = paint::SHEET_RADIUS * look.scale.ui;
                for sheet in sheets(seen) {
                    let (left, right) = (sheet.left as f32, sheet.right() as f32);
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
                borders(look, seen, out);
            }
            _ => {}
        }
    }

    /// Ширина панели и доли остаются; значок приложения тоже: второй раз его не прочтут.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Layout {
            sizes: std::mem::take(&mut self.sizes),
            favicon: std::mem::take(&mut self.favicon),
            ..Layout::default()
        };
    }
}

impl Layout {
    /// Что под точкой рамки, края окна, границы панелей.
    fn spot(&self, area: &AreaId, at: Point, seen: &Seen) -> Option<Under> {
        let hand = |act, source| Under {
            act,
            source,
            cursor: Cursor::Pointer,
            ..Under::default()
        };
        match area {
            AreaId::Root => Some(Under::default()),
            // Границы - поверх панелей: зазор между ними - в области редактора.
            AreaId::Edges => {
                let gaps = seen.see::<Rooms>(&())?.gaps;
                let on = |gap: &Option<draw::Area>| gap.is_some_and(|gap| Rect::from(gap).has(at));

                Some(Under {
                    source: GRIPS[gaps.iter().position(on)?],
                    cursor: Cursor::EwResize,
                    ..Under::default()
                })
            }
            AreaId::Frame => {
                let name = project(seen);
                let head = head(&name, seen)?;
                let button = head.under((at.x as f32, at.y as f32));

                Some(match button {
                    Some(Button::Project) => hand(Some(Act::MainMenu), Source::MenuButton),
                    Some(Button::Branch) if head.heading.checkout => {
                        hand(Some(Act::Key(K::GitCheckout)), Source::Branch)
                    }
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
            (_, Source::Grip) if clicks > 1 => self.resize(cx, |sizes| sizes.panel = WIDTH),
            (_, Source::PaneGrip) if clicks > 1 => self.resize(cx, |sizes| sizes.share = SHARE),
            (_, Source::Grip | Source::PaneGrip) => cx.grab(Grab::Hold),
            _ => {}
        }
    }

    fn resize(&mut self, cx: &mut Cx<Self>, change: impl FnOnce(&mut Sizes)) {
        if let Some(sizes) = self.sizes.get_mut(&(), cx) {
            change(sizes);
        }
    }

    /// Границу панели файлов ведут к точке `x` окна: не дальше его середины.
    fn pull_panel(&mut self, x: f64, cx: &mut Cx<Self>) {
        let scale = cx.look().scale.ui;
        let half = cx.see::<Window>(&()).map_or(0.0, |it| it.width as f32) / scale / 2.0;
        let width = paint::panel_width(x, scale);
        self.resize(cx, |sizes| sizes.panel = width.min(half).max(PANEL_MIN));
    }

    /// Границу между панелями редактора ведут к точке `x` окна.
    fn pull_panes(&mut self, x: f64, cx: &mut Cx<Self>) {
        let Some(RoomsView {
            columns: [left, right],
            gaps: [_, Some(gap)],
            ..
        }) = cx.see::<Rooms>(&())
        else {
            return;
        };
        let room = (left.width + right.width) as f64;
        let from = left.left as f64 + gap.width as f64 / 2.0;
        let share = ((x - from) / room.max(1.0)) as f32;
        self.resize(cx, |sizes| {
            sizes.share = share.clamp(SHARE_MIN, 1.0 - SHARE_MIN)
        });
    }
}

/// Границы зазоров `RoomsView::gaps`.
const GRIPS: [Source; 2] = [Source::Grip, Source::PaneGrip];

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

/// Граница под указателем или пока её тянут; тогда рядом ширина того, что левее.
fn borders(look: &Look, seen: &Seen, out: &mut Display) {
    let Some((rooms, split)) = seen.see::<Rooms>(&()).zip(seen.see::<Split>(&())) else {
        return;
    };
    let (hot, held) = (seen.hot(&EDGES), seen.grabbed(&EDGES));
    let lit = |(_, grip): &(_, Source)| [hot, held].contains(&Some(*grip));
    let gaps = rooms.gaps.into_iter().zip(GRIPS);
    let gaps = gaps.filter_map(|(gap, grip)| Some((gap?, grip)));
    for (gap, grip) in gaps.filter(lit) {
        let left = rooms.columns[0].width as f32 / look.scale.ui;
        let (width, hint) = match grip {
            Source::Grip => (split.panel, Phrase::SplitTo(WIDTH).to_string()),
            _ => (left, t(Text::SplitEven).to_owned()),
        };
        let width = format!("{} px", width.round());
        let chip = Chip {
            face: Face::Mono,
            text: &width,
            hint: &hint,
        };
        let (grip, chip) = match held {
            Some(_) => (BorderDrag::Drag, Some(chip)),
            None => (BorderDrag::Lit, None),
        };
        splitter(out, (look, seen.fonts()), gap, grip, chip);
    }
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

/// Точка окна под кнопкой проекта в заголовке: там встаёт меню проекта.
fn under_project(seen: &Seen) -> Option<Point> {
    let name = project(seen);
    let head = head(&name, seen)?;
    let [(left, _), _] = head.places_of();
    let (_, place) = seen.place(&FRAME)?;

    Some(Point {
        x: place.rect.x + f64::from(left),
        y: place.rect.y + place.rect.height,
    })
}

/// Заголовок с именем проекта `project`; окна нет - нет и его.
fn head<'a>(project: &'a str, seen: &Seen<'a>) -> Option<Head<'a>> {
    let (_, place) = seen.place(&FRAME)?;
    let branch = seen.see::<Branch>(&()).filter(|_| !project.is_empty());

    Some(Head {
        heading: Heading {
            project,
            branch: branch.map_or("", |it| it.branch.as_str()),
            checkout: branch.is_none_or(|it| !it.review),
        },
        maximized: seen.see::<Window>(&())?.maximized,
        area: place.rect.area(),
        look: seen.look(),
        fonts: seen.fonts(),
    })
}

/// Листы редактора: по листу на панель.
/// Полосы окна `width` на `height` вне листов `sheets`: края, верх и высота; каждая точка окна -
/// в одной полосе или одном листе.
fn around(
    sheets: &[draw::Area],
    (width, height): (usize, usize),
) -> Vec<((f32, f32), usize, usize)> {
    let mut rows: Vec<usize> = sheets
        .iter()
        .flat_map(|sheet| [sheet.top, sheet.top + sheet.height])
        .chain([0, height])
        .map(|row| row.min(height))
        .collect();
    rows.sort_unstable();
    rows.dedup();
    let mut out = Vec::new();
    for band in rows.windows(2) {
        let (top, bottom) = (band[0], band[1]);
        let mut covering: Vec<&draw::Area> = (sheets.iter())
            .filter(|sheet| sheet.top <= top && bottom <= sheet.top + sheet.height)
            .collect();
        covering.sort_by_key(|sheet| sheet.left);
        let mut from = 0;
        for sheet in covering {
            if sheet.left > from {
                out.push(((from as f32, sheet.left as f32), top, bottom - top));
            }
            from = from.max(sheet.right());
        }
        if from < width {
            out.push(((from as f32, width as f32), top, bottom - top));
        }
    }

    out
}

fn sheets(seen: &Seen) -> Vec<draw::Area> {
    let islands = seen.see::<Islands>(&());

    islands.map_or_else(Vec::new, |islands| islands.sheets().collect())
}
