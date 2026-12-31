//! Полоса вкладок: прокрутка её рядов, нажатия и видимые вкладки.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::ShownName;

use pepe_lib::{
    editor::{split_tree::PaneId, tabs::TabsToClose},
    files::untitled::is_untitled,
    viewers::markdown_page::is_own_page,
};
use pepe_ui::{
    draw::parts::{Tab, worst_problem_under},
    project_files::is_outside_project,
};

use super::{Panes, msg::PanesMsg, tab_bar_layout::TabBarLayout};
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
    /// показанной вкладке. Полосы других панелей всегда прокручены к своим показанным. Полоса со
    /// стрелками прокручивается к своей и сама, когда ряды в ней переставились.
    pub(super) fn scroll_rows(&mut self, row_shift: isize, reveals_shown: bool, cx: &mut Cx<Self>) {
        let Some(state) = self.state.get(&()) else {
            return;
        };
        let (mut first_rows, mut shown_rows) = (Vec::new(), BTreeMap::new());
        for (id, tab_bar) in self.tab_bars(&cx.views()) {
            let Some(pane) = state.pane(id) else {
                continue;
            };
            let is_active = id == state.active;
            let shown_path = pane.shown_path.as_ref();
            let shown_index =
                shown_path.and_then(|path| pane.tabs.iter().position(|it| it == path));
            let shown_row = tab_bar.shown_tab_row(shown_index);
            let is_rearranged = self.shown_rows.get(&id) != Some(&shown_row);
            let reveals = reveals_shown || !is_active || (tab_bar.has_arrows() && is_rearranged);
            let first_row = tab_bar.scrolled_top(
                if is_active { row_shift } else { 0 },
                reveals.then_some(shown_row),
            );
            if first_row != pane.first_visible_row {
                first_rows.push((id, first_row));
            }
            shown_rows.insert(id, shown_row);
        }
        self.shown_rows = shown_rows;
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
    pub(super) fn tab(&self, pane: PaneId, index: usize) -> Option<PathBuf> {
        let pane = self.state.get(&())?.pane(pane)?;

        pane.tabs.get(index).cloned()
    }

    /// Нажатие в полосе вкладок отдаёт фокус её панели. Левая кнопка показывает вкладку, которую
    /// потом можно перетащить, а на крестике закрывает её. Правая открывает меню вкладки, а мимо
    /// вкладок - меню показанной.
    pub(super) fn press(
        &mut self,
        pane: PaneId,
        (at, spot): (Point, HitSpot),
        button: Button,
        cx: &mut Cx<Self>,
    ) {
        if let HitSpot::TabArrow { is_forward, .. } = spot
            && button == Button::Left
        {
            self.switch_tab(cx, |state| state.select(pane));
            cx.send(PanesMsg::ScrollTabs(if is_forward { 1 } else { -1 }));
            return cx.focus(EDITOR);
        }
        let HitSpot::Tab {
            index,
            cross: is_cross,
            ..
        } = spot
        else {
            self.switch_tab(cx, |state| state.select(pane));
            if spot == HitSpot::TabBar(pane)
                && button == Button::Right
                && let Some(path) = self.shown_path()
            {
                self.menu(&path, (at, spot), cx);
            }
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

    /// Вкладки полосы `tab_bar`, видимые в `now`: номер в панели, файл и место от угла полосы.
    pub(super) fn visible_tabs(
        &self,
        pane: PaneId,
        tab_bar: &TabBarLayout,
        now: Instant,
    ) -> Vec<(usize, &PathBuf, pepe_ui::draw::Rect)> {
        let pane_tabs = self.state.get(&()).and_then(|state| state.pane(pane));
        let Some(pane_tabs) = pane_tabs else {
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
        name: &'a ShownName<'a>,
        rect: pepe_ui::draw::Rect,
        views: &ViewReader<'a>,
    ) -> Tab<'a> {
        let root = views
            .read::<Project>(&())
            .map_or(Path::new(""), |root| root);

        Tab {
            name,
            rect,
            is_dirty: (views.read::<Text>(&path.to_owned())).is_some_and(|text| text.is_dirty),
            is_outside_project: is_outside_project(path, root) && !is_own_page(path),
            is_untitled: is_untitled(path),
            tint: names(views)
                .filter(|_| !is_own_page(path) && !is_untitled(path))
                .map(|names| (path, names)),
            problem_is_error: worst_problem_under(files_with_problems(views), path, false),
            is_shown: false,
            hovered: false,
            close_hovered: false,
        }
    }
}
