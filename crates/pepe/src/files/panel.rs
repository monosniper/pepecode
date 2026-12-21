//! Панель файлов и полоска вместо спрятанной: что на месте дерева, шапка, подвал.

use pepe_ui::{
    draw::{
        self,
        pen::{
            FilesHeader, FilesHeaderLayout, FilesHeaderSpot, Pen, footer_height, rail_buttons,
            setup_button,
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
    input::{Action, Cursor, HitInfo, InputSource, TooltipContent, TooltipText},
    view::{Area, AreaKind, AreaRef, AreaView, Place, PlaceView, Point, Rect},
};

/// Списки на месте дерева, открытый последним - последний.
#[derive(Debug, Default)]
pub(super) struct Panel {
    pub(super) lists: Vec<ComponentId>,
}

/// Дерево или список в панели.
pub(super) struct ContentPlace;

pub(super) struct CollapsedPanel;

impl ComputeView<Area> for Panel {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            focused_child: Some(
                self.lists
                    .last()
                    .map_or(TREE, |part| panel_list_area(*part)),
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
    /// Место между шапкой и подвалом - у выбранного в панели.
    fn compute_view(&self, area: &AreaRef, seen: &mut TrackingReader) -> PlaceView {
        let active = seen
            .read::<Area>(&PANEL)
            .and_then(|it| it.focused_child.as_ref());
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
pub(super) fn panel_tab<'a>(
    lists: &[ComponentId],
    seen: &ViewReader<'a>,
) -> Option<&'a PanelTabView> {
    if !lists.is_empty() {
        return None;
    }

    seen.ids::<PanelTab>()
        .find_map(|part| seen.read::<PanelTab>(part))
}

/// Сегменты шапки: дерево и показанный список или сегмент без списка.
fn header_tabs(lists: &[ComponentId], seen: &ViewReader) -> Vec<(String, Option<usize>)> {
    let list = lists.last().and_then(|part| seen.read::<PanelList>(part));
    let list = list.map(|it| (it.label, it.count));
    let list = list.or_else(|| panel_tab(lists, seen).map(|it| (it.label, it.count)));
    let list = list.map(|(label, count)| (t(label).to_owned(), Some(count)));

    [(t(UiText::Files).to_owned(), None)]
        .into_iter()
        .chain(list)
        .collect()
}

impl Panel {
    /// Вызывает `work` с шапкой: кнопка нового файла - над деревом.
    fn with_header<R>(&self, seen: &ViewReader, work: impl FnOnce(&FilesHeader) -> R) -> R {
        let segments = header_tabs(&self.lists, seen);

        work(&FilesHeader {
            segments: &segments,
            on: usize::from(!self.lists.is_empty()),
            add: segments.len() == 1,
        })
    }

    /// Место кнопки шапки `spot` в окне.
    pub(super) fn button(&self, spot: FilesHeaderSpot, seen: &ViewReader) -> Option<Rect> {
        let panel = seen.place(&PANEL)?.1.rect;
        let by = (seen.look(), seen.fonts());
        let place = self.with_header(seen, |head| {
            FilesHeaderLayout::new(by, panel.width as usize, head)
        });

        Some(to_window_rect(panel, place.rect(spot)?))
    }

    pub(super) fn under(&self, at: Point, seen: &ViewReader) -> Option<HitInfo> {
        let panel = seen.place(&PANEL)?.1.rect;
        let by = (seen.look(), seen.fonts());
        let point = (at.x - panel.x, at.y - panel.y);
        if setup_button(by, panel.area()).contains(point) {
            return Some(settings_button(None));
        }
        let place = self.with_header(seen, |head| {
            FilesHeaderLayout::new(by, panel.width as usize, head)
        });
        let Some(spot) = place.under(point) else {
            return Some(HitInfo::default());
        };

        Some(match spot {
            FilesHeaderSpot::Add => {
                button_under(Some(Action::Menu), InputSource::FilesPanelHeader(spot))
            }
            _ => button_under(None, InputSource::FilesPanelHeader(spot)),
        })
    }

    pub(super) fn paint(&self, panel: draw::Area, seen: &ViewReader, pen: &mut Pen) {
        let hot = seen.hovered_source(&PANEL);
        let lit = match hot {
            Some(InputSource::FilesPanelHeader(spot)) => Some(spot),
            _ => None,
        };
        pen.part(panel, |pen| {
            self.with_header(seen, |head| pen.files_head(panel.width, head, lit));
            pen.files_footer(panel, hot == Some(InputSource::SettingsButton));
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

fn button_under(act: Option<Action>, source: InputSource) -> HitInfo {
    HitInfo {
        action: act,
        source,
        cursor: Cursor::Pointer,
        ..HitInfo::default()
    }
}

/// Кнопка настроек.
fn settings_button(tip: Option<TooltipContent>) -> HitInfo {
    HitInfo {
        tooltip: tip,
        ..button_under(
            Some(Action::Key(KeyAction::SettingsOpen)),
            InputSource::SettingsButton,
        )
    }
}

impl CollapsedPanel {
    /// Место полоски, считая от её угла.
    fn local_area(rail: Rect) -> draw::Area {
        draw::Area {
            left: 0,
            top: 0,
            ..rail.area()
        }
    }

    pub(super) fn under(at: Point, seen: &ViewReader) -> Option<HitInfo> {
        let rail = seen.place(&COLLAPSED_PANEL)?.1.rect;
        let buttons = rail_buttons(seen.look(), Self::local_area(rail));
        let point = (at.x - rail.x, at.y - rail.y);
        let Some(index) = buttons.iter().position(|rect| rect.contains(point)) else {
            return Some(HitInfo::default());
        };
        let tip = |name, act| TooltipContent {
            text: TooltipText::Button {
                name: t(name),
                action: Some(act),
            },
            anchor: to_window_rect(rail, buttons[index]),
        };

        Some(match index {
            0 => HitInfo {
                tooltip: Some(tip(UiText::Files, KeyAction::PanelFiles)),
                ..button_under(
                    Some(Action::Key(KeyAction::PanelFiles)),
                    InputSource::CollapsedPanel,
                )
            },
            _ => settings_button(Some(tip(UiText::Settings, KeyAction::SettingsOpen))),
        })
    }

    pub(super) fn paint(rail: Rect, seen: &ViewReader, pen: &mut Pen) {
        let lit = match seen.hovered_source(&COLLAPSED_PANEL) {
            Some(InputSource::CollapsedPanel) => Some(0),
            Some(InputSource::SettingsButton) => Some(1),
            _ => None,
        };
        pen.part(rail.area(), |pen| {
            pen.files_rail(Self::local_area(rail), lit)
        });
    }
}
