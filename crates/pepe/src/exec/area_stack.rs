//! Порядок видимых областей и фокус. `AreaStack` хранит, какой ребёнок корня выбран, а до области с
//! фокусом доходят от него по выбранным детям контейнеров.

use std::{collections::BTreeMap, time::Instant};

use super::{
    input::Context,
    published::ViewReader,
    view::{Area, AreaKey, AreaKind, EDITOR, Place, Point, ROOT, Rect, Stack, StackView},
};

pub(super) struct AreaStack {
    /// Номера, по порядку которых открывались видимые области.
    open_order: BTreeMap<AreaKey, u64>,
    last_number: u64,
    pub(super) focused_root_child: AreaKey,
    /// Куда вернуть фокус, когда область, которая его взяла, исчезнет.
    focus_return: BTreeMap<AreaKey, AreaKey>,
}

impl Default for AreaStack {
    fn default() -> Self {
        AreaStack {
            open_order: BTreeMap::new(),
            last_number: 0,
            focused_root_child: EDITOR,
            focus_return: BTreeMap::new(),
        }
    }
}

/// Область `area` и её предки до ребёнка корня включительно. Родитель области - та, что дала ей
/// место.
pub(super) fn ancestors(views: &ViewReader, area: &AreaKey) -> Vec<AreaKey> {
    let (mut path, mut next_area) = (Vec::new(), Some(area));
    while let Some(area) = next_area.filter(|area| **area != ROOT) {
        path.push(area.clone());
        next_area = views
            .place(area)
            .map(|(parent, _)| parent)
            .filter(|parent| *parent != area);
    }

    path
}

/// Что рисовать в момент `now`, снизу вверх: каждая видимая область в каждом своём месте. Место, у
/// которого нет `on_top`, рисуется сразу над областью, которая его дала. Порядок рисования
/// отличается от порядка нажатий: фон окна рисуется под строками ввода, а углы панелей - над ними,
/// потому что лежат поверх их теней.
pub(super) fn layers(views: &ViewReader, stack: &StackView, now: Instant) -> Vec<(AreaKey, Rect)> {
    let mut layers = Vec::new();
    let paint_level = |area: &&AreaKey| {
        let root_child = ancestors(views, area).pop();
        match root_child.map_or(0, |root_child| level(views, &root_child)) {
            INPUT_LINE_LEVEL => CORNERS_LEVEL,
            CORNERS_LEVEL | FRAME_LEVEL | RESIZE_BORDER_LEVEL => INPUT_LINE_LEVEL,
            level => level,
        }
    };
    let mut areas: Vec<_> = stack.order.iter().rev().collect();
    areas.sort_by_cached_key(paint_level);
    for area in areas {
        let Some((_, place)) = views.place(area) else {
            continue;
        };
        layers.push((area.clone(), place.at(now)));
        let child_places = views.ids::<Place>().filter(|id| id.parent == *area);
        for id in child_places.filter(|id| stack.order.contains(&id.area)) {
            let is_extra_place = views
                .place(&id.area)
                .is_some_and(|(parent, _)| parent != area);
            let child_place = views
                .read::<Place>(id)
                .filter(|child_place| !child_place.rect.is_empty());
            layers.extend(
                child_place
                    .filter(|_| is_extra_place)
                    .map(|child_place| (id.area.clone(), child_place.at(now))),
            );
        }
    }

    layers
}

const CORNERS_LEVEL: usize = 1;
const INPUT_LINE_LEVEL: usize = 2;
const FRAME_LEVEL: usize = 3;
const CARD_LEVEL: usize = 4;
const BACKDROP_LEVEL: usize = 5;
const RESIZE_BORDER_LEVEL: usize = 11;

/// Уровень области в порядке наложения. Фон окна ниже затемнения и окошек: окошко и экран настроек
/// закрывают и его.
fn level(views: &ViewReader, area: &AreaKey) -> usize {
    let Some(view) = views.read::<Area>(area) else {
        return 0;
    };
    let context = view.key_handling.map(|key_handling| key_handling.context);
    match view.kind {
        AreaKind::ResizeBorder => RESIZE_BORDER_LEVEL,
        AreaKind::WindowBackground => FRAME_LEVEL,
        AreaKind::Floating => 10,
        AreaKind::Overlay { .. } if context == Some(Context::Menu) => 7,
        // Модальное окошко лежит над вопросом о файле.
        AreaKind::Overlay { .. } if context == Some(Context::Modal) => 9,
        AreaKind::Overlay { .. } => 8,
        AreaKind::InputLine {
            above_backdrop: true,
            ..
        } => 6,
        AreaKind::Backdrop => BACKDROP_LEVEL,
        AreaKind::Card => CARD_LEVEL,
        AreaKind::InputLine { .. } => INPUT_LINE_LEVEL,
        AreaKind::PaneCorners => CORNERS_LEVEL,
        AreaKind::Pane => 0,
    }
}

/// Не закрыта ли область затемнением, меню или окошком.
pub(super) fn is_uncovered(views: &ViewReader, area: &AreaKey) -> bool {
    let covering =
        |area: &AreaKey| (BACKDROP_LEVEL..RESIZE_BORDER_LEVEL).contains(&level(views, area));

    !ancestors(views, area).iter().any(covering)
}

/// Верхняя область под точкой `at`, которую видно пользователю: фон и край окна, углы панелей
/// лежат поверх остальных, но ничего не показывают.
pub(super) fn seen_area(views: &ViewReader, at: Point) -> Option<AreaKey> {
    let stack = views.read::<Stack>(&())?;
    let is_seen = |area: &&AreaKey| {
        let kind = views.read::<Area>(area).map(|view| &view.kind);
        let place = views.place(area).map(|(_, place)| place.rect);

        place.is_some_and(|rect| rect.contains(at))
            && !matches!(
                kind,
                Some(AreaKind::ResizeBorder | AreaKind::WindowBackground | AreaKind::PaneCorners)
            )
    };

    stack.order.iter().find(is_seen).cloned()
}

/// Видна ли область: и она, и её предки опубликованы и имеют непустые места.
fn is_visible(views: &ViewReader, area: &AreaKey) -> bool {
    let is_placed =
        |area: &AreaKey| views.read::<Area>(area).is_some() && views.place(area).is_some();

    ancestors(views, area).iter().all(is_placed) && is_placed(&ROOT)
}

impl AreaStack {
    /// Выбирает ребёнка корня `area`. Если это сделал не указатель, а фокус держит область, которая
    /// его взяла, фокус остаётся у неё, а `area` получит его, когда она закроется.
    pub(super) fn select_root_child(
        &mut self,
        area: AreaKey,
        from_pointer: bool,
        views: &ViewReader,
    ) {
        if area == self.focused_root_child || !self.open_order.contains_key(&area) {
            return;
        }
        let takes_focus = |area: &AreaKey| {
            views
                .read::<Area>(area)
                .is_some_and(|view| view.takes_focus)
        };
        if !from_pointer
            && takes_focus(&self.focused_root_child)
            && self.open_order.contains_key(&self.focused_root_child)
        {
            self.focus_return
                .insert(self.focused_root_child.clone(), area);
            return;
        }
        let previous_child = std::mem::replace(&mut self.focused_root_child, area.clone());
        if takes_focus(&area) {
            self.focus_return.insert(area, previous_child);
        }
    }

    /// Пересчитывает порядок и фокус по опубликованным областям. Открыта бывает одна строка ввода:
    /// если появилась новая, возвращает прежние, чтобы их закрыли.
    pub(super) fn recompute(&mut self, views: &ViewReader) -> (StackView, Vec<AreaKey>) {
        let previous_last_number = self.last_number;
        let is_input_line = |area: &AreaKey| {
            let view = views.read::<Area>(area);

            view.is_some_and(|view| matches!(view.kind, AreaKind::InputLine { .. }))
        };
        let visible_areas: Vec<&AreaKey> = views
            .ids::<Area>()
            .filter(|area| is_visible(views, area))
            .collect();
        self.open_order
            .retain(|area, _| visible_areas.contains(&area));
        for &area in &visible_areas {
            if self.open_order.contains_key(area) {
                continue;
            }
            self.last_number += 1;
            self.open_order.insert(area.clone(), self.last_number);
            if views
                .read::<Area>(area)
                .is_some_and(|view| view.takes_focus)
            {
                let previous_child = std::mem::replace(&mut self.focused_root_child, area.clone());
                // Строка ввода, сменившая другую, вернёт фокус туда, откуда его взяла прежняя.
                let is_replaced = is_input_line(&previous_child)
                    || !self.open_order.contains_key(&previous_child);
                let return_area = self
                    .focus_return
                    .get(&previous_child)
                    .filter(|_| is_input_line(area) && is_replaced);
                let return_area = return_area.cloned().unwrap_or(previous_child);
                self.focus_return.insert(area.clone(), return_area);
            }
        }
        if !self.open_order.contains_key(&self.focused_root_child) {
            let return_area = self
                .focus_return
                .get(&self.focused_root_child)
                .filter(|area| self.open_order.contains_key(area));
            self.focused_root_child = return_area.cloned().unwrap_or(EDITOR);
        }
        self.focus_return
            .retain(|area, _| self.open_order.contains_key(area));
        let mut input_lines: Vec<(&AreaKey, &u64)> = self
            .open_order
            .iter()
            .filter(|(area, _)| is_input_line(area))
            .collect();
        input_lines.sort_by_key(|(_, number)| **number);
        let new_input_line = input_lines
            .pop()
            .filter(|(_, number)| **number > previous_last_number);
        let replaced_lines = new_input_line.map_or(Vec::new(), |_| {
            input_lines
                .into_iter()
                .map(|(area, _)| area.clone())
                .collect()
        });

        // Ребёнок лежит выше родителя, остальные области упорядочены по уровню и номеру открытия.
        let stack_position = |area: &AreaKey| {
            let path = ancestors(views, area);

            path.iter()
                .rev()
                .map(|ancestor| (level(views, ancestor), self.open_order[ancestor]))
                .collect::<Vec<_>>()
        };
        let mut order: Vec<&AreaKey> = self.open_order.keys().collect();
        order.sort_by_cached_key(|area| std::cmp::Reverse(stack_position(area)));

        let view = StackView {
            order: order.into_iter().cloned().collect(),
            focused_root_child: self.focused_root_child.clone(),
            focused_area: self.focused_area(views),
            focus_return: self.focus_return.get(&self.focused_root_child).cloned(),
        };

        (view, replaced_lines)
    }

    /// Область с фокусом: от выбранного ребёнка корня идёт по `focused_child`, пока ребёнок виден.
    fn focused_area(&self, views: &ViewReader) -> AreaKey {
        let mut focused_area = &self.focused_root_child;
        while let Some(child) = views
            .read::<Area>(focused_area)
            .and_then(|view| view.focused_child.as_ref())
            && self.open_order.contains_key(child)
        {
            focused_area = child;
        }

        focused_area.clone()
    }
}
