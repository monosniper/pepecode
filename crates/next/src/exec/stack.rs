//! `Stack`: порядок видимых областей и выбор на верхнем уровне; фокус - спуск по выборам.

use std::collections::BTreeMap;

use super::{
    input::Context,
    key::Seen,
    view::{Area, AreaKind, AreaRef, EDITOR, ROOT, StackView},
};

pub(super) struct StackState {
    /// Номера открытия живых областей.
    opened: BTreeMap<AreaRef, u64>,
    next: u64,
    /// Выбранный ребёнок корня.
    pub(super) top: AreaRef,
    /// Куда вернуть клавиши, когда область, которая их взяла, исчезнет.
    back: BTreeMap<AreaRef, AreaRef>,
}

impl Default for StackState {
    fn default() -> Self {
        StackState {
            opened: BTreeMap::new(),
            next: 0,
            top: EDITOR,
            back: BTreeMap::new(),
        }
    }
}

/// Путь от `area` до ребёнка корня включительно.
pub(super) fn path(seen: &Seen, area: &AreaRef) -> Vec<AreaRef> {
    let (mut path, mut next) = (Vec::new(), Some(area));
    while let Some((area, view)) = next.and_then(|it| Some((it, seen.see::<Area>(it)?))) {
        if *area == ROOT {
            break;
        }
        path.push(area.clone());
        next = view.parent.as_ref();
    }

    path
}

/// Уровень области в порядке поверх.
fn level(seen: &Seen, area: &AreaRef) -> usize {
    let Some(view) = seen.see::<Area>(area) else {
        return 0;
    };
    let menu = view.keys.is_some_and(|keys| keys.context == Context::Menu);
    match view.kind {
        AreaKind::Frame => 5,
        AreaKind::Tip => 4,
        AreaKind::Overlay { .. } if menu => 2,
        AreaKind::Overlay { .. } => 3,
        AreaKind::Line => 1,
        AreaKind::Pane => 0,
    }
}

/// Видна ли область: у неё и её предков не пустые места.
fn alive(seen: &Seen, area: &AreaRef) -> bool {
    let placed = |area: &AreaRef| seen.place(area).is_some_and(|place| !place.is_empty());

    placed(area) && path(seen, area).iter().all(placed) && placed(&ROOT)
}

impl StackState {
    /// Порядок и фокус по опубликованным областям.
    pub(super) fn recompute(&mut self, seen: &Seen) -> StackView {
        let live: Vec<&AreaRef> = seen
            .ids::<Area>()
            .filter(|area| alive(seen, area))
            .collect();
        self.opened.retain(|area, _| live.contains(&area));
        for &area in &live {
            if self.opened.contains_key(area) {
                continue;
            }
            self.next += 1;
            self.opened.insert(area.clone(), self.next);
            if seen.see::<Area>(area).is_some_and(|view| view.take) {
                let before = std::mem::replace(&mut self.top, area.clone());
                self.back.insert(area.clone(), before);
            }
        }
        if !self.opened.contains_key(&self.top) {
            let back = self
                .back
                .get(&self.top)
                .filter(|area| self.opened.contains_key(area));
            self.top = back.cloned().unwrap_or(EDITOR);
        }
        self.back.retain(|area, _| self.opened.contains_key(area));

        // Ребёнок выше родителя, остальное - по уровню и номеру открытия.
        let place = |area: &AreaRef| {
            let path = path(seen, area);

            path.iter()
                .rev()
                .map(|it| (level(seen, it), self.opened[it]))
                .collect::<Vec<_>>()
        };
        let mut order: Vec<&AreaRef> = self.opened.keys().collect();
        order.sort_by_cached_key(|area| std::cmp::Reverse(place(area)));

        StackView {
            order: order.into_iter().cloned().collect(),
            top: self.top.clone(),
            focus: self.leaf(seen),
        }
    }

    /// Спуск от `top` по выборам контейнеров, пока ребёнок виден.
    fn leaf(&self, seen: &Seen) -> AreaRef {
        let mut leaf = &self.top;
        while let Some(child) = seen.see::<Area>(leaf).and_then(|view| view.active.as_ref())
            && self.opened.contains_key(child)
        {
            leaf = child;
        }

        leaf.clone()
    }
}
