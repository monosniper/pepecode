//! Раскладка окна: корень, рамка и места детей корня.

mod geometry;
mod labels;
pub mod msg;
mod title;
pub mod view;

use std::{path::PathBuf, sync::Arc, time::Instant};

use labels::{paint_dividers, paint_tooltip};
use msg::LayoutMsg;
use pepe_ui::{
    draw::{
        self, DrawList, Item, UiStyle,
        code::FILL_SELECTED,
        layout::PaneSplit,
        title::{Heading, TitleButton},
    },
    picture::Picture,
};
use title::TitleBar;
use view::{
    Favicon, FaviconView, PANE_CORNERS, RESIZE_BORDER, Split, SplitView, TOOLTIP,
    WINDOW_BACKGROUND, WindowLayout, WindowLayoutView,
};

use crate::exec::{
    Component, ComponentId, ComputeView, Cx, TrackedMap, TrackingReader, ViewReader, ViewTypeId,
    WindowOp,
    input::{
        Action, Button, CursorIcon, HitInfo, HitSpot, Input, KeyAction, PointerCapture,
        ResizeDirection,
    },
    view::{
        Area, AreaId, AreaKey, AreaKind, AreaView, EDITOR, Place, PlaceId, PlaceView, Point,
        Project, ROOT, Rect, Tooltip, Window,
    },
    views_from_state,
};
use crate::{
    files::view::{COLLAPSED_PANEL, PANEL},
    panes::msg::PanesMsg,
    panes::view::{NewPanePreview, PaneRects, ShownFiles},
    status::view::STATUS_AREA,
    vcs::view::BranchLabel,
};
use geometry::{
    DIVIDERS, areas_around_panes, pages, project_menu_point, project_name, resize_direction_at,
    title_bar,
};

/// Ширина панели файлов до масштабирования: при запуске и после двойного щелчка по её границе,
/// наименьшая.
const DEFAULT_PANEL_WIDTH: f32 = 272.0;
const MIN_PANEL_WIDTH: f32 = 120.0;

/// Доля левой панели редактора после двойного щелчка по границе и ближайшая к краю.
const DEFAULT_LEFT_SHARE: f32 = 0.5;
const MIN_LEFT_SHARE: f32 = 0.15;

/// Ширина границы окна, за которую меняют его размер.
const RESIZE_BORDER_WIDTH: f32 = 5.0;

/// Значок приложения.
struct Icon(Arc<Picture>);

/// Своя область.
struct AreaState {
    view: AreaView,
}

/// Место ребёнка корня.
struct AreaPlace;

/// Хранимая раскладка.
struct Sizes {
    /// Ширина панели файлов; у спрятанной - та, с которой она вернётся.
    panel: f32,
    panel_collapsed: bool,
    left_share: f32,
}

impl Default for Sizes {
    fn default() -> Self {
        Sizes {
            panel: DEFAULT_PANEL_WIDTH,
            panel_collapsed: false,
            left_share: DEFAULT_LEFT_SHARE,
        }
    }
}

pub struct Layout {
    sizes: TrackedMap<Sizes>,
    favicon: TrackedMap<Icon>,
    areas: TrackedMap<AreaState>,
    places: TrackedMap<AreaPlace>,
}

views_from_state! { Layout {
    sizes: Sizes[id: ()] => { Split(id), WindowLayout(id) }
    favicon: Icon[id: ()] => { Favicon(id) }
    areas: AreaState[id: AreaId] => { Area(AreaKey { component: ComponentId::Layout, area: id }) }
    places: AreaPlace[id: AreaKey] => { Place(PlaceId { area: id, parent: ROOT }) }
} }

impl ComputeView<Favicon> for Icon {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> FaviconView {
        FaviconView(Arc::clone(&self.0))
    }
}

/// Открыт ли проект.
fn has_project(root: Option<&PathBuf>) -> bool {
    root.is_some_and(|root| !root.as_os_str().is_empty())
}

impl ComputeView<Split> for Sizes {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> SplitView {
        let there = !self.panel_collapsed && has_project(views.read::<Project>(&()));

        SplitView {
            panel: if there { self.panel } else { 0.0 },
            left_share: self.left_share,
        }
    }
}

impl ComputeView<WindowLayout> for Sizes {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> WindowLayoutView {
        let window = views.read::<Window>(&());
        let Some((window, split)) = window.zip(views.read::<Split>(&())) else {
            return WindowLayoutView::default();
        };
        let shown = views.read::<ShownFiles>(&());
        let (share, right) = (split.left_share, false);
        let halves = shown.is_some_and(|it| it.shown[1].is_some());
        let layout = pepe_ui::draw::layout::layout(
            window.width as usize,
            window.height as usize,
            views.style().scale.ui,
            split.panel,
            has_project(views.read::<Project>(&())),
            1,
            0.0,
            0.0,
            halves.then_some(PaneSplit { share, right }),
        );
        let gap = |gap: Option<(usize, usize)>| {
            gap.map(|(left, width)| draw::PixelRect {
                left,
                width,
                ..layout.panel
            })
        };

        WindowLayoutView {
            panel: layout.panel,
            collapsed_panel: layout.collapsed_panel,
            columns: [layout.pane, layout.other_pane],
            dividers: [
                gap(pepe_ui::draw::layout::panel_gap(&layout)),
                gap(pepe_ui::draw::layout::pane_gap(&layout)),
            ],
        }
    }
}

impl ComputeView<Area> for AreaState {
    fn compute_view(&self, _: &AreaId, _: &mut TrackingReader) -> AreaView {
        self.view.clone()
    }
}

impl ComputeView<Place> for AreaPlace {
    fn compute_view(&self, area: &AreaKey, views: &mut TrackingReader) -> PlaceView {
        let Some(window) = views.read::<Window>(&()) else {
            return PlaceView::default();
        };
        let scale = views.style().scale;
        let (width, height) = (window.width, window.height);
        let head = pepe_ui::draw::title::title_height(scale.ui) as f64;
        let rooms = views.read::<WindowLayout>(&()).copied().unwrap_or_default();
        let [own, other] = rooms.columns;
        let right = if other.width > 0 { other } else { own };
        let (left, room) = (own.left as f64, (right.right() - own.left) as f64);
        let status = (scale.size(pepe_ui::draw::parts::STATUS_BAR_HEIGHT) as f64)
            .min((height - head).max(0.0));
        // Между заголовком и строкой статуса.
        let middle = (height - head - status).max(0.0);
        let rect = match area {
            area if *area == PANEL => rooms.panel.into(),
            area if *area == COLLAPSED_PANEL => rooms.collapsed_panel.into(),
            // Подсказка стоит где угодно в окне.
            area if *area == TOOLTIP && views.read::<Tooltip>(&()).is_none_or(Option::is_none) => {
                Rect::default()
            }
            area if [ROOT, RESIZE_BORDER, TOOLTIP].contains(area) => {
                Rect::new(0.0, 0.0, width, height)
            }
            area if *area == WINDOW_BACKGROUND => Rect::new(0.0, 0.0, width, head),
            area if *area == STATUS_AREA => Rect::new(0.0, height - status, width, status),
            area if *area == PANE_CORNERS => Rect::new(0.0, head, width, middle),
            _ => Rect::new(left, head, room, middle),
        };

        rect.into()
    }
}

impl Default for Layout {
    fn default() -> Self {
        let root = AreaView::without_keys(AreaKind::Pane);
        let frame = AreaView::without_keys(AreaKind::WindowBackground);
        let rim = AreaView::without_keys(AreaKind::ResizeBorder);
        let edges = AreaView::without_keys(AreaKind::PaneCorners);
        let label = AreaView::without_keys(AreaKind::Floating);

        Layout {
            areas: TrackedMap::with_initial([
                (AreaId::Root, AreaState { view: root }),
                (AreaId::WindowBackground, AreaState { view: frame }),
                (AreaId::ResizeBorder, AreaState { view: rim }),
                (AreaId::PaneCorners, AreaState { view: edges }),
                (AreaId::Tooltip, AreaState { view: label }),
            ]),
            sizes: TrackedMap::with_initial([((), Sizes::default())]),
            favicon: TrackedMap::default(),
            places: TrackedMap::with_initial(
                [
                    ROOT,
                    WINDOW_BACKGROUND,
                    RESIZE_BORDER,
                    PANEL,
                    COLLAPSED_PANEL,
                    EDITOR,
                    PANE_CORNERS,
                    TOOLTIP,
                    STATUS_AREA,
                ]
                .map(|area| (area, AreaPlace)),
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
            LayoutMsg::TogglePanel => {
                self.resize(cx, |sizes| sizes.panel_collapsed = !sizes.panel_collapsed)
            }
            LayoutMsg::ExpandPanel => self.resize(cx, |sizes| sizes.panel_collapsed = false),
            LayoutMsg::CollapsePanel => self.resize(cx, |sizes| sizes.panel_collapsed = true),
            LayoutMsg::SetLeftShare(share) => {
                self.resize(cx, |sizes| {
                    sizes.left_share = share.clamp(MIN_LEFT_SHARE, 1.0 - MIN_LEFT_SHARE)
                });
            }
        }
    }

    /// Кнопки окна и заголовок, граница окна, границы панелей.
    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Pointer {
                spot,
                clicks,
                button: Button::Left,
                ..
            } => self.press((area, spot), clicks, cx),
            Input::Drag {
                at,
                spot: HitSpot::PanelDivider,
                ..
            } => self.drag_panel_divider(at.x, cx),
            Input::Drag {
                at,
                spot: HitSpot::PaneDivider,
                ..
            } => self.drag_pane_divider(at.x, cx),
            _ => {}
        }
    }

    /// Рамка, граница окна и границы панелей колесом не листаются: оно - тексту.
    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        _: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        self.window_hit_test(area, at, views)
            .map(HitInfo::with_wheel_to_text)
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        _: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        let theme = &style.theme;
        match area {
            AreaId::Root => {
                let draw::PixelRect { width, height, .. } = rect.area();
                let pages = pages(views);
                for (edges, top, height) in areas_around_panes(&pages, (width, height)) {
                    out.fill(edges, top as i32, height, theme.chrome);
                }
                for page in pages {
                    let edges = (page.left as f32, page.right() as f32);
                    out.fill(edges, page.top as i32, page.height, theme.background);
                }
            }
            AreaId::WindowBackground => {
                let name = project_name(views);
                if let Some(head) = title_bar(&name, views) {
                    let icon = self.favicon.get(&());
                    let hovered = views.hovered_spot(&WINDOW_BACKGROUND);
                    head.paint(icon.map(|icon| &*icon.0), hovered, out);
                }
            }
            AreaId::Tooltip => paint_tooltip(style, views, out),
            // Нижние углы страниц скругляет рисунок углов панелей; граница - над ними.
            AreaId::PaneCorners => {
                if let Some(landing) = views.read::<NewPanePreview>(&()).copied().flatten() {
                    let draw::PixelRect {
                        left,
                        top,
                        width,
                        height,
                    } = landing.area();
                    out.push(Item::FillAlpha {
                        edges: (left, left + width),
                        top,
                        height,
                        color: theme.accent,
                        alpha: FILL_SELECTED,
                    });
                }
                let radius = pepe_ui::draw::layout::PAGE_RADIUS * style.scale.ui;
                for page in pages(views) {
                    let (left, right) = (page.left as f32, page.right() as f32);
                    let bottom = (page.top + page.height) as f32 - radius;
                    for (x, across) in [(left + radius, -1.0), (right - radius, 1.0)] {
                        out.push(Item::Fillet {
                            center: (x, bottom),
                            radius,
                            toward: (across, 1.0),
                            color: theme.chrome,
                        });
                    }
                }
                paint_dividers(style, views, out);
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
    /// Что под точкой рамки, границы окна, границ панелей.
    fn window_hit_test(&self, area: &AreaId, at: Point, views: &ViewReader) -> Option<HitInfo> {
        let hand = |act, spot| HitInfo {
            action: act,
            spot,
            cursor_icon: CursorIcon::Pointer,
            ..HitInfo::default()
        };
        match area {
            AreaId::Root => Some(HitInfo::default()),
            // Границы - поверх панелей: зазор между ними - в области редактора.
            AreaId::PaneCorners => {
                let rooms = views.read::<WindowLayout>(&())?;
                let on = |gap: &Option<draw::PixelRect>| {
                    gap.is_some_and(|gap| Rect::from(gap).contains(at))
                };
                if let Some(gap) = rooms.dividers.iter().position(on) {
                    return Some(HitInfo {
                        spot: DIVIDERS[gap],
                        cursor_icon: CursorIcon::EwResize,
                        ..HitInfo::default()
                    });
                }
                // Поле окна справа от редактора - его.
                let column = Rect::from(*rooms.columns.iter().rev().find(|it| it.width > 0)?);
                let beside = at.x >= column.x + column.width
                    && (column.y..column.y + column.height).contains(&at.y);

                beside.then(|| HitInfo {
                    spot: HitSpot::EditorMargin,
                    ..HitInfo::default()
                })
            }
            AreaId::WindowBackground => {
                let name = project_name(views);
                let head = title_bar(&name, views)?;
                let button = head.button_at((at.x as f32, at.y as f32));

                Some(match button {
                    Some(TitleButton::Project) => hand(Some(Action::MainMenu), HitSpot::MenuButton),
                    Some(TitleButton::Branch) if head.heading.checkout => {
                        hand(Some(Action::Key(KeyAction::GitCheckout)), HitSpot::Branch)
                    }
                    Some(TitleButton::Close) => hand(Some(Action::Quit), HitSpot::CloseButton),
                    Some(TitleButton::Minimize) => hand(None, HitSpot::Minimize),
                    Some(TitleButton::Maximize) => hand(None, HitSpot::Maximize),
                    Some(TitleButton::Branch) | None => HitInfo::default(),
                })
            }
            AreaId::ResizeBorder => {
                let side = resize_direction_at(at, views)?;

                Some(HitInfo {
                    spot: HitSpot::WindowEdge(side),
                    cursor_icon: side.into(),
                    ..HitInfo::default()
                })
            }
            _ => None,
        }
    }
}

impl Layout {
    /// Нажатие в заголовке, на границе окна или панели: второе подряд в заголовке разворачивает
    /// окно, на границе панели возвращает ширину по умолчанию.
    fn press(&mut self, (area, spot): (&AreaId, HitSpot), clicks: usize, cx: &mut Cx<Self>) {
        match (area, spot) {
            (_, HitSpot::WindowEdge(side)) => cx.window(WindowOp::DragResize(side)),
            (_, HitSpot::Minimize) => cx.window(WindowOp::Minimize),
            (_, HitSpot::Maximize) => cx.window(WindowOp::ToggleMaximize),
            (AreaId::WindowBackground, HitSpot::Unnamed) => cx.window(match clicks % 2 {
                0 => WindowOp::ToggleMaximize,
                _ => WindowOp::DragMove,
            }),
            (_, HitSpot::PanelDivider) if clicks > 1 => {
                self.resize(cx, |sizes| sizes.panel = DEFAULT_PANEL_WIDTH)
            }
            (_, HitSpot::PaneDivider) if clicks > 1 => {
                self.resize(cx, |sizes| sizes.left_share = DEFAULT_LEFT_SHARE)
            }
            (_, HitSpot::PanelDivider | HitSpot::PaneDivider) => {
                cx.capture_pointer(PointerCapture::Drag)
            }
            (AreaId::PaneCorners, HitSpot::EditorMargin) => {
                cx.send(PanesMsg::FocusPane { right: true });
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

    /// Границу панели файлов тянут к точке `x` окна: не дальше его середины.
    fn drag_panel_divider(&mut self, x: f64, cx: &mut Cx<Self>) {
        let scale = cx.style().scale.ui;
        let half = cx.read::<Window>(&()).map_or(0.0, |it| it.width as f32) / scale / 2.0;
        let width = pepe_ui::draw::layout::panel_width(x, scale);
        self.resize(cx, |sizes| {
            sizes.panel = width.min(half).max(MIN_PANEL_WIDTH)
        });
    }

    /// Границу между панелями редактора тянут к точке `x` окна.
    fn drag_pane_divider(&mut self, x: f64, cx: &mut Cx<Self>) {
        let Some(WindowLayoutView {
            columns: [left, right],
            dividers: [_, Some(gap)],
            ..
        }) = cx.read::<WindowLayout>(&())
        else {
            return;
        };
        let room = (left.width + right.width) as f64;
        let from = left.left as f64 + gap.width as f64 / 2.0;
        let share = ((x - from) / room.max(1.0)) as f32;
        self.resize(cx, |sizes| {
            sizes.left_share = share.clamp(MIN_LEFT_SHARE, 1.0 - MIN_LEFT_SHARE)
        });
    }
}
