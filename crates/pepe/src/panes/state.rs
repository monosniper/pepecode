//! Две панели: ряды вкладок, показанное, активная. Правая без вкладок не стоит, левая пустеет
//! последней; в панели с вкладками одна показана.

use std::path::PathBuf;

use pepe_lib::editor::tabs::TabsToClose;

use super::msg::TabOrder;

/// Куда бросят перетаскиваемую вкладку.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum DropTarget {
    /// В ряд левой или правой панели перед вкладкой `index` этого ряда.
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
    /// Активная панель.
    pub(super) fn active_index(&self) -> usize {
        usize::from(self.right_active)
    }

    /// Файл активной панели.
    pub(super) fn active(&self) -> Option<&PathBuf> {
        self.shown[self.active_index()].as_ref()
    }

    /// Панель и место вкладки в ней.
    pub(super) fn find(&self, path: &PathBuf) -> Option<(usize, usize)> {
        let at = |side: usize| self.tabs[side].iter().position(|it| it == path);

        [0, 1].into_iter().find_map(|side| Some((side, at(side)?)))
    }

    /// Панель одна.
    pub(super) fn is_single(&self) -> bool {
        self.tabs[1].is_empty()
    }

    /// Вкладка появилась - в конце активной панели.
    pub(super) fn add(&mut self, path: PathBuf) {
        if self.find(&path).is_none() {
            self.tabs[self.active_index()].push(path);
            self.collapse_empty();
        }
    }

    /// Вкладка убрана; показанная уступает место соседке.
    fn remove(&mut self, path: &PathBuf) {
        let Some((side, at)) = self.find(path) else {
            return;
        };
        let row = &mut self.tabs[side];
        row.remove(at);
        if self.shown[side].as_ref() == Some(path) {
            self.shown[side] = row.get(at).or(row.last()).cloned();
        }
    }

    pub(super) fn close(&mut self, path: &PathBuf) {
        self.remove(path);
        self.collapse_empty();
    }

    /// Файл вкладки зовётся иначе.
    pub(super) fn rename(&mut self, old: &PathBuf, new: &PathBuf) {
        if let Some((side, at)) = self.find(old) {
            self.tabs[side][at].clone_from(new);
            if self.shown[side].as_ref() == Some(old) {
                self.shown[side] = Some(new.clone());
            }
        }
    }

    /// Вкладка, которую ещё не ставили: конец активной панели или соседней (`aside`).
    pub(super) fn place_tab(&mut self, path: &PathBuf, aside: bool) {
        self.remove(path);
        self.tabs[usize::from(self.right_active != aside)].push(path.clone());
        self.collapse_empty();
    }

    /// Вкладка - в конец другой панели (`to` - правой или левой, `None` - соседней), показана и с
    /// фокусом; при одной панели появляется вторая. `false` - переносить некуда.
    pub(super) fn move_to_pane(&mut self, path: &PathBuf, to: Option<bool>) -> bool {
        let Some((from, _)) = self.find(path) else {
            return false;
        };
        let alone = self.is_single();
        let to = match to {
            Some(right) => usize::from(right),
            None => 1 - from,
        };
        if alone && self.tabs[0].len() < 2 || !alone && to == from {
            return false;
        }
        self.remove(path);
        if alone && to == 0 {
            // Остальные - по другую сторону от перенесённой.
            self.swap_panes();
        }
        self.tabs[to].push(path.clone());
        self.collapse_empty();
        self.show(path);

        true
    }

    /// Бросок вкладки `path`: в своей панели меняется порядок, в другую она переезжает. Вкладка
    /// показана и с фокусом; `false` - ничего не изменилось.
    pub(super) fn drop_tab(&mut self, path: &PathBuf, landing: DropTarget) -> bool {
        let Some((from, at)) = self.find(path) else {
            return false;
        };
        let (to, slot) = match landing {
            DropTarget::NewPane => return self.move_to_pane(path, Some(true)),
            DropTarget::Row { right, index: slot } => (usize::from(right), slot),
        };
        // Место в ряду без самой вкладки.
        let slot = slot - usize::from(to == from && at < slot);
        if (to, slot) == (from, at) {
            return false;
        }
        match to == from {
            true => _ = self.tabs[from].remove(at),
            false => self.remove(path),
        }
        self.tabs[to].insert(slot, path.clone());
        self.collapse_empty();
        self.show(path);

        true
    }

    /// Показывает вкладку вместе с переходом фокуса в её панель.
    pub(super) fn show(&mut self, path: &PathBuf) {
        if let Some((side, _)) = self.find(path) {
            self.shown[side] = Some(path.clone());
            self.right_active = side == 1;
        }
    }

    pub(super) fn select(&mut self, right: bool) {
        self.right_active = right && !self.is_single();
    }

    /// Вкладка активной панели на `step` дальше показанной по кругу.
    pub(super) fn next_tab(&self, step: isize) -> Option<PathBuf> {
        let row = &self.tabs[self.active_index()];
        let at = row.iter().position(|it| Some(it) == self.active())? as isize + step;

        row.get(at.rem_euclid(row.len() as isize) as usize).cloned()
    }

    /// Вкладки, которые закрывает пункт `action` вкладки `path`: её панели, показанные - последними.
    pub(super) fn tabs_to_close(&self, path: &PathBuf, action: TabsToClose) -> Vec<PathBuf> {
        let Some((side, at)) = self.find(path) else {
            return Vec::new();
        };
        let selected = self.tabs[side].iter().enumerate();
        let selected = selected.filter(|(other, _)| action.closes(at, *other));
        let shown = self.shown[side].as_ref();
        let (last, mut first): (Vec<_>, Vec<_>) = selected
            .map(|(_, path)| path.clone())
            .partition(|path| Some(path) == shown);
        first.extend(last);

        first
    }

    /// Вкладки - по порядку прошлого сеанса `order`, вкладки не из него - за ними в своей панели;
    /// показанное сеанса показано, когда его вкладка только что появилась (`added`).
    pub(super) fn restore_order(&mut self, order: &TabOrder, added: &[PathBuf]) {
        let present: Vec<PathBuf> = self.tabs.iter().flatten().cloned().collect();
        let listed = |path: &PathBuf| order.tabs.iter().flatten().any(|it| it == path);
        let mut rows: [Vec<PathBuf>; 2] = Default::default();
        for (side, row) in rows.iter_mut().enumerate() {
            let kept = order.tabs[side]
                .iter()
                .filter(|path| present.contains(path));
            row.extend(kept.cloned());
            row.extend(self.tabs[side].iter().filter(|path| !listed(path)).cloned());
        }
        self.tabs = rows;
        for (row, shown) in self.tabs.iter().zip(&mut self.shown) {
            if shown.as_ref().is_some_and(|shown| !row.contains(shown)) {
                *shown = None;
            }
        }
        self.collapse_empty();
        let fresh = |path: &&PathBuf| added.contains(path);
        if let Some(other) = order.other.as_ref().filter(fresh)
            && let Some((side, _)) = self.find(other)
        {
            self.shown[side] = Some(other.clone());
        }
        if let Some(shown) = order.shown.as_ref().filter(fresh) {
            self.show(shown);
        }
    }

    fn swap_panes(&mut self) {
        self.tabs.swap(0, 1);
        self.shown.swap(0, 1);
        self.first_visible_rows.swap(0, 1);
    }

    /// Опустевшая панель закрыта: остаётся одна, она и активна.
    fn collapse_empty(&mut self) {
        if self.tabs[0].is_empty() {
            self.swap_panes();
            self.right_active = false;
        }
        self.right_active &= !self.is_single();
        for (row, shown) in self.tabs.iter().zip(&mut self.shown) {
            if shown.is_none() {
                *shown = row.last().cloned();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ряды "a b | c", показанное в скобках, активная - со звёздочкой.
    fn picture(sides: &PanesState) -> String {
        let row = |side: usize| {
            let tabs = sides.tabs[side].iter().map(|path| {
                let shown = sides.shown[side].as_ref() == Some(path);
                let name = path.display();

                if shown {
                    format!("[{name}]")
                } else {
                    name.to_string()
                }
            });
            let star = if usize::from(sides.right_active) == side {
                "*"
            } else {
                ""
            };

            format!("{star}{}", tabs.collect::<Vec<_>>().join(" "))
        };

        [row(0), row(1)].join("|")
    }

    fn opened(names: &[(&str, bool)]) -> PanesState {
        let mut sides = PanesState::default();
        for (name, aside) in names {
            let path = PathBuf::from(name);
            sides.add(path.clone());
            sides.place_tab(&path, *aside);
            sides.show(&path);
        }

        sides
    }

    #[test]
    fn single_tab_has_no_neighbour_panel() {
        assert_eq!(picture(&opened(&[("a", true)])), "*[a]|");
        let mut sides = opened(&[("a", false)]);
        assert!(!sides.move_to_pane(&"a".into(), None));
        assert_eq!(picture(&sides), "*[a]|");
    }

    #[test]
    fn aside_is_the_neighbour_of_the_active_panel() {
        let mut sides = opened(&[("a", false), ("b", false), ("c", true)]);
        assert_eq!(picture(&sides), "a [b]|*[c]");
        assert!(sides.move_to_pane(&"c".into(), None));
        assert_eq!(picture(&sides), "*a b [c]|");
        sides.show(&"a".into());
        assert!(sides.move_to_pane(&"a".into(), None));
        assert_eq!(picture(&sides), "[b] c|*[a]");
        sides.add("d".into());
        sides.place_tab(&"d".into(), true);
        assert_eq!(picture(&sides), "[b] c d|*[a]");
    }

    #[test]
    fn closed_tab_gives_way_to_the_next_one_and_an_empty_panel_is_closed() {
        let mut sides = opened(&[("a", false), ("b", false), ("c", false), ("d", true)]);
        sides.show(&"b".into());
        sides.close(&"b".into());
        assert_eq!(picture(&sides), "*a [c]|[d]");
        sides.close(&"c".into());
        assert_eq!(picture(&sides), "*[a]|[d]");
        sides.close(&"a".into());
        assert_eq!(picture(&sides), "*[d]|");
        let mut sides = opened(&[("a", false), ("b", true)]);
        sides.close(&"a".into());
        assert_eq!(picture(&sides), "*[b]|");
    }

    #[test]
    fn carried_tab_goes_where_it_is_told_and_the_rest_stay_on_the_other_side() {
        let mut sides = opened(&[("a", false), ("b", false), ("c", false)]);
        assert!(sides.move_to_pane(&"b".into(), Some(false)));
        assert_eq!(picture(&sides), "*[b]|a [c]");
        assert!(!sides.move_to_pane(&"b".into(), Some(false)), "уже там");
        assert!(sides.move_to_pane(&"c".into(), Some(false)));
        assert_eq!(picture(&sides), "*b [c]|[a]");
        // Опустевшая панель закрыта.
        assert!(sides.move_to_pane(&"a".into(), Some(false)));
        assert_eq!(picture(&sides), "*b c [a]|");
        assert!(sides.move_to_pane(&"c".into(), Some(true)));
        assert_eq!(picture(&sides), "b [a]|*[c]");
    }

    #[test]
    fn dropped_tab_takes_the_slot_under_the_pointer() {
        let row = |right, slot| DropTarget::Row { right, index: slot };
        let mut sides = opened(&[("a", false), ("b", false), ("c", false)]);
        assert!(!sides.drop_tab(&"b".into(), row(false, 1)), "перед собой");
        assert!(!sides.drop_tab(&"b".into(), row(false, 2)), "за собой");
        assert!(sides.drop_tab(&"a".into(), row(false, 3)));
        assert_eq!(picture(&sides), "*b c [a]|");
        assert!(sides.drop_tab(&"a".into(), row(false, 0)));
        assert_eq!(picture(&sides), "*[a] b c|");
        assert!(sides.drop_tab(&"a".into(), DropTarget::NewPane));
        assert_eq!(picture(&sides), "[b] c|*[a]");
        assert!(sides.drop_tab(&"c".into(), row(true, 0)));
        assert_eq!(picture(&sides), "[b]|*[c] a");
        assert!(sides.drop_tab(&"b".into(), row(true, 1)));
        assert_eq!(picture(&sides), "*c [b] a|");
    }

    #[test]
    fn rows_stay_scrolled_with_their_panel() {
        let mut sides = opened(&[("a", false), ("b", false), ("c", true)]);
        sides.first_visible_rows = [1, 2];
        assert!(sides.move_to_pane(&"b".into(), None));
        assert_eq!(sides.first_visible_rows, [1, 2]);
        // Левая опустела: полоса правой - с её рядами.
        sides.close(&"a".into());
        assert_eq!(sides.first_visible_rows[0], 2);
    }

    #[test]
    fn cycle_goes_round_its_own_panel() {
        let mut sides = opened(&[("a", false), ("b", false), ("c", true), ("d", false)]);
        assert_eq!(picture(&sides), "a [b]|*c [d]");
        assert_eq!(sides.next_tab(1), Some("c".into()));
        sides.show(&"a".into());
        assert_eq!(sides.next_tab(-1), Some("b".into()));
        assert_eq!(sides.next_tab(1), Some("b".into()));
    }

    #[test]
    fn closing_takes_the_panel_of_the_tab_and_the_shown_one_last() {
        let mut sides = opened(&[("a", false), ("b", false), ("c", false), ("d", true)]);
        sides.show(&"b".into());
        let closing = |action| {
            let paths = sides.tabs_to_close(&"b".into(), action).into_iter();

            paths
                .map(|path| path.display().to_string())
                .collect::<String>()
        };
        assert_eq!(closing(TabsToClose::This), "b");
        assert_eq!(closing(TabsToClose::Others), "ac");
        assert_eq!(closing(TabsToClose::Right), "c");
        assert_eq!(closing(TabsToClose::All), "acb");
    }
}
