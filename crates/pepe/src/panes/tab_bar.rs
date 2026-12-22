//! Полоса вкладок: прокрутка её рядов, нажатия и видимые вкладки.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::is_outside_project;
use pepe_lib::editor::tabs::TabsToClose;
use pepe_ui::draw::parts::{Tab, worst_problem_under};

use super::{Panes, tab_bar_layout::TabBarLayout};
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
    /// показанной вкладке. Полоса другой панели всегда прокручена к своей показанной.
    pub(super) fn scroll_rows(&mut self, row_shift: isize, reveals_shown: bool, cx: &mut Cx<Self>) {
        let Some(state) = self.state.get(&()) else {
            return;
        };
        let tab_bars = self.tab_bar_layouts(&cx.views());
        let mut first_rows = state.first_visible_rows;
        for (side, tab_bar) in tab_bars.iter().enumerate() {
            let (Some(tab_bar), is_active) = (tab_bar, side == state.active_index()) else {
                continue;
            };
            let shown = state.shown[side].as_ref();
            let shown_index =
                shown.and_then(|path| state.tabs[side].iter().position(|it| it == path));
            let row_shift = if is_active { row_shift } else { 0 };
            first_rows[side] = tab_bar.scrolled_top(
                row_shift,
                shown_index.filter(|_| reveals_shown || !is_active),
            );
        }
        if first_rows != state.first_visible_rows
            && let Some(state) = self.state.get_mut(&(), cx)
        {
            state.first_visible_rows = first_rows;
        }
    }

    /// Файл вкладки с номером `index` в левой или правой (`right`) панели.
    fn tab(&self, right: bool, index: usize) -> Option<PathBuf> {
        let state = self.state.get(&())?;

        state.tabs[usize::from(right)].get(index).cloned()
    }

    /// Нажатие в полосе вкладок отдаёт фокус её панели. Левая кнопка показывает вкладку, которую
    /// потом можно перетащить, а на крестике закрывает её. Правая открывает меню.
    pub(super) fn press(
        &mut self,
        right: bool,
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
            self.switch_tab(cx, |state| state.select(right));
            return cx.focus(EDITOR);
        };
        let Some(path) = self.tab(right, index) else {
            return;
        };
        match button {
            Button::Left if is_cross => {
                self.switch_tab(cx, |state| state.select(right));
                self.close(&path, TabsToClose::This, cx);
            }
            Button::Left => {
                self.press_tab(path.clone(), at, cx);
                self.switch_tab(cx, |state| state.show(&path));
                cx.capture_pointer(PointerCapture::DragItem);
            }
            Button::Right => {
                self.switch_tab(cx, |state| state.select(right));
                self.menu(&path, right, (at, spot), cx);
            }
            _ => return,
        }
        cx.focus(EDITOR);
    }

    /// Вкладки полосы, видимые в `now`: номер в панели, файл и место от угла полосы.
    pub(super) fn visible_tabs(
        &self,
        right: bool,
        now: Instant,
        views: &ViewReader,
    ) -> Vec<(usize, &PathBuf, pepe_ui::draw::Rect)> {
        let side = usize::from(right);
        let tab_bar: Option<TabBarLayout> =
            self.tab_bar_layouts(views).into_iter().nth(side).flatten();
        let Some((tab_bar, state)) = tab_bar.zip(self.state.get(&())) else {
            return Vec::new();
        };
        let dragged_path = self
            .dragged_tab
            .get(&())
            .map(|dragged_tab| &dragged_tab.path);
        let tabs = state.tabs[side].iter().enumerate();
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
