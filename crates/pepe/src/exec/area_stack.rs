//! `AreaStack`: порядок видимых областей и выбор на верхнем уровне; фокус - спуск по выборам.

use std::{collections::BTreeMap, time::Instant};

use super::{
    input::Context,
    published::ViewReader,
    view::{Area, AreaKind, AreaRef, EDITOR, Place, ROOT, Rect, StackView},
};

pub(super) struct AreaStack {
    /// Номера открытия живых областей.
    open_order: BTreeMap<AreaRef, u64>,
    next: u64,
    /// Выбранный ребёнок корня.
    pub(super) focused_root_child: AreaRef,
    /// Куда вернуть фокус, когда область, которая его взяла, исчезнет.
    focus_return: BTreeMap<AreaRef, AreaRef>,
}

impl Default for AreaStack {
    fn default() -> Self {
        AreaStack {
            open_order: BTreeMap::new(),
            next: 0,
            focused_root_child: EDITOR,
            focus_return: BTreeMap::new(),
        }
    }
}

/// Путь от `area` до ребёнка корня включительно: родитель - кто дал место.
pub(super) fn ancestors(seen: &ViewReader, area: &AreaRef) -> Vec<AreaRef> {
    let (mut path, mut next) = (Vec::new(), Some(area));
    while let Some(area) = next.filter(|area| **area != ROOT) {
        path.push(area.clone());
        next = seen.place(area).map(|(by, _)| by).filter(|by| *by != area);
    }

    path
}

/// Что рисуется в `now` снизу вверх: каждая видимая область в каждом её месте; место, которое
/// не поверх, - сразу над давшей его областью. Фон окна нажимается поверх строк ввода, а
/// рисуется под ними; строки ввода - под углами панелей: углы лежат поверх их теней.
pub(super) fn layers(seen: &ViewReader, stack: &StackView, now: Instant) -> Vec<(AreaRef, Rect)> {
    let mut layers = Vec::new();
    let drawn = |area: &&AreaRef| {
        let top = ancestors(seen, area).pop();
        match top.map_or(0, |top| level(seen, &top)) {
            INPUT_LINE_LEVEL => CORNERS_LEVEL,
            CORNERS_LEVEL | FRAME_LEVEL | RESIZE_BORDER_LEVEL => INPUT_LINE_LEVEL,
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
        let given = seen.ids::<Place>().filter(|id| id.parent == *area);
        for id in given.filter(|id| stack.order.contains(&id.area)) {
            let under = seen.place(&id.area).is_some_and(|(by, _)| by != area);
            let place = seen.read::<Place>(id).filter(|it| !it.rect.is_empty());
            layers.extend(
                place
                    .filter(|_| under)
                    .map(|it| (id.area.clone(), it.at(now))),
            );
        }
    }

    layers
}

const CORNERS_LEVEL: usize = 1;
const INPUT_LINE_LEVEL: usize = 2;
const FRAME_LEVEL: usize = 3;
const RESIZE_BORDER_LEVEL: usize = 10;

/// Уровень области в порядке поверх. Фон окна - под затемнением и окошками поверх: окошко и
/// экран настроек закрывают и его.
fn level(seen: &ViewReader, area: &AreaRef) -> usize {
    let Some(view) = seen.read::<Area>(area) else {
        return 0;
    };
    let context = view.key_handling.map(|keys| keys.context);
    match view.kind {
        AreaKind::ResizeBorder => RESIZE_BORDER_LEVEL,
        AreaKind::Frame => FRAME_LEVEL,
        AreaKind::Floating => 9,
        AreaKind::Overlay { .. } if context == Some(Context::Menu) => 6,
        // Окошко - над вопросом о файле.
        AreaKind::Overlay { .. } if context == Some(Context::Modal) => 8,
        AreaKind::Overlay { .. } => 7,
        AreaKind::InputLine {
            above_backdrop: true,
            ..
        } => 5,
        AreaKind::Backdrop => 4,
        AreaKind::InputLine { .. } => INPUT_LINE_LEVEL,
        AreaKind::PaneCorners => CORNERS_LEVEL,
        AreaKind::Pane => 0,
    }
}

/// Видна ли область: она и её предки опубликованы и на непустых местах.
fn is_visible(seen: &ViewReader, area: &AreaRef) -> bool {
    let placed = |area: &AreaRef| seen.read::<Area>(area).is_some() && seen.place(area).is_some();

    ancestors(seen, area).iter().all(placed) && placed(&ROOT)
}

impl AreaStack {
    /// Выбран ребёнок корня `area`; не указателем - область, которая взяла фокус, его держит и
    /// запоминает, куда вернуть.
    pub(super) fn select_root_child(&mut self, area: AreaRef, pointer: bool, seen: &ViewReader) {
        if area == self.focused_root_child || !self.open_order.contains_key(&area) {
            return;
        }
        let takes = |area: &AreaRef| seen.read::<Area>(area).is_some_and(|view| view.takes_focus);
        if !pointer
            && takes(&self.focused_root_child)
            && self.open_order.contains_key(&self.focused_root_child)
        {
            self.focus_return
                .insert(self.focused_root_child.clone(), area);
            return;
        }
        let before = std::mem::replace(&mut self.focused_root_child, area.clone());
        if takes(&area) {
            self.focus_return.insert(area, before);
        }
    }

    /// Порядок и фокус по опубликованным областям и прежняя строка ввода, если появилась другая:
    /// открыта одна.
    pub(super) fn recompute(&mut self, seen: &ViewReader) -> (StackView, Vec<AreaRef>) {
        let last = self.next;
        let line = |area: &AreaRef| {
            let view = seen.read::<Area>(area);

            view.is_some_and(|view| matches!(view.kind, AreaKind::InputLine { .. }))
        };
        let live: Vec<&AreaRef> = seen
            .ids::<Area>()
            .filter(|area| is_visible(seen, area))
            .collect();
        self.open_order.retain(|area, _| live.contains(&area));
        for &area in &live {
            if self.open_order.contains_key(area) {
                continue;
            }
            self.next += 1;
            self.open_order.insert(area.clone(), self.next);
            if seen.read::<Area>(area).is_some_and(|view| view.takes_focus) {
                let before = std::mem::replace(&mut self.focused_root_child, area.clone());
                // Строка вместо строки вернёт фокус туда, откуда его взяла прежняя.
                let gone = line(&before) || !self.open_order.contains_key(&before);
                let back = self
                    .focus_return
                    .get(&before)
                    .filter(|_| line(area) && gone);
                let back = back.cloned().unwrap_or(before);
                self.focus_return.insert(area.clone(), back);
            }
        }
        if !self.open_order.contains_key(&self.focused_root_child) {
            let back = self
                .focus_return
                .get(&self.focused_root_child)
                .filter(|area| self.open_order.contains_key(area));
            self.focused_root_child = back.cloned().unwrap_or(EDITOR);
        }
        self.focus_return
            .retain(|area, _| self.open_order.contains_key(area));
        let mut lines: Vec<(&AreaRef, &u64)> = self
            .open_order
            .iter()
            .filter(|(area, _)| line(area))
            .collect();
        lines.sort_by_key(|(_, number)| **number);
        let newest = lines.pop().filter(|(_, number)| **number > last);
        let former = newest.map_or(Vec::new(), |_| {
            lines.into_iter().map(|(area, _)| area.clone()).collect()
        });

        // Ребёнок выше родителя, остальное - по уровню и номеру открытия.
        let place = |area: &AreaRef| {
            let path = ancestors(seen, area);

            path.iter()
                .rev()
                .map(|it| (level(seen, it), self.open_order[it]))
                .collect::<Vec<_>>()
        };
        let mut order: Vec<&AreaRef> = self.open_order.keys().collect();
        order.sort_by_cached_key(|area| std::cmp::Reverse(place(area)));

        let view = StackView {
            order: order.into_iter().cloned().collect(),
            focused_root_child: self.focused_root_child.clone(),
            focused_area: self.focused_area(seen),
            focus_return: self.focus_return.get(&self.focused_root_child).cloned(),
        };

        (view, former)
    }

    /// Область с фокусом: спуск от выбранного ребёнка корня по выборам контейнеров, пока ребёнок
    /// виден.
    fn focused_area(&self, seen: &ViewReader) -> AreaRef {
        let mut leaf = &self.focused_root_child;
        while let Some(child) = seen
            .read::<Area>(leaf)
            .and_then(|view| view.focused_child.as_ref())
            && self.open_order.contains_key(child)
        {
            leaf = child;
        }

        leaf.clone()
    }
}
