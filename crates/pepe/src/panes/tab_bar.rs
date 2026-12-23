//! Полоса вкладок: прокрутка её рядов, нажатия и видимые вкладки.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::is_outside_project;
use pepe_lib::editor::{split_tree::PaneId, tabs::TabsToClose};
use pepe_ui::draw::parts::{Tab, worst_problem_under};

use super::Panes;
use crate::{
    exec::{
        Cx, ViewReader,
        input::{Button, HitSpot, PointerCapture},
        view::{EDITOR, Point, Project},
    },
    files::view::files_with_problems,
    texts::view::Text,
    vcs::view::names,
};

impl Panes {
    /// Прокручивает полосу активной панели на `row_shift` рядов, а с `reveals_shown` - ещё и к
    /// показанной вкладке. Полосы других панелей всегда прокручены к своим показанным.
    pub(super) fn scroll_rows(&mut self, row_shift: isize, reveals_shown: bool, cx: &mut Cx<Self>) {
        let Some(state) = self.state.get(&()) else {
            return;
        };
        let first_rows: Vec<(PaneId, usize)> = self
            .tab_bars(&cx.views())
            .into_iter()
            .filter_map(|(id, tab_bar)| {
                let (pane, is_active) = (state.pane(id)?, id == state.active);
                let shown = pane.shown.as_ref();
                let shown_index = shown.and_then(|path| pane.tabs.iter().position(|it| it == path));
                let row_shift = if is_active { row_shift } else { 0 };
                let first_row = tab_bar.scrolled_top(
                    row_shift,
                    shown_index.filter(|_| reveals_shown || !is_active),
                );

                (first_row != pane.first_visible_row).then_some((id, first_row))
            })
            .collect();
        if !first_rows.is_empty()
            && let Some(state) = self.state.get_mut(&(), cx)
        {
            for (id, first_row) in first_rows {
                if let Some(pane) = state.pane_mut(id) {
                    pane.first_visible_row = first_row;
                }
            }
        }
    }

    /// Файл вкладки с номером `index` в панели `pane`.
    fn tab(&self, pane: PaneId, index: usize) -> Option<PathBuf> {
        let pane = self.state.get(&())?.pane(pane)?;

        pane.tabs.get(index).cloned()
    }

    /// Нажатие в полосе вкладок отдаёт фокус её панели. Левая кнопка показывает вкладку, которую
    /// потом можно перетащить, а на крестике закрывает её. Правая открывает меню.
    pub(super) fn press(
        &mut self,
        pane: PaneId,
        (at, spot): (Point, HitSpot),
        button: Button,
        cx: &mut Cx<Self>,
    ) {
        let HitSpot::Tab {
            index,
            cross: is_cross,
            ..
        } = spot
        else {
            self.switch_tab(cx, |state| state.select(pane));
            return cx.focus(EDITOR);
        };
        let Some(path) = self.tab(pane, index) else {
            return;
        };
        match button {
            Button::Left if is_cross => {
                self.switch_tab(cx, |state| state.select(pane));
                self.close(&path, TabsToClose::This, cx);
            }
            Button::Left => {
                self.press_tab(path.clone(), at, cx);
                self.switch_tab(cx, |state| state.show(&path));
                cx.capture_pointer(PointerCapture::DragItem);
            }
            Button::Right => {
                self.switch_tab(cx, |state| state.select(pane));
                self.menu(&path, (at, spot), cx);
            }
            _ => return,
        }
        cx.focus(EDITOR);
    }

    /// Вкладки полосы, видимые в `now`: номер в панели, файл и место от угла полосы.
    pub(super) fn visible_tabs(
        &self,
        pane: PaneId,
        now: Instant,
        views: &ViewReader,
    ) -> Vec<(usize, &PathBuf, pepe_ui::draw::Rect)> {
        let pane_tabs = self.state.get(&()).and_then(|state| state.pane(pane));
        let Some((tab_bar, pane_tabs)) = self.tab_bar(pane, views).zip(pane_tabs) else {
            return Vec::new();
        };
        let dragged_path = self
            .dragged_tab
            .get(&())
            .map(|dragged_tab| &dragged_tab.path);
        let tabs = pane_tabs.tabs.iter().enumerate();
        let tabs = tabs.filter(|(_, path)| Some(*path) != dragged_path);

        tabs.filter_map(|(index, path)| {
            let shift = self.tabs.get(path)?.shift.at(now);

            Some((index, path, tab_bar.rect(index, shift)?))
        })
        .collect()
    }

    /// Вкладка `path`, готовая к рисованию на месте `rect`.
    pub(super) fn tab_to_draw<'a>(
        path: &'a Path,
        name: &'a str,
        rect: pepe_ui::draw::Rect,
        views: &ViewReader<'a>,
    ) -> Tab<'a> {
        let root = views
            .read::<Project>(&())
            .map_or(Path::new(""), |root| root);

        Tab {
            name,
            rect,
            dirty: (views.read::<Text>(&path.to_owned())).is_some_and(|text| text.dirty),
            outside: is_outside_project(path, root),
            tint: names(views).map(|names| (path, names)),
            problem_is_error: worst_problem_under(files_with_problems(views), path, false),
            shown: false,
            hovered: false,
            close_hovered: false,
        }
    }
}
