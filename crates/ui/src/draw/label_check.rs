//! Проверка кадра: надписи помещаются в свои области и не лежат друг на друге.

use super::{ClipKind, DrawList, Fit, Item, LabelRow, Line, PixelRect};

/// Подъём и спуск букв от базовой линии в долях кегля.
const ASCENT: f32 = 0.8;
const DESCENT: f32 = 0.25;
/// Сколько пикселей съедает округление мест.
const ROUNDING: f32 = 0.5;

/// Что не так с надписью кадра. Места - в пикселях окна.
#[derive(Clone, Debug, PartialEq)]
pub enum LabelFault {
    /// Буквы выходят за рамку надписи.
    OutOfFrame {
        text: String,
        letters: Edges,
        frame: Edges,
    },
    /// Рамка надписи выходит за край части, в которой лежит.
    OutOfPart {
        text: String,
        frame: Edges,
        part: Edges,
    },
    /// Рамка надписи лежит мимо окна прокрутки, а у `Fit::Scroll` - не совпадает с ним.
    OutOfViewport {
        text: String,
        frame: Edges,
        viewport: Edges,
    },
    /// Буквы двух надписей лежат друг на друге, и между ними нет ничего непрозрачного.
    Overlap { texts: [String; 2], common: Edges },
}

/// Края прямоугольника в пикселях окна.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edges {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Edges {
    /// Прямоугольник `rect`, места которого отсчитаны от точки `corner`.
    fn placed(rect: PixelRect, corner: (f32, f32)) -> Self {
        let (left, top) = (corner.0 + rect.left as f32, corner.1 + rect.top as f32);

        Edges {
            left,
            top,
            right: left + rect.width as f32,
            bottom: top + rect.height as f32,
        }
    }

    fn intersection(self, other: Edges) -> Edges {
        Edges {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    /// Есть ли в прямоугольнике хоть что-то, кроме погрешности округления.
    fn is_visible(self) -> bool {
        self.right - self.left > ROUNDING && self.bottom - self.top > ROUNDING
    }

    /// Лежит ли `other` внутри с точностью до округления.
    fn holds(self, other: Edges) -> bool {
        other.left >= self.left - ROUNDING
            && other.top >= self.top - ROUNDING
            && other.right <= self.right + ROUNDING
            && other.bottom <= self.bottom + ROUNDING
    }
}

/// Область, внутри которой рисуют: её угол в окне, видимая часть, вид и край, с которым сверяются
/// места надписей. У части это она сама вместе с частями вокруг неё, у окна прокрутки - только оно.
#[derive(Clone, Copy)]
struct Area {
    corner: (f32, f32),
    visible: Edges,
    kind: ClipKind,
    edges: Edges,
}

impl Area {
    fn nested(self, rect: PixelRect, kind: ClipKind) -> Area {
        let edges = Edges::placed(rect, self.corner);

        Area {
            corner: (edges.left, edges.top),
            visible: self.visible.intersection(edges),
            kind,
            edges: match (self.kind, kind) {
                (ClipKind::Part, ClipKind::Part) => self.edges.intersection(edges),
                _ => edges,
            },
        }
    }

    /// Проверяет, на своём ли месте строка `row`, буквы которой занимают `letters`.
    fn check(self, row: &LabelRow, letters: Edges) -> Option<LabelFault> {
        let text = row.line().text().to_owned();
        let rect = row.frame();
        let frame = Edges {
            left: self.corner.0 + rect.left,
            top: self.corner.1 + rect.top as f32,
            right: self.corner.0 + rect.right(),
            bottom: self.corner.1 + rect.top as f32 + rect.height as f32,
        };
        if row.fit() != Fit::Scroll && !frame.holds(letters) {
            return Some(LabelFault::OutOfFrame {
                text,
                letters,
                frame,
            });
        }
        match self.kind {
            ClipKind::Part => (!self.edges.holds(frame)).then_some(LabelFault::OutOfPart {
                text,
                frame,
                part: self.edges,
            }),
            ClipKind::Viewport => {
                let is_right = match row.fit() {
                    Fit::Scroll => frame.holds(self.edges) && self.edges.holds(frame),
                    _ => !self.edges.is_visible() || frame.intersection(self.edges).is_visible(),
                };

                (!is_right).then_some(LabelFault::OutOfViewport {
                    text,
                    frame,
                    viewport: self.edges,
                })
            }
        }
    }
}

/// Надпись на своём месте в окне.
struct PlacedLabel<'a> {
    line: &'a Line,
    /// Номер по порядку рисования среди всех примитивов кадра.
    order: usize,
    /// Место, занятое буквами.
    letters: Edges,
    /// Видимая часть этого места.
    visible: Edges,
    /// Участки, занятые буквами: от левого края строки, слева направо.
    spans: Vec<(f32, f32)>,
    /// Левый край строки.
    left: f32,
}

impl PlacedLabel<'_> {
    fn text(&self) -> String {
        self.line.text().to_owned()
    }

    /// Общее место букв с надписью `other`.
    fn common(&self, other: &PlacedLabel) -> Option<Edges> {
        let common = self.visible.intersection(other.visible);
        if !common.is_visible() {
            return None;
        }
        let (mut own_spans, mut other_spans) =
            (self.spans.iter().peekable(), other.spans.iter().peekable());
        while let (Some(own), Some(other_span)) = (own_spans.peek(), other_spans.peek()) {
            let own = (self.left + own.0, self.left + own.1);
            let other_span = (other.left + other_span.0, other.left + other_span.1);
            let letters = Edges {
                left: common.left.max(own.0).max(other_span.0),
                right: common.right.min(own.1).min(other_span.1),
                ..common
            };
            if letters.is_visible() {
                return Some(letters);
            }
            match own.1 < other_span.1 {
                true => _ = own_spans.next(),
                false => _ = other_spans.next(),
            }
        }

        None
    }
}

/// Проверяет надписи кадра размера `size`, списки которого `lists` идут снизу вверх. Буквы обязаны
/// поместиться в рамку надписи, рамка - в часть, где она лежит (`ClipKind::Part`; без неё - в окно),
/// а буквы двух надписей - не лежать друг на друге, если между ними не нарисовано непрозрачное.
/// Рамка строки, которая сдвигается (`Fit::Scroll`), - само окно прокрутки (`ClipKind::Viewport`),
/// а прочие рамки в таком окне обязаны быть хоть немного видны: прокрученное за его верх и низ в
/// список не попадает.
pub fn check_labels<'a>(
    lists: impl IntoIterator<Item = &'a DrawList>,
    size: (usize, usize),
) -> Vec<LabelFault> {
    let FrameLabels {
        labels,
        covers,
        mut faults,
    } = frame_labels(lists, size);
    faults.extend(overlaps(labels, &covers));

    faults
}

/// Надписи кадра размера `size`, в которых есть буквы: текст и место, занятое буквами.
pub fn labels<'a>(
    lists: impl IntoIterator<Item = &'a DrawList>,
    size: (usize, usize),
) -> Vec<(String, Edges)> {
    let labels = frame_labels(lists, size).labels.into_iter();

    labels.map(|label| (label.text(), label.letters)).collect()
}

/// Видимые надписи кадра, всё непрозрачное - номер по порядку рисования и место - и отказы о том,
/// где стоят сами надписи.
struct FrameLabels<'a> {
    labels: Vec<PlacedLabel<'a>>,
    covers: Vec<(usize, Edges)>,
    faults: Vec<LabelFault>,
}

fn frame_labels<'a>(
    lists: impl IntoIterator<Item = &'a DrawList>,
    size: (usize, usize),
) -> FrameLabels<'a> {
    let window_rect = PixelRect {
        width: size.0,
        height: size.1,
        ..PixelRect::default()
    };
    let window_edges = Edges::placed(window_rect, (0.0, 0.0));
    let window = Area {
        corner: (0.0, 0.0),
        visible: window_edges,
        kind: ClipKind::Part,
        edges: window_edges,
    };
    let (mut faults, mut labels, mut covers) = (Vec::new(), Vec::new(), Vec::new());
    let items = lists.into_iter().flat_map(DrawList::items);
    let mut areas = vec![window];
    for (order, item) in items.enumerate() {
        let area = areas.last().copied().unwrap_or(window);
        match item {
            &Item::BeginClip(rect, kind) => areas.push(area.nested(rect, kind)),
            Item::EndClip => _ = areas.pop(),
            Item::Text(row) => {
                let Some(label) = placed_label((row.line(), row.at()), area, order) else {
                    continue;
                };
                faults.extend(area.check(row, label.letters));
                if label.visible.is_visible() {
                    labels.push(label);
                }
            }
            item => covers.extend(opaque_edges(item, area).map(|edges| (order, edges))),
        }
    }

    FrameLabels {
        labels,
        covers,
        faults,
    }
}

/// Надпись `line` в точке `at` области `area`; `None` - букв в ней нет.
fn placed_label(
    (line, at): (&Line, (f32, i32)),
    area: Area,
    order: usize,
) -> Option<PlacedLabel<'_>> {
    let spans = line.letter_spans();
    let (first, last) = (spans.first()?, spans.last()?);
    let left = area.corner.0 + at.0;
    let baseline = area.corner.1 + at.1 as f32 + line.baseline();
    let font_size = line.font_size();
    let letters = Edges {
        left: left + first.0,
        top: baseline - ASCENT * font_size,
        right: left + last.1,
        bottom: baseline + DESCENT * font_size,
    };

    Some(PlacedLabel {
        line,
        order,
        letters,
        visible: letters.intersection(area.visible),
        left,
        spans,
    })
}

/// Что закрывает собой непрозрачный примитив `item` области `area`; `None` - сквозь него видно.
fn opaque_edges(item: &Item, area: Area) -> Option<Edges> {
    let from_corner = |(left, top): (f32, f32), (width, height): (f32, f32)| Edges {
        left,
        top,
        right: left + width,
        bottom: top + height,
    };
    let edges = match *item {
        Item::Fill {
            edges, top, height, ..
        }
        | Item::Round {
            edges, top, height, ..
        } => from_corner((edges.0, top as f32), (edges.1 - edges.0, height as f32)),
        Item::Pill {
            edges,
            top,
            height,
            alpha: 255,
            ..
        } => from_corner(
            (edges.0 as f32, top as f32),
            (edges.1.saturating_sub(edges.0) as f32, height as f32),
        ),
        Item::Page {
            ref picture,
            rows,
            at,
        } => from_corner(
            (at.0 as f32, at.1 as f32),
            (picture.width as f32, rows as f32),
        ),
        Item::ScaledPicture { size, at, .. } => {
            from_corner((at.0 as f32, at.1 as f32), (size.0 as f32, size.1 as f32))
        }
        Item::ZoomedPicture { room, .. } => from_corner((0.0, 0.0), (room.0 as f32, room.1 as f32)),
        _ => return None,
    };
    let (x, y) = area.corner;
    let edges = Edges {
        left: x + edges.left,
        top: y + edges.top,
        right: x + edges.right,
        bottom: y + edges.bottom,
    };

    Some(area.visible.intersection(edges)).filter(|edges| edges.is_visible())
}

/// Надписи из `labels`, буквы которых лежат друг на друге. Надписи перебираются по высоте, и каждая
/// сравнивается только с теми, что ещё не кончились над ней. `covers` - непрозрачное: номер по
/// порядку рисования и место.
fn overlaps(mut labels: Vec<PlacedLabel>, covers: &[(usize, Edges)]) -> Vec<LabelFault> {
    labels.sort_by(|one, other| one.visible.top.total_cmp(&other.visible.top));
    let mut faults = Vec::new();
    let mut active_labels: Vec<&PlacedLabel> = Vec::new();
    for label in &labels {
        active_labels.retain(|active| active.visible.bottom - label.visible.top > ROUNDING);
        for active in &active_labels {
            let Some(common) = label.common(active) else {
                continue;
            };
            let (lower, upper) = match active.order < label.order {
                true => (*active, label),
                false => (label, *active),
            };
            let first_cover = covers.partition_point(|(order, _)| *order < lower.order);
            let mut covers = covers[first_cover..].iter();
            let is_covered = covers
                .by_ref()
                .take_while(|(order, _)| *order < upper.order)
                .any(|(_, cover)| cover.holds(common));
            if !is_covered {
                faults.push(LabelFault::Overlap {
                    texts: [lower.text(), upper.text()],
                    common,
                });
            }
        }
        active_labels.push(label);
    }

    faults
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{Face, Fonts, Label, Rect, Scale};

    const SIZE: (usize, usize) = (400, 200);

    fn rect(left: usize, top: usize, width: usize, height: usize) -> PixelRect {
        PixelRect {
            left,
            top,
            width,
            height,
        }
    }

    /// Тексты, о которых говорят отказы: у вышедшей надписи один, у наложения - нижний и верхний.
    fn faults(draw: impl FnOnce(&mut DrawList, &Fonts)) -> Vec<Vec<String>> {
        let (fonts, mut list) = (Fonts::new(), DrawList::default());
        draw(&mut list, &fonts);
        let faults = check_labels([&list], SIZE).into_iter();

        faults
            .map(|fault| match fault {
                LabelFault::OutOfFrame { text, .. }
                | LabelFault::OutOfPart { text, .. }
                | LabelFault::OutOfViewport { text, .. } => vec![text],
                LabelFault::Overlap { texts, .. } => texts.to_vec(),
            })
            .collect()
    }

    /// Надпись `text` в рамке по её размеру с левым верхним углом `corner`.
    fn code(fonts: &Fonts, text: &str, corner: (f32, i32)) -> Label {
        let whole = frame(0.0, 0, f32::MAX, usize::MAX);
        let label = fonts.label(Face::Code, text, whole, Fit::CutEnd, Scale::DEFAULT);

        label.moved_to(corner)
    }

    #[test]
    fn label_fits_its_part_whole() {
        let write = |kind: ClipKind, left: f32, top: i32| {
            faults(|list, fonts| {
                let label = code(fonts, "abcd", (left, top));
                let draw = |list: &mut DrawList| list.text(&label, 0);
                let width = label.width().ceil() as usize;
                match kind {
                    ClipKind::Part => list.part(rect(10, 10, width, 30), draw),
                    ClipKind::Viewport => list.viewport(rect(10, 10, width, 30), draw),
                }
            })
        };
        assert!(write(ClipKind::Part, 0.0, 0).is_empty());
        for (left, top) in [(-1.0, 0), (2.0, 0), (0.0, -8), (0.0, 20), (500.0, 0)] {
            assert_eq!(write(ClipKind::Part, left, top), [["abcd"]], "{left} {top}");
            let is_beside = left == 500.0;
            assert_eq!(
                write(ClipKind::Viewport, left, top).len(),
                usize::from(is_beside)
            );
        }
    }

    #[test]
    fn window_and_outer_part_hold_labels_too() {
        // Вне частей надпись обязана поместиться в окно.
        let label = |left| faults(|list, fonts| list.text(&code(fonts, "abcd", (left, 0)), 0));
        assert!(label(0.0).is_empty());
        assert_eq!(label(SIZE.0 as f32 - 5.0), [["abcd"]]);
        // Вложенная часть шире внешней: надпись режет внешняя.
        let nested = |outer_width| {
            faults(|list, fonts| {
                list.part(rect(0, 0, outer_width, 30), |list| {
                    list.part(rect(0, 0, 300, 30), |list| {
                        list.text(&code(fonts, "abcd", (0.0, 0)), 0);
                    });
                });
            })
        };
        assert!(nested(100).is_empty());
        assert_eq!(nested(20), [["abcd"]]);
        // Часть в прокрученном окне уходит за его край вместе с надписью.
        let scrolled = faults(|list, fonts| {
            list.viewport(rect(0, 0, 20, 30), |list| {
                list.part(rect(5, 10, 100, 30), |list| {
                    list.text(&code(fonts, "abcd", (0.0, 0)), 0);
                });
            });
        });
        assert!(scrolled.is_empty(), "{scrolled:?}");
    }

    fn frame(left: f32, top: i32, width: f32, height: usize) -> Rect {
        Rect {
            left,
            top,
            width,
            height,
        }
    }

    /// Виды отказов о надписи `text` с рамкой `frame` по правилу `fit` в области 100 на 40.
    fn framed(kind: ClipKind, frame: Rect, fit: Fit) -> Vec<&'static str> {
        let (fonts, mut list) = (Fonts::new(), DrawList::default());
        let label = fonts.label(Face::Code, "abcd efgh", frame, fit, Scale::DEFAULT);
        let draw = |list: &mut DrawList| list.text(&label, 0);
        match kind {
            ClipKind::Part => list.part(rect(10, 10, 100, 40), draw),
            ClipKind::Viewport => list.viewport(rect(10, 10, 100, 40), draw),
        }
        kinds(check_labels([&list], SIZE))
    }

    fn kinds(faults: Vec<LabelFault>) -> Vec<&'static str> {
        (faults.iter())
            .map(|fault| match fault {
                LabelFault::OutOfFrame { .. } => "рамка",
                LabelFault::OutOfPart { .. } => "часть",
                LabelFault::OutOfViewport { .. } => "окно",
                LabelFault::Overlap { .. } => "наложение",
            })
            .collect()
    }

    #[test]
    fn frame_holds_the_letters_and_lies_in_its_part() {
        for fit in [Fit::CutEnd, Fit::CutStart, Fit::Wrap] {
            assert!(framed(ClipKind::Part, frame(0.0, 0, 50.0, 40), fit).is_empty());
            // Рамка ниже строки букв не держит.
            let low = framed(ClipKind::Part, frame(0.0, 0, 50.0, 3), fit);
            assert_eq!(low.is_empty(), fit == Fit::Wrap, "{fit:?}: {low:?}");
            // Рамка вышла за часть, хотя буквы ещё внутри.
            let wide = framed(ClipKind::Part, frame(0.0, 0, 150.0, 40), fit);
            assert_eq!(wide, ["часть"], "{fit:?}");
        }
        // Раскладка шире рамки, в которую её поставили.
        let wide = faults(|list, fonts| {
            let label = code(fonts, "abcd", (0.0, 0));
            list.text(&label.in_frame(frame(0.0, 0, 20.0, 40)), 0);
        });
        assert_eq!(wide, [["abcd"]]);
    }

    #[test]
    fn frame_in_a_viewport_is_partly_seen() {
        let label = |left| framed(ClipKind::Viewport, frame(left, 0, 90.0, 20), Fit::CutEnd);
        for left in [-80.0, 0.0, 90.0] {
            assert!(label(left).is_empty(), "{left}");
        }
        for left in [-90.0, 100.0] {
            assert_eq!(label(left), ["окно"], "{left}");
        }
    }

    #[test]
    fn frame_of_a_scrolled_line_is_its_viewport() {
        let scrolled = |size| {
            let (fonts, mut list) = (Fonts::new(), DrawList::default());
            let line = fonts.lay(Face::Code, &"long line ".repeat(9), Scale::DEFAULT);
            let label = Label::scrolled(&line, (-30.0, -5), size);
            list.viewport(rect(10, 10, 100, 40), |list| list.code(&label, 0, None));

            kinds(check_labels([&list], SIZE))
        };
        assert_eq!(scrolled((100, 40)), [""; 0]);
        assert_eq!(scrolled((90, 40)), ["окно"]);
        assert_eq!(scrolled((100, 50)), ["окно"]);
    }

    #[test]
    fn spaces_at_the_edges_take_no_room() {
        let label = |text: &str| {
            faults(|list, fonts| {
                list.part(rect(0, 0, 40, 30), |list| {
                    let label = code(fonts, text, (0.0, 0));
                    list.text(&label.in_frame(frame(0.0, 0, 40.0, 30)), 0);
                });
            })
        };
        assert!(label("ab        ").is_empty());
        assert!(label("          ").is_empty());
        assert_eq!(label("ab       c").len(), 1);
    }

    #[test]
    fn letters_of_two_labels_do_not_meet() {
        let two = |left: f32, top: i32| {
            faults(|list, fonts| {
                list.text(&code(fonts, "first", (50.0, 50)), 0);
                list.text(&code(fonts, "second", (left, top)), 0);
            })
        };
        let width = Fonts::new().width(Face::Code, "first", Scale::DEFAULT);
        assert_eq!(two(60.0, 50), [["first", "second"]]);
        assert_eq!(two(60.0, 60), [["first", "second"]]);
        assert!(two(50.0 + width, 50).is_empty());
        assert!(two(60.0, 90).is_empty());
    }

    #[test]
    fn every_two_of_three_labels_in_a_row_are_compared() {
        // Надпись "note" не задевает ни одну из двух, которые лежат друг на друге, где бы ни стояла.
        let labels = [("path", 0.0), ("note", 200.0), ("work", 20.0)];
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let faults = faults(|list, fonts| {
                for (text, left) in order.map(|index| labels[index]) {
                    list.text(&code(fonts, text, (left, 0)), 0);
                }
            });
            assert_eq!(faults.len(), 1, "{order:?}: {faults:?}");
            let mut texts = faults[0].clone();
            texts.sort();
            assert_eq!(texts, ["path", "work"]);
        }
    }

    #[test]
    fn inlay_stands_in_the_gap_of_its_line() {
        let inlay = |shift: f32| {
            faults(|list, fonts| {
                let cell = fonts.cell(Scale::DEFAULT);
                let line = fonts.lay(Face::Code, "call(value)", Scale::DEFAULT);
                let line = fonts.spread(&line, &[(5, 6.0 * cell)]);
                list.text(&Label::scrolled(&line, (0.0, 0), SIZE), 0);
                list.text(&code(fonts, "name:", (5.0 * cell + shift, 0)), 0);
            })
        };
        assert!(inlay(0.0).is_empty());
        assert_eq!(inlay(12.0), [["call(value)", "name:"]]);
        // Подпись между словами, разделёнными табами, лежит на пустом месте.
        let tabs = faults(|list, fonts| {
            let cell = fonts.cell(Scale::DEFAULT);
            list.text(&code(fonts, "a\t\tb", (0.0, 0)), 0);
            list.text(&code(fonts, "note", (2.0 * cell, 0)), 0);
        });
        assert!(tabs.is_empty(), "{tabs:?}");
    }

    #[test]
    fn opaque_thing_between_two_labels_parts_them() {
        let covered = |cover: Item| {
            faults(|list, fonts| {
                list.text(&code(fonts, "below", (50.0, 50)), 0);
                list.push(cover);
                list.text(&code(fonts, "above", (60.0, 50)), 0);
            })
        };
        let round = |edges| Item::Round {
            edges,
            top: 40,
            height: 60,
            radius: 4.0,
            color: 0,
        };
        let pill = |alpha| Item::Pill {
            edges: (40, 200),
            top: 40,
            height: 60,
            color: 0,
            alpha,
        };
        assert!(covered(round((40.0, 200.0))).is_empty());
        assert!(covered(pill(255)).is_empty());
        let partly = covered(round((40.0, 65.0)));
        assert_eq!(partly, [["below", "above"]], "закрыта не вся общая часть");
        for seen_through in [pill(254), Item::Scrim(None)] {
            assert_eq!(covered(seen_through), [["below", "above"]]);
        }
        // Закрывает только то, что нарисовано между надписями.
        let late = faults(|list, fonts| {
            list.text(&code(fonts, "below", (50.0, 50)), 0);
            list.text(&code(fonts, "above", (60.0, 50)), 0);
            list.push(round((40.0, 200.0)));
        });
        assert_eq!(late, [["below", "above"]]);
    }

    #[test]
    fn code_goes_under_the_scrollbar_and_the_numbers() {
        let faults = faults(|list, fonts| {
            list.viewport(rect(0, 0, 200, 100), |list| {
                list.viewport(rect(30, 0, 170, 100), |list| {
                    list.text(&code(fonts, &"long line ".repeat(9), (-55.0, 0)), 0);
                });
                list.fill((0.0, 30.0), 0, 20, 0);
                list.text(&code(fonts, "12", (5.0, 0)), 0);
                list.push(Item::Pill {
                    edges: (190, 198),
                    top: 0,
                    height: 40,
                    color: 0,
                    alpha: 255,
                });
            });
        });
        assert!(faults.is_empty(), "{faults:?}");
    }

    #[test]
    fn hidden_part_of_a_label_lies_on_nothing() {
        // Строки списка у края окна прокрутки видны частично: под краем уже другая надпись.
        let faults = faults(|list, fonts| {
            list.viewport(rect(0, 0, 200, 50), |list| {
                list.text(&code(fonts, "last row", (0.0, 40)), 0);
            });
            list.text(&code(fonts, "footer", (0.0, 50)), 0);
        });
        assert!(faults.is_empty(), "{faults:?}");
    }

    #[test]
    fn labels_of_two_areas_are_compared() {
        let fonts = Fonts::new();
        let list = |text: &str| {
            let mut list = DrawList::default();
            list.part(rect(10, 10, 100, 30), |list| {
                list.text(&code(&fonts, text, (0.0, 0)), 0);
            });

            list
        };
        let lists = [list("below"), list("above")];
        assert_eq!(kinds(check_labels(&lists, SIZE)), ["наложение"]);
    }
}
