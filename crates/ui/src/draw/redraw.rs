//! Кадр по частям: сравнивает примитивы нынешнего кадра и прошлого и рисует заново только те
//! прямоугольники, где они различаются.

use std::{
    collections::{HashMap, VecDeque},
    ops::Range,
    sync::{Arc, Mutex, OnceLock},
    thread,
};

use super::{
    DrawList, Fonts, Item, PixelRect, Raster, Scale, UiStyle,
    canvas::Canvas,
    fonts::glyphs::SharedFonts,
    placed::{PlacedItem, placed_items},
    work_counts::count_redrawn,
};
use crate::theme::Theme;

/// За сколько кадров помнятся изменения: буфер старше рисуется целиком.
const MAX_AGE: usize = 4;
/// Прямоугольники, между которыми строк не больше, рисуются одним.
const JOINED_GAP: usize = 4;
/// Закрывать другие примитивы может тот, чья площадь не меньше кадра, делённого на это число: мелкие
/// проверять дороже, чем рисовать под ними.
const COVER_SHARE: usize = 200;

/// Сколько потоков рисует большую часть кадра.
const MAX_THREADS: usize = 4;
/// Площадь части кадра в точках, начиная с которой её полосы рисуют несколько потоков: меньшая
/// рисуется быстрее, чем запускаются потоки.
const PARALLEL_AREA: usize = 1 << 18;

fn thread_count() -> usize {
    static COUNT: OnceLock<usize> = OnceLock::new();

    *COUNT.get_or_init(|| {
        thread::available_parallelism().map_or(1, |count| count.get().min(MAX_THREADS))
    })
}

/// Растр кадра, который помнит, что нарисовал в прошлый раз.
#[derive(Default)]
pub struct FrameRaster {
    /// Свой растр у каждого потока; первый рисует и всё, что по частям не делится.
    rasters: [Raster; MAX_THREADS],
    /// Последний нарисованный кадр; `None` - следующий рисуется целиком.
    last: Option<LastFrame>,
    /// Изменения последних кадров, начиная с нового.
    damage: VecDeque<Vec<PixelRect>>,
    /// Готовые точки кадра под последним затемнением и вместе с ним; пуст, пока затемнения нет.
    dimmed: Vec<u32>,
}

struct LastFrame {
    size: (usize, usize),
    theme: Theme,
    scale: Scale,
    stamps: Vec<Stamp>,
    /// Сколько первых примитивов нарисовано в `dimmed`.
    dimmed_count: usize,
    /// Держит строки и картинки, по указателям которых сняты отпечатки.
    _lists: Vec<Arc<DrawList>>,
}

/// Примитив показанного кадра: отпечаток и место.
#[derive(Clone, Copy)]
struct Stamp {
    fingerprint: u64,
    bounds: PixelRect,
}

impl FrameRaster {
    /// Рисует списки `lists` в точки `pixels` поверх того, что в них есть.
    pub fn draw_whole<'a>(
        &mut self,
        lists: impl IntoIterator<Item = &'a DrawList>,
        look: (&UiStyle, &Fonts),
        pixels: &mut [u32],
        size: (usize, usize),
    ) {
        for list in lists {
            self.rasters[0].draw(list, look, pixels, size);
        }
    }

    /// Следующий кадр рисуется целиком: сменилось то, чего в списках нет.
    pub fn forget(&mut self) {
        self.last = None;
        self.dimmed = Vec::new();
    }

    /// Рисует кадр из списков `lists` в точки `pixels`, где лежит кадр, показанный `age` кадров
    /// назад; ноль - там не кадр. Первый список закрашивает всё окно. Возвращает, чем этот кадр
    /// отличается от прошлого.
    pub fn redraw(
        &mut self,
        lists: Vec<Arc<DrawList>>,
        (style, fonts): (&UiStyle, &Fonts),
        pixels: &mut [u32],
        size: (usize, usize),
        age: usize,
    ) -> Vec<PixelRect> {
        // Пока кадр не дорисован, прошлого нет: паника оставит буфер испорченным.
        let last = self.last.take().filter(|last| {
            last.size == size && last.theme == style.theme && last.scale == style.scale
        });
        if last.is_none() {
            // Прежние изменения названы для другого окна: их места могут лежать за его краем.
            self.damage.clear();
        }
        let window = PixelRect {
            width: size.0,
            height: size.1,
            ..PixelRect::default()
        };
        let items = placed_items(lists.iter().map(|list| &**list), style, size);
        let stamps: Vec<Stamp> = (items.iter())
            .map(|item| Stamp {
                fingerprint: item.fingerprint(),
                bounds: item.bounds,
            })
            .collect();
        let dimmed_count = (items.iter())
            .rposition(|placed_item| matches!(placed_item.item, Item::Scrim(None)))
            .map_or(0, |index| index + 1);
        // Затемнённое и то, что над ним, сравниваются порознь: окошко движется, а под ним всё
        // прежнее.
        let [dimmed_damage, damage] = match &last {
            Some(last) if (last.dimmed_count > 0) == (dimmed_count > 0) => {
                let (last_dimmed, last_above) = last.stamps.split_at(last.dimmed_count);
                let (dimmed, undimmed) = stamps.split_at(dimmed_count);
                let dimmed_damage = changed_places(last_dimmed, dimmed);
                let above_damage = changed_places(last_above, undimmed);
                let damage = join_parts([&dimmed_damage[..], &above_damage].concat());

                [join_parts(dimmed_damage), damage]
            }
            _ => [vec![window], vec![window]],
        };
        self.damage.push_front(damage.clone());
        self.damage.truncate(MAX_AGE);
        let stale = match age {
            0 => vec![window],
            _ if age > self.damage.len() => vec![window],
            _ => join_parts(self.damage.range(..age).flatten().copied().collect()),
        };

        let covers = covers(&items, window);
        fonts.with_font_system(|fonts| {
            let painter = PartPainter {
                look: (style, &Mutex::new(fonts)),
                items: &items,
                covers: &covers,
                stride: size.0,
            };
            if dimmed_count == 0 {
                self.dimmed = Vec::new();
            } else {
                self.dimmed.resize(size.0 * size.1, 0);
                for &part in &dimmed_damage {
                    let target = (&mut self.dimmed[..], &mut self.rasters[..]);
                    painter.paint(target, part, 0..dimmed_count, &[]);
                }
            }
            for &part in &stale {
                count_redrawn(part);
                let target = (&mut *pixels, &mut self.rasters[..]);
                painter.paint(target, part, dimmed_count..items.len(), &self.dimmed);
            }
        });
        self.last = Some(LastFrame {
            size,
            theme: style.theme,
            scale: style.scale,
            stamps,
            dimmed_count,
            _lists: lists,
        });

        damage
    }
}

/// Рисует части кадра из примитивов `items`.
struct PartPainter<'a, 'f> {
    look: (&'a UiStyle, &'a SharedFonts<'f>),
    items: &'a [PlacedItem<'a>],
    /// Номера больших непрозрачных примитивов и что они закрывают.
    covers: &'a [(usize, PixelRect)],
    stride: usize,
}

impl PartPainter<'_, '_> {
    /// Рисует в прямоугольнике `part` кадра `pixels` примитивы с номерами `range` поверх точек
    /// `under` или, если их нет, поверх прежних. Большую часть рисуют полосами несколько потоков.
    fn paint(
        &self,
        (pixels, rasters): (&mut [u32], &mut [Raster]),
        part: PixelRect,
        range: Range<usize>,
        under: &[u32],
    ) {
        if part.is_empty() {
            return;
        }
        let has_scaled_picture = has_scaled_picture(&self.items[range.clone()], part);
        let thread_count = match part.width * part.height >= PARALLEL_AREA && !has_scaled_picture {
            true => thread_count(),
            false => 1,
        };
        let rows_in_band = part.height.div_ceil(thread_count);
        let rows = &mut pixels[part.top * self.stride..part.bottom() * self.stride];
        let bands =
            (rows.chunks_mut(rows_in_band * self.stride).enumerate()).map(|(index, rows)| {
                let band = PixelRect {
                    top: part.top + index * rows_in_band,
                    height: rows.len() / self.stride,
                    ..part
                };

                (rows, band)
            });
        let mut bands = bands.zip(rasters);
        let own_band = bands.next();
        thread::scope(|scope| {
            for (band, raster) in bands {
                let range = range.clone();
                scope.spawn(move || self.paint_band(band, raster, range, under));
            }
            if let Some((band, raster)) = own_band {
                self.paint_band(band, raster, range.clone(), under);
            }
        });
    }

    /// Рисует полосу `band`, строки которой лежат в `pixels`. Того, что закроет примитив из того же
    /// `range`, не рисует.
    fn paint_band(
        &self,
        (pixels, band): (&mut [u32], PixelRect),
        raster: &mut Raster,
        range: Range<usize>,
        under: &[u32],
    ) {
        let covers = |from: usize| {
            let covers = self.covers.iter();

            covers.filter(move |(index, _)| (from..range.end).contains(index))
        };
        if !under.is_empty() {
            for part in visible_parts(band, covers(range.start).map(|(_, cover)| *cover)) {
                for y in part.top..part.bottom() {
                    let row = y * self.stride + part.left..y * self.stride + part.right();
                    let first_pixel = band.top * self.stride;
                    pixels[row.start - first_pixel..row.end - first_pixel]
                        .copy_from_slice(&under[row]);
                }
            }
        }
        for index in range.clone() {
            let placed_item = &self.items[index];
            let visible = placed_item.bounds.intersection(band);
            if visible.is_empty() {
                continue;
            }
            for clip in visible_parts(visible, covers(index + 1).map(|(_, cover)| *cover)) {
                let canvas = Canvas::of_band(pixels, self.stride, placed_item.area, band);
                let (style, fonts) = self.look;
                raster.draw_item(placed_item.item, &mut canvas.clipped(clip), style, fonts);
            }
        }
    }
}

/// Рисуется ли в прямоугольнике `part` уменьшенная картинка: её растр готовится сразу на всю
/// высоту, и у каждого потока эта работа была бы своя.
fn has_scaled_picture(items: &[PlacedItem], part: PixelRect) -> bool {
    items.iter().any(|placed_item| {
        let is_scaled = matches!(
            placed_item.item,
            Item::ZoomedPicture { .. } | Item::ScaledPicture { .. }
        );

        is_scaled && !placed_item.bounds.intersection(part).is_empty()
    })
}

/// Большие непрозрачные примитивы: номер и что закрыто.
fn covers(items: &[PlacedItem], window: PixelRect) -> Vec<(usize, PixelRect)> {
    let min_area = window.width * window.height / COVER_SHARE;

    (items.iter().enumerate())
        .filter_map(|(index, item)| Some((index, item.opaque_rect()?)))
        .filter(|(_, cover)| cover.width * cover.height > min_area)
        .collect()
}

/// Части прямоугольника `rect`, которых не закрывают прямоугольники `covers`.
fn visible_parts(rect: PixelRect, covers: impl Iterator<Item = PixelRect>) -> Vec<PixelRect> {
    let mut visible = vec![rect];
    for cover in covers {
        if rect.intersection(cover).is_empty() {
            continue;
        }
        visible = (visible.into_iter())
            .flat_map(|part| around(part, cover))
            .filter(|part| !part.is_empty())
            .collect();
    }

    visible
}

/// Части прямоугольника `part` вокруг `cover`: выше, ниже, слева и справа.
fn around(part: PixelRect, cover: PixelRect) -> [PixelRect; 4] {
    let hidden_part = part.intersection(cover);
    if hidden_part.is_empty() {
        let empty_rect = PixelRect::default();

        return [part, empty_rect, empty_rect, empty_rect];
    }
    let upper_part = PixelRect {
        height: hidden_part.top - part.top,
        ..part
    };
    let lower_part = PixelRect {
        top: hidden_part.bottom(),
        height: part.bottom() - hidden_part.bottom(),
        ..part
    };
    let left = PixelRect {
        left: part.left,
        width: hidden_part.left - part.left,
        ..hidden_part
    };
    let right = PixelRect {
        left: hidden_part.right(),
        width: part.right() - hidden_part.right(),
        ..hidden_part
    };

    [upper_part, lower_part, left, right]
}

/// Места примитивов, которые появились, исчезли или сменили порядок.
fn changed_places(old: &[Stamp], new: &[Stamp]) -> Vec<PixelRect> {
    let is_same = |(a, b): &(&Stamp, &Stamp)| a.fingerprint == b.fingerprint;
    let same_head = old.iter().zip(new).take_while(is_same).count();
    let (old, new) = (&old[same_head..], &new[same_head..]);
    let same_tail = (old.iter().rev().zip(new.iter().rev()))
        .take_while(is_same)
        .count();
    let (old, new) = (&old[..old.len() - same_tail], &new[..new.len() - same_tail]);
    let mut unmatched_counts: HashMap<u64, usize> = HashMap::new();
    for stamp in old {
        *unmatched_counts.entry(stamp.fingerprint).or_default() += 1;
    }
    let mut take_unmatched = |stamp: &&Stamp| {
        let count = unmatched_counts
            .get_mut(&stamp.fingerprint)
            .filter(|count| **count > 0);

        count.map(|count| *count -= 1).is_some()
    };
    let (kept_new, added_stamps): (Vec<&Stamp>, Vec<&Stamp>) =
        new.iter().partition(&mut take_unmatched);
    // В счётчиках осталось то, чего в новом кадре нет.
    let (removed_stamps, kept_old): (Vec<&Stamp>, Vec<&Stamp>) =
        old.iter().partition(&mut take_unmatched);
    let is_order_same = (kept_old.iter().map(|stamp| stamp.fingerprint))
        .eq(kept_new.iter().map(|stamp| stamp.fingerprint));
    let reordered_stamps = if is_order_same { Vec::new() } else { kept_new };

    ([added_stamps, removed_stamps, reordered_stamps]
        .into_iter()
        .flatten())
    .map(|stamp| stamp.bounds)
    .filter(|bounds| !bounds.is_empty())
    .collect()
}

/// Объединяет прямоугольники, которые соседствуют по строкам: остаются прямоугольники в разных
/// строках, сверху вниз.
fn join_parts(mut parts: Vec<PixelRect>) -> Vec<PixelRect> {
    parts.sort_unstable_by_key(|part| part.top);
    let mut joined_parts: Vec<PixelRect> = Vec::new();
    for part in parts {
        match joined_parts.last_mut() {
            Some(last) if part.top <= last.bottom() + JOINED_GAP => *last = last.union(part),
            _ => joined_parts.push(part),
        }
    }

    joined_parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{
        DEFAULT_STYLE, Face, FloatingShape, Icon, Label, Line, Rect, Size, parts::Painter,
    };

    const SIZE: (usize, usize) = (160, 120);
    const FRAMES: usize = 400;

    /// Строка `line` в точке `at` с цветом и начертанием `look`.
    fn text_item(line: &Arc<Line>, at: (f32, i32), look: (u32, u8)) -> Item {
        let mut list = DrawList::default();
        list.text_runs(&Label::scrolled(line, at, SIZE), |_| look);

        list.items()[0].clone()
    }

    /// Числа, одинаковые в каждом прогоне.
    struct Numbers(u64);

    impl Numbers {
        fn number_below(&mut self, limit: usize) -> usize {
            self.0 = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);

            (self.0 >> 33) as usize % limit
        }

        fn place(&mut self) -> (f32, i32) {
            let quarter = self.number_below(4) as f32 / 4.0;

            (
                self.number_below(200) as f32 - 20.0 + quarter,
                self.number_below(150) as i32 - 15,
            )
        }

        /// Случайный примитив каждого вида, в том числе у краёв и за ними.
        fn item(&mut self, fonts: &Fonts) -> Item {
            let ((left, top), color) = (self.place(), self.number_below(0x100_0000) as u32);
            let (width, height) = (
                self.number_below(60) as f32 + 1.5,
                self.number_below(40) + 1,
            );
            let edges = (left, left + width);
            let whole_edges = (left.max(0.0) as usize, left.max(0.0) as usize + height);
            let shape = [FloatingShape::Popup, FloatingShape::Dialog][self.number_below(2)];
            match self.number_below(12) {
                0 => Item::Fill {
                    edges,
                    top,
                    height,
                    color,
                },
                1 => Item::FillAlpha {
                    edges: whole_edges,
                    top: top.max(0) as usize,
                    height,
                    color,
                    alpha: 100,
                },
                2 => Item::Round {
                    edges,
                    top,
                    height,
                    radius: 7.5,
                    color,
                },
                3 => Item::Pill {
                    edges: whole_edges,
                    top: top.max(0) as usize,
                    height,
                    color,
                    alpha: 200,
                },
                4 => Item::Fillet {
                    center: (left, top as f32),
                    radius: 9.5,
                    corner_direction: [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0)][self.number_below(3)],
                    color,
                },
                5 => Item::Ring {
                    center: (left, top as f32),
                    radius: 8.0,
                    thick: 2.5,
                    from: 0.1,
                    sweep: 0.7,
                    color,
                },
                6 => Item::Squiggle {
                    edges,
                    bottom: top,
                    color,
                },
                7 | 8 => {
                    let text = ["qЙÅ|_", "g\u{301}\u{301}", "код {}"][self.number_below(3)];
                    let face = [Face::Code, Face::Title][self.number_below(2)];

                    let line = fonts.lay(face, text, Scale::DEFAULT);
                    let look = (color, self.number_below(3) as u8);

                    text_item(&line, (left, top), look)
                }
                9 => Item::Icon {
                    icon: Icon::Folder,
                    size: Size::S16,
                    at: (left, top),
                    color,
                },
                10 => Item::Shadow {
                    edges,
                    top,
                    height,
                    shape,
                },
                _ => {
                    let hole = Rect {
                        left,
                        top,
                        width,
                        height,
                    };

                    Item::Scrim(Some((hole, shape)))
                }
            }
        }
    }

    fn list_of(items: &[Item]) -> Arc<DrawList> {
        let mut list = DrawList::default();
        for item in items {
            list.push(item.clone());
        }

        Arc::new(list)
    }

    fn background(color: u32) -> Item {
        Item::Fill {
            edges: (0.0, SIZE.0 as f32),
            top: 0,
            height: SIZE.1,
            color,
        }
    }

    fn full_frame(
        lists: &[Arc<DrawList>],
        look: (&UiStyle, &Fonts),
        size: (usize, usize),
    ) -> Vec<u32> {
        let mut pixels = vec![0; size.0 * size.1];
        let mut raster = Raster::default();
        for list in lists {
            raster.draw(list, look, &mut pixels, size);
        }

        pixels
    }

    /// Места примитивов не меньше нарисованного: иначе кадр по частям терял бы их края.
    #[test]
    fn primitives_do_not_paint_outside_their_bounds() {
        const UNPAINTED: u32 = 0x12_3456;
        let (fonts, mut numbers) = (Fonts::new(), Numbers(11));
        let mut raster = Raster::default();
        for _ in 0..FRAMES {
            let list = list_of(&[numbers.item(&fonts)]);
            for PlacedItem { item, area, bounds } in placed_items([&*list], &DEFAULT_STYLE, SIZE) {
                let mut pixels = vec![UNPAINTED; SIZE.0 * SIZE.1];
                fonts.with_font_system(|system| {
                    let system = &std::sync::Mutex::new(system);
                    let mut canvas = Canvas::new(&mut pixels, SIZE.0, area);
                    raster.draw_item(item, &mut canvas, &DEFAULT_STYLE, system);
                });
                for (index, pixel) in pixels.into_iter().enumerate() {
                    let (x, y) = (index % SIZE.0, index / SIZE.0);
                    let is_inside = (bounds.left..bounds.right()).contains(&x)
                        && (bounds.top..bounds.bottom()).contains(&y);
                    assert!(pixel == UNPAINTED || is_inside, "{item:?}: {x} {y}");
                }
            }
        }
    }

    /// Текст, разрезанный краем кадра, виден у края так же, как в середине: вместе со знаками, которые
    /// стоят над буквой и своей ширины не имеют.
    #[test]
    fn text_at_the_frame_edge_is_the_same_as_inside() {
        let fonts = Fonts::new();
        let look = (&DEFAULT_STYLE, &fonts);
        let (width, height, margin) = (40, 40, 60);
        let marked_letter = "g\u{301}\u{301}\u{301}";
        for face in [Face::Code, Face::Title] {
            for left in -30..width as i32 {
                let frame = |left: i32, width: usize| {
                    let line = fonts.lay(face, marked_letter, Scale::DEFAULT);
                    let text = text_item(&line, (left as f32, 8), (0xff_ffff, 0));

                    full_frame(&[list_of(&[text])], look, (width, height))
                };
                let edge_frame = frame(left, width);
                let inner_frame = frame(left + margin as i32, width + 2 * margin);
                let inner_rows = inner_frame.chunks(width + 2 * margin);
                for (edge_row, inner_row) in edge_frame.chunks(width).zip(inner_rows) {
                    assert!(edge_row == &inner_row[margin..][..width], "{left}");
                }
            }
        }
    }

    #[test]
    fn window_without_points_has_nothing_to_paint() {
        let fonts = Fonts::new();
        let mut raster = FrameRaster::default();
        for size in [(0, 0), (0, 40), (40, 0)] {
            for scrim in [None, Some(Item::Scrim(None))] {
                let items: Vec<Item> = [background(1)].into_iter().chain(scrim).collect();
                let look = (&DEFAULT_STYLE, &fonts);
                let changed = raster.redraw(vec![list_of(&items)], look, &mut [], size, 0);
                let is_empty = |area: &PixelRect| area.width == 0 || area.height == 0;
                assert!(changed.iter().all(is_empty), "{size:?}: {changed:?}");
            }
        }
    }

    /// Большую часть кадра рисуют полосами несколько потоков: текст, скругления и тень на стыках полос
    /// те же, что в кадре, нарисованном целиком.
    #[test]
    fn frame_painted_by_bands_equals_the_whole_one() {
        let size = (700, 501);
        assert!(size.0 * size.1 >= PARALLEL_AREA);
        let fonts = Fonts::new();
        let look = (&DEFAULT_STYLE, &fonts);
        let dialog = |top: i32| {
            let (edges, height) = ((60.0, 640.0), 380);
            let radius = FloatingShape::Dialog.radius_of(
                Rect {
                    left: edges.0,
                    top,
                    width: edges.1 - edges.0,
                    height,
                },
                1.0,
            );
            let texts = (0..height as i32 / 13).map(|row| {
                let text = format!("{row} qЙ|_ код {{}}");
                let line = fonts.lay(Face::Code, &text, Scale::DEFAULT);
                let at = (90.0 + row as f32, top + row * 13);

                text_item(&line, at, (0xddeeff, 0))
            });
            let surface = [
                Item::Shadow {
                    edges,
                    top,
                    height,
                    shape: FloatingShape::Dialog,
                },
                Item::Round {
                    edges,
                    top,
                    height,
                    radius,
                    color: 0x22_2a30,
                },
            ];

            surface.into_iter().chain(texts).collect::<Vec<Item>>()
        };
        let background = Item::Fill {
            edges: (0.0, size.0 as f32),
            top: 0,
            height: size.1,
            color: 0x33_4455,
        };
        let mut raster = FrameRaster::default();
        let mut pixels = vec![1; size.0 * size.1];
        for (age, (top, has_scrim)) in [(20, false), (47, true), (51, true), (33, false)]
            .into_iter()
            .enumerate()
        {
            let scrim = has_scrim.then_some(Item::Scrim(None));
            let items: Vec<Item> = (dialog(10).into_iter())
                .chain(scrim)
                .chain(dialog(top))
                .collect();
            let lists = vec![list_of(std::slice::from_ref(&background)), list_of(&items)];
            raster.redraw(lists.clone(), look, &mut pixels, size, age.min(1));
            assert!(pixels == full_frame(&lists, look, size), "кадр {age}");
        }
    }

    /// Случайные списки меняются понемногу, а буферов пять, и возраст у них разный: кадр по частям в каждом
    /// равен целому, а вне названных изменений равен прошлому.
    #[test]
    fn redrawn_frame_equals_the_whole_one_at_any_age() {
        let (fonts, mut numbers) = (Fonts::new(), Numbers(7));
        let look = (&DEFAULT_STYLE, &fonts);
        let mut raster = FrameRaster::default();
        let mut items: Vec<Item> = (0..12).map(|_| numbers.item(&fonts)).collect();
        let mut buffers = vec![(vec![1; SIZE.0 * SIZE.1], None); 5];
        let mut shown_pixels = vec![2; SIZE.0 * SIZE.1];
        for frame in 0..FRAMES {
            for _ in 0..numbers.number_below(3) {
                let index = numbers.number_below(items.len());
                match numbers.number_below(5) {
                    0 => items.insert(index, numbers.item(&fonts)),
                    1 if items.len() > 4 => _ = items.remove(index),
                    2 => items.swap(index, 0),
                    // Окошко с затемнением под ним - то есть, то нет.
                    3 => match items.iter().position(|it| matches!(it, Item::Scrim(None))) {
                        Some(scrim) if items.len() > 4 => _ = items.remove(scrim),
                        Some(_) => {}
                        None => items.insert(index, Item::Scrim(None)),
                    },
                    _ => items[index] = numbers.item(&fonts),
                }
            }
            // Область с теми же местами внутри время от времени сдвигается.
            let part = PixelRect {
                left: 13 + frame / 7 % 3,
                top: 17 + frame / 11 % 3,
                width: 90,
                height: 70,
            };
            let lists = [
                list_of(&[background(0x33_4455)]),
                list_of(
                    &[
                        &items[..4],
                        &[Item::BeginClip(part, crate::draw::ClipKind::Part)],
                        &items[4..],
                        &[Item::EndClip],
                    ]
                    .concat(),
                ),
            ];
            let count = buffers.len();
            let (pixels, shown_at) = &mut buffers[numbers.number_below(count)];
            let age = shown_at.map_or(0, |shown_at| frame - shown_at);
            let damage = raster.redraw(lists.to_vec(), look, pixels, SIZE, age);
            *shown_at = Some(frame);
            let expected = full_frame(&lists, look, SIZE);
            assert!(*pixels == expected, "кадр {frame}, возраст {age}");
            let is_damaged = |x: usize, y: usize| {
                (damage.iter()).any(|part| {
                    (part.left..part.right()).contains(&x) && (part.top..part.bottom()).contains(&y)
                })
            };
            for (index, (old, new)) in shown_pixels.iter().zip(&expected).enumerate() {
                let (x, y) = (index % SIZE.0, index / SIZE.0);
                assert!(old == new || is_damaged(x, y), "кадр {frame}: {x} {y}");
            }
            shown_pixels = expected;
        }
    }

    /// Прошлый кадр не годится после смены размера, темы и масштаба и после `forget`: буфер прежнего
    /// возраста рисуется целиком. Прежний кадр не меняет ничего.
    #[test]
    fn frame_is_whole_after_a_change_that_lists_do_not_show() {
        let fonts = Fonts::new();
        let icon = Item::Icon {
            icon: Icon::Folder,
            size: Size::S16,
            at: (5.0, 5),
            color: 0xff_ffff,
        };
        let background = Item::Fill {
            edges: (0.0, SIZE.0 as f32),
            top: 0,
            height: 2 * SIZE.1,
            color: 0x33_4455,
        };
        let lists = [list_of(&[background, icon])];
        let mut light = DEFAULT_STYLE.clone();
        light.theme = Theme::LIGHT;
        let mut large = light.clone();
        large.scale.ui = 2.0;
        let narrow = (SIZE.0 / 2, SIZE.1 * 2);
        let mut raster = FrameRaster::default();
        let mut pixels = vec![1; SIZE.0 * SIZE.1];
        assert_eq!(pixels.len(), narrow.0 * narrow.1);
        let steps = [
            (&DEFAULT_STYLE, SIZE),
            (&light, SIZE),
            (&large, SIZE),
            (&large, narrow),
        ];
        for (index, (style, size)) in steps.into_iter().enumerate() {
            let mut redraw = |pixels: &mut Vec<u32>| {
                raster.redraw(lists.to_vec(), (style, &fonts), pixels, size, 1)
            };
            let full_rect = PixelRect {
                width: size.0,
                height: size.1,
                ..PixelRect::default()
            };
            assert_eq!(redraw(&mut pixels), [full_rect], "шаг {index}");
            assert!(
                pixels == full_frame(&lists, (style, &fonts), size),
                "шаг {index}"
            );
            assert_eq!(redraw(&mut pixels), []);
        }
        raster.redraw(lists.to_vec(), (&large, &fonts), &mut pixels, SIZE, 1);
        raster.forget();
        pixels.fill(1);
        raster.redraw(lists.to_vec(), (&large, &fonts), &mut pixels, SIZE, 1);
        assert!(pixels == full_frame(&lists, (&large, &fonts), SIZE));
    }

    /// Окно уменьшилось, а буферу два кадра: место прежнего кадра в новом окне не помещается.
    #[test]
    fn shrunk_window_forgets_the_places_of_the_larger_one() {
        let fonts = Fonts::new();
        let look = (&DEFAULT_STYLE, &fonts);
        let small = (SIZE.0 / 2, SIZE.1 / 2);
        let mut raster = FrameRaster::default();
        let mut pixels = vec![1; SIZE.0 * SIZE.1];
        for color in [1, 2, 3] {
            let lists = vec![list_of(&[background(color)])];
            raster.redraw(lists, look, &mut pixels, SIZE, 2);
        }
        pixels.truncate(small.0 * small.1);
        for color in [4, 5] {
            let lists = vec![list_of(&[background(color)])];
            raster.redraw(lists, look, &mut pixels, small, 2);
            assert!(pixels.iter().all(|pixel| *pixel == color));
        }
    }

    /// Окошко закрывает затемнение без выреза так же, как затемнение с вырезом: на его краях нет
    /// лишней тени.
    #[test]
    fn dialog_hides_the_dimmed_points_under_it() {
        let fonts = Fonts::new();
        for theme in [Theme::DARK, Theme::LIGHT] {
            for scale in [1.0, 1.25, 1.5, 2.0] {
                for left in [40.0, 40.3, 40.5, 40.9] {
                    let mut style = DEFAULT_STYLE.clone();
                    (style.theme, style.scale.ui) = (theme, scale);
                    let rect = Rect {
                        left,
                        top: 30,
                        width: 70.6,
                        height: 50,
                    };
                    let frame = |hole| {
                        let mut list = DrawList::default();
                        list.push(background(0xc0_8040));
                        list.push(Item::Scrim(hole));
                        let mut painter = Painter {
                            out: &mut list,
                            style: &style,
                            fonts: &fonts,
                        };
                        painter.float(rect, FloatingShape::Dialog);

                        full_frame(&[Arc::new(list)], (&style, &fonts), SIZE)
                    };
                    let with_hole = frame(Some((rect, FloatingShape::Dialog)));
                    assert!(frame(None) == with_hole, "{scale} {left}");
                }
            }
        }
    }

    /// Закрытое не рисуется, а вокруг него каждая точка рисуется один раз.
    #[test]
    fn covered_parts_are_skipped() {
        let mut numbers = Numbers(3);
        let mut rect = |limit: usize| PixelRect {
            left: numbers.number_below(10),
            top: numbers.number_below(10),
            width: numbers.number_below(limit),
            height: numbers.number_below(limit),
        };
        let contains = |rect: &PixelRect, x: usize, y: usize| {
            (rect.left..rect.right()).contains(&x) && (rect.top..rect.bottom()).contains(&y)
        };
        for _ in 0..FRAMES {
            let (outer_rect, covers) = (rect(20), [rect(12), rect(12), rect(6)]);
            let parts = visible_parts(outer_rect, covers.into_iter());
            for (x, y) in (0..40).flat_map(|x| (0..40).map(move |y| (x, y))) {
                let is_covered = covers.iter().any(|cover| contains(cover, x, y));
                let count = (parts.iter()).filter(|part| contains(part, x, y)).count();
                let is_visible = contains(&outer_rect, x, y) && !is_covered;
                assert_eq!(
                    count,
                    usize::from(is_visible),
                    "{outer_rect:?} {covers:?} {x} {y}"
                );
            }
        }
    }

    /// Точки картинки собраны заново, но те же самые: место на экране не перерисовывается.
    #[test]
    fn picture_with_the_same_pixels_is_not_redrawn() {
        let fonts = Fonts::new();
        let picture = |color: u32| Item::Picture {
            pixels: vec![color; 15].into(),
            width: 5,
            at: (10, 10),
        };
        let (mut raster, mut pixels) = (FrameRaster::default(), vec![0; SIZE.0 * SIZE.1]);
        let mut redraw = |color| {
            let lists = vec![list_of(&[background(1), picture(color)])];

            raster.redraw(lists, (&DEFAULT_STYLE, &fonts), &mut pixels, SIZE, 1)
        };
        let color = 0xff12_3456;
        redraw(color);
        assert_eq!(redraw(color), []);
        assert_eq!(redraw(color + 1).len(), 1);
    }

    /// Уменьшенная картинка не мешает рисовать полосами те части кадра, где её нет.
    #[test]
    fn scaled_picture_counts_only_where_it_is_drawn() {
        let picture = Arc::new(crate::picture::Picture {
            width: 1,
            height: 1,
            pixels: vec![0],
            frames: Vec::new(),
        });
        let list = list_of(&[Item::ScaledPicture {
            picture,
            size: (20, 20),
            at: (10, 10),
        }]);
        let items: Vec<PlacedItem> = placed_items([&*list], &DEFAULT_STYLE, SIZE);
        let part = |top| PixelRect {
            left: 0,
            top,
            width: SIZE.0,
            height: 20,
        };
        assert!(has_scaled_picture(&items, part(20)));
        assert!(!has_scaled_picture(&items, part(40)));
    }
}
