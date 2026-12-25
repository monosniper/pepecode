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

use super::view::{
    COLLAPSED_PANEL, PANEL, PanelList, PanelTab, PanelTabView, TREE, panel_list_area,
};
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
        let list = views.read::<PanelList>(&area.component);
        let footer_height = match list.is_some_and(|list| list.is_tab) {
            true => 0.0,
            false => header_height,
        };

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
                (height - header_height - footer_height).max(0.0),
            )
            .into()
        })
    }
}

/// Сегменты шапки, которые откроют списки компонента: того, чей список показан, а без списков -
/// любого.
pub(super) fn panel_tabs<'a>(lists: &[ComponentId], views: &ViewReader<'a>) -> &'a [PanelTabView] {
    let tabs = match lists.last() {
        Some(component) => views.read::<PanelTab>(component),
        None => views
            .ids::<PanelTab>()
            .find_map(|component| views.read::<PanelTab>(component)),
    };

    tabs.map_or(&[], |tabs| tabs)
}

/// Подписи сегментов шапки: "Файлы", показанный список и те, что можно открыть, и номер
/// показанного.
fn header_tabs(lists: &[ComponentId], views: &ViewReader) -> (Vec<(String, Option<usize>)>, usize) {
    let list = lists
        .last()
        .and_then(|component| views.read::<PanelList>(component));
    let tabs = panel_tabs(lists, views);
    let shown_index = list.and_then(|list| tabs.iter().position(|tab| tab.label == list.label));
    let tabs = tabs.iter().map(|tab| (tab.label, tab.count));
    // Список на время стоит вместо вкладок.
    let list = list
        .filter(|_| shown_index.is_none())
        .map(|it| (it.label, it.count));
    let is_temporary = list.is_some();
    let segments = tabs.filter(|_| !is_temporary).chain(list);
    let segments =
        segments.map(|(label, count)| (t(label).to_owned(), (count > 0).then_some(count)));
    let segments = [(t(UiText::Files).to_owned(), None)]
        .into_iter()
        .chain(segments);

    (
        segments.collect(),
        match lists.is_empty() {
            true => 0,
            false => 1 + shown_index.unwrap_or(0),
        },
    )
}

impl Panel {
    /// Есть ли у панели подвал: место показанной вкладки доходит до самого низа.
    fn has_footer(&self, views: &ViewReader) -> bool {
        let list = (self.lists.last()).and_then(|component| views.read::<PanelList>(component));

        !list.is_some_and(|list| list.is_tab)
    }

    /// Вызывает `use_header` с шапкой панели. Кнопка нового файла в ней есть, только пока видно
    /// дерево.
    fn with_header<R>(&self, views: &ViewReader, use_header: impl FnOnce(&FilesHeader) -> R) -> R {
        let (segments, active_segment) = header_tabs(&self.lists, views);

        use_header(&FilesHeader {
            segments: &segments,
            active_segment,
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
        let button = settings_button_rect(style_and_fonts, panel.area());
        if self.has_footer(views) && button.contains(point) {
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
            if self.has_footer(views) {
                painter.files_footer(panel, hovered_spot == Some(HitSpot::SettingsButton));
            }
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
