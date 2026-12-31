//! Раскладка окна: его корень, заголовок и граница и места, которые корень даёт своим детям.

mod geometry;
mod labels;
pub mod msg;
pub mod view;

use std::{path::PathBuf, sync::Arc, time::Instant};

use labels::{paint_dividers, paint_tooltip};
use msg::LayoutMsg;
use pepe_lib::editor::split_tree::Axis;
use pepe_ui::{
    draw::{
        self, DrawList, Item, UiStyle,
        code::FILL_SELECTED,
        parts::TitleBar,
        title::{TitleBarLayout, TitleButton},
    },
    picture::{Picture, shrink},
};
use view::{
    DEFAULT_PANEL_WIDTH, Favicon, FaviconView, FilesPanelWidth, HeadingTexts, MIN_PANEL_WIDTH,
    PANE_CORNERS, RESIZE_BORDER, TOOLTIP, TitleIcon, TitleIconView, WINDOW_BACKGROUND,
    WindowLayout, WindowLayoutView,
};

use crate::exec::{
    Component, ComponentId, ComputeView, Cx, Deadline, RedrawNeed, TrackedMap, TrackingReader,
    ViewReader, ViewTypeId, WindowOp,
    input::{
        Action, Button, CursorIcon, HitInfo, HitSpot, Input, KeyAction, PointerCapture,
        ResizeDirection, TooltipContent, TooltipText,
    },
    view::{
        Area, AreaId, AreaKey, AreaKind, AreaView, EDITOR, Place, PlaceId, PlaceView, Point,
        Project, ROOT, Rect, Tooltip, Window,
    },
    views_from_state,
};
use crate::{
    config::view::Style,
    files::view::{COLLAPSED_PANEL, PANEL},
    panes::{
        msg::PanesMsg,
        view::{DropPreview, PaneRects, SplitLayout},
    },
    status::view::{STATUS_AREA, next_spinner_frame, spinner_frame},
    vcs::view::BranchLabel,
};
use geometry::{
    areas_around_panes, dividers, pages, project_menu_point, refresh_button_rect,
    resize_direction_at, title_bar,
};

const SWITCH_DEADLINE: &str = "кадр переключения ветки";

/// Кнопка заголовка, у которой указатель стоит в `spot`.
fn title_button(spot: HitSpot) -> Option<TitleButton> {
    Some(match spot {
        HitSpot::MenuButton => TitleButton::Project,
        HitSpot::Branch => TitleButton::Branch,
        HitSpot::OpenRequest => TitleButton::OpenRequest,
        HitSpot::CloseRequest => TitleButton::CloseRequest,
        HitSpot::RefreshRequest => TitleButton::RefreshRequest,
        HitSpot::Minimize => TitleButton::Minimize,
        HitSpot::Maximize => TitleButton::Maximize,
        HitSpot::CloseButton => TitleButton::Close,
        _ => return None,
    })
}

struct Icon(Arc<Picture>);

struct AreaState {
    view: AreaView,
}

struct AreaPlace;

struct Sizes {
    /// Ширина панели файлов; у свёрнутой - та, с которой она вернётся.
    panel: f32,
    panel_collapsed: bool,
}

impl Default for Sizes {
    fn default() -> Self {
        Sizes {
            panel: DEFAULT_PANEL_WIDTH,
            panel_collapsed: false,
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
    sizes: Sizes[id: ()] => { FilesPanelWidth(id), WindowLayout(id) }
    favicon: Icon[id: ()] => { Favicon(id), TitleIcon(id) }
    areas: AreaState[id: AreaId] => { Area(AreaKey { component: ComponentId::Layout, area: id }) }
    places: AreaPlace[id: AreaKey] => { Place(PlaceId { area: id, parent: ROOT }) }
} }

impl ComputeView<TitleIcon> for Icon {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> TitleIconView {
        views.read::<Style>(&());
        let size = (TitleBarLayout::ICON * views.style().scale.ui).round() as usize;

        TitleIconView {
            size,
            pixels: shrink(&self.0, (size, size)).into(),
        }
    }
}

impl ComputeView<Favicon> for Icon {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> FaviconView {
        FaviconView(Arc::clone(&self.0))
    }
}

fn has_project(root: Option<&PathBuf>) -> bool {
    root.is_some_and(|root| !root.as_os_str().is_empty())
}

impl ComputeView<FilesPanelWidth> for Sizes {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> f32 {
        let is_panel_shown = !self.panel_collapsed && has_project(views.read::<Project>(&()));

        if is_panel_shown { self.panel } else { 0.0 }
    }
}

impl ComputeView<WindowLayout> for Sizes {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> WindowLayoutView {
        let window = views.read::<Window>(&());
        let Some((window, panel_width)) = window.zip(views.read::<FilesPanelWidth>(&())) else {
            return WindowLayoutView::default();
        };
        let layout = pepe_ui::draw::layout::layout(
            (window.width as usize, window.height as usize),
            views.style().scale.ui,
            *panel_width,
            has_project(views.read::<Project>(&())),
        );
        let panel_gap = pepe_ui::draw::layout::panel_gap(&layout);

        WindowLayoutView {
            panel: layout.panel,
            collapsed_panel: layout.collapsed_panel,
            editor: layout.pane,
            panel_divider: panel_gap.map(|(left, width)| draw::PixelRect {
                left,
                width,
                ..layout.panel
            }),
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
        let title_height = pepe_ui::draw::title::title_height(scale.ui) as f64;
        let window_layout = views.read::<WindowLayout>(&()).copied().unwrap_or_default();
        let editor = window_layout.editor;
        let (left, editor_width) = (editor.left as f64, editor.width as f64);
        let status_height = (scale.size(pepe_ui::draw::parts::STATUS_BAR_HEIGHT) as f64)
            .min((height - title_height).max(0.0));
        let content_height = (height - title_height - status_height).max(0.0);
        let rect = match area {
            area if *area == PANEL => window_layout.panel.into(),
            area if *area == COLLAPSED_PANEL => window_layout.collapsed_panel.into(),
            // Место у подсказки, если она есть, - всё окно.
            area if *area == TOOLTIP && views.read::<Tooltip>(&()).is_none_or(Option::is_none) => {
                Rect::default()
            }
            area if [ROOT, RESIZE_BORDER, TOOLTIP].contains(area) => {
                Rect::new(0.0, 0.0, width, height)
            }
            area if *area == WINDOW_BACKGROUND => Rect::new(0.0, 0.0, width, title_height),
            area if *area == STATUS_AREA => {
                Rect::new(0.0, height - status_height, width, status_height)
            }
            area if *area == PANE_CORNERS => Rect::new(0.0, title_height, width, content_height),
            _ => Rect::new(left, title_height, editor_width, content_height),
        };

        rect.into()
    }
}

impl Default for Layout {
    fn default() -> Self {
        let root = AreaView::without_keys(AreaKind::Pane);
        let window_background = AreaView::without_keys(AreaKind::WindowBackground);
        let resize_border = AreaView::without_keys(AreaKind::ResizeBorder);
        let pane_corners = AreaView::without_keys(AreaKind::PaneCorners);
        let tooltip = AreaView::without_keys(AreaKind::Floating);

        Layout {
            areas: TrackedMap::with_initial([
                (AreaId::Root, AreaState { view: root }),
                (
                    AreaId::WindowBackground,
                    AreaState {
                        view: window_background,
                    },
                ),
                (
                    AreaId::ResizeBorder,
                    AreaState {
                        view: resize_border,
                    },
                ),
                (AreaId::PaneCorners, AreaState { view: pane_corners }),
                (AreaId::Tooltip, AreaState { view: tooltip }),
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
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Pointer {
                at,
                spot,
                clicks,
                button: Button::Left,
                ..
            } => self.press((area, spot, at), clicks, cx),
            Input::Drag {
                at,
                spot: HitSpot::PanelDivider,
                ..
            } => self.drag_panel_divider(at.x, cx),
            Input::Drag {
                at,
                spot: HitSpot::PaneDivider(pane_after),
                ..
            } => cx.send(PanesMsg::DragDivider { pane_after, at }),
            _ => {}
        }
    }

    /// Рамка и границы сами не прокручиваются, поэтому колесо над ними достаётся тексту.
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
        now: Instant,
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
                let texts = HeadingTexts::new(views);
                if let Some(title) = title_bar(&texts, views) {
                    let icon = views.read::<TitleIcon>(&());
                    let icon = icon.map(|icon| (icon.size, &icon.pixels));
                    let hovered = views.hovered_spot(&WINDOW_BACKGROUND);
                    let hovered = hovered.and_then(title_button);
                    let since = texts.switching_since();
                    let frame = since.map_or(0, |since| spinner_frame(since, now));
                    title.paint(icon, hovered, frame, out);
                }
            }
            AreaId::Tooltip => paint_tooltip(style, views, out),
            // Нижние углы страниц скругляются здесь; границы рисуются поверх них.
            AreaId::PaneCorners => {
                if let Some(preview_rect) = views.read::<DropPreview>(&()).copied().flatten() {
                    let draw::PixelRect {
                        left,
                        top,
                        width,
                        height,
                    } = preview_rect.area();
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
                    for (x, toward_x) in [(left + radius, -1.0), (right - radius, 1.0)] {
                        out.push(Item::Fillet {
                            center: (x, bottom),
                            radius,
                            corner_direction: (toward_x, 1.0),
                            color: theme.chrome,
                        });
                    }
                }
                paint_dividers(style, views, out);
            }
            _ => {}
        }
    }

    /// Когда показать следующий кадр кольца у ветки, на которую идёт переключение.
    fn next_deadline(&self, now: Instant, views: &ViewReader) -> Option<Deadline> {
        let since = views.read::<BranchLabel>(&())?.switching_since?;

        Some(Deadline {
            at: next_spinner_frame(since, now),
            redraw: RedrawNeed::AtDeadline,
            name: SWITCH_DEADLINE,
        })
    }

    /// Размеры панелей остаются. Значок приложения тоже: второй раз его не прочтут.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Layout {
            sizes: std::mem::take(&mut self.sizes),
            favicon: std::mem::take(&mut self.favicon),
            ..Layout::default()
        };
    }
}

impl Layout {
    fn window_hit_test(&self, area: &AreaId, at: Point, views: &ViewReader) -> Option<HitInfo> {
        let button_hit = |action, spot| HitInfo {
            action,
            spot,
            cursor_icon: CursorIcon::Pointer,
            ..HitInfo::default()
        };
        match area {
            AreaId::Root => Some(HitInfo::default()),
            // Границы проверяются первыми: зазор между панелями лежит в области редактора.
            AreaId::PaneCorners => {
                let mut dividers = dividers(views).into_iter();
                if let Some((spot, _, axis)) =
                    dividers.find(|(_, gap, _)| Rect::from(*gap).contains(at))
                {
                    return Some(HitInfo {
                        spot,
                        cursor_icon: match axis {
                            Axis::Across => CursorIcon::EwResize,
                            Axis::Down => CursorIcon::NsResize,
                        },
                        ..HitInfo::default()
                    });
                }
                // Свободное место справа от редактора относится к нему.
                let editor = views.read::<WindowLayout>(&())?.editor;
                let editor = Some(Rect::from(editor)).filter(|editor| !editor.is_empty())?;
                let is_in_margin = at.x >= editor.x + editor.width
                    && (editor.y..editor.y + editor.height).contains(&at.y);

                is_in_margin.then(|| HitInfo {
                    spot: HitSpot::EditorMargin,
                    ..HitInfo::default()
                })
            }
            AreaId::WindowBackground => {
                let texts = HeadingTexts::new(views);
                let title = title_bar(&texts, views)?;
                let button = title.button_at((at.x as f32, at.y as f32));
                // Неактивная кнопка не нажимается, но и окно за неё не тянут.
                let disabled_spot = match button {
                    Some(TitleButton::Branch) => Some(HitSpot::Branch),
                    Some(TitleButton::OpenRequest) => Some(HitSpot::OpenRequest),
                    _ => None,
                };
                if let Some(spot) = disabled_spot.filter(|_| title.heading.is_switching) {
                    return Some(HitInfo {
                        spot,
                        ..HitInfo::default()
                    });
                }

                Some(match button {
                    Some(TitleButton::Project) => {
                        button_hit(Some(Action::MainMenu), HitSpot::MenuButton)
                    }
                    Some(TitleButton::OpenRequest) => button_hit(
                        Some(Action::Key(KeyAction::GitReview)),
                        HitSpot::OpenRequest,
                    ),
                    Some(TitleButton::CloseRequest) => button_hit(
                        Some(Action::Key(KeyAction::GitCloseRequest)),
                        HitSpot::CloseRequest,
                    ),
                    Some(TitleButton::RefreshRequest) => HitInfo {
                        tooltip: texts.refresh_note().map(|text| TooltipContent {
                            text: TooltipText::Text(text.into()),
                            anchor: refresh_button_rect(&title),
                        }),
                        ..button_hit(
                            Some(Action::Key(KeyAction::GitRefreshRequest)),
                            HitSpot::RefreshRequest,
                        )
                    },
                    Some(TitleButton::Branch) if title.heading.request.is_none() => {
                        button_hit(Some(Action::Key(KeyAction::GitBranches)), HitSpot::Branch)
                    }
                    Some(TitleButton::Close) => {
                        button_hit(Some(Action::Quit), HitSpot::CloseButton)
                    }
                    Some(TitleButton::Minimize) => button_hit(None, HitSpot::Minimize),
                    Some(TitleButton::Maximize) => button_hit(None, HitSpot::Maximize),
                    Some(TitleButton::Branch) | None => HitInfo::default(),
                })
            }
            AreaId::ResizeBorder => {
                let direction = resize_direction_at(at, views)?;

                Some(HitInfo {
                    spot: HitSpot::WindowEdge(direction),
                    cursor_icon: direction.into(),
                    ..HitInfo::default()
                })
            }
            _ => None,
        }
    }
}

impl Layout {
    /// Нажатие в заголовке, на границе окна или панели. Второе подряд разворачивает окно, если оно
    /// в заголовке, и возвращает ширину по умолчанию, если на границе панели.
    fn press(
        &mut self,
        (area, spot, at): (&AreaId, HitSpot, Point),
        clicks: usize,
        cx: &mut Cx<Self>,
    ) {
        match (area, spot) {
            (_, HitSpot::WindowEdge(direction)) => cx.window(WindowOp::DragResize(direction)),
            (_, HitSpot::Minimize) => cx.window(WindowOp::Minimize),
            (_, HitSpot::Maximize) => cx.window(WindowOp::ToggleMaximize),
            (AreaId::WindowBackground, HitSpot::Unnamed) => cx.window(match clicks % 2 {
                0 => WindowOp::ToggleMaximize,
                _ => WindowOp::DragMove,
            }),
            (_, HitSpot::PanelDivider) if clicks > 1 => {
                self.resize(cx, |sizes| sizes.panel = DEFAULT_PANEL_WIDTH)
            }
            (_, HitSpot::PaneDivider(after)) if clicks > 1 => {
                cx.send(PanesMsg::ResetDivider(after))
            }
            (_, HitSpot::PanelDivider | HitSpot::PaneDivider(_)) => {
                cx.capture_pointer(PointerCapture::Drag)
            }
            (AreaId::PaneCorners, HitSpot::EditorMargin) => cx.send(PanesMsg::FocusAt(at)),
            _ => {}
        }
    }

    fn resize(&mut self, cx: &mut Cx<Self>, change: impl FnOnce(&mut Sizes)) {
        if let Some(sizes) = self.sizes.get_mut(&(), cx) {
            change(sizes);
        }
    }

    /// Границу панели файлов тянут к точке `x` окна, но не дальше его середины. Наименьшая ширина
    /// панели важнее: в самом узком окне она заходит и за середину.
    fn drag_panel_divider(&mut self, x: f64, cx: &mut Cx<Self>) {
        let scale = cx.style().scale.ui;
        let half_window = cx
            .read::<Window>(&())
            .map_or(0.0, |window| window.width as f32)
            / scale
            / 2.0;
        let width = pepe_ui::draw::layout::panel_width(x, scale);
        self.resize(cx, |sizes| {
            sizes.panel = width.min(half_window).max(MIN_PANEL_WIDTH)
        });
    }
}
