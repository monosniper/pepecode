//! Две панели: порядок вкладок, показанные файлы и активная панель. Если вкладок нет в правой
//! панели, её нет и на экране; левая пуста, только когда вкладок нет совсем. В панели с вкладками
//! одна из них показана.

use std::path::PathBuf;

use pepe_lib::editor::tabs::TabsToClose;

use super::msg::TabOrder;

/// Куда встанет перетаскиваемая вкладка, если её отпустить.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum DropTarget {
    /// В левую или правую панель, перед вкладкой с номером `index`.
    Row { right: bool, index: usize },
    /// В новую правую панель.
    NewPane,
}

#[derive(Default)]
pub(super) struct PanesState {
    pub(super) tabs: [Vec<PathBuf>; 2],
    pub(super) shown: [Option<PathBuf>; 2],
    /// Верхний видимый ряд полосы.
    pub(super) first_visible_rows: [usize; 2],
    pub(super) right_active: bool,
}

impl PanesState {
    pub(super) fn active_index(&self) -> usize {
        usize::from(self.right_active)
    }

    /// Файл активной панели.
    pub(super) fn active(&self) -> Option<&PathBuf> {
        self.shown[self.active_index()].as_ref()
    }

    /// Панель, в которой лежит вкладка, и её номер в этой панели.
    pub(super) fn find(&self, path: &PathBuf) -> Option<(usize, usize)> {
        let index_in = |side: usize| self.tabs[side].iter().position(|it| it == path);

        [0, 1]
            .into_iter()
            .find_map(|side| Some((side, index_in(side)?)))
    }

    pub(super) fn is_single(&self) -> bool {
        self.tabs[1].is_empty()
    }

    /// Добавляет вкладку в конец активной панели, если её ещё нет.
    pub(super) fn add(&mut self, path: PathBuf) {
        if self.find(&path).is_none() {
            self.tabs[self.active_index()].push(path);
            self.collapse_empty();
        }
    }

    /// Убирает вкладку. Если она была показана, вместо неё показывается соседняя.
    fn remove(&mut self, path: &PathBuf) {
        let Some((side, index)) = self.find(path) else {
            return;
        };
        let tabs = &mut self.tabs[side];
        tabs.remove(index);
        if self.shown[side].as_ref() == Some(path) {
            self.shown[side] = tabs.get(index).or(tabs.last()).cloned();
        }
    }

    pub(super) fn close(&mut self, path: &PathBuf) {
        self.remove(path);
        self.collapse_empty();
    }

    /// Файл вкладки переименован или переехал.
    pub(super) fn rename(&mut self, old: &PathBuf, new: &PathBuf) {
        if let Some((side, index)) = self.find(old) {
            self.tabs[side][index].clone_from(new);
            if self.shown[side].as_ref() == Some(old) {
                self.shown[side] = Some(new.clone());
            }
        }
    }

    /// Ставит новую вкладку в конец активной панели или соседней с ней (`in_other_pane`).
    pub(super) fn place_tab(&mut self, path: &PathBuf, in_other_pane: bool) {
        self.remove(path);
        self.tabs[usize::from(self.right_active != in_other_pane)].push(path.clone());
        self.collapse_empty();
    }

    /// Переносит вкладку в конец другой панели и показывает её там. `to_right` - в правую или в
    /// левую, `None` - в соседнюю. Если панель одна, появляется вторая. Возвращает `false`, если
    /// переносить некуда.
    pub(super) fn try_move_to_pane(&mut self, path: &PathBuf, to_right: Option<bool>) -> bool {
        let Some((from_side, _)) = self.find(path) else {
            return false;
        };
        let is_single = self.is_single();
        let to_side = match to_right {
            Some(right) => usize::from(right),
            None => 1 - from_side,
        };
        if is_single && self.tabs[0].len() < 2 || !is_single && to_side == from_side {
            return false;
        }
        self.remove(path);
        if is_single && to_side == 0 {
            // Вкладка встанет в левую панель, поэтому остальные переходят в правую.
            self.swap_panes();
        }
        self.tabs[to_side].push(path.clone());
        self.collapse_empty();
        self.show(path);

        true
    }

    /// Ставит отпущенную вкладку `path` на новое место в её панели или в другой и показывает её.
    /// Возвращает `false`, если ничего не изменилось.
    pub(super) fn try_drop_tab(&mut self, path: &PathBuf, drop_target: DropTarget) -> bool {
        let Some((from_side, index)) = self.find(path) else {
            return false;
        };
        let (to_side, drop_index) = match drop_target {
            DropTarget::NewPane => return self.try_move_to_pane(path, Some(true)),
            DropTarget::Row {
                right,
                index: drop_index,
            } => (usize::from(right), drop_index),
        };
        // Дальше место считается в ряду, из которого вкладка уже вынута.
        let drop_index = drop_index - usize::from(to_side == from_side && index < drop_index);
        if (to_side, drop_index) == (from_side, index) {
            return false;
        }
        match to_side == from_side {
            true => _ = self.tabs[from_side].remove(index),
            false => self.remove(path),
        }
        self.tabs[to_side].insert(drop_index, path.clone());
        self.collapse_empty();
        self.show(path);

        true
    }

    /// Показывает вкладку и делает её панель активной.
    pub(super) fn show(&mut self, path: &PathBuf) {
        if let Some((side, _)) = self.find(path) {
            self.shown[side] = Some(path.clone());
            self.right_active = side == 1;
        }
    }

    pub(super) fn select(&mut self, right: bool) {
        self.right_active = right && !self.is_single();
    }

    /// Вкладка активной панели на `step` дальше показанной; за последней идёт первая.
    pub(super) fn next_tab(&self, step: isize) -> Option<PathBuf> {
        let tabs = &self.tabs[self.active_index()];
        let index = tabs.iter().position(|it| Some(it) == self.active())? as isize + step;

        tabs.get(index.rem_euclid(tabs.len() as isize) as usize)
            .cloned()
    }

    /// Вкладки, которые закрывает пункт `action` в меню вкладки `path`. Показанная закрывается
    /// последней.
    pub(super) fn tabs_to_close(&self, path: &PathBuf, action: TabsToClose) -> Vec<PathBuf> {
        let Some((side, index)) = self.find(path) else {
            return Vec::new();
        };
        let closed_tabs = self.tabs[side].iter().enumerate();
        let closed_tabs = closed_tabs.filter(|(other, _)| action.closes(index, *other));
        let shown = self.shown[side].as_ref();
        let (shown_tab, mut closing_order): (Vec<_>, Vec<_>) = closed_tabs
            .map(|(_, path)| path.clone())
            .partition(|path| Some(path) == shown);
        closing_order.extend(shown_tab);

        closing_order
    }

    /// Расставляет вкладки по порядку прошлого сеанса `order`; остальные встают за ними в своей
    /// панели. Показанный в сеансе файл показывается, только если его вкладка появилась сейчас
    /// (`added`).
    pub(super) fn restore_order(&mut self, order: &TabOrder, added: &[PathBuf]) {
        let open_tabs: Vec<PathBuf> = self.tabs.iter().flatten().cloned().collect();
        let is_saved = |path: &PathBuf| order.tabs.iter().flatten().any(|it| it == path);
        let mut rows: [Vec<PathBuf>; 2] = Default::default();
        for (side, row) in rows.iter_mut().enumerate() {
            let saved_tabs = order.tabs[side]
                .iter()
                .filter(|path| open_tabs.contains(path));
            row.extend(saved_tabs.cloned());
            row.extend(
                self.tabs[side]
                    .iter()
                    .filter(|path| !is_saved(path))
                    .cloned(),
            );
        }
        self.tabs = rows;
        for (row, shown) in self.tabs.iter().zip(&mut self.shown) {
            if shown.as_ref().is_some_and(|shown| !row.contains(shown)) {
                *shown = None;
            }
        }
        self.collapse_empty();
        let is_added = |path: &&PathBuf| added.contains(path);
        if let Some(other) = order.other.as_ref().filter(is_added)
            && let Some((side, _)) = self.find(other)
        {
            self.shown[side] = Some(other.clone());
        }
        if let Some(shown) = order.shown.as_ref().filter(is_added) {
            self.show(shown);
        }
    }

    fn swap_panes(&mut self) {
        self.tabs.swap(0, 1);
        self.shown.swap(0, 1);
        self.first_visible_rows.swap(0, 1);
    }

    /// Убирает панель, в которой не осталось вкладок: вторая становится левой и активной. В панели
    /// без показанной вкладки показывает последнюю.
    fn collapse_empty(&mut self) {
        if self.tabs[0].is_empty() {
            self.swap_panes();
            self.right_active = false;
        }
        self.right_active &= !self.is_single();
        for (tabs, shown) in self.tabs.iter().zip(&mut self.shown) {
            if shown.is_none() {
                *shown = tabs.last().cloned();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Панели строкой "a b | c": показанная вкладка в скобках, активная панель со звёздочкой.
    fn picture(panes: &PanesState) -> String {
        let row = |side: usize| {
            let tabs = panes.tabs[side].iter().map(|path| {
                let shown = panes.shown[side].as_ref() == Some(path);
                let name = path.display();

                if shown {
                    format!("[{name}]")
                } else {
                    name.to_string()
                }
            });
            let marker = if usize::from(panes.right_active) == side {
                "*"
            } else {
                ""
            };

            format!("{marker}{}", tabs.collect::<Vec<_>>().join(" "))
        };

        [row(0), row(1)].join("|")
    }

    fn opened(names: &[(&str, bool)]) -> PanesState {
        let mut panes = PanesState::default();
        for (name, in_other_pane) in names {
            let path = PathBuf::from(name);
            panes.add(path.clone());
            panes.place_tab(&path, *in_other_pane);
            panes.show(&path);
        }

        panes
    }

    #[test]
    fn single_tab_has_no_neighbour_panel() {
        assert_eq!(picture(&opened(&[("a", true)])), "*[a]|");
        let mut panes = opened(&[("a", false)]);
        assert!(!panes.try_move_to_pane(&"a".into(), None));
        assert_eq!(picture(&panes), "*[a]|");
    }

    #[test]
    fn aside_is_the_neighbour_of_the_active_panel() {
        let mut panes = opened(&[("a", false), ("b", false), ("c", true)]);
        assert_eq!(picture(&panes), "a [b]|*[c]");
        assert!(panes.try_move_to_pane(&"c".into(), None));
        assert_eq!(picture(&panes), "*a b [c]|");
        panes.show(&"a".into());
        assert!(panes.try_move_to_pane(&"a".into(), None));
        assert_eq!(picture(&panes), "[b] c|*[a]");
        panes.add("d".into());
        panes.place_tab(&"d".into(), true);
        assert_eq!(picture(&panes), "[b] c d|*[a]");
    }

    #[test]
    fn closed_tab_gives_way_to_the_next_one_and_an_empty_panel_is_closed() {
        let mut panes = opened(&[("a", false), ("b", false), ("c", false), ("d", true)]);
        panes.show(&"b".into());
        panes.close(&"b".into());
        assert_eq!(picture(&panes), "*a [c]|[d]");
        panes.close(&"c".into());
        assert_eq!(picture(&panes), "*[a]|[d]");
        panes.close(&"a".into());
        assert_eq!(picture(&panes), "*[d]|");
        let mut panes = opened(&[("a", false), ("b", true)]);
        panes.close(&"a".into());
        assert_eq!(picture(&panes), "*[b]|");
    }

    #[test]
    fn carried_tab_goes_where_it_is_told_and_the_rest_stay_on_the_other_side() {
        let mut panes = opened(&[("a", false), ("b", false), ("c", false)]);
        assert!(panes.try_move_to_pane(&"b".into(), Some(false)));
        assert_eq!(picture(&panes), "*[b]|a [c]");
        assert!(!panes.try_move_to_pane(&"b".into(), Some(false)), "уже там");
        assert!(panes.try_move_to_pane(&"c".into(), Some(false)));
        assert_eq!(picture(&panes), "*b [c]|[a]");
        // Правая панель опустела, и её больше нет.
        assert!(panes.try_move_to_pane(&"a".into(), Some(false)));
        assert_eq!(picture(&panes), "*b c [a]|");
        assert!(panes.try_move_to_pane(&"c".into(), Some(true)));
        assert_eq!(picture(&panes), "b [a]|*[c]");
    }

    #[test]
    fn dropped_tab_takes_the_slot_under_the_pointer() {
        let row = |right, index| DropTarget::Row { right, index };
        let mut panes = opened(&[("a", false), ("b", false), ("c", false)]);
        assert!(
            !panes.try_drop_tab(&"b".into(), row(false, 1)),
            "перед собой"
        );
        assert!(!panes.try_drop_tab(&"b".into(), row(false, 2)), "за собой");
        assert!(panes.try_drop_tab(&"a".into(), row(false, 3)));
        assert_eq!(picture(&panes), "*b c [a]|");
        assert!(panes.try_drop_tab(&"a".into(), row(false, 0)));
        assert_eq!(picture(&panes), "*[a] b c|");
        assert!(panes.try_drop_tab(&"a".into(), DropTarget::NewPane));
        assert_eq!(picture(&panes), "[b] c|*[a]");
        assert!(panes.try_drop_tab(&"c".into(), row(true, 0)));
        assert_eq!(picture(&panes), "[b]|*[c] a");
        assert!(panes.try_drop_tab(&"b".into(), row(true, 1)));
        assert_eq!(picture(&panes), "*c [b] a|");
    }

    #[test]
    fn rows_stay_scrolled_with_their_panel() {
        let mut panes = opened(&[("a", false), ("b", false), ("c", true)]);
        panes.first_visible_rows = [1, 2];
        assert!(panes.try_move_to_pane(&"b".into(), None));
        assert_eq!(panes.first_visible_rows, [1, 2]);
        // Левая панель опустела: правая встала на её место вместе с прокруткой своей полосы.
        panes.close(&"a".into());
        assert_eq!(panes.first_visible_rows[0], 2);
    }

    #[test]
    fn cycle_goes_round_its_own_panel() {
        let mut panes = opened(&[("a", false), ("b", false), ("c", true), ("d", false)]);
        assert_eq!(picture(&panes), "a [b]|*c [d]");
        assert_eq!(panes.next_tab(1), Some("c".into()));
        panes.show(&"a".into());
        assert_eq!(panes.next_tab(-1), Some("b".into()));
        assert_eq!(panes.next_tab(1), Some("b".into()));
    }

    #[test]
    fn closing_takes_the_panel_of_the_tab_and_the_shown_one_last() {
        let mut panes = opened(&[("a", false), ("b", false), ("c", false), ("d", true)]);
        panes.show(&"b".into());
        let closed_by = |action| {
            let paths = panes.tabs_to_close(&"b".into(), action).into_iter();

            paths
                .map(|path| path.display().to_string())
                .collect::<String>()
        };
        assert_eq!(closed_by(TabsToClose::This), "b");
        assert_eq!(closed_by(TabsToClose::Others), "ac");
        assert_eq!(closed_by(TabsToClose::Right), "c");
        assert_eq!(closed_by(TabsToClose::All), "acb");
    }
}
