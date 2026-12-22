//! `AreaStack`: порядок видимых областей и выбор на верхнем уровне; фокус - спуск по выборам.

use std::{collections::BTreeMap, time::Instant};

use super::{
    input::Context,
    published::ViewReader,
    view::{Area, AreaKey, AreaKind, EDITOR, Place, ROOT, Rect, StackView},
};

pub(super) struct AreaStack {
    /// Номера открытия живых областей.
    open_order: BTreeMap<AreaKey, u64>,
    next: u64,
    /// Выбранный ребёнок корня.
    pub(super) focused_root_child: AreaKey,
    /// Куда вернуть фокус, когда область, которая его взяла, исчезнет.
    focus_return: BTreeMap<AreaKey, AreaKey>,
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
pub(super) fn ancestors(views: &ViewReader, area: &AreaKey) -> Vec<AreaKey> {
    let (mut path, mut next) = (Vec::new(), Some(area));
    while let Some(area) = next.filter(|area| **area != ROOT) {
        path.push(area.clone());
        next = views.place(area).map(|(by, _)| by).filter(|by| *by != area);
    }

    path
}

/// Что рисуется в `now` снизу вверх: каждая видимая область в каждом её месте; место, которое
/// не поверх, - сразу над давшей его областью. Фон окна нажимается поверх строк ввода, а
/// рисуется под ними; строки ввода - под углами панелей: углы лежат поверх их теней.
pub(super) fn layers(views: &ViewReader, stack: &StackView, now: Instant) -> Vec<(AreaKey, Rect)> {
    let mut layers = Vec::new();
    let drawn = |area: &&AreaKey| {
        let top = ancestors(views, area).pop();
        match top.map_or(0, |top| level(views, &top)) {
            INPUT_LINE_LEVEL => CORNERS_LEVEL,
            CORNERS_LEVEL | FRAME_LEVEL | RESIZE_BORDER_LEVEL => INPUT_LINE_LEVEL,
            level => level,
        }
    };
    let mut order: Vec<_> = stack.order.iter().rev().collect();
    order.sort_by_key(drawn);
    for area in order {
        let Some((_, place)) = views.place(area) else {
            continue;
        };
        layers.push((area.clone(), place.at(now)));
        let given = views.ids::<Place>().filter(|id| id.parent == *area);
        for id in given.filter(|id| stack.order.contains(&id.area)) {
            let under = views.place(&id.area).is_some_and(|(by, _)| by != area);
            let place = views.read::<Place>(id).filter(|it| !it.rect.is_empty());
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
fn level(views: &ViewReader, area: &AreaKey) -> usize {
    let Some(view) = views.read::<Area>(area) else {
        return 0;
    };
    let context = view.key_handling.map(|keys| keys.context);
    match view.kind {
        AreaKind::ResizeBorder => RESIZE_BORDER_LEVEL,
        AreaKind::WindowBackground => FRAME_LEVEL,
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
fn is_visible(views: &ViewReader, area: &AreaKey) -> bool {
    let placed = |area: &AreaKey| views.read::<Area>(area).is_some() && views.place(area).is_some();

    ancestors(views, area).iter().all(placed) && placed(&ROOT)
}

impl AreaStack {
    /// Выбран ребёнок корня `area`; не указателем - область, которая взяла фокус, его держит и
    /// запоминает, куда вернуть.
    pub(super) fn select_root_child(&mut self, area: AreaKey, pointer: bool, views: &ViewReader) {
        if area == self.focused_root_child || !self.open_order.contains_key(&area) {
            return;
        }
        let takes = |area: &AreaKey| {
            views
                .read::<Area>(area)
                .is_some_and(|view| view.takes_focus)
        };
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
    pub(super) fn recompute(&mut self, views: &ViewReader) -> (StackView, Vec<AreaKey>) {
        let last = self.next;
        let line = |area: &AreaKey| {
            let view = views.read::<Area>(area);

            view.is_some_and(|view| matches!(view.kind, AreaKind::InputLine { .. }))
        };
        let live: Vec<&AreaKey> = views
            .ids::<Area>()
            .filter(|area| is_visible(views, area))
            .collect();
        self.open_order.retain(|area, _| live.contains(&area));
        for &area in &live {
            if self.open_order.contains_key(area) {
                continue;
            }
            self.next += 1;
            self.open_order.insert(area.clone(), self.next);
            if views
                .read::<Area>(area)
                .is_some_and(|view| view.takes_focus)
            {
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
        let mut lines: Vec<(&AreaKey, &u64)> = self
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
        let place = |area: &AreaKey| {
            let path = ancestors(views, area);

            path.iter()
                .rev()
                .map(|it| (level(views, it), self.open_order[it]))
                .collect::<Vec<_>>()
        };
        let mut order: Vec<&AreaKey> = self.open_order.keys().collect();
        order.sort_by_cached_key(|area| std::cmp::Reverse(place(area)));

        let view = StackView {
            order: order.into_iter().cloned().collect(),
            focused_root_child: self.focused_root_child.clone(),
            focused_area: self.focused_area(views),
            focus_return: self.focus_return.get(&self.focused_root_child).cloned(),
        };

        (view, former)
    }

    /// Область с фокусом: спуск от выбранного ребёнка корня по выборам контейнеров, пока ребёнок
    /// виден.
    fn focused_area(&self, views: &ViewReader) -> AreaKey {
        let mut leaf = &self.focused_root_child;
        while let Some(child) = views
            .read::<Area>(leaf)
            .and_then(|view| view.focused_child.as_ref())
            && self.open_order.contains_key(child)
        {
            leaf = child;
        }

        leaf.clone()
    }
}
