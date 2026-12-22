//! Раскладка окна на части: панель файлов, две панели редактора на фоне окна, фон между ними,
//! граница с подписью ширины.

use crate::draw::{
    PixelRect,
    parts::{files::tree::COLLAPSED_PANEL_WIDTH, tabs::tabs_height},
};

/// Зазор между фоном окна и панелями (`space-1-5`); он же - граница, за которую тянут панель.
pub const SPACE: f32 = 6.0;
/// Отступ над первой строкой текста на странице панели.
const PAGE_TOP: f32 = 6.0;
/// Скругление нижних углов страницы панели (`radius-page`).
pub const PAGE_RADIUS: f32 = 8.0;

/// Части окна.
pub struct WindowParts {
    /// Заголовок окна: сверху, во всю ширину.
    pub title: PixelRect,
    /// Панель файлов: слева на фоне окна, между заголовком и строкой статуса.
    pub panel: PixelRect,
    /// Свёрнутая панель у левого края окна; без неё ширина нулевая.
    pub collapsed_panel: PixelRect,
    /// Ряды вкладок: верх панели редактора, на фоне окна.
    pub tabs: PixelRect,
    /// Страница панели редактора под вкладками: отступ над текстом, колонка авторов, редактор,
    /// предпросмотр; нижние углы скруглены.
    pub page: PixelRect,
    /// Колонка авторов строк: слева от редактора; без неё ширина нулевая.
    pub blame: PixelRect,
    /// Редактор: текст файла.
    pub text: PixelRect,
    /// Предпросмотр Markdown справа от редактора; без него ширина нулевая.
    pub preview: PixelRect,
    /// Строка статуса: снизу, во всю ширину.
    pub status: PixelRect,
    /// Полоса над просмотром файла не с текстом или хлебные крошки внизу страницы под редактором;
    /// без них высота нулевая.
    pub bar: PixelRect,
    /// Панель редактора целиком: вкладки, страница и панель предпросмотра.
    pub pane: PixelRect,
    /// Другая панель редактора; без неё ширина нулевая.
    pub other_pane: PixelRect,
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
pub struct PaneParts {
    pub tabs: PixelRect,
    pub page: PixelRect,
    pub text: PixelRect,
}

impl PaneParts {
    /// Панель в области `rect` с вкладками в `rows` рядов.
    pub fn new(rect: PixelRect, scale: f32, rows: usize) -> PaneParts {
        let tabs = tabs_height(scale, rows).min(rect.height);
        let pad = crate::draw::geom::scaled(PAGE_TOP, scale).min(rect.height - tabs);
        let below = |from: usize| PixelRect {
            top: rect.top + from,
            height: rect.height - from,
            ..rect
        };

        PaneParts {
            tabs: PixelRect {
                height: tabs,
                ..rect
            },
            page: below(tabs),
            text: below(tabs + pad),
        }
    }
}

/// Панель с предпросмотром справа долей `share` места текста, как в `layout`: панель без него,
/// место предпросмотра и зазор перед предпросмотром в этом месте. Отдельная панель предпросмотра
/// (`apart`, таблица) - во всю высоту панели; панель уже на её ширину и зазор.
pub fn with_preview(
    pane: PaneParts,
    share: f32,
    apart: bool,
    scale: f32,
) -> (PaneParts, PixelRect, usize) {
    let text = pane.text;
    let aside = (text.width as f32 * share.clamp(0.0, 1.0)) as usize;
    let editor = text.width - aside;
    let mut cut = pane;
    if !apart {
        cut.text.width = editor;
        let place = PixelRect {
            left: text.left + editor,
            width: aside,
            ..text
        };
        return (cut, place, 0);
    }
    let gap = crate::draw::geom::scaled(SPACE, scale).min(editor);
    cut.tabs.width -= aside + gap;
    cut.page.width -= aside + gap;
    cut.text.width = editor - gap;
    let place = PixelRect {
        left: cut.page.left + cut.page.width,
        top: pane.tabs.top,
        width: gap + aside,
        height: pane.page.top + pane.page.height - pane.tabs.top,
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

/// Раскладка окна при панели файлов шириной `panel` (ноль - панель спрятана; `collapsed_panel` - на её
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
    collapsed: bool,
    tab_rows: usize,
    blame: f32,
    preview: f32,
    halves: Option<PaneSplit>,
) -> WindowParts {
    let title = crate::draw::title::title_height(scale).min(height);
    let status = crate::draw::geom::scaled(crate::draw::parts::status::STATUS_BAR_HEIGHT, scale)
        .min(height - title);
    let middle = height - title - status;
    let gap = crate::draw::geom::scaled(SPACE, scale);
    let (panel, _) = self::editor_area(width, scale, panel);
    let collapsed_panel = match panel == 0 && collapsed {
        true => crate::draw::geom::scaled(COLLAPSED_PANEL_WIDTH, scale).min(width / 2),
        false => 0,
    };
    let pane = match (panel, collapsed_panel) {
        (0, 0) => gap,
        (0, collapsed_width) => collapsed_width,
        (panel, _) => 2 * gap + panel,
    };
    let room = width.saturating_sub(pane + gap);
    let (pane_left, room, other) = match halves {
        Some(PaneSplit { share, right }) => {
            let (left, (from, rest)) = self::split_panes(room, scale, share);
            let (first, second) = ((pane, left), (pane + from, rest));
            let ((left, room), other) = if right {
                (second, first)
            } else {
                (first, second)
            };

            (left, room, other)
        }
        None => (pane, room, (0, 0)),
    };
    let blame = ((blame * scale) as usize).min(room / 2);
    // Предпросмотр Markdown занимает долю `preview` места редактора справа.
    let rest = room - blame;
    let aside = (rest as f32 * preview.clamp(0.0, 1.0)) as usize;
    let editor = rest - aside;
    let rect = |left, top, width, height| PixelRect {
        left,
        top,
        width,
        height,
    };
    let own = rect(pane_left.min(width), title, room, middle);
    let PaneParts { tabs, page, text } = PaneParts::new(own, scale, tab_rows);
    let (text, below) = (text.top, text.height);

    WindowParts {
        title: rect(0, 0, width, title),
        panel: rect(gap.min(width), title, panel, middle),
        collapsed_panel: rect(0, title, collapsed_panel, middle),
        tabs,
        page,
        blame: rect(pane_left.min(width), text, blame, below),
        text: rect(pane_left.min(width) + blame, text, editor, below),
        preview: rect(pane_left.min(width) + blame + editor, text, aside, below),
        status: rect(0, height - status, width, status),
        bar: rect(pane_left.min(width), page.top, 0, 0),
        pane: own,
        other_pane: rect(
            other.0.min(width),
            title,
            other.1,
            middle * usize::from(other.1 > 0),
        ),
    }
}

/// Зазор между двумя панелями редактора: левый край и ширина; без второй панели - нет.
pub fn pane_gap(layout: &WindowParts) -> Option<(usize, usize)> {
    let (own, other) = (layout.pane, layout.other_pane);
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
pub fn panel_gap(layout: &WindowParts) -> Option<(usize, usize)> {
    let panel = layout.panel;
    if panel.width == 0 {
        return None;
    }
    let from = panel.left + panel.width;
    let pane = match layout.other_pane.width > 0 {
        true => layout.pane.left.min(layout.other_pane.left),
        false => layout.pane.left,
    };

    Some((from, pane.saturating_sub(from)))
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
        assert_eq!((left.text.left, left.text.width), (272, 358));
        assert_eq!((right.text.left, right.text.width), (636, 358));
        assert_eq!((left.other_pane.left, left.other_pane.width), (636, 358));
        assert_eq!((right.other_pane.left, right.other_pane.width), (272, 358));
        // Ряды вкладок у каждой панели свои.
        assert_eq!((left.text.top, right.text.top), (80, 110));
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
