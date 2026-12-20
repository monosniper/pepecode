//! `Stack`: порядок видимых областей и выбор на верхнем уровне; фокус - спуск по выборам.

use std::{collections::BTreeMap, time::Instant};

use super::{
    input::Context,
    key::Seen,
    view::{Area, AreaKind, AreaRef, EDITOR, Place, ROOT, Rect, StackView},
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

/// Путь от `area` до ребёнка корня включительно: родитель - кто дал место.
pub(super) fn path(seen: &Seen, area: &AreaRef) -> Vec<AreaRef> {
    let (mut path, mut next) = (Vec::new(), Some(area));
    while let Some(area) = next.filter(|area| **area != ROOT) {
        path.push(area.clone());
        next = seen.place(area).map(|(by, _)| by).filter(|by| *by != area);
    }

    path
}

/// Что рисуется в `now` снизу вверх: каждая видимая область в каждом её месте; место, которое
/// не поверх, - сразу над давшей его областью. Рамка окна нажимается поверх строк ввода, а рисуется
/// под ними; строки ввода - под рамой: её углы лежат поверх их теней.
pub(super) fn layers(seen: &Seen, stack: &StackView, now: Instant) -> Vec<(AreaRef, Rect)> {
    let mut layers = Vec::new();
    let drawn = |area: &&AreaRef| {
        let top = path(seen, area).pop();
        match top.map_or(0, |top| level(seen, &top)) {
            LINE => COVER,
            COVER | FRAME | RIM => LINE,
            level => level,
        }
    };
    let mut order: Vec<_> = stack.order.iter().rev().collect();
    order.sort_by_key(drawn);
    for area in order {
        let Some((_, place)) = seen.place(area) else {
            continue;
        };
        layers.push((area.clone(), place.at(now)));
        let given = seen.ids::<Place>().filter(|id| id.by == *area);
        for id in given.filter(|id| stack.order.contains(&id.area)) {
            let under = seen.place(&id.area).is_some_and(|(by, _)| by != area);
            let place = seen.see::<Place>(id).filter(|it| !it.rect.is_empty());
            layers.extend(
                place
                    .filter(|_| under)
                    .map(|it| (id.area.clone(), it.at(now))),
            );
        }
    }

    layers
}

const COVER: usize = 1;
const LINE: usize = 2;
const FRAME: usize = 3;
const RIM: usize = 10;

/// Уровень области в порядке поверх. Рамка окна - под затемнением и оверлеями: у main окошко и
/// экран настроек закрывают и её.
fn level(seen: &Seen, area: &AreaRef) -> usize {
    let Some(view) = seen.see::<Area>(area) else {
        return 0;
    };
    let context = view.keys.map(|keys| keys.context);
    match view.kind {
        AreaKind::Rim => RIM,
        AreaKind::Frame => FRAME,
        AreaKind::Tip => 9,
        AreaKind::Overlay { .. } if context == Some(Context::Menu) => 6,
        // Окошко - над вопросом о файле, как у main.
        AreaKind::Overlay { .. } if context == Some(Context::Modal) => 8,
        AreaKind::Overlay { .. } => 7,
        AreaKind::Line { high: true, .. } => 5,
        AreaKind::Veil => 4,
        AreaKind::Line { .. } => LINE,
        AreaKind::Cover => COVER,
        AreaKind::Pane => 0,
    }
}

/// Видна ли область: она и её предки опубликованы и на непустых местах.
fn alive(seen: &Seen, area: &AreaRef) -> bool {
    let placed = |area: &AreaRef| seen.see::<Area>(area).is_some() && seen.place(area).is_some();

    path(seen, area).iter().all(placed) && placed(&ROOT)
}

impl StackState {
    /// Выбран ребёнок корня `area`; не указателем - область, которая взяла клавиши, их держит и
    /// запоминает, куда вернуть.
    pub(super) fn choose(&mut self, area: AreaRef, pointer: bool, seen: &Seen) {
        if area == self.top || !self.opened.contains_key(&area) {
            return;
        }
        let takes = |area: &AreaRef| seen.see::<Area>(area).is_some_and(|view| view.take);
        if !pointer && takes(&self.top) && self.opened.contains_key(&self.top) {
            self.back.insert(self.top.clone(), area);
            return;
        }
        let before = std::mem::replace(&mut self.top, area.clone());
        if takes(&area) {
            self.back.insert(area, before);
        }
    }

    /// Порядок и фокус по опубликованным областям и прежняя строка ввода, если появилась другая:
    /// открыта одна.
    pub(super) fn recompute(&mut self, seen: &Seen) -> (StackView, Vec<AreaRef>) {
        let last = self.next;
        let line = |area: &AreaRef| {
            let view = seen.see::<Area>(area);

            view.is_some_and(|view| matches!(view.kind, AreaKind::Line { .. }))
        };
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
                // Строка вместо строки вернёт клавиши туда, откуда их взяла прежняя.
                let gone = line(&before) || !self.opened.contains_key(&before);
                let back = self.back.get(&before).filter(|_| line(area) && gone);
                let back = back.cloned().unwrap_or(before);
                self.back.insert(area.clone(), back);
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
        let mut lines: Vec<(&AreaRef, &u64)> =
            self.opened.iter().filter(|(area, _)| line(area)).collect();
        lines.sort_by_key(|(_, number)| **number);
        let newest = lines.pop().filter(|(_, number)| **number > last);
        let former = newest.map_or(Vec::new(), |_| {
            lines.into_iter().map(|(area, _)| area.clone()).collect()
        });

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

        let view = StackView {
            order: order.into_iter().cloned().collect(),
            top: self.top.clone(),
            focus: self.leaf(seen),
            beneath: self.back.get(&self.top).cloned(),
        };

        (view, former)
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
