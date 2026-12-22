//! Холст кадра: рисует в точки области прямоугольники, скругления, дуги, картинки, тени и волну.

use std::ops::Range;

use crate::draw::PixelRect;

/// Область кадра, в которую рисуют: координаты отсчитываются от её левого верхнего угла,
/// за её края рисунок не выходит. Точки вне `clip` остаются прежними, а остальные от `clip` не
/// зависят: кадр, нарисованный по частям, равен нарисованному целиком.
pub struct Canvas<'a> {
    pub(crate) pixels: &'a mut [u32],
    /// Ширина кадра.
    pub(crate) stride: usize,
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
            rect,
            clip: rect,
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
        let start = (self.rect.top + y) * self.stride + self.rect.left;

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
        (left, top): (usize, usize),
    ) {
        let columns = self.columns(left..left + width);
        if columns.is_empty() {
            return;
        }
        let height = pixels.len() / width;
        for y in self.rows(top as i32..(top + height) as i32) {
            let source = &pixels[(y - top) * width..][..width];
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
    /// сторона `radius` направлена в сторону `toward` (знаки по осям), а круг радиуса `radius`
    /// проведён вокруг той же точки. Так рисуются скруглённый угол снаружи и вогнутый угол изнутри;
    /// край сглажен на ширину пикселя.
    pub(crate) fn fillet(
        &mut self,
        center: (f32, f32),
        radius: f32,
        toward: (f32, f32),
        color: u32,
    ) {
        let (x, y) = center;
        let (corner_x, corner_y) = (x + toward.0 * radius, y + toward.1 * radius);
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

/// Маска тени: куски строк холста - строка, первый столбец и степени затемнения от 0 до 255.
/// Считается один раз для места и вида окошка, а накладывается в каждом кадре.
#[derive(Default)]
pub(crate) struct ShadowMask {
    row_pieces: Vec<(i32, i32, Vec<u8>)>,
}

impl ShadowMask {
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
        // `inner_depth` от верхнего и нижнего все строки одинаковы: считаются они один раз.
        let inner_depth = radius.max(max_blur) + 1.0;
        let max_offset = shadows.iter().map(|shadow| shadow.0).fold(0.0, f32::max);
        let inner_columns =
            (left + inner_depth).ceil() as i32..(right - inner_depth).floor() as i32;
        let inner_rows = (top as f32 + max_offset + inner_depth).ceil() as i32
            ..(bottom - inner_depth).floor() as i32;
        let mut inner_row_pieces = 0..0;
        let mut row_pieces: Vec<(i32, i32, Vec<u8>)> = Vec::new();
        for y in first as i32..last as i32 {
            if y > inner_rows.start && inner_rows.contains(&y) {
                for index in inner_row_pieces.clone() {
                    let (_, start, alphas) = &row_pieces[index];
                    row_pieces.push((y, *start, alphas.clone()));
                }
                continue;
            }
            let pieces_start = row_pieces.len();
            let center_y = y as f32 + 0.5;
            // Столбцы, целиком закрытые самим прямоугольником, пропускаются.
            let covered = caster
                .edges_at(center_y)
                .map(|(left, right)| ((left + 1.0).ceil() as i32, (right - 1.0).floor() as i32));
            let column_ranges = match covered {
                Some((covered_start, covered_end)) if covered_start < covered_end => {
                    vec![(left_column, covered_start), (covered_end, right_column)]
                }
                _ => vec![(left_column, right_column)],
            };
            for (start, end) in column_ranges {
                let alpha_at = |x: i32| {
                    let point = (x as f32 + 0.5, center_y);
                    if caster.distance(point) < -1.0 {
                        return 0;
                    }
                    let transparency = blurred_rects.iter().fold(
                        1.0,
                        |transparency, (shadow_rect, blur, alpha)| {
                            let ramp =
                                (0.5 - shadow_rect.distance(point) / (2.0 * blur)).clamp(0.0, 1.0);
                            transparency * (1.0 - alpha * ramp * ramp * (3.0 - 2.0 * ramp))
                        },
                    );
                    ((1.0 - transparency) * 255.0) as u8
                };
                let inner_start = inner_columns.start.clamp(start, end);
                let inner_end = inner_columns.end.clamp(inner_start, end);
                let mut alphas: Vec<u8> = (start..inner_start).map(alpha_at).collect();
                if inner_start < inner_end {
                    let inner_length = (inner_end - inner_start) as usize;
                    alphas.resize(alphas.len() + inner_length, alpha_at(inner_start));
                }
                alphas.extend((inner_end..end).map(alpha_at));
                row_pieces.push((y, start, alphas));
            }
            if y == inner_rows.start {
                inner_row_pieces = pieces_start..row_pieces.len();
            }
        }

        Self { row_pieces }
    }

    /// Накладывает маску на холст цветом `color`, сдвинув её на `(dx, dy)`.
    pub(crate) fn apply(&self, canvas: &mut Canvas, color: u32, (dx, dy): (i32, i32)) {
        let (Some(first), Some(last)) = (self.row_pieces.first(), self.row_pieces.last()) else {
            return;
        };
        let rows = canvas.rows(first.0 + dy..last.0 + dy + 1);
        for (y, start, alphas) in &self.row_pieces {
            let (Ok(y), start) = (usize::try_from(y + dy), start + dx) else {
                continue;
            };
            if !rows.contains(&y) {
                continue;
            }
            let end = (start + alphas.len() as i32).max(0) as usize;
            let columns = canvas.columns(start.max(0) as usize..end);
            let alphas = alphas.iter().skip((columns.start as i32 - start) as usize);
            for (pixel, &alpha) in canvas.row(y, columns).iter_mut().zip(alphas) {
                if alpha != 0 {
                    *pixel = blend(*pixel, color, u32::from(alpha));
                }
            }
        }
    }
}

impl Canvas<'_> {
    /// Рисует дугу кольца с центром в (`x`, `y`): `radius` - до середины черты, `thickness` - её
    /// толщина. Дуга начинается от доли оборота `from` (ноль - верх, по часовой стрелке) и занимает
    /// долю `sweep`. Край сглажен.
    pub(crate) fn ring(
        &mut self,
        (x, y): (f32, f32),
        (radius, thickness): (f32, f32),
        (from, sweep): (f32, f32),
        color: u32,
    ) {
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
                let turn = dx.atan2(-dy) / std::f32::consts::TAU;
                if coverage > 0.0 && (turn - from).rem_euclid(1.0) <= sweep {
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
            let hole_edges = hole.and_then(|hole| Some((hole, hole.edges_at(center_y)?)));
            let row = self.row(y, columns.clone());
            let Some((hole, (hole_left, hole_right))) = hole_edges else {
                shade(row, color, alpha);
                continue;
            };
            let (inside, outside) = (
                (
                    (hole_left + 1.0).ceil().max(0.0) as usize,
                    (hole_right - 1.0).floor().max(0.0) as usize,
                ),
                (
                    (hole_left - 1.0).floor().max(0.0) as usize,
                    (hole_right + 1.0).ceil().max(0.0) as usize,
                ),
            );
            // Сглаживать нужно только точки у краёв выреза; дальше от него затемнение ровное.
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

/// Смешивает цвета 0x00RRGGBB: при `alpha` 0 получается `background`, при 255 - `foreground`.
pub fn blend(background: u32, foreground: u32, alpha: u32) -> u32 {
    // Вес переводится в 0..=256, чтобы делить сдвигом. Красный и синий считаются одним умножением.
    let alpha = alpha + (alpha >> 7);
    let mix_channels = |mask: u32| {
        (((background & mask) * (256 - alpha) + (foreground & mask) * alpha) >> 8) & mask
    };

    mix_channels(0xff00ff) | mix_channels(0x00ff00)
}

/// Полвысоты зигзага и толщина волнистой черты при масштабе `scale`.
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
    for x in left..right {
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
        ] {
            let mut pixels = vec![0xc08040; width * height];
            whole_canvas(&mut pixels, width)
                .scrim((0, alpha), Some((edges, top, rect_height, radius)));
            let hole =
                RoundedRect::new(edges, (top as f32, top as f32 + rect_height as f32), radius);
            for (index, pixel) in pixels.into_iter().enumerate() {
                let (x, center_y) = (index % width, (index / width) as f32 + 0.5);
                let coverage = hole.edges_at(center_y).map_or(0.0, |(left, right)| {
                    let column = x as f32;
                    if column >= (left + 1.0).ceil() && column < (right - 1.0).floor() {
                        1.0
                    } else if column >= (left - 1.0).floor() && column < (right + 1.0).ceil() {
                        (0.5 - hole.distance((column + 0.5, center_y))).clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                });
                let expected = blend(0xc08040, 0, ((1.0 - coverage) * alpha as f32) as u32);
                assert_eq!(pixel, expected, "{edges:?} {x} {center_y}");
            }
        }
    }

    /// Строки и столбцы тени, посчитанные один раз на всю середину, совпадают с расчётом каждой точки.
    #[test]
    fn shadow_mask_equals_the_point_by_point_one() {
        for (width, height, radius, scale) in [
            (300.0, 240, 8.0, 1.0),
            (301.4, 200, 6.0, 1.5),
            (90.0, 70, 8.0, 1.0),
            (30.0, 300, 15.0, 1.0),
            (260.7, 20, 10.0, 1.0),
        ] {
            let edges = (0.3, 0.3 + width);
            let shadows = [
                (16.0 * scale, 40.0 * scale, 0x8c),
                (2.0 * scale, 6.0 * scale, 0x66),
            ];
            let mask = ShadowMask::new((edges, 0, height, radius), &shadows);
            let rect_at =
                |offset: f32| RoundedRect::new(edges, (offset, height as f32 + offset), radius);
            let caster = rect_at(0.0);
            let rects = shadows.map(|(offset, blur, alpha)| (rect_at(offset), blur, alpha));
            for (y, start, alphas) in &mask.row_pieces {
                for (x, &alpha) in (*start..).zip(alphas) {
                    let point = (x as f32 + 0.5, *y as f32 + 0.5);
                    let transparency = rects.iter().fold(1.0, |rest, (rect, blur, alpha)| {
                        let ramp = (0.5 - rect.distance(point) / (2.0 * blur)).clamp(0.0, 1.0);

                        rest * (1.0 - *alpha as f32 / 255.0 * ramp * ramp * (3.0 - 2.0 * ramp))
                    });
                    let expected = match caster.distance(point) < -1.0 {
                        true => 0,
                        false => ((1.0 - transparency) * 255.0) as u8,
                    };
                    assert_eq!(alpha, expected, "{width}x{height}: {x} {y}");
                }
            }
            let rows = mask.row_pieces.iter().map(|(y, ..)| *y);
            assert_eq!(rows.clone().min(), Some((-40.0 * scale) as i32));
            assert_eq!(rows.max(), Some((height as f32 + 56.0 * scale) as i32 - 1));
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
