//! Раскладка окна на части: панель файлов, две панели редактора на фоне окна, фон между ними,
//! граница с подписью ширины.

use crate::draw::{
    Area,
    pen::{files::tree::COLLAPSED_PANEL_WIDTH, tabs::tabs_height},
};

/// Зазор между фоном окна и панелями (`space-1-5`); он же - граница, за которую тянут панель.
pub const SPACE: f32 = 6.0;
/// Отступ над первой строкой текста на странице панели.
const PAGE_TOP: f32 = 6.0;
/// Скругление нижних углов страницы панели (`radius-sheet`).
pub const PAGE_RADIUS: f32 = 8.0;

/// Части окна.
pub struct Layout {
    /// Заголовок окна: сверху, во всю ширину.
    pub title: Area,
    /// Панель файлов: слева на фоне окна, между заголовком и строкой статуса.
    pub panel: Area,
    /// Свёрнутая панель у левого края окна; без неё ширина нулевая.
    pub rail: Area,
    /// Ряды вкладок: верх панели редактора, на фоне окна.
    pub tabs: Area,
    /// Страница панели редактора под вкладками: отступ над текстом, колонка авторов, редактор,
    /// предпросмотр; нижние углы скруглены.
    pub page: Area,
    /// Колонка авторов строк: слева от редактора; без неё ширина нулевая.
    pub blame: Area,
    /// Редактор: текст файла.
    pub pane: Area,
    /// Предпросмотр Markdown справа от редактора; без него ширина нулевая.
    pub preview: Area,
    /// Строка статуса: снизу, во всю ширину.
    pub status: Area,
    /// Полоса над просмотром файла не с текстом или хлебные крошки внизу страницы под редактором;
    /// без них высота нулевая.
    pub bar: Area,
    /// Панель редактора целиком: вкладки, страница и панель предпросмотра.
    pub active_pane: Area,
    /// Другая панель редактора; без неё ширина нулевая.
    pub other_pane: Area,
}

/// Состояние границы, которую тянут мышью.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DividerState {
    /// Под указателем.
    Hovered,
    /// Её тянут.
    Drag,
}

/// Две панели редактора: доля левой в месте под редактор и раскладывается ли правая.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneSplit {
    pub share: f32,
    pub right: bool,
}

/// Панель редактора: ряды вкладок сверху и страница под ними, текст - на странице под отступом.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneAreas {
    pub tabs: Area,
    pub sheet: Area,
    pub text: Area,
}

impl PaneAreas {
    /// Панель в области `area` с вкладками в `rows` рядов.
    pub fn new(area: Area, scale: f32, rows: usize) -> PaneAreas {
        let tabs = tabs_height(scale, rows).min(area.height);
        let pad = crate::draw::geom::scaled(PAGE_TOP, scale).min(area.height - tabs);
        let below = |from: usize| Area {
            top: area.top + from,
            height: area.height - from,
            ..area
        };

        PaneAreas {
            tabs: Area {
                height: tabs,
                ..area
            },
            sheet: below(tabs),
            text: below(tabs + pad),
        }
    }
}

/// Панель с предпросмотром справа долей `share` места текста, как в `layout`: панель без него,
/// место предпросмотра и зазор перед предпросмотром в этом месте. Отдельная панель предпросмотра
/// (`apart`, таблица) - во всю высоту панели; панель уже на её ширину и зазор.
pub fn with_preview(
    island: PaneAreas,
    share: f32,
    apart: bool,
    scale: f32,
) -> (PaneAreas, Area, usize) {
    let text = island.text;
    let aside = (text.width as f32 * share.clamp(0.0, 1.0)) as usize;
    let editor = text.width - aside;
    let mut cut = island;
    if !apart {
        cut.text.width = editor;
        let place = Area {
            left: text.left + editor,
            width: aside,
            ..text
        };
        return (cut, place, 0);
    }
    let gap = crate::draw::geom::scaled(SPACE, scale).min(editor);
    cut.tabs.width -= aside + gap;
    cut.sheet.width -= aside + gap;
    cut.text.width = editor - gap;
    let place = Area {
        left: cut.sheet.left + cut.sheet.width,
        top: island.tabs.top,
        width: gap + aside,
        height: island.sheet.top + island.sheet.height - island.tabs.top,
    };

    (cut, place, gap)
}

/// Делит место под редактор шириной `room` между двумя панелями: ширина левой, левый край и
/// ширина правой; `share` - доля левой.
pub fn split_panes(room: usize, scale: f32, share: f32) -> (usize, (usize, usize)) {
    let gap = crate::draw::geom::scaled(SPACE, scale);
    let rest = room.saturating_sub(gap);
    let left = ((rest as f32 * share).round() as usize).min(rest);

    (left, (left + gap, rest - left))
}

/// Место под редактор в окне шириной `width` при панели файлов шириной `panel` до масштабирования:
/// ширина панели, левый край и ширина места. Между ними и у краёв - фон окна.
pub fn editor_area(width: usize, scale: f32, panel: f32) -> (usize, (usize, usize)) {
    let gap = crate::draw::geom::scaled(SPACE, scale);
    let panel = ((panel * scale) as usize).min(width / 2);
    let left = if panel == 0 { gap } else { 2 * gap + panel };

    (panel, (left.min(width), width.saturating_sub(left + gap)))
}

/// Раскладка окна при панели файлов шириной `panel` (ноль - панель спрятана; `rail` - на её
/// месте свёрнутая панель с кнопкой, которая её возвращает), вкладках
/// в `tab_rows` рядов и колонке авторов строк шириной `blame` (ноль - колонки нет); в узком окне
/// панель занимает не больше его половины. Панель файлов и панель редактора стоят на фоне окна
/// с зазорами.
/// При двух панелях (`halves`) место под редактор делится зазором: раскладка - одной из них.
#[allow(clippy::too_many_arguments)]
pub fn layout(
    width: usize,
    height: usize,
    scale: f32,
    panel: f32,
    rail: bool,
    tab_rows: usize,
    blame: f32,
    preview: f32,
    halves: Option<PaneSplit>,
) -> Layout {
    let title = crate::draw::title::title_height(scale).min(height);
    let status =
        crate::draw::geom::scaled(crate::draw::pen::status::STATUS, scale).min(height - title);
    let middle = height - title - status;
    let gap = crate::draw::geom::scaled(SPACE, scale);
    let (panel, _) = self::editor_area(width, scale, panel);
    let rail = match panel == 0 && rail {
        true => crate::draw::geom::scaled(COLLAPSED_PANEL_WIDTH, scale).min(width / 2),
        false => 0,
    };
    let island = match (panel, rail) {
        (0, 0) => gap,
        (0, rail) => rail,
        (panel, _) => 2 * gap + panel,
    };
    let room = width.saturating_sub(island + gap);
    let (island, room, other) = match halves {
        Some(PaneSplit { share, right }) => {
            let (left, (from, rest)) = self::split_panes(room, scale, share);
            let (first, second) = ((island, left), (island + from, rest));
            let ((island, room), other) = if right {
                (second, first)
            } else {
                (first, second)
            };

            (island, room, other)
        }
        None => (island, room, (0, 0)),
    };
    let blame = ((blame * scale) as usize).min(room / 2);
    // Предпросмотр Markdown занимает долю `preview` места редактора справа.
    let rest = room - blame;
    let aside = (rest as f32 * preview.clamp(0.0, 1.0)) as usize;
    let editor = rest - aside;
    let area = |left, top, width, height| Area {
        left,
        top,
        width,
        height,
    };
    let own = area(island.min(width), title, room, middle);
    let PaneAreas { tabs, sheet, text } = PaneAreas::new(own, scale, tab_rows);
    let (text, below) = (text.top, text.height);

    Layout {
        title: area(0, 0, width, title),
        panel: area(gap.min(width), title, panel, middle),
        rail: area(0, title, rail, middle),
        tabs,
        page: sheet,
        blame: area(island.min(width), text, blame, below),
        pane: area(island.min(width) + blame, text, editor, below),
        preview: area(island.min(width) + blame + editor, text, aside, below),
        status: area(0, height - status, width, status),
        bar: area(island.min(width), sheet.top, 0, 0),
        active_pane: own,
        other_pane: area(
            other.0.min(width),
            title,
            other.1,
            middle * usize::from(other.1 > 0),
        ),
    }
}

/// Зазор между двумя панелями редактора: левый край и ширина; без второй панели - нет.
pub fn pane_gap(layout: &Layout) -> Option<(usize, usize)> {
    let (own, other) = (layout.active_pane, layout.other_pane);
    if other.width == 0 {
        return None;
    }
    let (left, right) = match own.left < other.left {
        true => (own, other),
        false => (other, own),
    };
    let from = left.left + left.width;

    Some((from, right.left.saturating_sub(from)))
}

/// Зазор между панелью файлов и первой панелью редактора, за который тянут панель: левый
/// край и ширина; без панели - нет.
pub fn panel_gap(layout: &Layout) -> Option<(usize, usize)> {
    let panel = layout.panel;
    if panel.width == 0 {
        return None;
    }
    let from = panel.left + panel.width;
    let island = match layout.other_pane.width > 0 {
        true => layout.active_pane.left.min(layout.other_pane.left),
        false => layout.active_pane.left,
    };

    Some((from, island.saturating_sub(from)))
}

/// Ширина панели файлов при масштабе 1, если её правую границу тянут к точке `x` окна.
pub fn panel_width(x: f64, scale: f32) -> f32 {
    (x / f64::from(scale)) as f32 - 1.5 * SPACE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_panes_share_the_editor_room_across_a_gap() {
        // Место под редактор 722, за вычетом зазора 716: левой - доля 0.5.
        let halves = |right| Some(PaneSplit { share: 0.5, right });
        let left = layout(1000, 562, 1.0, 260.0, false, 1, 0.0, 0.0, halves(false));
        let right = layout(1000, 562, 1.0, 260.0, false, 2, 0.0, 0.0, halves(true));
        assert_eq!((left.tabs.left, left.tabs.width), (272, 358));
        assert_eq!((left.pane.left, left.pane.width), (272, 358));
        assert_eq!((right.pane.left, right.pane.width), (636, 358));
        assert_eq!((left.other_pane.left, left.other_pane.width), (636, 358));
        assert_eq!((right.other_pane.left, right.other_pane.width), (272, 358));
        // Ряды вкладок у каждой панели свои.
        assert_eq!((left.pane.top, right.pane.top), (80, 110));
        assert_eq!(pane_gap(&left), Some((630, 6)));
        assert_eq!(pane_gap(&right), Some((630, 6)));
        // Граница панели файлов - у левой панели редактора, какая бы панель ни была активной.
        assert_eq!(panel_gap(&left), Some((266, 6)));
        assert_eq!(panel_gap(&right), Some((266, 6)));
        assert_eq!(
            pane_gap(&layout(1000, 562, 1.0, 260.0, false, 1, 0.0, 0.0, None)),
            None
        );
        assert_eq!(
            panel_gap(&layout(1000, 562, 1.0, 260.0, false, 1, 0.0, 0.0, None)),
            Some((266, 6))
        );
        assert_eq!(
            panel_gap(&layout(
                1000,
                562,
                1.0,
                0.0,
                true,
                1,
                0.0,
                0.0,
                halves(true)
            )),
            None
        );
    }
}
