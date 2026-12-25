//! Панели редактора: дерево разрезов, порядок вкладок, показанные файлы и активная панель. Панели
//! без вкладок нет на экране; пустой остаётся только единственная, когда вкладок нет совсем. В
//! панели с вкладками одна из них показана.

use std::path::PathBuf;

use pepe_lib::editor::{
    split_tree::{PaneId, Side, SplitTree},
    tabs::{TabAction, TabsToClose},
};

use super::{msg::TabOrder, view::PaneTabs};

/// Куда встанет перетаскиваемая вкладка, если её отпустить.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum DropTarget {
    /// В полосу панели, перед вкладкой с номером `index`.
    Row { pane: PaneId, index: usize },
    /// В конец вкладок панели.
    Pane(PaneId),
    /// В новую панель у стороны `side` панели `neighbour_pane`.
    NewPane { neighbour_pane: PaneId, side: Side },
    /// У края панели, где новой панели не хватит места: вкладка останется на своём.
    NoRoom,
}

/// В каком порядке ищется соседняя панель, когда сторона не названа.
const ASIDE: [Side; 4] = [Side::Right, Side::Left, Side::Bottom, Side::Top];

#[derive(Clone)]
pub(super) struct PanesState {
    /// Панели в том же порядке, что в `splits`.
    pub(super) panes: Vec<PaneTabs>,
    pub(super) splits: SplitTree,
    pub(super) active: PaneId,
    /// Наибольший выданный номер панели.
    last_id: u32,
}

impl Default for PanesState {
    fn default() -> Self {
        let pane = PaneTabs::default();

        PanesState {
            active: pane.id,
            splits: SplitTree::Pane(pane.id),
            last_id: pane.id.0,
            panes: vec![pane],
        }
    }
}

impl PanesState {
    pub(super) fn pane(&self, id: PaneId) -> Option<&PaneTabs> {
        self.panes.iter().find(|pane| pane.id == id)
    }

    pub(super) fn pane_mut(&mut self, id: PaneId) -> Option<&mut PaneTabs> {
        self.panes.iter_mut().find(|pane| pane.id == id)
    }

    fn active_pane(&self) -> Option<&PaneTabs> {
        self.pane(self.active)
    }

    /// Файл активной панели.
    pub(super) fn shown_path(&self) -> Option<&PathBuf> {
        self.active_pane()?.shown_path.as_ref()
    }

    /// Панель, в которой лежит вкладка, и её номер в этой панели.
    pub(super) fn find(&self, path: &PathBuf) -> Option<(PaneId, usize)> {
        self.panes.iter().find_map(|pane| {
            let index = pane.tabs.iter().position(|it| it == path)?;

            Some((pane.id, index))
        })
    }

    /// Можно ли вынести вкладку панели `id` в новую панель: в ней есть другие.
    pub(super) fn can_split(&self, id: PaneId) -> bool {
        self.pane(id).is_some_and(|pane| pane.tabs.len() > 1)
    }

    /// Есть ли панели кроме активной: можно объединить их или закрыть одну.
    pub(super) fn has_other_panes(&self) -> bool {
        self.panes.len() > 1
    }

    /// Нужен ли пункт `action` в меню вкладки `path`: он что-то изменит, и другой пункт не закроет
    /// того же. "Закрыть панель" стоит рядом с "Закрыть все", если вкладок в панели несколько.
    pub(super) fn is_in_menu(&self, path: &PathBuf, action: TabAction) -> bool {
        let Some((id, _)) = self.find(path) else {
            return false;
        };
        match action {
            TabAction::Close(TabsToClose::This) | TabAction::Path(_) | TabAction::History => true,
            TabAction::Close(TabsToClose::AllPanes) | TabAction::Merge => self.has_other_panes(),
            TabAction::Close(action) => {
                (self.tabs_to_close(path, action).iter()).any(|closed| closed != path)
            }
            TabAction::Split(_) => self.can_split(id),
            TabAction::Move(side) => self.neighbour_sides(id).contains(&side),
        }
    }

    /// Стороны, с которых у панели есть соседняя.
    pub(super) fn neighbour_sides(&self, id: PaneId) -> Vec<Side> {
        let has_neighbour = |side: &Side| self.splits.neighbour(id, *side).is_some();

        Side::ALL.into_iter().filter(has_neighbour).collect()
    }

    pub(super) fn new_id(&mut self) -> PaneId {
        self.last_id += 1;

        PaneId(self.last_id)
    }

    fn push(&mut self, id: PaneId, path: PathBuf) {
        if let Some(pane) = self.pane_mut(id) {
            pane.tabs.push(path);
        }
    }

    /// Добавляет вкладку в конец активной панели, если её ещё нет.
    pub(super) fn add(&mut self, path: PathBuf) {
        if self.find(&path).is_none() {
            self.push(self.active, path);
            self.collapse_empty();
        }
    }

    /// Убирает вкладку. Если она была показана, вместо неё показывается соседняя.
    fn remove(&mut self, path: &PathBuf) {
        let Some((id, index)) = self.find(path) else {
            return;
        };
        if let Some(pane) = self.pane_mut(id) {
            pane.tabs.remove(index);
            if pane.shown_path.as_ref() == Some(path) {
                pane.shown_path = pane.tabs.get(index).or(pane.tabs.last()).cloned();
            }
        }
    }

    pub(super) fn close(&mut self, path: &PathBuf) {
        self.remove(path);
        self.collapse_empty();
    }

    /// Файл вкладки переименован или переехал.
    pub(super) fn rename(&mut self, old: &PathBuf, new: &PathBuf) {
        if let Some((id, index)) = self.find(old)
            && let Some(pane) = self.pane_mut(id)
        {
            pane.tabs[index].clone_from(new);
            if pane.shown_path.as_ref() == Some(old) {
                pane.shown_path = Some(new.clone());
            }
        }
    }

    /// Заводит пустую панель со стороны `side` от `neighbour_pane`.
    fn add_pane(&mut self, neighbour_pane: PaneId, side: Side) -> PaneId {
        let id = self.new_id();
        self.splits.insert(id, neighbour_pane, side);
        self.panes.push(PaneTabs {
            id,
            ..PaneTabs::default()
        });
        self.sort_panes();

        id
    }

    fn sort_panes(&mut self) {
        let order = self.splits.panes();
        self.panes
            .sort_by_key(|pane| order.iter().position(|id| *id == pane.id));
    }

    /// Первая из соседних с `id` панелей со сторон `sides`.
    fn first_neighbour(&self, id: PaneId, sides: &[Side]) -> Option<PaneId> {
        sides
            .iter()
            .find_map(|side| self.splits.neighbour(id, *side))
    }

    /// Ставит новую вкладку в конец активной панели или соседней с ней (`in_other_pane`). Если
    /// соседней нет, она появляется справа.
    pub(super) fn place_tab(&mut self, path: &PathBuf, in_other_pane: bool) {
        self.remove(path);
        let is_empty = self.active_pane().is_none_or(|pane| pane.tabs.is_empty());
        let id = match in_other_pane && !is_empty {
            false => self.active,
            true => match self.first_neighbour(self.active, &ASIDE) {
                Some(id) => id,
                None => self.add_pane(self.active, Side::Right),
            },
        };
        self.push(id, path.clone());
        self.collapse_empty();
    }

    /// Переносит вкладку в конец панели `to` и показывает её там.
    fn move_to(&mut self, path: &PathBuf, to: PaneId) {
        self.remove(path);
        self.push(to, path.clone());
        self.collapse_empty();
        self.show(path);
    }

    /// Переносит вкладку в новую панель со стороны `side` от панели `neighbour_pane`. Возвращает
    /// `false`, если вкладка в своей панели одна и новая панель ничего бы не изменила.
    pub(super) fn try_split(&mut self, path: &PathBuf, neighbour_pane: PaneId, side: Side) -> bool {
        let Some((from, _)) = self.find(path) else {
            return false;
        };
        if from == neighbour_pane && !self.can_split(from) {
            return false;
        }
        let to = self.add_pane(neighbour_pane, side);
        self.move_to(path, to);

        true
    }

    /// Переносит вкладку в соседнюю панель со стороны `side`. Если с этой стороны панели нет, она
    /// появляется. Возвращает `false`, если переносить некуда.
    pub(super) fn try_move(&mut self, path: &PathBuf, side: Side) -> bool {
        self.move_or_split(path, &[side], side)
    }

    /// Переносит вкладку в соседнюю панель, а если панель одна, то в новую справа. Возвращает
    /// `false`, если переносить некуда.
    pub(super) fn try_move_aside(&mut self, path: &PathBuf) -> bool {
        self.move_or_split(path, &ASIDE, Side::Right)
    }

    /// Переносит вкладку в первую из соседних панелей со сторон `sides`, а если таких нет, то в
    /// новую со стороны `new_side`.
    fn move_or_split(&mut self, path: &PathBuf, sides: &[Side], new_side: Side) -> bool {
        let Some((from, _)) = self.find(path) else {
            return false;
        };
        match self.first_neighbour(from, sides) {
            Some(to) => {
                self.move_to(path, to);

                true
            }
            None => self.try_split(path, from, new_side),
        }
    }

    /// Ставит отпущенную вкладку `path` на новое место и показывает её. Возвращает `false`, если
    /// ничего не изменилось.
    pub(super) fn try_drop_tab(&mut self, path: &PathBuf, drop_target: DropTarget) -> bool {
        let Some((from, index)) = self.find(path) else {
            return false;
        };
        let (to, drop_index) = match drop_target {
            DropTarget::NewPane {
                neighbour_pane,
                side,
            } => return self.try_split(path, neighbour_pane, side),
            DropTarget::NoRoom => return false,
            DropTarget::Pane(to) if to == from => return false,
            DropTarget::Pane(to) => {
                self.move_to(path, to);

                return true;
            }
            DropTarget::Row {
                pane,
                index: drop_index,
            } => (pane, drop_index),
        };
        // Дальше место считается в ряду, из которого вкладка уже вынута.
        let drop_index = drop_index - usize::from(to == from && index < drop_index);
        if (to, drop_index) == (from, index) || self.pane(to).is_none() {
            return false;
        }
        if to != from {
            self.remove(path);
        }
        if let Some(pane) = self.pane_mut(to) {
            if to == from {
                pane.tabs.remove(index);
            }
            pane.tabs.insert(drop_index, path.clone());
        }
        self.collapse_empty();
        self.show(path);

        true
    }

    /// Собирает вкладки всех панелей в активной; порядок - как у панелей на экране. Возвращает
    /// `false`, если панель одна.
    pub(super) fn try_merge(&mut self) -> bool {
        if !self.has_other_panes() {
            return false;
        }
        let panes = self.panes.iter_mut();
        let tabs = panes.flat_map(|pane| std::mem::take(&mut pane.tabs));
        let tabs: Vec<PathBuf> = tabs.collect();
        if let Some(pane) = self.pane_mut(self.active) {
            pane.tabs = tabs;
        }
        self.collapse_empty();

        true
    }

    /// Показывает вкладку и делает её панель активной.
    pub(super) fn show(&mut self, path: &PathBuf) {
        if let Some((id, _)) = self.find(path)
            && let Some(pane) = self.pane_mut(id)
        {
            pane.shown_path = Some(path.clone());
            self.active = id;
        }
    }

    pub(super) fn select(&mut self, id: PaneId) {
        if self.pane(id).is_some() {
            self.active = id;
        }
    }

    /// Вкладка активной панели на `step` дальше показанной; за последней идёт первая.
    pub(super) fn next_tab(&self, step: isize) -> Option<PathBuf> {
        let tabs = &self.active_pane()?.tabs;
        let index = tabs.iter().position(|it| Some(it) == self.shown_path())? as isize + step;

        tabs.get(index.rem_euclid(tabs.len() as isize) as usize)
            .cloned()
    }

    /// Вкладки, которые закрывает пункт `action` в меню вкладки `path`. Показанные закрываются
    /// последними.
    pub(super) fn tabs_to_close(&self, path: &PathBuf, action: TabsToClose) -> Vec<PathBuf> {
        let Some((id, index)) = self.find(path) else {
            return Vec::new();
        };
        if action == TabsToClose::Pane && !self.has_other_panes() {
            return Vec::new();
        }
        let is_affected = |pane: &&PaneTabs| pane.id == id || action == TabsToClose::AllPanes;
        let closed_tabs = self.panes.iter().filter(is_affected).flat_map(|pane| {
            let tabs = pane.tabs.iter().enumerate();
            let tabs = tabs.filter(|(other, _)| action.closes(index, *other));

            tabs.map(|(_, path)| (path.clone(), Some(path) == pane.shown_path.as_ref()))
        });
        let (shown_tabs, other_tabs): (Vec<_>, Vec<_>) =
            closed_tabs.partition(|(_, is_shown)| *is_shown);
        let closing_order = other_tabs.into_iter().chain(shown_tabs);

        closing_order.map(|(path, _)| path).collect()
    }

    /// Даёт панелям прошлого сеанса номера: первая - это нынешняя первая, остальные новые.
    pub(super) fn number_saved_panes(&mut self, order: TabOrder) -> TabOrder {
        let first_id = self.panes[0].id;
        let ids: Vec<PaneId> = (0..order.panes.len())
            .map(|index| match index {
                0 => first_id,
                _ => self.new_id(),
            })
            .collect();
        let new_id = |id: PaneId| ids.get(id.0 as usize).copied().unwrap_or(first_id);
        let panes = order.panes.into_iter().zip(&ids);

        TabOrder {
            panes: panes.map(|(pane, &id)| PaneTabs { id, ..pane }).collect(),
            splits: order.splits.map(|splits| splits.renumbered(&new_id)),
            shown_path: order.shown_path,
        }
    }

    /// Расставляет вкладки по порядку прошлого сеанса `order`; остальные встают за ними в своей
    /// панели. Показанный в сеансе файл показывается, только если его вкладка появилась сейчас
    /// (`added_paths`).
    pub(super) fn restore_order(&mut self, order: &TabOrder, added_paths: &[PathBuf]) {
        let open_tabs: Vec<PathBuf> = (self.panes.iter())
            .flat_map(|pane| pane.tabs.iter().cloned())
            .collect();
        for pane in &mut self.panes {
            pane.tabs.retain(|path| !order.contains(path));
        }
        for saved_pane in &order.panes {
            let mut tabs = saved_pane.tabs.clone();
            tabs.retain(|path| open_tabs.contains(path));
            // Без дерева разрезов вкладки встают в первую панель, если их прежней уже нет.
            let id = match self.pane(saved_pane.id).is_none() && order.splits.is_none() {
                true => self.panes[0].id,
                false => saved_pane.id,
            };
            if let Some(pane) = self.pane_mut(id) {
                tabs.append(&mut pane.tabs);
                pane.tabs = tabs;
            } else {
                self.panes.push(PaneTabs {
                    id: saved_pane.id,
                    tabs,
                    ..PaneTabs::default()
                });
            }
        }
        if let Some(splits) = &order.splits {
            let mut splits = splits.clone();
            for pane in &self.panes {
                if let Some(&last) = splits.panes().last()
                    && !splits.contains(pane.id)
                {
                    splits.insert(pane.id, last, Side::Right);
                }
            }
            self.splits = splits;
            self.sort_panes();
        }
        let is_added = |path: &&PathBuf| added_paths.contains(path);
        for pane in &mut self.panes {
            let saved_pane = order
                .panes
                .iter()
                .find(|saved_pane| saved_pane.id == pane.id);
            let saved_shown = saved_pane
                .and_then(|saved_pane| saved_pane.shown_path.as_ref())
                .filter(is_added);
            if let Some(saved_path) = saved_shown.filter(|path| pane.tabs.contains(path)) {
                pane.shown_path = Some(saved_path.clone());
            }
            if pane
                .shown_path
                .as_ref()
                .is_some_and(|shown_path| !pane.tabs.contains(shown_path))
            {
                pane.shown_path = None;
            }
        }
        self.collapse_empty();
        if let Some(shown_path) = order.shown_path.as_ref().filter(is_added) {
            self.show(shown_path);
        }
    }

    /// Убирает панели, в которых не осталось вкладок, кроме единственной. В панели без показанной
    /// вкладки показывает последнюю.
    fn collapse_empty(&mut self) {
        let empty_panes: Vec<PaneId> = (self.panes.iter())
            .filter(|pane| pane.tabs.is_empty())
            .map(|pane| pane.id)
            .collect();
        for id in empty_panes {
            if let Some(successor) = self.splits.remove(id) {
                self.panes.retain(|pane| pane.id != id);
                if self.active == id {
                    self.active = successor;
                }
            }
        }
        for pane in &mut self.panes {
            if pane.shown_path.is_none() {
                pane.shown_path = pane.tabs.last().cloned();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Панели строкой "a b|c": показанная вкладка в скобках, активная панель со звёздочкой.
    fn picture(panes: &PanesState) -> String {
        let pane_words = |pane: &PaneTabs| {
            let tabs = pane.tabs.iter().map(|path| {
                let is_shown = pane.shown_path.as_ref() == Some(path);
                let name = path.display();

                if is_shown {
                    format!("[{name}]")
                } else {
                    name.to_string()
                }
            });
            let marker = if panes.active == pane.id { "*" } else { "" };

            format!("{marker}{}", tabs.collect::<Vec<_>>().join(" "))
        };
        let words: Vec<String> = panes.panes.iter().map(pane_words).collect();
        assert_eq!(
            panes.splits.panes(),
            panes.panes.iter().map(|pane| pane.id).collect::<Vec<_>>()
        );

        words.join("|")
    }

    fn panes_with_tabs(names: &[(&str, bool)]) -> PanesState {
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
    fn single_tab_has_no_neighbour_pane() {
        assert_eq!(picture(&panes_with_tabs(&[("a", true)])), "*[a]");
        let mut panes = panes_with_tabs(&[("a", false)]);
        assert!(!panes.try_move_aside(&"a".into()));
        for side in Side::ALL {
            assert!(!panes.try_move(&"a".into(), side));
        }
        assert_eq!(picture(&panes), "*[a]");
    }

    #[test]
    fn aside_is_the_neighbour_of_the_active_pane() {
        let mut panes = panes_with_tabs(&[("a", false), ("b", false), ("c", true)]);
        assert_eq!(picture(&panes), "a [b]|*[c]");
        assert!(panes.try_move_aside(&"c".into()));
        assert_eq!(picture(&panes), "*a b [c]");
        panes.show(&"a".into());
        assert!(panes.try_move_aside(&"a".into()));
        assert_eq!(picture(&panes), "[b] c|*[a]");
        panes.add("d".into());
        panes.place_tab(&"d".into(), true);
        assert_eq!(picture(&panes), "[b] c d|*[a]");
        // Под одной панелью - другая: соседняя и она.
        let mut panes = panes_with_tabs(&[("a", false), ("b", false)]);
        assert!(panes.try_move(&"b".into(), Side::Bottom));
        panes.place_tab(&"c".into(), true);
        assert_eq!(picture(&panes), "[a] c|*[b]");
    }

    #[test]
    fn closed_tab_gives_way_to_the_next_one_and_an_empty_pane_is_closed() {
        let mut panes = panes_with_tabs(&[("a", false), ("b", false), ("c", false), ("d", true)]);
        panes.show(&"b".into());
        panes.close(&"b".into());
        assert_eq!(picture(&panes), "*a [c]|[d]");
        panes.close(&"c".into());
        assert_eq!(picture(&panes), "*[a]|[d]");
        panes.close(&"a".into());
        assert_eq!(picture(&panes), "*[d]");
        let mut panes = panes_with_tabs(&[("a", false), ("b", true)]);
        panes.close(&"a".into());
        assert_eq!(picture(&panes), "*[b]");
        panes.close(&"b".into());
        assert_eq!(picture(&panes), "*", "пустая панель остаётся одна");
    }

    #[test]
    fn moved_tab_goes_to_the_neighbour_or_opens_a_pane() {
        let mut panes = panes_with_tabs(&[("a", false), ("b", false), ("c", false)]);
        assert!(panes.try_move(&"b".into(), Side::Left));
        assert_eq!(picture(&panes), "*[b]|a [c]");
        assert!(!panes.try_move(&"b".into(), Side::Left), "она там одна");
        assert!(panes.try_move(&"c".into(), Side::Left));
        assert_eq!(picture(&panes), "*b [c]|[a]");
        assert!(panes.try_move(&"a".into(), Side::Left));
        assert_eq!(picture(&panes), "*b c [a]");
        assert!(panes.try_move(&"c".into(), Side::Right));
        assert_eq!(picture(&panes), "b [a]|*[c]");
        assert!(panes.try_move(&"b".into(), Side::Bottom));
        assert_eq!(picture(&panes), "[a]|*[b]|[c]");
        assert_eq!(
            panes.splits.to_text(),
            "(right 0.5 (down 0.5 * 0.5 *) 0.5 *)"
        );
        assert_eq!(
            panes.neighbour_sides(panes.active),
            [Side::Right, Side::Top]
        );
        // Разрез вправо не занимает уже стоящую справа панель.
        assert!(panes.try_move(&"b".into(), Side::Top));
        let neighbour_pane = panes.active;
        assert!(panes.try_split(&"b".into(), neighbour_pane, Side::Right));
        assert_eq!(picture(&panes), "[a]|*[b]|[c]");
        assert_eq!(panes.splits.to_text(), "(right 0.25 * 0.25 * 0.5 *)");
    }

    #[test]
    fn dropped_tab_takes_the_slot_under_the_pointer() {
        let mut panes = panes_with_tabs(&[("a", false), ("b", false), ("c", false)]);
        let first = panes.active;
        let row = |pane, index| DropTarget::Row { pane, index };
        assert!(
            !panes.try_drop_tab(&"b".into(), row(first, 1)),
            "перед собой"
        );
        assert!(!panes.try_drop_tab(&"b".into(), row(first, 2)), "за собой");
        assert!(!panes.try_drop_tab(&"b".into(), DropTarget::Pane(first)));
        assert!(panes.try_drop_tab(&"a".into(), row(first, 3)));
        assert_eq!(picture(&panes), "*b c [a]");
        assert!(panes.try_drop_tab(&"a".into(), row(first, 0)));
        assert_eq!(picture(&panes), "*[a] b c");
        let new_pane = |neighbour_pane, side| DropTarget::NewPane {
            neighbour_pane,
            side,
        };
        assert!(panes.try_drop_tab(&"a".into(), new_pane(first, Side::Right)));
        assert_eq!(picture(&panes), "[b] c|*[a]");
        let second = panes.active;
        assert!(!panes.try_drop_tab(&"a".into(), new_pane(second, Side::Top)));
        assert!(panes.try_drop_tab(&"c".into(), row(second, 0)));
        assert_eq!(picture(&panes), "[b]|*[c] a");
        assert!(panes.try_drop_tab(&"b".into(), row(second, 1)));
        assert_eq!(picture(&panes), "*c [b] a");
        assert!(panes.try_drop_tab(&"c".into(), new_pane(second, Side::Top)));
        assert_eq!(picture(&panes), "*[c]|[b] a");
        let first = panes.active;
        assert!(panes.try_drop_tab(&"b".into(), DropTarget::Pane(first)));
        assert_eq!(picture(&panes), "*c [b]|[a]");
        // Единственная вкладка уходит к другой панели, а её панель закрывается.
        assert!(panes.try_drop_tab(&"a".into(), new_pane(first, Side::Left)));
        assert_eq!(picture(&panes), "*[a]|c [b]");
    }

    #[test]
    fn rows_stay_scrolled_with_their_pane() {
        let mut panes = panes_with_tabs(&[("a", false), ("b", false), ("c", true)]);
        let first_rows = |panes: &PanesState| {
            let panes = panes.panes.iter();

            panes.map(|pane| pane.first_visible_row).collect::<Vec<_>>()
        };
        for (pane, row) in panes.panes.iter_mut().zip([1, 2]) {
            pane.first_visible_row = row;
        }
        assert!(panes.try_move_aside(&"b".into()));
        assert_eq!(first_rows(&panes), [1, 2]);
        panes.close(&"a".into());
        assert_eq!(first_rows(&panes), [2]);
    }

    #[test]
    fn cycle_goes_round_its_own_pane() {
        let mut panes = panes_with_tabs(&[("a", false), ("b", false), ("c", true), ("d", false)]);
        assert_eq!(picture(&panes), "a [b]|*c [d]");
        assert_eq!(panes.next_tab(1), Some("c".into()));
        panes.show(&"a".into());
        assert_eq!(panes.next_tab(-1), Some("b".into()));
        assert_eq!(panes.next_tab(1), Some("b".into()));
    }

    #[test]
    fn closing_takes_the_pane_of_the_tab_and_the_shown_one_last() {
        let mut panes = panes_with_tabs(&[("a", false), ("b", false), ("c", false), ("d", true)]);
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
        assert_eq!(closed_by(TabsToClose::Pane), "acb");
        assert_eq!(closed_by(TabsToClose::AllPanes), "acbd");
        let single_pane = panes_with_tabs(&[("a", false), ("b", false)]);
        assert!(
            (single_pane.tabs_to_close(&"b".into(), TabsToClose::Pane)).is_empty(),
            "единственная панель не закрывается"
        );
    }

    #[test]
    fn merged_panes_leave_their_tabs_in_order_in_the_active_one() {
        let mut panes = panes_with_tabs(&[("a", false), ("b", false), ("c", true), ("d", false)]);
        assert!(panes.try_move(&"d".into(), Side::Bottom));
        panes.show(&"c".into());
        assert_eq!(picture(&panes), "a [b]|*[c]|[d]");
        let active = panes.active;
        assert!(panes.try_merge());
        assert_eq!(picture(&panes), "*a b [c] d");
        assert_eq!(panes.active, active);
        assert!(!panes.try_merge());
        assert_eq!(picture(&panes), "*a b [c] d");
    }

    /// Файлы сеанса открываются по одному в любом порядке: панель встаёт на своё место, когда
    /// открылась её первая вкладка.
    #[test]
    fn saved_panes_come_to_their_places_one_by_one() {
        let saved_pane = |tabs: &[&str], shown_name: &str| PaneTabs {
            tabs: tabs.iter().map(PathBuf::from).collect(),
            shown_path: Some(shown_name.into()),
            ..PaneTabs::default()
        };
        let mut panes = PanesState::default();
        let order = panes.number_saved_panes(TabOrder {
            panes: vec![
                saved_pane(&["a", "b"], "a"),
                saved_pane(&["нет"], "нет"),
                saved_pane(&["c"], "c"),
                saved_pane(&["d", "e"], "e"),
            ],
            splits: SplitTree::parse("(right 0.3 * 0.2 * 0.5 (down 0.6 * 0.4 *))"),
            shown_path: Some("d".into()),
        });
        let mut steps = Vec::new();
        for name in ["d", "x", "b", "c", "a", "e"] {
            panes.add(name.into());
            panes.restore_order(&order, &[name.into()]);
            steps.push(picture(&panes));
        }
        assert_eq!(
            steps,
            [
                "*[d]",
                "*[d] x",
                "[b]|*[d] x",
                "[b]|[c]|*[d] x",
                "[a] b|[c]|*[d] x",
                "[a] b|[c]|*d [e] x",
            ]
        );
        assert_eq!(
            panes.splits.to_text(),
            "(right 0.5 * 0.5 (down 0.6 * 0.4 *))"
        );
    }
}
