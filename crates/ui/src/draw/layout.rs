//! Раскладка окна на части: заголовок, панель файлов, место панелей редактора, предпросмотр,
//! строка статуса и зазоры между ними.

use crate::draw::{
    PixelRect,
    parts::{files::tree::COLLAPSED_PANEL_WIDTH, tabs::tabs_height},
};

/// Зазор между частями окна, в котором виден его фон (`space-1-5`). За него же тянут границу
/// панели.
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
    /// Страница панели редактора под вкладками: на ней отступ над текстом, колонка авторов,
    /// редактор и предпросмотр. Нижние углы скруглены.
    pub page: PixelRect,
    /// Колонка авторов строк: слева от редактора; без неё ширина нулевая.
    pub blame: PixelRect,
    /// Редактор: текст файла.
    pub text: PixelRect,
    /// Предпросмотр Markdown справа от редактора; без него ширина нулевая.
    pub preview: PixelRect,
    /// Строка статуса: снизу, во всю ширину.
    pub status: PixelRect,
    /// Полоса над просмотром файла не с текстом или хлебные крошки под редактором. Без них высота
    /// нулевая.
    pub bar: PixelRect,
    /// Место панелей редактора: вкладки, страницы и предпросмотр.
    pub pane: PixelRect,
}

/// Состояние границы, которую тянут мышью.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DividerState {
    /// Под указателем.
    Hovered,
    /// Её тянут.
    Drag,
}

/// Панель редактора: вкладки сверху, под ними страница, на странице - текст с отступом.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneParts {
    pub tabs: PixelRect,
    pub page: PixelRect,
    pub text: PixelRect,
}

impl PaneParts {
    /// Делит область `rect` на вкладки в `rows` рядов, страницу и текст.
    pub fn new(rect: PixelRect, scale: f32, rows: usize) -> PaneParts {
        let tabs_height = tabs_height(scale, rows).min(rect.height);
        let padding = crate::draw::geom::scaled(PAGE_TOP, scale).min(rect.height - tabs_height);
        let rest_from = |offset: usize| PixelRect {
            top: rect.top + offset,
            height: rect.height - offset,
            ..rect
        };

        PaneParts {
            tabs: PixelRect {
                height: tabs_height,
                ..rect
            },
            page: rest_from(tabs_height),
            text: rest_from(tabs_height + padding),
        }
    }
}

/// Отдаёт предпросмотру справа долю `share` места текста, как `layout`. Возвращает панель без него,
/// место предпросмотра и ширину зазора в начале этого места. Отдельная панель предпросмотра
/// (`is_separate`, у таблицы) занимает всю высоту панели редактора, а та становится уже на её
/// ширину и зазор.
pub fn with_preview(
    pane: PaneParts,
    share: f32,
    is_separate: bool,
    scale: f32,
) -> (PaneParts, PixelRect, usize) {
    let text = pane.text;
    let preview_width = (text.width as f32 * share.clamp(0.0, 1.0)) as usize;
    let editor_width = text.width - preview_width;
    let mut narrowed_pane = pane;
    if !is_separate {
        narrowed_pane.text.width = editor_width;
        let preview = PixelRect {
            left: text.left + editor_width,
            width: preview_width,
            ..text
        };
        return (narrowed_pane, preview, 0);
    }
    let gap = crate::draw::geom::scaled(SPACE, scale).min(editor_width);
    narrowed_pane.tabs.width -= preview_width + gap;
    narrowed_pane.page.width -= preview_width + gap;
    narrowed_pane.text.width = editor_width - gap;
    let preview = PixelRect {
        left: narrowed_pane.page.left + narrowed_pane.page.width,
        top: pane.tabs.top,
        width: gap + preview_width,
        height: pane.page.top + pane.page.height - pane.tabs.top,
    };

    (narrowed_pane, preview, gap)
}

/// Место под редактор в окне шириной `width`, если ширина панели файлов при масштабе 1 - `panel`.
/// Возвращает ширину панели в пикселях, левый край и ширину места. Между ними и у краёв виден фон
/// окна.
pub fn editor_area(width: usize, scale: f32, panel_width: f32) -> (usize, (usize, usize)) {
    let gap = crate::draw::geom::scaled(SPACE, scale);
    let panel_width = ((panel_width * scale) as usize).min(width / 2);
    let left = if panel_width == 0 {
        gap
    } else {
        2 * gap + panel_width
    };

    (
        panel_width,
        (left.min(width), width.saturating_sub(left + gap)),
    )
}

/// Раскладывает окно. `panel` - ширина панели файлов, ноль - она спрятана; при `collapsed` на её
/// месте стоит узкая полоса с кнопкой, которая возвращает панель. `tab_rows` - число рядов вкладок,
/// `blame` - ширина колонки авторов (ноль - колонки нет), `preview` - доля предпросмотра. В узком
/// окне панель файлов занимает не больше половины.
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
) -> WindowParts {
    let title_height = crate::draw::title::title_height(scale).min(height);
    let status_height =
        crate::draw::geom::scaled(crate::draw::parts::status::STATUS_BAR_HEIGHT, scale)
            .min(height - title_height);
    let middle_height = height - title_height - status_height;
    let gap = crate::draw::geom::scaled(SPACE, scale);
    let (panel_width, _) = self::editor_area(width, scale, panel);
    let collapsed_width = match panel_width == 0 && collapsed {
        true => crate::draw::geom::scaled(COLLAPSED_PANEL_WIDTH, scale).min(width / 2),
        false => 0,
    };
    let pane_left = match (panel_width, collapsed_width) {
        (0, 0) => gap,
        (0, collapsed_width) => collapsed_width,
        (panel_width, _) => 2 * gap + panel_width,
    };
    let pane_width = width.saturating_sub(pane_left + gap);
    let blame_width = ((blame * scale) as usize).min(pane_width / 2);
    // Предпросмотр Markdown занимает долю `preview` места редактора справа.
    let free_width = pane_width - blame_width;
    let preview_width = (free_width as f32 * preview.clamp(0.0, 1.0)) as usize;
    let editor_width = free_width - preview_width;
    let rect = |left, top, width, height| PixelRect {
        left,
        top,
        width,
        height,
    };
    let pane = rect(
        pane_left.min(width),
        title_height,
        pane_width,
        middle_height,
    );
    let PaneParts { tabs, page, text } = PaneParts::new(pane, scale, tab_rows);
    let (text_top, text_height) = (text.top, text.height);

    WindowParts {
        title: rect(0, 0, width, title_height),
        panel: rect(gap.min(width), title_height, panel_width, middle_height),
        collapsed_panel: rect(0, title_height, collapsed_width, middle_height),
        tabs,
        page,
        blame: rect(pane_left.min(width), text_top, blame_width, text_height),
        text: rect(
            pane_left.min(width) + blame_width,
            text_top,
            editor_width,
            text_height,
        ),
        preview: rect(
            pane_left.min(width) + blame_width + editor_width,
            text_top,
            preview_width,
            text_height,
        ),
        status: rect(0, height - status_height, width, status_height),
        bar: rect(pane_left.min(width), page.top, 0, 0),
        pane,
    }
}

/// Зазор между панелью файлов и редактором: за него тянут границу. Возвращает левый
/// край и ширину, а без панели файлов - `None`.
pub fn panel_gap(layout: &WindowParts) -> Option<(usize, usize)> {
    let panel = layout.panel;
    if panel.width == 0 {
        return None;
    }
    let gap_left = panel.left + panel.width;

    Some((gap_left, layout.pane.left.saturating_sub(gap_left)))
}

/// Ширина панели файлов при масштабе 1, если её правую границу тянут к точке `x` окна.
pub fn panel_width(x: f64, scale: f32) -> f32 {
    (x / f64::from(scale)) as f32 - 1.5 * SPACE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_of_files_and_the_editor_meet_at_a_gap() {
        let window_layout = layout(1000, 562, 1.0, 260.0, false, 1, 0.0, 0.0);
        assert_eq!(
            (window_layout.pane.left, window_layout.pane.width),
            (272, 722)
        );
        assert_eq!(panel_gap(&window_layout), Some((266, 6)));
        let collapsed = layout(1000, 562, 1.0, 0.0, true, 1, 0.0, 0.0);
        assert_eq!(collapsed.pane.left, collapsed.collapsed_panel.width);
        assert_eq!(panel_gap(&collapsed), None);
    }
}
