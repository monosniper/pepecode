//! Вкладка-страница: оформленный Markdown на всё место с прокруткой и ссылками.

use pepe_core::visible_path;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_lib::{editor::list::scroll_lines, infra::failure::Failure};
use pepe_ui::{
    draw::{
        self, DrawList, UiStyle,
        parts::{Document, DocumentSpot, Painter, ViewerSpot},
    },
    markdown::Block,
    text::{Phrase, UiText, shown},
};

use super::{TabContent, Viewers, WheelEvent, msg::ViewersMsg, view::viewer_area};
use crate::{
    exec::{
        Cx, ViewReader,
        input::{CursorIcon, HitInfo, HitSpot, KeyAction},
        view::{Point, Rect},
        work::{Answer, Query, WorkQueue},
    },
    panes,
    widget::{
        list::{ListScroll, Rows},
        with_measuring_pen,
    },
};

/// Наибольшая ширина колонки текста при масштабе 1: длиннее строку читать неудобно.
const COLUMN: f32 = 760.0;

#[derive(Debug)]
pub(super) struct MarkdownPageTab {
    pub(super) blocks: Arc<Vec<Block>>,
    pub(super) scroll: ListScroll,
}

/// Место страницы `path` на экране: вся страница панели. `None` - её не видно.
fn page_place(path: &Path, views: &ViewReader) -> Option<Rect> {
    let place = views.place(&viewer_area(path.to_owned()))?.1.rect;

    Some(place)
        .filter(|rect| !rect.is_empty())
        .map(|rect| panes::view::page_rect(rect, views).into())
}

/// Колонка текста посередине места `rect`.
fn column(rect: Rect, scale: f32) -> draw::PixelRect {
    let area = rect.area();
    let width = area.width.min((COLUMN * scale) as usize);

    draw::PixelRect {
        left: area.left + (area.width - width) / 2,
        width,
        ..area
    }
}

/// Документ, разложенный по ширине колонки.
fn document(blocks: &Arc<Vec<Block>>, width: usize, views: &ViewReader) -> Document {
    with_measuring_pen(views.style(), views.fonts(), |painter| {
        painter.markdown_layout(blocks, width)
    })
}

impl MarkdownPageTab {
    /// На сколько страницу можно прокрутить.
    fn max_top(&self, area: draw::PixelRect, views: &ViewReader) -> f64 {
        f64::from(document(&self.blocks, area.width, views).shift(area.height, 1.0))
    }

    /// Что под точкой `at` окна; у ссылки - её адрес.
    fn spot_at(
        &self,
        path: &Path,
        (at, now): (Point, Instant),
        views: &ViewReader,
    ) -> DocumentSpot {
        let Some(rect) = page_place(path, views) else {
            return DocumentSpot::Nothing;
        };
        let area = column(rect, views.style().scale.ui);
        let local = (
            (at.x - area.left as f64) as f32,
            (at.y - area.top as f64) as f32,
        );
        let document = document(&self.blocks, area.width, views);

        with_measuring_pen(views.style(), views.fonts(), |painter| {
            document.hit_at(local, self.scroll.drawn_top(now) as f32, painter)
        })
    }

    pub(super) fn hit_info(
        &self,
        path: &Path,
        at: (Point, Instant),
        views: &ViewReader,
    ) -> HitInfo {
        match self.spot_at(path, at, views) {
            DocumentSpot::Link(_) => HitInfo {
                spot: HitSpot::Viewer(ViewerSpot::MarkdownLink),
                cursor_icon: CursorIcon::Pointer,
                ..HitInfo::default()
            },
            DocumentSpot::Text | DocumentSpot::Nothing => HitInfo::default(),
        }
    }

    pub(super) fn paint(
        &self,
        path: &Path,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let Some(rect) = page_place(path, views) else {
            return;
        };
        let fonts = views.fonts();
        let painter = &mut Painter { out, style, fonts };
        let background = style.theme.background;
        painter.part(rect.area(), |painter| {
            let (width, height) = (rect.width as f32, rect.height as usize);
            painter.out.fill((0.0, width), 0, height, background);
        });
        let area = column(rect, style.scale.ui);
        let document = document(&self.blocks, area.width, views);
        let top = self.scroll.drawn_top(now) as f32;
        painter.viewport(area, |painter| {
            painter.markdown_page((area.width, area.height), &document, top, None);
        });
    }
}

impl Viewers {
    fn page_tab_mut(&mut self, path: &PathBuf, cx: &mut Cx<Self>) -> Option<&mut MarkdownPageTab> {
        if !matches!(
            self.tabs.get(path)?.content,
            TabContent::MarkdownPage(Some(_))
        ) {
            return None;
        }
        match &mut self.tabs.get_mut(path, cx)?.content {
            TabContent::MarkdownPage(page_tab) => page_tab.as_mut(),
            _ => None,
        }
    }

    /// Прокручивает страницу `path`, как просит `scroll`: она получает прокрутку, её пределы,
    /// высоту строки и сколько строк видно.
    fn scroll_page(
        &mut self,
        path: &PathBuf,
        scroll: impl FnOnce(&mut ListScroll, Rows, (f64, f64), Instant),
        cx: &mut Cx<Self>,
    ) -> bool {
        let views = cx.views();
        let Some(TabContent::MarkdownPage(Some(page_tab))) =
            self.tabs.get(path).map(|tab| &tab.content)
        else {
            return false;
        };
        let Some(rect) = page_place(path, &views) else {
            return true;
        };
        let area = column(rect, views.style().scale.ui);
        let max_top = page_tab.max_top(area, &views);
        let line = views.style().line() as f64;
        let now = cx.now;
        if let Some(page_tab) = self.page_tab_mut(path, cx) {
            let rows = Rows::Uneven {
                edges: &[],
                page: 1,
                view: rect.height,
                max_top,
            };
            let page_lines = (rect.height / line).max(1.0);
            scroll(&mut page_tab.scroll, rows, (line, page_lines), now);
        }

        true
    }

    /// Листает страницу клавишей; `false` - открыта не страница.
    pub(super) fn act_on_page(
        &mut self,
        path: &PathBuf,
        action: KeyAction,
        cx: &mut Cx<Self>,
    ) -> bool {
        let scroll = |scroll: &mut ListScroll, rows: Rows, (line, page), now| {
            if let Some(lines) = scroll_lines(Some(action), 1.0, page) {
                scroll.scroll_smoothly(lines * line, rows, now);
            }
        };

        self.scroll_page(path, scroll, cx)
    }

    pub(super) fn wheel_page(&mut self, path: &PathBuf, wheel: WheelEvent, cx: &mut Cx<Self>) {
        let scroll = |scroll: &mut ListScroll, rows: Rows, (line, _), now| {
            scroll.wheel(wheel, line, rows, now);
        };
        self.scroll_page(path, scroll, cx);
    }

    /// Открывает в браузере ссылку под точкой `at`.
    pub(super) fn open_page_link(&mut self, path: &PathBuf, at: Point, cx: &mut Cx<Self>) {
        let Some(TabContent::MarkdownPage(Some(page_tab))) =
            self.tabs.get(path).map(|tab| &tab.content)
        else {
            return;
        };
        if let DocumentSpot::Link(url) = page_tab.spot_at(path, (at, cx.now), &cx.views()) {
            let query = Query::new(WorkQueue::Programs, move |system| system.open_url(&url));
            cx.query(query, ViewersMsg::LinkOpened);
        }
    }

    /// Страница разобрана. Прокрутка прежней остаётся.
    pub(super) fn page_read(
        &mut self,
        path: &PathBuf,
        answer: Answer<Result<Arc<Vec<Block>>, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let Some(tab) = self.tabs.get_mut(path, cx) else {
            return;
        };
        match super::read_result(path, answer) {
            Ok(blocks) => {
                let scroll = match &mut tab.content {
                    TabContent::MarkdownPage(Some(page_tab)) => {
                        std::mem::take(&mut page_tab.scroll)
                    }
                    _ => ListScroll::default(),
                };
                tab.content = TabContent::MarkdownPage(Some(MarkdownPageTab { blocks, scroll }));
            }
            Err(error) => {
                tab.content = TabContent::Broken(error.clone());
                cx.tell_failure(
                    UiText::WorkOpening,
                    error.of(Phrase::OfFile(shown(visible_path(path)))),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_is_in_the_middle_and_no_wider_than_a_line_to_read() {
        let of = |width, scale| {
            let rect = Rect {
                x: 10.0,
                y: 5.0,
                width,
                height: 100.0,
            };
            let area = column(rect, scale);

            (area.left, area.width)
        };
        assert_eq!(of(500.0, 1.0), (10, 500));
        assert_eq!(of(1000.0, 1.0), (130, 760));
        assert_eq!(of(2000.0, 2.0), (250, 1520));
    }
}
