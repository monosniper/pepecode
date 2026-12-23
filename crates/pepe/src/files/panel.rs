//! Раскрытая и свёрнутая панель файлов: шапка, подвал и место для дерева или списка между ними.

use pepe_ui::{
    draw::{
        self,
        parts::{
            FilesHeader, FilesHeaderLayout, FilesHeaderSpot, Painter, collapsed_panel_buttons,
            footer_height, settings_button_rect,
        },
    },
    keys::KeyAction,
    text::{UiText, t},
};

use super::view::{COLLAPSED_PANEL, PANEL, PanelList, PanelTab, TREE, panel_list_area};
use crate::exec::{
    ComponentId, ComputeView, TrackingReader, ViewReader,
    input::{Action, CursorIcon, HitInfo, HitSpot, TooltipContent, TooltipText},
    view::{Area, AreaKey, AreaKind, AreaView, Place, PlaceView, Point, Rect},
};

/// Панель файлов и списки, показанные на месте дерева: виден последний, он открыт позже всех.
#[derive(Debug, Default)]
pub(super) struct Panel {
    pub(super) lists: Vec<ComponentId>,
}

/// Место дерева или списка внутри панели.
pub(super) struct ContentPlace;

pub(super) struct CollapsedPanel;

impl ComputeView<Area> for Panel {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            focused_child: Some(
                self.lists
                    .last()
                    .map_or(TREE, |component| panel_list_area(*component)),
            ),
            click_only_closes_menu: true,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl ComputeView<Area> for CollapsedPanel {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            click_only_closes_menu: true,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl ComputeView<Place> for ContentPlace {
    /// Между шапкой и подвалом стоит только то, что панель сейчас показывает.
    fn compute_view(&self, area: &AreaKey, views: &mut TrackingReader) -> PlaceView {
        let active = views
            .read::<Area>(&PANEL)
            .and_then(|it| it.focused_child.as_ref());
        let panel_place = views.place(&PANEL).filter(|_| active == Some(area));
        let header_height = footer_height(views.style().scale.ui) as f64;

        panel_place.map_or(PlaceView::default(), |(_, place)| {
            let Rect {
                x,
                y,
                width,
                height,
            } = place.rect;

            Rect::new(
                x,
                y + header_height,
                width,
                (height - 2.0 * header_height).max(0.0),
            )
            .into()
        })
    }
}

/// Сегмент шапки: подпись, число строк, чей список он показывает (`None` - дерево) и действие,
/// которое этот список открывает.
pub(super) struct Segment {
    label: UiText,
    count: Option<usize>,
    pub(super) component: Option<ComponentId>,
    pub(super) action: Option<KeyAction>,
}

/// Сегменты шапки: "Файлы", списки, которые можно открыть, и показанный, если его среди них нет.
pub(super) fn segments(lists: &[ComponentId], views: &ViewReader) -> Vec<Segment> {
    let files = Segment {
        label: UiText::Files,
        count: None,
        component: None,
        action: None,
    };
    let tabs = views.ids::<PanelTab>().filter_map(|component| {
        let tab = views.read::<PanelTab>(component)?;

        Some(Segment {
            label: tab.label,
            count: tab.count,
            component: Some(*component),
            action: Some(tab.act),
        })
    });
    let mut segments: Vec<Segment> = std::iter::once(files).chain(tabs).collect();
    let shown = lists
        .last()
        .filter(|shown| segments.iter().all(|it| it.component != Some(**shown)));
    if let Some((shown, list)) = shown.and_then(|it| Some((*it, views.read::<PanelList>(it)?))) {
        segments.push(Segment {
            label: list.label,
            count: list.count,
            component: Some(shown),
            action: None,
        });
    }

    segments
}

impl Panel {
    /// Вызывает `use_header` с шапкой панели. Кнопка нового файла в ней есть, только пока видно
    /// дерево.
    fn with_header<R>(&self, views: &ViewReader, use_header: impl FnOnce(&FilesHeader) -> R) -> R {
        let segments = segments(&self.lists, views);
        let shown = self.lists.last().copied();
        let on = segments.iter().position(|it| it.component == shown);
        let labels: Vec<_> = (segments.iter())
            .map(|segment| (t(segment.label).to_owned(), segment.count))
            .collect();

        use_header(&FilesHeader {
            segments: &labels,
            on: on.unwrap_or(0),
            add: self.lists.is_empty(),
        })
    }

    /// Где в окне кнопка шапки `spot`.
    pub(super) fn button_rect(&self, spot: FilesHeaderSpot, views: &ViewReader) -> Option<Rect> {
        let panel = views.place(&PANEL)?.1.rect;
        let style_and_fonts = (views.style(), views.fonts());
        let layout = self.with_header(views, |header| {
            FilesHeaderLayout::new(style_and_fonts, panel.width as usize, header)
        });

        Some(to_window_rect(panel, layout.rect(spot)?))
    }

    pub(super) fn hit_test(&self, at: Point, views: &ViewReader) -> Option<HitInfo> {
        let panel = views.place(&PANEL)?.1.rect;
        let style_and_fonts = (views.style(), views.fonts());
        let point = (at.x - panel.x, at.y - panel.y);
        if settings_button_rect(style_and_fonts, panel.area()).contains(point) {
            return Some(settings_button_hit(None));
        }
        let layout = self.with_header(views, |header| {
            FilesHeaderLayout::new(style_and_fonts, panel.width as usize, header)
        });
        let Some(spot) = layout.under(point) else {
            return Some(HitInfo::default());
        };

        Some(match spot {
            FilesHeaderSpot::Add => button_hit(Some(Action::Menu), HitSpot::FilesPanelHeader(spot)),
            _ => button_hit(None, HitSpot::FilesPanelHeader(spot)),
        })
    }

    pub(super) fn paint(&self, panel: draw::PixelRect, views: &ViewReader, painter: &mut Painter) {
        let hovered_spot = views.hovered_spot(&PANEL);
        let hovered = match hovered_spot {
            Some(HitSpot::FilesPanelHeader(spot)) => Some(spot),
            _ => None,
        };
        painter.part(panel, |painter| {
            self.with_header(views, |header| {
                painter.files_head(panel.width, header, hovered)
            });
            painter.files_footer(panel, hovered_spot == Some(HitSpot::SettingsButton));
        });
    }
}

fn to_window_rect(area: Rect, rect: draw::Rect) -> Rect {
    Rect::new(
        area.x + f64::from(rect.left),
        area.y + f64::from(rect.top),
        rect.width.into(),
        rect.height as f64,
    )
}

fn button_hit(action: Option<Action>, spot: HitSpot) -> HitInfo {
    HitInfo {
        action,
        spot,
        cursor_icon: CursorIcon::Pointer,
        ..HitInfo::default()
    }
}

fn settings_button_hit(tooltip: Option<TooltipContent>) -> HitInfo {
    HitInfo {
        tooltip,
        ..button_hit(
            Some(Action::Key(KeyAction::SettingsOpen)),
            HitSpot::SettingsButton,
        )
    }
}

impl CollapsedPanel {
    /// Прямоугольник свёрнутой панели, отсчитанный от её же угла.
    fn local_area(collapsed_panel: Rect) -> draw::PixelRect {
        draw::PixelRect {
            left: 0,
            top: 0,
            ..collapsed_panel.area()
        }
    }

    pub(super) fn hit_test(at: Point, views: &ViewReader) -> Option<HitInfo> {
        let collapsed_panel = views.place(&COLLAPSED_PANEL)?.1.rect;
        let buttons = collapsed_panel_buttons(views.style(), Self::local_area(collapsed_panel));
        let point = (at.x - collapsed_panel.x, at.y - collapsed_panel.y);
        let Some(index) = buttons.iter().position(|rect| rect.contains(point)) else {
            return Some(HitInfo::default());
        };
        let tooltip = |name, action| TooltipContent {
            text: TooltipText::Button {
                name: t(name),
                action: Some(action),
            },
            anchor: to_window_rect(collapsed_panel, buttons[index]),
        };

        Some(match index {
            0 => HitInfo {
                tooltip: Some(tooltip(UiText::Files, KeyAction::PanelFiles)),
                ..button_hit(
                    Some(Action::Key(KeyAction::PanelFiles)),
                    HitSpot::CollapsedPanel,
                )
            },
            _ => settings_button_hit(Some(tooltip(UiText::Settings, KeyAction::SettingsOpen))),
        })
    }

    pub(super) fn paint(collapsed_panel: Rect, views: &ViewReader, painter: &mut Painter) {
        let hovered = match views.hovered_spot(&COLLAPSED_PANEL) {
            Some(HitSpot::CollapsedPanel) => Some(0),
            Some(HitSpot::SettingsButton) => Some(1),
            _ => None,
        };
        painter.part(collapsed_panel.area(), |painter| {
            painter.files_rail(Self::local_area(collapsed_panel), hovered)
        });
    }
}
