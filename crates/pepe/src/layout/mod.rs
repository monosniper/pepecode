//! Раскладка окна: корень, рамка и места детей корня.

mod chips;
pub mod msg;
mod title;
pub mod view;

use std::{path::PathBuf, sync::Arc, time::Instant};

use chips::{borders, label};
use msg::LayoutMsg;
use pepe_ui::{
    draw::{
        self, Display, Item, Look,
        code::FILL_SELECTED,
        layout::PaneSplit,
        title::{Button, Heading},
    },
    picture::Picture,
};
use title::Head;
use view::{
    EDGES, FRAME, Favicon, FaviconView, LABEL, RIM, RoomsView, Split, SplitView, WindowLayout,
};

use crate::exec::{
    Component, ComponentId, ComputeView, Cx, TrackedMap, TrackingReader, ViewReader, ViewTypeId,
    WindowOp,
    input::{
        Action, Button as Finger, Cursor, HitInfo, Input, InputSource, K, PointerCapture,
        ResizeDirection,
    },
    view::{
        Area, AreaId, AreaKind, AreaRef, AreaView, EDITOR, Place, PlaceId, PlaceView, Point,
        Project, ROOT, Rect, Tooltip, Window,
    },
    views_from_state,
};
use crate::{
    files::view::{PANEL, RAIL},
    panes::msg::PanesMsg,
    panes::view::{NewPanePreview, PaneRects, ShownFiles},
    status::view::STATUS,
    vcs::view::BranchLabel as Branch,
};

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
    sizes: TrackedMap<Sizes>,
    favicon: TrackedMap<Icon>,
    zones: TrackedMap<Zone>,
    slots: TrackedMap<Slot>,
}

views_from_state! { Layout {
    sizes: Sizes[id: ()] => { Split(id), WindowLayout(id) }
    favicon: Icon[id: ()] => { Favicon(id) }
    zones: Zone[id: AreaId] => { Area(AreaRef { component: ComponentId::Layout, area: id }) }
    slots: Slot[id: AreaRef] => { Place(PlaceId { area: id, parent: ROOT }) }
} }

impl ComputeView<Favicon> for Icon {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> FaviconView {
        FaviconView(Arc::clone(&self.0))
    }
}

/// Открыт ли проект.
fn opened(root: Option<&PathBuf>) -> bool {
    root.is_some_and(|root| !root.as_os_str().is_empty())
}

impl ComputeView<Split> for Sizes {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> SplitView {
        let there = !self.hidden && opened(seen.read::<Project>(&()));

        SplitView {
            panel: if there { self.panel } else { 0.0 },
            share: self.share,
        }
    }
}

impl ComputeView<WindowLayout> for Sizes {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> RoomsView {
        let window = seen.read::<Window>(&());
        let Some((window, split)) = window.zip(seen.read::<Split>(&())) else {
            return RoomsView::default();
        };
        let shown = seen.read::<ShownFiles>(&());
        let (share, right) = (split.share, false);
        let halves = shown.is_some_and(|it| it.shown[1].is_some());
        let layout = pepe_ui::draw::layout::layout(
            window.width as usize,
            window.height as usize,
            seen.look().scale.ui,
            split.panel,
            opened(seen.read::<Project>(&())),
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
                gap(pepe_ui::draw::layout::panel_gap(&layout)),
                gap(pepe_ui::draw::layout::pane_gap(&layout)),
            ],
        }
    }
}

impl ComputeView<Area> for Zone {
    fn compute_view(&self, _: &AreaId, _: &mut TrackingReader) -> AreaView {
        self.view.clone()
    }
}

impl ComputeView<Place> for Slot {
    fn compute_view(&self, area: &AreaRef, seen: &mut TrackingReader) -> PlaceView {
        let Some(window) = seen.read::<Window>(&()) else {
            return PlaceView::default();
        };
        let scale = seen.look().scale;
        let (width, height) = (window.width, window.height);
        let head = pepe_ui::draw::title::title_height(scale.ui) as f64;
        let rooms = seen.read::<WindowLayout>(&()).copied().unwrap_or_default();
        let [own, other] = rooms.columns;
        let right = if other.width > 0 { other } else { own };
        let (left, room) = (own.left as f64, (right.right() - own.left) as f64);
        let status = (scale.size(pepe_ui::draw::pen::STATUS) as f64).min((height - head).max(0.0));
        // Между заголовком и строкой статуса.
        let middle = (height - head - status).max(0.0);
        let rect = match area {
            area if *area == PANEL => rooms.panel.into(),
            area if *area == RAIL => rooms.rail.into(),
            // Подсказка стоит где угодно в окне.
            area if *area == LABEL && seen.read::<Tooltip>(&()).is_none_or(Option::is_none) => {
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
        let root = AreaView::without_keys(AreaKind::Pane);
        let frame = AreaView::without_keys(AreaKind::Frame);
        let rim = AreaView::without_keys(AreaKind::ResizeBorder);
        let edges = AreaView::without_keys(AreaKind::PaneCorners);
        let label = AreaView::without_keys(AreaKind::Floating);

        Layout {
            zones: TrackedMap::with_initial([
                (AreaId::Root, Zone { view: root }),
                (AreaId::Frame, Zone { view: frame }),
                (AreaId::ResizeBorder, Zone { view: rim }),
                (AreaId::PaneCorners, Zone { view: edges }),
                (AreaId::Tooltip, Zone { view: label }),
            ]),
            sizes: TrackedMap::with_initial([((), Sizes::default())]),
            favicon: TrackedMap::default(),
            slots: TrackedMap::with_initial(
                [ROOT, FRAME, RIM, PANEL, RAIL, EDITOR, EDGES, LABEL, STATUS]
                    .map(|area| (area, Slot)),
            ),
        }
    }
}

impl Component for Layout {
    const ID: ComponentId = ComponentId::Layout;
    const WATCHES: &'static [ViewTypeId] = &[];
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
                source: InputSource::DragHandle,
                ..
            } => self.pull_panel(at.x, cx),
            Input::Drag {
                at,
                source: InputSource::PaneDivider,
                ..
            } => self.pull_panes(at.x, cx),
            _ => {}
        }
    }

    /// Рамка, края окна и границы панелей колесом не листаются: оно - тексту.
    fn hit_test(&self, area: &AreaId, at: Point, _: Instant, seen: &ViewReader) -> Option<HitInfo> {
        self.spot(area, at, seen).map(HitInfo::with_wheel_to_text)
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        _: Instant,
        look: &Look,
        seen: &ViewReader,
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
                    let hot = seen.hovered_source(&FRAME);
                    head.paint(icon.map(|icon| &*icon.0), hot, out);
                }
            }
            AreaId::Tooltip => label(look, seen, out),
            // Нижние углы листов скруглены рамой; граница - над ними.
            AreaId::PaneCorners => {
                if let Some(landing) = seen.read::<NewPanePreview>(&()).copied().flatten() {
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
                let radius = pepe_ui::draw::layout::SHEET_RADIUS * look.scale.ui;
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
    fn spot(&self, area: &AreaId, at: Point, seen: &ViewReader) -> Option<HitInfo> {
        let hand = |act, source| HitInfo {
            action: act,
            source,
            cursor: Cursor::Pointer,
            ..HitInfo::default()
        };
        match area {
            AreaId::Root => Some(HitInfo::default()),
            // Границы - поверх панелей: зазор между ними - в области редактора.
            AreaId::PaneCorners => {
                let rooms = seen.read::<WindowLayout>(&())?;
                let on =
                    |gap: &Option<draw::Area>| gap.is_some_and(|gap| Rect::from(gap).contains(at));
                if let Some(gap) = rooms.gaps.iter().position(on) {
                    return Some(HitInfo {
                        source: GRIPS[gap],
                        cursor: Cursor::EwResize,
                        ..HitInfo::default()
                    });
                }
                // Поле окна справа от редактора - его.
                let column = Rect::from(*rooms.columns.iter().rev().find(|it| it.width > 0)?);
                let beside = at.x >= column.x + column.width
                    && (column.y..column.y + column.height).contains(&at.y);

                beside.then(|| HitInfo {
                    source: InputSource::EditorMargin,
                    ..HitInfo::default()
                })
            }
            AreaId::Frame => {
                let name = project(seen);
                let head = head(&name, seen)?;
                let button = head.under((at.x as f32, at.y as f32));

                Some(match button {
                    Some(Button::Project) => hand(Some(Action::MainMenu), InputSource::MenuButton),
                    Some(Button::Branch) if head.heading.checkout => {
                        hand(Some(Action::Key(K::GitCheckout)), InputSource::Branch)
                    }
                    Some(Button::Close) => hand(Some(Action::Quit), InputSource::CloseButton),
                    Some(Button::Minimize) => hand(None, InputSource::Minimize),
                    Some(Button::Maximize) => hand(None, InputSource::Maximize),
                    Some(Button::Branch) | None => HitInfo::default(),
                })
            }
            AreaId::ResizeBorder => {
                let side = rim(at, seen)?;

                Some(HitInfo {
                    source: InputSource::WindowEdge(side),
                    cursor: side.into(),
                    ..HitInfo::default()
                })
            }
            _ => None,
        }
    }
}

impl Layout {
    /// Нажатие в заголовке, на краю окна или границе: второе подряд в заголовке разворачивает
    /// окно, на границе возвращает ширину по умолчанию.
    fn press(&mut self, (area, source): (&AreaId, InputSource), clicks: usize, cx: &mut Cx<Self>) {
        match (area, source) {
            (_, InputSource::WindowEdge(side)) => cx.window(WindowOp::DragResize(side)),
            (_, InputSource::Minimize) => cx.window(WindowOp::Minimize),
            (_, InputSource::Maximize) => cx.window(WindowOp::ToggleMaximize),
            (AreaId::Frame, InputSource::Unnamed) => cx.window(match clicks % 2 {
                0 => WindowOp::ToggleMaximize,
                _ => WindowOp::DragMove,
            }),
            (_, InputSource::DragHandle) if clicks > 1 => {
                self.resize(cx, |sizes| sizes.panel = WIDTH)
            }
            (_, InputSource::PaneDivider) if clicks > 1 => {
                self.resize(cx, |sizes| sizes.share = SHARE)
            }
            (_, InputSource::DragHandle | InputSource::PaneDivider) => {
                cx.capture_pointer(PointerCapture::Drag)
            }
            (AreaId::PaneCorners, InputSource::EditorMargin) => {
                cx.send(PanesMsg::Side { right: true });
                cx.focus(EDITOR);
            }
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
        let half = cx.read::<Window>(&()).map_or(0.0, |it| it.width as f32) / scale / 2.0;
        let width = pepe_ui::draw::layout::panel_width(x, scale);
        self.resize(cx, |sizes| sizes.panel = width.min(half).max(PANEL_MIN));
    }

    /// Границу между панелями редактора ведут к точке `x` окна.
    fn pull_panes(&mut self, x: f64, cx: &mut Cx<Self>) {
        let Some(RoomsView {
            columns: [left, right],
            gaps: [_, Some(gap)],
            ..
        }) = cx.read::<WindowLayout>(&())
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
const GRIPS: [InputSource; 2] = [InputSource::DragHandle, InputSource::PaneDivider];

/// Край окна под точкой; у развёрнутого краёв нет. Углы - поверх сторон.
fn rim(at: Point, seen: &ViewReader) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    let window = seen.read::<Window>(&()).filter(|it| !it.maximized)?;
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

/// Имя открытого проекта.
fn project(seen: &ViewReader) -> String {
    let name = seen.read::<Project>(&()).and_then(|root| root.file_name());

    name.map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Точка окна под кнопкой проекта в заголовке: там встаёт меню проекта.
fn under_project(seen: &ViewReader) -> Option<Point> {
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
fn head<'a>(project: &'a str, seen: &ViewReader<'a>) -> Option<Head<'a>> {
    let (_, place) = seen.place(&FRAME)?;
    let branch = seen.read::<Branch>(&()).filter(|_| !project.is_empty());

    Some(Head {
        heading: Heading {
            project,
            branch: branch.map_or("", |it| it.branch.as_str()),
            checkout: branch.is_none_or(|it| !it.review),
        },
        maximized: seen.read::<Window>(&())?.maximized,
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

fn sheets(seen: &ViewReader) -> Vec<draw::Area> {
    let islands = seen.read::<PaneRects>(&());

    islands.map_or_else(Vec::new, |islands| islands.sheets().collect())
}
