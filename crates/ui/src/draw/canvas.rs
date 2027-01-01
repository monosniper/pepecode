//! Холст кадра: рисует в точки области прямоугольники, скругления, дуги, картинки, тени и волну.

use std::ops::Range;

use crate::draw::PixelRect;

/// Область кадра, в которую рисуют: координаты отсчитываются от её левого верхнего угла,
/// за её края рисунок не выходит. Точки вне `clip` остаются прежними, а остальные от `clip` не
/// зависят: кадр, нарисованный по частям, равен нарисованному целиком.
pub struct Canvas<'a> {
    pixels: &'a mut [u32],
    /// Ширина кадра.
    stride: usize,
    /// Строка кадра, с которой начинаются `pixels`.
    first_row: usize,
    pub(crate) rect: PixelRect,
    /// Часть кадра, в которой меняются точки; лежит внутри `rect`.
    clip: PixelRect,
}

impl<'a> Canvas<'a> {
    /// `pixels` - кадр шириной `stride` в формате 0x00RRGGBB; `rect` лежит внутри него.
    pub fn new(pixels: &'a mut [u32], stride: usize, rect: PixelRect) -> Self {
        debug_assert!(rect.left + rect.width <= stride);
        debug_assert!((rect.top + rect.height) * stride <= pixels.len());
        Self {
            pixels,
            stride,
            first_row: 0,
            rect,
            clip: rect,
        }
    }

    /// Холст области `rect` для части кадра: в `pixels` лежат только строки прямоугольника `band`,
    /// и меняются точки только в нём.
    pub(crate) fn of_band(
        pixels: &'a mut [u32],
        stride: usize,
        rect: PixelRect,
        band: PixelRect,
    ) -> Self {
        debug_assert!(band.height * stride <= pixels.len());
        Self {
            pixels,
            stride,
            first_row: band.top,
            rect,
            clip: rect.intersection(band),
        }
    }

    /// Тот же холст, на котором меняются только точки прямоугольника кадра `clip`.
    pub(crate) fn clipped(self, clip: PixelRect) -> Self {
        let clip = self.clip.intersection(clip);

        Self { clip, ..self }
    }

    /// Записывает заливку или растр (`is_picture`) в список нарисованного; в обычной сборке ничего
    /// не делает.
    #[cfg_attr(not(any(test, feature = "drawn")), allow(unused_variables))]
    fn log_shape(
        &self,
        is_picture: bool,
        (left, right): (f32, f32),
        top: i32,
        height: usize,
        color: u32,
    ) {
        #[cfg(any(test, feature = "drawn"))]
        {
            use crate::draw::draw_log::{Kind, log_drawn};
            let bounds = (left, top as f32, right, top as f32 + height as f32);
            let kind = if is_picture {
                Kind::Picture
            } else {
                Kind::Rect
            };
            log_drawn(kind, self.rect, bounds, color);
        }
    }

    fn log_fill(&self, edges: (f32, f32), top: i32, height: usize, color: u32) {
        self.log_shape(false, edges, top, height, color);
    }

    /// Строки области из `rows`, в которых меняются точки.
    pub(crate) fn rows(&self, rows: Range<i32>) -> Range<usize> {
        let start = rows.start.max(0) as usize;

        overlap(
            start..rows.end.max(0) as usize,
            self.clip.top - self.rect.top..self.clip.bottom() - self.rect.top,
        )
    }

    /// Столбцы области из `columns`, в которых меняются точки.
    pub(crate) fn columns(&self, columns: Range<usize>) -> Range<usize> {
        let left = self.rect.left;

        overlap(columns, self.clip.left - left..self.clip.right() - left)
    }

    /// Точки строки `y` области в столбцах `columns`. То и другое - из `rows` и `columns`: там, где
    /// точки не меняются, строк холст не отдаёт.
    pub(crate) fn row(&mut self, y: usize, columns: Range<usize>) -> &mut [u32] {
        let start = (self.rect.top + y - self.first_row) * self.stride + self.rect.left;

        &mut self.pixels[start + columns.start..start + columns.end]
    }

    /// Копирует первые `rows` строк картинки `pixels` шириной `width` так, что её левый верхний
    /// угол встаёт в `left`, `top`; что не попало в область, отрезается.
    pub(crate) fn blit(
        &mut self,
        (pixels, width): (&[u32], usize),
        rows: usize,
        left: usize,
        top: i64,
    ) {
        let edges = (left as f32, (left + width) as f32);
        self.log_shape(true, edges, top as i32, rows, 0);
        let columns = self.columns(left..left + width);
        if columns.is_empty() {
            return;
        }
        let rows = rows.min(pixels.len() / width);
        for y in self.rows(top as i32..top as i32 + rows as i32) {
            let source = &pixels[(y as i64 - top) as usize * width..][..width];
            let source = &source[columns.start - left..columns.end - left];
            self.row(y, columns.clone()).copy_from_slice(source);
        }
    }

    /// Закрашивает колонки от `left` до `right` полосы цветом `color` с непрозрачностью `alpha` из
    /// 255.
    pub(crate) fn fill_alpha(
        &mut self,
        (left, right): (usize, usize),
        (top, height): (usize, usize),
        color: u32,
        alpha: u32,
    ) {
        let columns = self.columns(left..right);
        for y in self.rows(top as i32..(top + height) as i32) {
            shade(self.row(y, columns.clone()), color, alpha);
        }
    }

    /// Закрашивает прямоугольник с полукруглыми концами по длинной стороне цветом `color` с
    /// непрозрачностью `alpha` из 255.
    pub(crate) fn pill(
        &mut self,
        (left, right): (usize, usize),
        (top, height): (usize, usize),
        color: u32,
        alpha: u32,
    ) {
        let bottom = top + height;
        let radius = (right - left).min(height) as f32 / 2.0;
        // Насколько центр пикселя ближе к краю, чем центр скругления.
        let beyond_center = |from_start: usize, from_end: usize| {
            (radius - (from_start.min(from_end) as f32 + 0.5)).max(0.0)
        };
        let columns = self.columns(left..right);
        for y in self.rows(top as i32..bottom as i32) {
            let dy = beyond_center(y - top, bottom - 1 - y);
            let pixels = self.row(y, columns.clone());
            for (column, pixel) in columns.clone().zip(pixels) {
                let dx = beyond_center(column - left, right - 1 - column);
                // Какая доля пикселя лежит внутри скругления: край сглажен на ширину пикселя.
                let coverage = (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
                *pixel = blend(*pixel, color, (alpha * (coverage * 256.0) as u32) >> 8);
            }
        }
    }

    /// Рисует картинку 0xAARRGGBB шириной `width` левым верхним углом в (`left`, `top`).
    pub(crate) fn draw_image(
        &mut self,
        (pixels, width): (&[u32], usize),
        (left, top): (usize, i32),
    ) {
        let columns = self.columns(left..left + width);
        if columns.is_empty() {
            return;
        }
        let height = pixels.len() / width;
        for y in self.rows(top..top + height as i32) {
            let source = &pixels[(y as i32 - top) as usize * width..][..width];
            let source = &source[columns.start - left..columns.end - left];
            for (target, &pixel) in self.row(y, columns.clone()).iter_mut().zip(source) {
                *target = blend(*target, pixel & 0xff_ffff, pixel >> 24);
            }
        }
    }

    /// Закрашивает колонки от `left` до `right` в полосе с верхом `top` и высотой `height`.
    pub(crate) fn fill(&mut self, left: f32, right: f32, top: i32, height: usize, color: u32) {
        self.log_fill((left.round(), right.round()), top, height, color);
        let pixel_column = |x: f32| (x.round().max(0.0) as usize).min(self.rect.width);
        let columns = self.columns(pixel_column(left)..pixel_column(right));
        for y in self.rows(top..top + height as i32) {
            self.row(y, columns.clone()).fill(color);
        }
    }

    /// Закрашивает прямоугольник со скруглёнными углами радиуса `radius`; край сглажен
    /// на ширину пикселя.
    pub(crate) fn round(
        &mut self,
        (left, right): (f32, f32),
        top: i32,
        height: usize,
        radius: f32,
        color: u32,
    ) {
        self.log_fill((left, right), top, height, color);
        let radius = radius.min((right - left) / 2.0).min(height as f32 / 2.0);
        let (first, last) = (
            left.floor().max(0.0) as usize,
            (right.ceil() as usize).min(self.rect.width),
        );
        let bottom = top as f32 + height as f32;
        let columns = self.columns(first..last);
        for y in self.rows(top..top + height as i32) {
            let center_y = y as f32 + 0.5;
            let dy = (top as f32 + radius - center_y)
                .max(center_y - (bottom - radius))
                .max(0.0);
            // Столбцы, покрытые целиком: их середина не дальше `radius - 0.5` от центра скругления.
            // Они закрашиваются без смешения.
            let reach_squared = (radius - 0.5).powi(2) - dy * dy;
            let solid_columns = (reach_squared >= 0.0).then(|| {
                let half_width = reach_squared.sqrt();
                let solid_start =
                    (left + radius - half_width - 0.5).ceil().max(first as f32) as usize;
                // Если фигура стоит у правого края холста, сплошная часть начинается не дальше
                // края.
                let solid_start = solid_start.min(last);
                let solid_end = (right - radius + half_width + 0.5).floor().max(0.0) as usize;
                (solid_start, solid_end.min(last).max(solid_start))
            });
            let pixels = self.row(y, columns.clone());
            let clamp = |column: usize| column.clamp(columns.start, columns.end);
            let (solid_start, solid_end) = solid_columns.unwrap_or((last, last));
            let (solid_start, solid_end) = (clamp(solid_start), clamp(solid_end));
            for column in (columns.start..solid_start).chain(solid_end..columns.end) {
                let pixel = &mut pixels[column - columns.start];
                let center_x = column as f32 + 0.5;
                let dx = (left + radius - center_x)
                    .max(center_x - (right - radius))
                    .max(0.0);
                let coverage = (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
                *pixel = blend(*pixel, color, (coverage * 255.0) as u32);
            }
            pixels[solid_start - columns.start..solid_end - columns.start].fill(color);
        }
    }

    /// Закрашивает цветом `color` часть квадрата вне круга. Квадрат стоит на точке `center`, его
    /// сторона `radius` направлена в сторону `corner_direction` (знаки по осям), а круг радиуса
    /// `radius` проведён вокруг той же точки. Так рисуются скруглённый угол снаружи и вогнутый угол
    /// изнутри; край сглажен на ширину пикселя.
    pub(crate) fn fillet(
        &mut self,
        center: (f32, f32),
        radius: f32,
        corner_direction: (f32, f32),
        color: u32,
    ) {
        let (x, y) = center;
        let (corner_x, corner_y) = (
            x + corner_direction.0 * radius,
            y + corner_direction.1 * radius,
        );
        let first = x.min(corner_x).floor().max(0.0) as usize;
        let last = (x.max(corner_x).ceil().max(0.0) as usize).min(self.rect.width);
        let columns = self.columns(first..last);
        for row in self.rows(y.min(corner_y).floor() as i32..y.max(corner_y).ceil() as i32) {
            let pixels = self.row(row, columns.clone());
            let dy = row as f32 + 0.5 - y;
            for (column, pixel) in columns.clone().zip(pixels) {
                let dx = column as f32 + 0.5 - x;
                let coverage = (dx.hypot(dy) - radius + 0.5).clamp(0.0, 1.0);
                *pixel = blend(*pixel, color, (coverage * 255.0) as u32);
            }
        }
    }
}

/// Общая часть отрезков; у отрезков, которые не пересекаются, - пустой в нуле.
fn overlap(a: Range<usize>, b: Range<usize>) -> Range<usize> {
    let common = a.start.max(b.start)..a.end.min(b.end);
    if common.is_empty() { 0..0 } else { common }
}

/// Скруглённый прямоугольник: левый и правый край, верх, высота, радиус.
pub(crate) type Shape = ((f32, f32), i32, usize, f32);

/// Маска тени. Считается один раз для вида окошка, а накладывается в каждом кадре. Дальше размытия и
/// скруглений от краёв прямоугольника тень вдоль них не меняется, поэтому маска посчитана для
/// небольшого прямоугольника (`compact_size`), а под большой растягивается в середине.
#[derive(Default)]
pub(crate) struct ShadowMask {
    /// Размер прямоугольника, для которого посчитана маска.
    size: (f32, usize),
    /// Первая строка и столбцы, между которыми лежит маска.
    top: i32,
    columns: (i32, i32),
    /// Номер строки, которая повторяется при растягивании.
    middle_row: usize,
    rows: Vec<MaskRow>,
}

/// Степени затемнения строки от 0 до 255: у левого края маски, у правого и между ними.
#[derive(Default)]
struct MaskRow {
    left: Vec<u8>,
    middle: u8,
    right: Vec<u8>,
}

/// Насколько далеко от краёв прямоугольника со скруглением `radius` меняется размытие теней
/// `shadows` и насколько тени сдвинуты вниз.
fn shadow_depth(radius: f32, shadows: &[(f32, f32, u32)]) -> (f32, f32) {
    let max_blur = shadows.iter().map(|shadow| shadow.1).fold(0.0, f32::max);
    let max_offset = shadows.iter().map(|shadow| shadow.0).fold(0.0, f32::max);

    (radius.max(max_blur) + 1.0, max_offset)
}

impl ShadowMask {
    /// Размер прямоугольника, маска которого годится прямоугольнику размера `size`: большой
    /// уменьшается на целое число точек, пока в середине остаётся место для растягивания.
    pub(crate) fn compact_size(
        (width, height): (f32, usize),
        radius: f32,
        shadows: &[(f32, f32, u32)],
    ) -> (f32, usize) {
        let (inner_depth, max_offset) = shadow_depth(radius, shadows);
        let min_width = 2.0 * inner_depth.ceil() + 4.0;
        let min_height = (min_width + max_offset.ceil()) as usize;

        (
            width - (width - min_width).floor().max(0.0),
            height.min(min_height),
        )
    }

    /// Считает тени под скруглённым прямоугольником `shape`. У каждой тени - сдвиг вниз, размытие в
    /// обе стороны от края и непрозрачность у края. Под самим прямоугольником маска пуста: его
    /// закроет то, что отбрасывает тень.
    pub(crate) fn new(shape: Shape, shadows: &[(f32, f32, u32)]) -> Self {
        let ((left, right), top, height, radius) = shape;
        let bottom = top as f32 + height as f32;
        let caster = RoundedRect::new((left, right), (top as f32, bottom), radius);
        let blurred_rects: Vec<(RoundedRect, f32, f32)> = (shadows.iter())
            .map(|&(offset, blur, alpha)| {
                let shadow_rect = RoundedRect::new(
                    (left, right),
                    (top as f32 + offset, bottom + offset),
                    radius,
                );
                (shadow_rect, blur.max(1.0), alpha as f32 / 255.0)
            })
            .collect();
        let farthest_edge = |choose: fn(f32, f32) -> f32, edge: f32, direction: f32| {
            (shadows.iter()).fold(edge, |farthest, &(offset, blur, _)| {
                choose(
                    farthest,
                    edge + offset * direction.max(0.0) + direction * blur,
                )
            })
        };
        let (first, last) = (
            farthest_edge(f32::min, top as f32, -1.0).floor(),
            farthest_edge(f32::max, bottom, 1.0).ceil(),
        );
        let max_blur = shadows.iter().map(|shadow| shadow.1).fold(0.0, f32::max);
        let (left_column, right_column) = (
            (left - max_blur).floor() as i32,
            (right + max_blur).ceil() as i32,
        );
        // Дальше `inner_depth` от левого и правого края тень в строке не меняется, а дальше
        // `inner_depth` от верхнего и нижнего все строки одинаковы.
        let (inner_depth, max_offset) = shadow_depth(radius, shadows);
        let inner_columns =
            (left + inner_depth).ceil() as i32..(right - inner_depth).floor() as i32;
        let middle_y = (top as f32 + max_offset + inner_depth).ceil() as i32;
        let rows = (first as i32..last as i32).map(|y| {
            let center_y = y as f32 + 0.5;
            let alpha_at = |x: i32| {
                let point = (x as f32 + 0.5, center_y);
                if caster.distance(point) < -1.0 {
                    return 0;
                }
                let transparency =
                    blurred_rects
                        .iter()
                        .fold(1.0, |transparency, (shadow_rect, blur, alpha)| {
                            let ramp =
                                (0.5 - shadow_rect.distance(point) / (2.0 * blur)).clamp(0.0, 1.0);
                            transparency * (1.0 - alpha * ramp * ramp * (3.0 - 2.0 * ramp))
                        });
                ((1.0 - transparency) * 255.0) as u8
            };
            // Столбцы, целиком закрытые самим прямоугольником, пропускаются.
            let covered = caster
                .edges_at(center_y)
                .map(|(left, right)| ((left + 1.0).ceil() as i32, (right - 1.0).floor() as i32));
            let (left_end, right_start, middle) = match covered {
                Some((covered_start, covered_end)) if covered_start < covered_end => {
                    (covered_start, covered_end, 0)
                }
                _ if inner_columns.is_empty() => (right_column, right_column, 0),
                _ => (
                    inner_columns.start,
                    inner_columns.end,
                    alpha_at(inner_columns.start),
                ),
            };

            MaskRow {
                left: (left_column..left_end).map(alpha_at).collect(),
                middle,
                right: (right_start..right_column).map(alpha_at).collect(),
            }
        });

        Self {
            size: (right - left, height),
            top: first as i32,
            columns: (left_column, right_column),
            middle_row: (middle_y - first as i32) as usize,
            rows: rows.collect(),
        }
    }

    /// Накладывает маску под прямоугольник размера `size` на холст цветом `color`, сдвинув её на
    /// `(dx, dy)`.
    pub(crate) fn apply(
        &self,
        canvas: &mut Canvas,
        color: u32,
        (dx, dy): (i32, i32),
        size: (f32, usize),
    ) {
        let extra_columns = (size.0 - self.size.0).round() as i32;
        let extra_rows = size.1.saturating_sub(self.size.1);
        let (left, right) = (self.columns.0 + dx, self.columns.1 + dx + extra_columns);
        let top = self.top + dy;
        let columns = canvas.columns(left.max(0) as usize..right.max(0) as usize);
        let first_column = columns.start as i32;
        for y in canvas.rows(top..top + (self.rows.len() + extra_rows) as i32) {
            let index = (y as i32 - top) as usize;
            let index = match index <= self.middle_row {
                true => index,
                false => (index.saturating_sub(extra_rows)).max(self.middle_row),
            };
            let row = &self.rows[index];
            let middle_start = left + row.left.len() as i32;
            let right_start = right - row.right.len() as i32;
            let pixels = canvas.row(y, columns.clone());
            let width = pixels.len() as i32;
            let in_row = |column: i32| (column - first_column).clamp(0, width) as usize;
            let (left_end, middle_end) = (in_row(middle_start), in_row(right_start));
            let (left_pixels, rest) = pixels.split_at_mut(left_end);
            let (middle_pixels, right_pixels) = rest.split_at_mut(middle_end - left_end);
            // Сколько точек края маски осталось левее столбцов, в которых меняются точки.
            let skipped = |alphas: &[u8], start: i32| {
                (first_column - start).clamp(0, alphas.len() as i32) as usize
            };
            let left_alphas = &row.left[skipped(&row.left, left)..][..left_pixels.len()];
            shade_by(left_pixels, color, left_alphas);
            if row.middle > 0 {
                shade(middle_pixels, color, u32::from(row.middle));
            }
            let right_alphas = &row.right[skipped(&row.right, right_start)..][..right_pixels.len()];
            shade_by(right_pixels, color, right_alphas);
        }
    }
}

impl Canvas<'_> {
    /// Рисует дугу кольца с центром в (`x`, `y`): `radius` - до середины черты, `thickness` - её
    /// толщина. Дуга начинается от доли оборота `from` (ноль - верх, по часовой стрелке) и занимает
    /// долю `sweep`. Края вдоль черты сглажены, торцы - нет.
    pub(crate) fn ring(
        &mut self,
        (x, y): (f32, f32),
        (radius, thickness): (f32, f32),
        (from, sweep): (f32, f32),
        color: u32,
    ) {
        // Иначе у пустой дуги закрасится точка, которая стоит ровно в её начале.
        if sweep <= 0.0 {
            return;
        }
        let outer_radius = radius + thickness;
        let rows = (y - outer_radius).floor() as i32..(y + outer_radius).ceil() as i32;
        let (left, right) = (
            (x - outer_radius).floor().max(0.0) as usize,
            (x + outer_radius).ceil().max(0.0) as usize,
        );
        let columns = self.columns(left..right);
        for row in self.rows(rows) {
            let pixels = self.row(row, columns.clone());
            let dy = row as f32 + 0.5 - y;
            for (column, pixel) in columns.clone().zip(pixels) {
                let dx = column as f32 + 0.5 - x;
                let coverage = (thickness / 2.0 - ((dx * dx + dy * dy).sqrt() - radius).abs()
                    + 0.5)
                    .clamp(0.0, 1.0);
                let turn = || dx.atan2(-dy) / std::f32::consts::TAU;
                if coverage > 0.0 && (turn() - from).rem_euclid(1.0) <= sweep {
                    *pixel = blend(*pixel, color, (coverage * 255.0) as u32);
                }
            }
        }
    }

    /// Затемняет всю область цветом `color` с непрозрачностью `alpha`, кроме скруглённого
    /// прямоугольника `hole`. Край выреза сглажен.
    pub(crate) fn scrim(&mut self, (color, alpha): (u32, u32), hole: Option<Shape>) {
        let hole = hole.map(|((left, right), top, height, radius)| {
            RoundedRect::new(
                (left, right),
                (top as f32, top as f32 + height as f32),
                radius,
            )
        });
        let columns = self.columns(0..self.rect.width);
        for y in self.rows(0..self.rect.height as i32) {
            let center_y = y as f32 + 0.5;
            // Сглаживать нужно только точки не дальше половины пикселя от края выреза. У пологой
            // части скругления таких в строке много.
            let outer_edges =
                hole.and_then(|hole| Some((hole, hole.grown(0.5).edges_at(center_y)?)));
            let row = self.row(y, columns.clone());
            let Some((hole, (outer_left, outer_right))) = outer_edges else {
                shade(row, color, alpha);
                continue;
            };
            let outside = (
                outer_left.floor().max(0.0) as usize,
                outer_right.ceil().max(0.0) as usize,
            );
            let inner_edges = hole.grown(-0.5).edges_at(center_y);
            let inside = inner_edges.map_or((outside.1, outside.1), |(left, right)| {
                (
                    left.ceil().max(0.0) as usize,
                    right.floor().max(0.0) as usize,
                )
            });
            let in_row = |column: usize| column.clamp(columns.start, columns.end) - columns.start;
            let (outside_start, outside_end) = (in_row(outside.0), in_row(outside.1));
            let edges = [
                outside_start..in_row(inside.0).clamp(outside_start, outside_end),
                in_row(inside.1.max(inside.0)).clamp(outside_start, outside_end)..outside_end,
            ];
            shade(&mut row[..outside_start], color, alpha);
            shade(&mut row[outside_end..], color, alpha);
            for x in edges.into_iter().flatten() {
                let center = ((columns.start + x) as f32 + 0.5, center_y);
                let coverage = (0.5 - hole.distance(center)).clamp(0.0, 1.0);
                row[x] = blend(row[x], color, ((1.0 - coverage) * alpha as f32) as u32);
            }
        }
    }
}

/// Скруглённый прямоугольник. Умеет считать расстояние от точки до своего края, отрицательное
/// внутри.
#[derive(Clone, Copy)]
struct RoundedRect {
    center: (f32, f32),
    half_size: (f32, f32),
    radius: f32,
}

impl RoundedRect {
    fn new((left, right): (f32, f32), (top, bottom): (f32, f32), radius: f32) -> Self {
        let half_size = ((right - left) / 2.0, (bottom - top) / 2.0);

        Self {
            center: ((left + right) / 2.0, (top + bottom) / 2.0),
            radius: radius.min(half_size.0).min(half_size.1).max(0.0),
            half_size,
        }
    }

    /// Прямоугольник, края которого отодвинуты наружу на `distance`, а при отрицательном - внутрь.
    fn grown(self, distance: f32) -> Self {
        let (half_width, half_height) = self.half_size;

        Self {
            half_size: (half_width + distance, half_height + distance),
            radius: (self.radius + distance).max(0.0),
            ..self
        }
    }

    /// Левый и правый край прямоугольника на высоте `y`; `None` - он туда не доходит.
    fn edges_at(&self, y: f32) -> Option<(f32, f32)> {
        let corner_y = (y - self.center.1).abs() - (self.half_size.1 - self.radius);
        if corner_y > self.radius {
            return None;
        }
        let inset = match corner_y > 0.0 {
            true => {
                self.radius
                    - (self.radius * self.radius - corner_y * corner_y)
                        .max(0.0)
                        .sqrt()
            }
            false => 0.0,
        };

        Some((
            self.center.0 - self.half_size.0 + inset,
            self.center.0 + self.half_size.0 - inset,
        ))
    }

    fn distance(&self, (x, y): (f32, f32)) -> f32 {
        let corner_x = (x - self.center.0).abs() - (self.half_size.0 - self.radius);
        let corner_y = (y - self.center.1).abs() - (self.half_size.1 - self.radius);

        corner_x.max(0.0).hypot(corner_y.max(0.0)) + corner_x.max(corner_y).min(0.0) - self.radius
    }
}

/// Закрашивает точки `pixels` цветом `color` с непрозрачностью `alpha` из 255.
fn shade(pixels: &mut [u32], color: u32, alpha: u32) {
    for pixel in pixels {
        *pixel = blend(*pixel, color, alpha);
    }
}

/// Закрашивает точки `pixels` цветом `color`, каждую со своей непрозрачностью из `alphas`: их столько
/// же, сколько точек. Считает то же, что `blend`, но блоками: каналы лежат в 16-битных числах, и
/// компилятор обрабатывает блок векторно.
fn shade_by(pixels: &mut [u32], color: u32, alphas: &[u8]) {
    const BLOCK: usize = 16;
    type Channels = [u16; 2 * BLOCK];
    fn split(values: [u32; BLOCK]) -> Channels {
        let mut channels = [0; 2 * BLOCK];
        for (index, value) in values.into_iter().enumerate() {
            channels[2 * index] = value as u16;
            channels[2 * index + 1] = (value >> 16) as u16;
        }

        channels
    }
    debug_assert_eq!(pixels.len(), alphas.len());
    let (pixel_blocks, last_pixels) = pixels.as_chunks_mut::<BLOCK>();
    let (alpha_blocks, last_alphas) = alphas.as_chunks::<BLOCK>();
    let mask = 0xff00ff;
    let foreground = [color, color >> 8].map(|color| split([color & mask; BLOCK]));
    for (pixels, alphas) in pixel_blocks.iter_mut().zip(alpha_blocks) {
        let weights = split(alphas.map(|alpha| {
            let weight = u32::from(alpha) + u32::from(alpha >> 7);

            weight | weight << 16
        }));
        let mix = |background: Channels, foreground: &Channels| {
            let mut mixed = [0; 2 * BLOCK];
            for (index, mixed) in mixed.iter_mut().enumerate() {
                let weight = weights[index];
                *mixed = (background[index] * (256 - weight) + foreground[index] * weight) >> 8;
            }

            mixed
        };
        let red_blue = mix(split(pixels.map(|pixel| pixel & mask)), &foreground[0]);
        let green = mix(
            split(pixels.map(|pixel| (pixel >> 8) & mask)),
            &foreground[1],
        );
        let join = |channels: &Channels, index: usize| {
            u32::from(channels[2 * index]) | u32::from(channels[2 * index + 1]) << 16
        };
        for (index, pixel) in pixels.iter_mut().enumerate() {
            *pixel = join(&red_blue, index) | join(&green, index) << 8;
        }
    }
    for (pixel, &alpha) in last_pixels.iter_mut().zip(last_alphas) {
        *pixel = blend(*pixel, color, u32::from(alpha));
    }
}

/// Смешивает цвета 0x00RRGGBB: при `alpha` 0 получается `background`, при 255 - `foreground`.
pub fn blend(background: u32, foreground: u32, alpha: u32) -> u32 {
    debug_assert!(alpha <= 255);
    // Вес переводится в 0..=256, чтобы делить сдвигом. Красный и синий считаются одним умножением.
    let alpha = alpha + (alpha >> 7);
    let mix_channels = |mask: u32| {
        (((background & mask) * (256 - alpha) + (foreground & mask) * alpha) >> 8) & mask
    };

    mix_channels(0xff00ff) | mix_channels(0x00ff00)
}

/// Размах зигзага, он же половина его периода, и толщина волнистой черты при масштабе `scale`.
fn squiggle_size(scale: f32) -> (i32, usize) {
    (
        (2.0 * scale).round().max(2.0) as i32,
        scale.round().max(1.0) as usize,
    )
}

/// На сколько строк волнистая черта поднимается над своим нижним краем.
pub(crate) fn squiggle_height(scale: f32) -> i32 {
    let (height, thickness) = squiggle_size(scale);

    height + thickness as i32
}

/// Рисует волнистую черту от `left` до `right` над нижним краем строки `bottom`. Это зигзаг: каждый
/// столбец сдвинут на пиксель, и за половину периода черта проходит `height` вверх или вниз.
pub(crate) fn squiggle(
    canvas: &mut Canvas,
    left: f32,
    right: f32,
    bottom: i32,
    scale: f32,
    color: u32,
) {
    let (height, thickness) = squiggle_size(scale);
    let (left, right) = (left.round() as i32, right.round() as i32);
    let columns = canvas.columns(left.max(0) as usize..right.max(0) as usize);
    for x in columns.start as i32..columns.end as i32 {
        let phase = (x - left) % (2 * height);
        let offset = if phase < height {
            phase
        } else {
            2 * height - phase
        };
        let y = bottom - thickness as i32 - offset;
        canvas.fill(x as f32, x as f32 + 1.0, y, thickness, color);
    }
}

#[cfg(test)]
pub(super) mod tests {

    use super::*;

    /// Холст на весь кадр шириной `width`.
    pub(crate) fn whole_canvas(pixels: &mut [u32], width: usize) -> Canvas<'_> {
        let height = pixels.len() / width;
        let rect = PixelRect {
            left: 0,
            top: 0,
            width,
            height,
        };

        Canvas::new(pixels, width, rect)
    }

    const BACKGROUND: u32 = crate::theme::Theme::DARK.background;
    const TEXT: u32 = crate::theme::Theme::DARK.text;

    #[test]
    fn rounded_shape_fills_its_middle_and_leaves_its_corners() {
        let mut pixels = vec![0u32; 40 * 20];
        let rect = PixelRect {
            left: 0,
            top: 0,
            width: 40,
            height: 20,
        };
        Canvas::new(&mut pixels, 40, rect).round((4.0, 36.0), 2, 16, 8.0, 0xffffff);
        let pixel_at = |x: usize, y: usize| pixels[y * 40 + x];

        assert_eq!(
            (pixel_at(20, 10), pixel_at(5, 10), pixel_at(34, 10)),
            (0xffffff, 0xffffff, 0xffffff)
        );
        assert_eq!(
            (
                pixel_at(4, 2),
                pixel_at(35, 17),
                pixel_at(3, 10),
                pixel_at(20, 1)
            ),
            (0, 0, 0, 0)
        );
        // Край сглажен, поэтому на дуге есть полутон.
        assert!((0..40).any(|x| !matches!(pixel_at(x, 3), 0 | 0xffffff)));
    }

    #[test]
    fn rounded_shape_past_the_right_edge_is_clipped() {
        let mut pixels = vec![0u32; 40 * 20];
        let rect = PixelRect {
            left: 0,
            top: 0,
            width: 40,
            height: 20,
        };
        let mut canvas = Canvas::new(&mut pixels, 40, rect);
        // Левый край фигуры - у правого края холста, ровно на нём и за ним.
        for left in [37.3, 39.5, 40.0, 40.7] {
            canvas.round((left, left + 30.0), 2, 16, 4.0, 0xffffff);
        }

        assert_eq!(pixels[10 * 40 + 38], 0xffffff);
    }

    /// Затемнение у краёв холста, за ними и у окошка, которое меньше своих скруглений, совпадает с
    /// формулой, посчитанной в каждой точке отдельно.
    #[test]
    fn scrim_covers_every_point_once() {
        let (width, height, alpha) = (40, 30, 140);
        for (edges, top, rect_height, radius) in [
            ((8.0, 30.0), 5, 18, 6.0),
            ((8.4, 29.7), 5, 18, 6.0),
            ((-5.0, 12.0), -4, 20, 6.0),
            ((30.0, 55.0), 20, 25, 6.0),
            ((-5.0, 60.0), 3, 9, 4.0),
            ((15.0, 17.0), 5, 12, 1.0),
            ((15.3, 16.1), 5, 12, 0.4),
            ((50.0, 60.0), 5, 12, 4.0),
            ((2.0, 38.0), 2, 26, 13.0),
        ] {
            let mut pixels = vec![0xc08040; width * height];
            whole_canvas(&mut pixels, width)
                .scrim((0, alpha), Some((edges, top, rect_height, radius)));
            let hole =
                RoundedRect::new(edges, (top as f32, top as f32 + rect_height as f32), radius);
            for (index, pixel) in pixels.into_iter().enumerate() {
                let (x, center_y) = (index % width, (index / width) as f32 + 0.5);
                let coverage = (0.5 - hole.distance((x as f32 + 0.5, center_y))).clamp(0.0, 1.0);
                let expected = blend(0xc08040, 0, ((1.0 - coverage) * alpha as f32) as u32);
                assert_eq!(pixel, expected, "{edges:?} {x} {center_y}");
            }
        }
    }

    /// Маска небольшого прямоугольника, растянутая под большой, совпадает с расчётом каждой точки.
    #[test]
    fn shadow_mask_equals_the_point_by_point_one() {
        for (left, width, height, radius, scale) in [
            (0.0, 300.0, 240, 8.0, 1.0),
            (0.3, 301.4, 200, 6.0, 1.5),
            (0.0, 90.0, 70, 8.0, 1.0),
            (0.0, 30.0, 300, 15.0, 1.0),
            (0.3, 260.7, 20, 10.0, 1.0),
        ] {
            let edges = (left, left + width);
            let shadows = [
                (16.0 * scale, 40.0 * scale, 0x8c),
                (2.0 * scale, 6.0 * scale, 0x66),
            ];
            let compact = ShadowMask::compact_size((width, height), radius, &shadows);
            assert!(compact.0 <= width && compact.1 <= height);
            let mask = ShadowMask::new(((left, left + compact.0), 0, compact.1, radius), &shadows);
            let rect_at =
                |offset: f32| RoundedRect::new(edges, (offset, height as f32 + offset), radius);
            let caster = rect_at(0.0);
            let rects = shadows.map(|(offset, blur, alpha)| (rect_at(offset), blur, alpha));
            let margin = 100;
            let canvas_width = width as usize + 2 * margin;
            let mut pixels = vec![0xffffff; canvas_width * (height + 2 * margin)];
            let at = (margin as i32, margin as i32);
            let mut canvas = whole_canvas(&mut pixels, canvas_width);
            mask.apply(&mut canvas, 0, at, (width, height));
            for (index, pixel) in pixels.into_iter().enumerate() {
                let (x, y) = (index % canvas_width, index / canvas_width);
                let point = (
                    x as f32 - margin as f32 + 0.5,
                    y as f32 - margin as f32 + 0.5,
                );
                let transparency = rects.iter().fold(1.0, |rest, (rect, blur, alpha)| {
                    let ramp = (0.5 - rect.distance(point) / (2.0 * blur)).clamp(0.0, 1.0);

                    rest * (1.0 - *alpha as f32 / 255.0 * ramp * ramp * (3.0 - 2.0 * ramp))
                });
                let is_covered = caster.edges_at(point.1).is_some_and(|(left, right)| {
                    point.0 > (left + 1.0).ceil() && point.0 < (right - 1.0).floor()
                });
                let alpha = match is_covered || caster.distance(point) < -1.0 {
                    true => 0,
                    false => ((1.0 - transparency) * 255.0) as u32,
                };
                let expected = blend(0xffffff, 0, alpha);
                let difference = (pixel & 0xff).abs_diff(expected & 0xff);
                // Дробный край уменьшенного прямоугольника округляется иначе.
                let tolerance = u32::from(left != 0.0);
                assert!(difference <= tolerance, "{width}x{height}: {x} {y}");
            }
        }
    }

    #[test]
    fn shading_by_blocks_blends_every_point_the_same() {
        let alphas: Vec<u8> = (0..=255).chain(0..7).collect();
        let points = (0..alphas.len() as u32).map(|index| index.wrapping_mul(0x9e_3779) & 0xffffff);
        for color in [0, 0xffffff, 0x3a8c1f] {
            let mut pixels: Vec<u32> = points.clone().collect();
            shade_by(&mut pixels, color, &alphas);
            let expected = (points.clone().zip(&alphas))
                .map(|(pixel, &alpha)| blend(pixel, color, alpha.into()));
            assert!(pixels.into_iter().eq(expected), "{color:06x}");
        }
    }

    #[test]
    fn blend_spans_from_under_to_over() {
        assert_eq!(blend(BACKGROUND, TEXT, 0), BACKGROUND);
        assert_eq!(blend(BACKGROUND, TEXT, 255), TEXT);
        assert_eq!(blend(0x000000, 0xffffff, 128), 0x808080);
        assert_eq!(blend(0xff0000, 0x0000ff, 64), 0xbf003f);
    }
}
