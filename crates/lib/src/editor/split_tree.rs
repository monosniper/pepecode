//! Дерево разрезов редактора: лист - панель, узел - разрез вбок или вниз с долями частей. Соседние
//! узлы режут в разные стороны, и в каждом не меньше двух частей.

use pepe_ui::draw::PixelRect;

/// Номер панели редактора. Он остаётся за ней, пока панель есть.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PaneId(pub u32);

/// Сторона панели.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub const ALL: [Side; 4] = [Self::Left, Self::Right, Self::Top, Self::Bottom];

    /// Куда режет панель, вставшая с этой стороны.
    pub fn axis(self) -> Axis {
        match self {
            Self::Left | Self::Right => Axis::Across,
            Self::Top | Self::Bottom => Axis::Down,
        }
    }

    fn is_first(self) -> bool {
        matches!(self, Self::Left | Self::Top)
    }
}

/// Как стоят части разреза.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Слева направо.
    Across,
    /// Сверху вниз.
    Down,
}

impl Axis {
    /// Размер вдоль разреза из ширины и высоты.
    fn length(self, (width, height): (usize, usize)) -> usize {
        match self {
            Self::Across => width,
            Self::Down => height,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SplitTree {
    Pane(PaneId),
    /// Части с их долями; доли в сумме дают единицу.
    Split(Axis, Vec<(f32, SplitTree)>),
}

/// Граница между двумя соседними частями разреза.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneDivider {
    /// Первая панель за границей. Перед ней стоит только одна граница.
    pub pane_after: PaneId,
    pub axis: Axis,
    pub gap: PixelRect,
    /// Размеры частей перед границей и за ней.
    pub sizes: (usize, usize),
    /// Наименьшие размеры этих частей.
    pub min_sizes: (usize, usize),
}

impl PaneDivider {
    /// Какая доля обеих частей достанется первой, если границу тянут в точку `(x, y)`: обе части
    /// остаются не меньше наименьшего размера.
    pub fn share_at(&self, (x, y): (f64, f64)) -> f32 {
        let (at, gap_start, gap_size) = match self.axis {
            Axis::Across => (x, self.gap.left, self.gap.width),
            Axis::Down => (y, self.gap.top, self.gap.height),
        };
        let start = gap_start as f64 - self.sizes.0 as f64 + gap_size as f64 / 2.0;
        let total = (self.sizes.0 + self.sizes.1).max(1) as f64;

        self.limited_share(((at - start) / total) as f32)
    }

    /// Доля первой части, ближайшая к `share`, при которой обе части не меньше наименьшего размера.
    /// Если места не хватает обеим, граница стоит на месте.
    pub fn limited_share(&self, share: f32) -> f32 {
        let total = self.sizes.0 + self.sizes.1;
        let share_of = |size: usize| size as f32 / total.max(1) as f32;
        if total < self.min_sizes.0 + self.min_sizes.1 {
            return share_of(self.sizes.0);
        }

        share.clamp(
            share_of(self.min_sizes.0),
            share_of(total - self.min_sizes.1),
        )
    }
}

/// Зазор между панелями и наименьший размер панели, в пикселях.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PaneLimits {
    pub gap: usize,
    pub min_width: usize,
    pub min_height: usize,
}

/// Места панелей и границ между ними.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanePlaces {
    pub panes: Vec<(PaneId, PixelRect)>,
    pub dividers: Vec<PaneDivider>,
}

/// Размер каждой из частей `parts` вдоль разреза длиной `length` и её наименьший размер. Части,
/// которым доля даёт меньше наименьшего, получают его, а остальные делят оставшееся по долям.
fn part_sizes(
    axis: Axis,
    parts: &[(f32, SplitTree)],
    length: usize,
    limits: PaneLimits,
) -> Vec<(usize, usize)> {
    let min_sizes = parts
        .iter()
        .map(|(_, part)| axis.length(part.min_size(limits)));
    let min_sizes: Vec<usize> = min_sizes.collect();
    let free_length = length.saturating_sub(limits.gap * (parts.len() - 1));
    if min_sizes.iter().sum::<usize>() >= free_length {
        return min_sizes.iter().map(|&size| (size, size)).collect();
    }
    let mut is_held = vec![false; parts.len()];
    loop {
        let (mut rest, mut rest_share) = (free_length, 1.0);
        for (index, _) in is_held
            .iter()
            .enumerate()
            .filter(|(_, is_part_held)| **is_part_held)
        {
            rest -= min_sizes[index];
            rest_share -= parts[index].0;
        }
        let last_free = is_held.iter().rposition(|is_part_held| !is_part_held);
        let (mut passed_share, mut edge) = (0.0, 0);
        let mut sizes = Vec::new();
        for (index, (share, _)) in parts.iter().enumerate() {
            if is_held[index] {
                sizes.push(min_sizes[index]);
                continue;
            }
            passed_share += share;
            let next_edge = match Some(index) == last_free {
                true => rest,
                false => {
                    ((rest as f32 * passed_share / rest_share).round() as usize).clamp(edge, rest)
                }
            };
            sizes.push(next_edge - edge);
            edge = next_edge;
        }
        let too_small: Vec<usize> = (0..parts.len())
            .filter(|&index| sizes[index] < min_sizes[index])
            .collect();
        if too_small.is_empty() {
            return sizes.into_iter().zip(min_sizes).collect();
        }
        for index in too_small {
            is_held[index] = true;
        }
    }
}

/// Левый, верхний, правый и нижний край в долях редактора.
type UnitRect = [f32; 4];

/// Насколько сумма долей может отличаться от единицы.
const SHARES_ERROR: f32 = 1e-3;
/// Глубже этого дерево из файла сеанса не читается.
const MAX_DEPTH: usize = 64;

impl Default for SplitTree {
    fn default() -> Self {
        SplitTree::Pane(PaneId::default())
    }
}

impl SplitTree {
    /// Панели слева направо и сверху вниз.
    pub fn panes(&self) -> Vec<PaneId> {
        let mut panes = Vec::new();
        self.visit(&mut |pane| panes.push(pane));

        panes
    }

    fn visit(&self, out: &mut impl FnMut(PaneId)) {
        match self {
            Self::Pane(pane) => out(*pane),
            Self::Split(_, parts) => parts.iter().for_each(|(_, part)| part.visit(out)),
        }
    }

    pub fn contains(&self, pane: PaneId) -> bool {
        match self {
            Self::Pane(it) => *it == pane,
            Self::Split(_, parts) => parts.iter().any(|(_, part)| part.contains(pane)),
        }
    }

    fn first_pane(&self) -> PaneId {
        match self {
            Self::Pane(pane) => *pane,
            Self::Split(_, parts) => parts[0].1.first_pane(),
        }
    }

    fn last_pane(&self) -> PaneId {
        match self {
            Self::Pane(pane) => *pane,
            Self::Split(_, parts) => parts[parts.len() - 1].1.last_pane(),
        }
    }

    /// Ставит новую панель `pane` со стороны `side` панели `neighbour_pane`; та отдаёт ей половину
    /// места.
    pub fn insert(&mut self, pane: PaneId, neighbour_pane: PaneId, side: Side) {
        let axis = side.axis();
        match self {
            Self::Pane(it) if *it == neighbour_pane => {
                let mut parts = vec![(0.5, Self::Pane(neighbour_pane)), (0.5, Self::Pane(pane))];
                if side.is_first() {
                    parts.swap(0, 1);
                }
                *self = Self::Split(axis, parts);
            }
            Self::Pane(_) => {}
            Self::Split(own_axis, parts) => {
                let Some(index) = parts
                    .iter()
                    .position(|(_, part)| part.contains(neighbour_pane))
                else {
                    return;
                };
                let (share, part) = &mut parts[index];
                if *own_axis != axis || !matches!(part, Self::Pane(_)) {
                    return part.insert(pane, neighbour_pane, side);
                }
                *share /= 2.0;
                let new_part = (*share, Self::Pane(pane));
                parts.insert(index + usize::from(!side.is_first()), new_part);
            }
        }
    }

    /// Убирает панель, и её место занимает соседняя часть разреза. Возвращает ближайшую панель этой
    /// части. Единственную панель убрать нельзя.
    pub fn remove(&mut self, pane: PaneId) -> Option<PaneId> {
        let Self::Split(axis, parts) = self else {
            return None;
        };
        let index = parts.iter().position(|(_, part)| part.contains(pane))?;
        let successor = match &mut parts[index].1 {
            Self::Pane(_) => {
                let (share, _) = parts.remove(index);
                let successor_index = index.saturating_sub(1);
                parts[successor_index].0 += share;

                match index {
                    0 => parts[successor_index].1.first_pane(),
                    _ => parts[successor_index].1.last_pane(),
                }
            }
            part => part.remove(pane)?,
        };
        // Часть могла сжаться до разреза в ту же сторону: он вливается в этот.
        let flatten = |(share, part)| match part {
            Self::Split(inner_axis, inner_parts) if inner_axis == *axis => inner_parts
                .into_iter()
                .map(|(inner_share, part)| (share * inner_share, part))
                .collect(),
            part => vec![(share, part)],
        };
        *parts = std::mem::take(parts)
            .into_iter()
            .flat_map(flatten)
            .collect();
        if parts.len() == 1 {
            *self = parts.remove(0).1;
        }

        Some(successor)
    }

    /// Панель, которая граничит с `pane` со стороны `side`. Из нескольких берётся та, с которой
    /// граница длиннее.
    pub fn neighbour(&self, pane: PaneId, side: Side) -> Option<PaneId> {
        let mut rects = Vec::new();
        self.unit_rects([0.0, 0.0, 1.0, 1.0], &mut rects);
        let (_, own_rect) = *rects.iter().find(|(it, _)| *it == pane)?;
        let shared_length = |other: UnitRect| {
            let (own_edge, other_edge, axis_index) = match side {
                Side::Left => (own_rect[0], other[2], 1),
                Side::Right => (own_rect[2], other[0], 1),
                Side::Top => (own_rect[1], other[3], 0),
                Side::Bottom => (own_rect[3], other[1], 0),
            };
            let length = own_rect[axis_index + 2].min(other[axis_index + 2])
                - own_rect[axis_index].max(other[axis_index]);

            (own_edge == other_edge && length > 0.0).then_some(length)
        };
        let mut best: Option<(f32, PaneId)> = None;
        for (other, rect) in rects {
            if other != pane
                && let Some(length) = shared_length(rect)
                && best.is_none_or(|(best_length, _)| length > best_length)
            {
                best = Some((length, other));
            }
        }

        best.map(|(_, pane)| pane)
    }

    /// Крайние части берут края разреза как есть, поэтому края соседних панелей равны точно.
    fn unit_rects(&self, rect: UnitRect, out: &mut Vec<(PaneId, UnitRect)>) {
        match self {
            Self::Pane(pane) => out.push((*pane, rect)),
            Self::Split(axis, parts) => {
                let axis_index = usize::from(*axis == Axis::Down);
                let (start, end) = (rect[axis_index], rect[axis_index + 2]);
                let (mut passed_share, mut part_start) = (0.0, start);
                for (index, (share, part)) in parts.iter().enumerate() {
                    passed_share += share;
                    let part_end = match index + 1 == parts.len() {
                        true => end,
                        false => start + (end - start) * passed_share,
                    };
                    let mut part_rect = rect;
                    (part_rect[axis_index], part_rect[axis_index + 2]) = (part_start, part_end);
                    part.unit_rects(part_rect, out);
                    part_start = part_end;
                }
            }
        }
    }

    /// Граница перед панелью `pane_after` отдаёт части перед собой долю `share` от обеих частей.
    pub fn set_share(&mut self, pane_after: PaneId, share: f32) {
        let Self::Split(_, parts) = self else {
            return;
        };
        let Some(index) = parts.iter().position(|(_, part)| part.contains(pane_after)) else {
            return;
        };
        if parts[index].1.first_pane() != pane_after || index == 0 {
            return parts[index].1.set_share(pane_after, share);
        }
        let total = parts[index - 1].0 + parts[index].0;
        parts[index - 1].0 = total * share;
        parts[index].0 = total - total * share;
    }

    /// Наименьшие ширина и высота, в которых каждая панель не меньше своего предела.
    pub fn min_size(&self, limits: PaneLimits) -> (usize, usize) {
        let (axis, parts) = match self {
            Self::Pane(_) => return (limits.min_width, limits.min_height),
            Self::Split(axis, parts) => (axis, parts),
        };
        let gaps = limits.gap * (parts.len() - 1);
        let sizes = parts.iter().map(|(_, part)| part.min_size(limits));
        let (width, height) = sizes.fold((0, 0), |(width, height), part| match axis {
            Axis::Across => (width + part.0, height.max(part.1)),
            Axis::Down => (width.max(part.0), height + part.1),
        });

        match axis {
            Axis::Across => (width + gaps, height),
            Axis::Down => (width, height + gaps),
        }
    }

    /// Раскладывает панели в `rect`; между частями разреза - зазор. Части делят место по долям, но
    /// ни одна не меньше наименьшего размера. Если места не хватает всем, все стоят наименьшими, а
    /// лишнее уходит за край `rect` и отрезается; часть с панелью `active` остаётся видна.
    pub fn places(&self, rect: PixelRect, limits: PaneLimits, active: PaneId) -> PanePlaces {
        let mut places = PanePlaces::default();
        self.place_in(rect, limits, active, &mut places);

        places
    }

    fn place_in(&self, rect: PixelRect, limits: PaneLimits, active: PaneId, out: &mut PanePlaces) {
        let (axis, parts) = match self {
            Self::Pane(pane) => return out.panes.push((*pane, rect)),
            Self::Split(axis, parts) => (*axis, parts),
        };
        let length = axis.length((rect.width, rect.height));
        let part_sizes = part_sizes(axis, parts, length, limits);
        let mut starts = Vec::new();
        let mut next_start = 0;
        for (size, _) in &part_sizes {
            starts.push(next_start);
            next_start += size + limits.gap;
        }
        let active_part = parts.iter().position(|(_, part)| part.contains(active));
        let hidden_length = active_part.map_or(0, |index| {
            (starts[index] + part_sizes[index].0).saturating_sub(length)
        });
        let slice = |start: usize, end: usize| {
            let to_visible = |edge: usize| edge.saturating_sub(hidden_length).min(length);
            let (start, end) = (to_visible(start), to_visible(end));
            match axis {
                Axis::Across => PixelRect {
                    left: rect.left + start,
                    width: end - start,
                    ..rect
                },
                Axis::Down => PixelRect {
                    top: rect.top + start,
                    height: end - start,
                    ..rect
                },
            }
        };
        for (index, (_, part)) in parts.iter().enumerate() {
            let (start, (size, min_size)) = (starts[index], part_sizes[index]);
            if let Some(previous) = index.checked_sub(1) {
                let (previous_size, previous_min_size) = part_sizes[previous];
                out.dividers.push(PaneDivider {
                    pane_after: part.first_pane(),
                    axis,
                    gap: slice(starts[previous] + previous_size, start),
                    sizes: (previous_size, size),
                    min_sizes: (previous_min_size, min_size),
                });
            }
            part.place_in(slice(start, start + size), limits, active, out);
        }
    }

    /// Доли разрезов, в которых часть держится наименьшим размером, становятся такими, как части
    /// стоят в месте размера `size`.
    pub fn adopt_sizes(&mut self, size: (usize, usize), limits: PaneLimits) {
        let Self::Split(axis, parts) = self else {
            return;
        };
        let axis = *axis;
        let sizes = part_sizes(axis, parts, axis.length(size), limits);
        let total: usize = sizes.iter().map(|(size, _)| size).sum();
        let is_held = |((share, _), (size, min_size)): (&(f32, SplitTree), &(usize, usize))| {
            size == min_size && ((share * total as f32).round() as usize) < *size
        };
        let has_held_part = parts.iter().zip(&sizes).any(is_held);
        for ((share, part), (part_size, _)) in parts.iter_mut().zip(sizes) {
            if has_held_part {
                *share = part_size as f32 / total as f32;
            }
            let part_size = match axis {
                Axis::Across => (part_size, size.1),
                Axis::Down => (size.0, part_size),
            };
            part.adopt_sizes(part_size, limits);
        }
    }

    /// То же дерево с другими номерами панелей.
    pub fn renumbered(&self, new_id: &impl Fn(PaneId) -> PaneId) -> SplitTree {
        match self {
            Self::Pane(pane) => Self::Pane(new_id(*pane)),
            Self::Split(axis, parts) => {
                let parts = parts.iter();

                Self::Split(
                    *axis,
                    parts
                        .map(|(share, part)| (*share, part.renumbered(new_id)))
                        .collect(),
                )
            }
        }
    }

    /// Запись дерева: панель - `*`, разрез - `(right <доля> <часть> ...)` или `(down ...)`. Номера
    /// панелей не пишутся: их порядок задаёт `panes`.
    pub fn to_text(&self) -> String {
        match self {
            Self::Pane(_) => "*".to_owned(),
            Self::Split(axis, parts) => {
                let name = match axis {
                    Axis::Across => "right",
                    Axis::Down => "down",
                };
                let parts = parts
                    .iter()
                    .map(|(share, part)| format!(" {share} {}", part.to_text()));

                format!("({name}{})", parts.collect::<String>())
            }
        }
    }

    /// Читает запись `to_text`; панели получают номера по порядку с нуля. `None` - запись испорчена.
    pub fn parse(text: &str) -> Option<SplitTree> {
        let spaced = text.replace('(', " ( ").replace(')', " ) ");
        let mut words = spaced.split_whitespace();
        let mut next_pane = 0;
        let tree = Self::parse_words(&mut words, &mut next_pane, 0)?;

        words.next().is_none().then_some(tree)
    }

    fn parse_words<'a>(
        words: &mut impl Iterator<Item = &'a str>,
        next_pane: &mut u32,
        depth: usize,
    ) -> Option<SplitTree> {
        match words.next()? {
            "*" => {
                let pane = PaneId(*next_pane);
                *next_pane += 1;

                Some(Self::Pane(pane))
            }
            "(" if depth < MAX_DEPTH => {
                let axis = match words.next()? {
                    "right" => Axis::Across,
                    "down" => Axis::Down,
                    _ => return None,
                };
                let mut parts = Vec::new();
                loop {
                    let word = words.next()?;
                    if word == ")" {
                        break;
                    }
                    let share: f32 = word.parse().ok().filter(|share| *share > 0.0)?;
                    parts.push((share, Self::parse_words(words, next_pane, depth + 1)?));
                }
                let total: f32 = parts.iter().map(|(share, _)| share).sum();
                let is_nested = |(_, part): &(f32, SplitTree)| matches!(part, Self::Split(it, _) if *it == axis);
                let is_valid = parts.len() > 1
                    && (total - 1.0).abs() < SHARES_ERROR
                    && !parts.iter().any(is_nested);

                is_valid.then_some(Self::Split(axis, parts))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn pane(number: u32) -> PaneId {
        PaneId(number)
    }

    /// Слева 0, справа сверху 1, под ней 2 и 3 рядом.
    fn nested() -> SplitTree {
        let mut tree = SplitTree::default();
        tree.insert(pane(1), pane(0), Side::Right);
        tree.insert(pane(2), pane(1), Side::Bottom);
        tree.insert(pane(3), pane(2), Side::Right);

        tree
    }

    const RECT: PixelRect = PixelRect {
        left: 10,
        top: 20,
        width: 206,
        height: 106,
    };

    const GAPS: PaneLimits = PaneLimits {
        gap: 6,
        min_width: 0,
        min_height: 0,
    };
    const LIMITS: PaneLimits = PaneLimits {
        min_width: 40,
        min_height: 30,
        ..GAPS
    };

    fn rect(left: usize, top: usize, width: usize, height: usize) -> PixelRect {
        PixelRect {
            left,
            top,
            width,
            height,
        }
    }

    #[test]
    fn new_pane_takes_half_of_its_neighbour() {
        let mut tree = nested();
        assert_eq!(
            tree.to_text(),
            "(right 0.5 * 0.5 (down 0.5 * 0.5 (right 0.5 * 0.5 *)))"
        );
        assert_eq!(tree.panes(), [0, 1, 2, 3].map(PaneId));
        // Разрез в ту же сторону добавляет часть, а не узел.
        tree.insert(pane(4), pane(0), Side::Left);
        assert_eq!(tree.panes(), [4, 0, 1, 2, 3].map(PaneId));
        assert!(tree.to_text().starts_with("(right 0.25 * 0.25 * 0.5 (down"));
        tree.insert(pane(5), pane(1), Side::Top);
        assert_eq!(tree.panes(), [4, 0, 5, 1, 2, 3].map(PaneId));
    }

    #[test]
    fn neighbour_takes_the_place_of_a_removed_pane() {
        let mut tree = nested();
        assert_eq!(tree.remove(pane(1)), Some(pane(2)));
        assert_eq!(
            tree.to_text(),
            "(right 0.5 * 0.25 * 0.25 *)",
            "разрезы в одну сторону слились"
        );
        assert_eq!(tree.remove(pane(3)), Some(pane(2)));
        assert_eq!(tree.to_text(), "(right 0.5 * 0.5 *)");
        assert_eq!(tree.remove(pane(0)), Some(pane(2)));
        assert_eq!(tree, SplitTree::Pane(pane(2)));
        assert_eq!(tree.remove(pane(2)), None, "единственная остаётся");
        assert_eq!(tree.remove(pane(7)), None);
        let mut tree = nested();
        assert_eq!(tree.remove(pane(0)), Some(pane(1)));
        assert_eq!(tree.to_text(), "(down 0.5 * 0.5 (right 0.5 * 0.5 *))");
    }

    #[test]
    fn neighbour_is_the_one_with_the_longest_common_edge() {
        let mut tree = nested();
        let neighbours = |tree: &SplitTree, number| {
            Side::ALL.map(|side| tree.neighbour(pane(number), side).map(|it| it.0))
        };
        assert_eq!(neighbours(&tree, 0), [None, Some(1), None, None]);
        assert_eq!(neighbours(&tree, 1), [Some(0), None, None, Some(2)]);
        assert_eq!(neighbours(&tree, 2), [Some(0), Some(3), Some(1), None]);
        assert_eq!(neighbours(&tree, 3), [Some(2), None, Some(1), None]);
        tree.set_share(pane(2), 0.3);
        tree.set_share(pane(3), 0.3);
        assert_eq!(tree.neighbour(pane(0), Side::Right), Some(pane(2)));
        assert_eq!(tree.neighbour(pane(1), Side::Bottom), Some(pane(3)));
        assert_eq!(tree.neighbour(pane(9), Side::Left), None);
    }

    #[test]
    fn places_share_the_room_across_the_gaps() {
        let mut tree = nested();
        let places = tree.places(RECT, GAPS, pane(0));
        assert_eq!(
            places.panes,
            [
                (pane(0), rect(10, 20, 100, 106)),
                (pane(1), rect(116, 20, 100, 50)),
                (pane(2), rect(116, 76, 47, 50)),
                (pane(3), rect(169, 76, 47, 50)),
            ]
        );
        let gaps: Vec<_> = places
            .dividers
            .iter()
            .map(|divider| {
                (
                    divider.pane_after.0,
                    divider.axis,
                    divider.gap,
                    divider.sizes,
                )
            })
            .collect();
        assert_eq!(
            gaps,
            [
                (1, Axis::Across, rect(110, 20, 6, 106), (100, 100)),
                (2, Axis::Down, rect(116, 70, 100, 6), (50, 50)),
                (3, Axis::Across, rect(163, 76, 6, 50), (47, 47)),
            ]
        );
        // Точка посередине зазора - та же доля.
        assert_eq!(places.dividers[0].share_at((113.0, 0.0)), 0.5);
        assert_eq!(places.dividers[1].share_at((0.0, 73.0)), 0.5);
        assert_eq!(places.dividers[1].share_at((0.0, 53.0)), 0.3);
        tree.set_share(pane(1), 0.25);
        assert_eq!(tree.places(RECT, GAPS, pane(0)).panes[0].1.width, 50);
        // Граница между двумя из трёх частей третью не двигает.
        let mut row = SplitTree::parse("(right 0.25 * 0.25 * 0.5 *)").unwrap();
        row.set_share(pane(1), 0.2);
        let panes = row
            .places(rect(0, 0, 100, 10), PaneLimits::default(), pane(0))
            .panes;
        let widths: Vec<usize> = panes.iter().map(|(_, rect)| rect.width).collect();
        assert_eq!(widths, [10, 40, 50]);
    }

    #[test]
    fn cramped_panes_stay_inside() {
        for (width, height) in [(0, 0), (3, 2), (20, 7), (90, 40)] {
            let outer = rect(5, 5, width, height);
            for active in 0..4 {
                let places = nested().places(outer, LIMITS, pane(active));
                for (id, inner) in places.panes {
                    assert!(inner.left >= outer.left, "{inner:?} в {outer:?}");
                    assert!(inner.top >= outer.top, "{inner:?} в {outer:?}");
                    assert!(inner.right() <= outer.right(), "{inner:?} в {outer:?}");
                    assert!(inner.bottom() <= outer.bottom(), "{inner:?} в {outer:?}");
                    let is_whole = inner.width >= LIMITS.min_width.min(width)
                        && inner.height >= LIMITS.min_height.min(height);
                    assert!(id != pane(active) || is_whole, "{id:?}: {inner:?}");
                }
            }
        }
    }

    fn widths(places: &PanePlaces) -> Vec<usize> {
        places.panes.iter().map(|(_, rect)| rect.width).collect()
    }

    #[test]
    fn panes_shrink_by_their_shares_down_to_the_limit() {
        let row = SplitTree::parse("(right 0.2 * 0.3 * 0.5 *)").unwrap();
        let widths_in =
            |width, active| widths(&row.places(rect(0, 0, width, 50), LIMITS, pane(active)));
        assert_eq!(widths_in(412, 0), [80, 120, 200]);
        assert_eq!(widths_in(212, 0), [40, 60, 100]);
        assert_eq!(widths_in(172, 0), [40, 45, 75]);
        assert_eq!(widths_in(132, 0), [40, 40, 40]);
        // Всем не хватает места: лишнее отрезано по краю, а активная панель видна целиком.
        assert_eq!(widths_in(100, 0), [40, 40, 8]);
        assert_eq!(widths_in(100, 2), [8, 40, 40]);
        assert_eq!(nested().min_size(LIMITS), (132, 66));
    }

    #[test]
    fn divider_stops_at_the_limit_of_both_sides() {
        let tree = nested();
        let places = tree.places(RECT, LIMITS, pane(0));
        let [outer, _, inner] = places.dividers[..] else {
            panic!("{places:?}");
        };
        // За внешней границей стоят две панели рядом.
        assert_eq!(outer.min_sizes, (40, 86));
        assert_eq!(outer.share_at((0.0, 0.0)), 0.2);
        assert_eq!(outer.share_at((500.0, 0.0)), 0.57);
        assert_eq!(outer.limited_share(0.5), 0.5);
        assert_eq!(inner.min_sizes, (40, 40));
        let cramped_divider = PaneDivider {
            sizes: (40, 40),
            min_sizes: (40, 86),
            ..outer
        };
        assert_eq!(cramped_divider.limited_share(0.9), 0.5);
    }

    #[test]
    fn shares_follow_the_sizes_on_the_screen_only_when_a_pane_is_held() {
        let text = "(right 0.02 * 0.49 * 0.49 *)";
        let mut row = SplitTree::parse(text).unwrap();
        row.adopt_sizes((5012, 50), LIMITS);
        assert_eq!(row.to_text(), text, "хватает места всем");
        let place = rect(0, 0, 212, 50);
        let old_places = row.places(place, LIMITS, pane(0));
        row.adopt_sizes((212, 50), LIMITS);
        assert_eq!(row.to_text(), "(right 0.2 * 0.4 * 0.4 *)");
        assert_eq!(row.places(place, LIMITS, pane(0)), old_places);
    }

    /// Доли, принятые в тесном окне, сеанс читает обратно.
    #[test]
    fn shares_adopted_in_a_cramped_window_are_read_back() {
        let parts = " 0.03125 *".repeat(16);
        let texts = [
            format!("(right 0.5 *{parts})"),
            "(down 0.001 * 0.999 (right 0.999 * 0.001 (down 0.5 * 0.5 *)))".to_owned(),
        ];
        for text in texts {
            for size in [(1, 1), (40, 40), (97, 53), (641, 211)] {
                let mut tree = SplitTree::parse(&text).unwrap();
                tree.adopt_sizes(size, LIMITS);
                assert_eq!(SplitTree::parse(&tree.to_text()), Some(tree), "{size:?}");
            }
        }
    }

    #[test]
    fn text_is_read_back_and_a_broken_one_is_refused() {
        let mut tree = nested();
        tree.set_share(pane(1), 0.3);
        let text = tree.to_text();
        assert_eq!(SplitTree::parse(&text), Some(tree));
        assert_eq!(SplitTree::parse("*"), Some(SplitTree::default()));
        // Скобки закрыты: отказ - только из-за глубины.
        let nested_text = |depth: usize| {
            format!(
                "{}*{}",
                "(right 0.5 * 0.5 (down 0.5 * 0.5 ".repeat(depth),
                "))".repeat(depth)
            )
        };
        assert!(SplitTree::parse(&nested_text(1)).is_some());
        let too_deep = nested_text(1000);
        for broken in [
            "",
            "* *",
            "(right 1 *)",
            "(up 0.5 * 0.5 *)",
            "(right 0.5 * 0.4 *)",
            "(right -0.5 * 1.5 *)",
            "(right NaN * 0.5 *)",
            "(right 0.5 * 0.5 (right 0.5 * 0.5 *))",
            "(right 0.5 * 0.5 *",
            &too_deep,
        ] {
            assert_eq!(SplitTree::parse(broken), None, "{broken:.40}");
        }
        let renumbered = nested().renumbered(&|pane| PaneId(pane.0 + 4));
        assert_eq!(renumbered.panes(), [4, 5, 6, 7].map(PaneId));
    }
}
