//! Полоса вкладок: прокрутка рядов, нажатие во вкладку, вкладки на экране.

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
    /// Ряды полос под их ширину: свои прокручены на `shift`, а с `show` виден ряд показанной; у
    /// другой панели он виден всегда.
    pub(super) fn scroll_rows(&mut self, shift: isize, show: bool, cx: &mut Cx<Self>) {
        let Some(sides) = self.state.get(&()) else {
            return;
        };
        let strips = self.tab_bar_layouts(&cx.views());
        let mut tops = sides.first_visible_rows;
        for (side, strip) in strips.iter().enumerate() {
            let (Some(strip), own) = (strip, side == sides.active_index()) else {
                continue;
            };
            let shown = sides.shown[side].as_ref();
            let at = shown.and_then(|path| sides.tabs[side].iter().position(|it| it == path));
            let shift = if own { shift } else { 0 };
            tops[side] = strip.scrolled_top(shift, at.filter(|_| show || !own));
        }
        if tops != sides.first_visible_rows
            && let Some(sides) = self.state.get_mut(&(), cx)
        {
            sides.first_visible_rows = tops;
        }
    }

    /// Вкладка `at` полосы `right`.
    fn tab(&self, right: bool, at: usize) -> Option<PathBuf> {
        let sides = self.state.get(&())?;

        sides.tabs[usize::from(right)].get(at).cloned()
    }

    /// Нажатие в полосе вкладок: фокус - её панели. Вкладка показывается, и её можно перетащить;
    /// значок закрытия закрывает, правая кнопка открывает меню.
    pub(super) fn press(
        &mut self,
        right: bool,
        (at, spot): (Point, HitSpot),
        button: Button,
        cx: &mut Cx<Self>,
    ) {
        let HitSpot::Tab { index, cross, .. } = spot else {
            self.switch_tab(cx, |sides| sides.select(right));
            return cx.focus(EDITOR);
        };
        let Some(path) = self.tab(right, index) else {
            return;
        };
        match button {
            Button::Left if cross => {
                self.switch_tab(cx, |sides| sides.select(right));
                self.close(&path, TabsToClose::This, cx);
            }
            Button::Left => {
                self.press_tab(path.clone(), at, cx);
                self.switch_tab(cx, |sides| sides.show(&path));
                cx.capture_pointer(PointerCapture::DragItem);
            }
            Button::Right => {
                self.switch_tab(cx, |sides| sides.select(right));
                self.menu(&path, right, (at, spot), cx);
            }
            _ => return,
        }
        cx.focus(EDITOR);
    }

    /// Вкладки полосы `right` на экране в `now`: номер в ряду и место от угла полосы.
    pub(super) fn visible_tabs(
        &self,
        right: bool,
        now: Instant,
        views: &ViewReader,
    ) -> Vec<(usize, &PathBuf, pepe_ui::draw::Rect)> {
        let side = usize::from(right);
        let strip: Option<TabBarLayout> =
            self.tab_bar_layouts(views).into_iter().nth(side).flatten();
        let Some((strip, sides)) = strip.zip(self.state.get(&())) else {
            return Vec::new();
        };
        let hidden = self.dragged_tab.get(&()).map(|ghost| &ghost.path);
        let row = sides.tabs[side].iter().enumerate();
        let row = row.filter(|(_, path)| Some(*path) != hidden);

        row.filter_map(|(at, path)| {
            let shift = self.tabs.get(path)?.shift.at(now);

            Some((at, path, strip.rect(at, shift)?))
        })
        .collect()
    }

    /// Вкладка `path` для рисования на месте `rect`.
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
