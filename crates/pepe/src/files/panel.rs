//! Панель файлов и полоска вместо спрятанной: что на месте дерева, шапка, подвал.

use pepe_ui::{
    draw::{
        self,
        pen::{Head, HeadPlace, HeadSpot, Pen, footer_height, rail_buttons, setup_button},
    },
    keys::Act as K,
    text::{Text, t},
};

use super::view::{PANEL, PanelList, PanelTab, RAIL, SegmentView, TREE, listing};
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
pub(super) struct Slot;

pub(super) struct Rail;

impl ComputeView<Area> for Panel {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            focused_child: Some(self.lists.last().map_or(TREE, |part| listing(*part))),
            click_only_closes_menu: true,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl ComputeView<Area> for Rail {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            click_only_closes_menu: true,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl ComputeView<Place> for Slot {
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
pub(super) fn segment<'a>(lists: &[ComponentId], seen: &ViewReader<'a>) -> Option<&'a SegmentView> {
    if !lists.is_empty() {
        return None;
    }

    seen.ids::<PanelTab>()
        .find_map(|part| seen.read::<PanelTab>(part))
}

/// Сегменты шапки: дерево и показанный список или сегмент без списка.
fn segments(lists: &[ComponentId], seen: &ViewReader) -> Vec<(String, Option<usize>)> {
    let list = lists.last().and_then(|part| seen.read::<PanelList>(part));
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
    fn head<R>(&self, seen: &ViewReader, work: impl FnOnce(&Head) -> R) -> R {
        let segments = segments(&self.lists, seen);

        work(&Head {
            segments: &segments,
            on: usize::from(!self.lists.is_empty()),
            add: segments.len() == 1,
        })
    }

    /// Место кнопки шапки `spot` в окне.
    pub(super) fn button(&self, spot: HeadSpot, seen: &ViewReader) -> Option<Rect> {
        let panel = seen.place(&PANEL)?.1.rect;
        let by = (seen.look(), seen.fonts());
        let place = self.head(seen, |head| HeadPlace::new(by, panel.width as usize, head));

        Some(within(panel, place.rect(spot)?))
    }

    pub(super) fn under(&self, at: Point, seen: &ViewReader) -> Option<HitInfo> {
        let panel = seen.place(&PANEL)?.1.rect;
        let by = (seen.look(), seen.fonts());
        let point = (at.x - panel.x, at.y - panel.y);
        if setup_button(by, panel.area()).contains(point) {
            return Some(setup(None));
        }
        let place = self.head(seen, |head| HeadPlace::new(by, panel.width as usize, head));
        let Some(spot) = place.under(point) else {
            return Some(HitInfo::default());
        };

        Some(match spot {
            HeadSpot::Add => hand(Some(Action::Menu), InputSource::FilesPanelHeader(spot)),
            _ => hand(None, InputSource::FilesPanelHeader(spot)),
        })
    }

    pub(super) fn paint(&self, panel: draw::Area, seen: &ViewReader, pen: &mut Pen) {
        let hot = seen.hovered_source(&PANEL);
        let lit = match hot {
            Some(InputSource::FilesPanelHeader(spot)) => Some(spot),
            _ => None,
        };
        pen.part(panel, |pen| {
            self.head(seen, |head| pen.files_head(panel.width, head, lit));
            pen.files_footer(panel, hot == Some(InputSource::SettingsButton));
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

fn hand(act: Option<Action>, source: InputSource) -> HitInfo {
    HitInfo {
        action: act,
        source,
        cursor: Cursor::Pointer,
        ..HitInfo::default()
    }
}

/// Кнопка настроек.
fn setup(tip: Option<TooltipContent>) -> HitInfo {
    HitInfo {
        tooltip: tip,
        ..hand(
            Some(Action::Key(K::SettingsOpen)),
            InputSource::SettingsButton,
        )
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

    pub(super) fn under(at: Point, seen: &ViewReader) -> Option<HitInfo> {
        let rail = seen.place(&RAIL)?.1.rect;
        let buttons = rail_buttons(seen.look(), Self::inside(rail));
        let point = (at.x - rail.x, at.y - rail.y);
        let Some(index) = buttons.iter().position(|rect| rect.contains(point)) else {
            return Some(HitInfo::default());
        };
        let tip = |name, act| TooltipContent {
            text: TooltipText::Button {
                name: t(name),
                action: Some(act),
            },
            anchor: within(rail, buttons[index]),
        };

        Some(match index {
            0 => HitInfo {
                tooltip: Some(tip(Text::Files, K::PanelFiles)),
                ..hand(
                    Some(Action::Key(K::PanelFiles)),
                    InputSource::CollapsedPanel,
                )
            },
            _ => setup(Some(tip(Text::Settings, K::SettingsOpen))),
        })
    }

    pub(super) fn paint(rail: Rect, seen: &ViewReader, pen: &mut Pen) {
        let lit = match seen.hovered_source(&RAIL) {
            Some(InputSource::CollapsedPanel) => Some(0),
            Some(InputSource::SettingsButton) => Some(1),
            _ => None,
        };
        pen.part(rail.area(), |pen| pen.files_rail(Self::inside(rail), lit));
    }
}
