//! Холст кадра: область рисования, заливка, скругление, копирование, смешение цветов и волна.

use crate::draw::PixelRect;

/// Область кадра, в которую рисуют: координаты отсчитываются от её левого верхнего угла,
/// за её края рисунок не выходит.
pub struct Canvas<'a> {
    pub(crate) pixels: &'a mut [u32],
    /// Ширина кадра.
    pub(crate) stride: usize,
    pub(crate) rect: PixelRect,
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
        }
    }

    /// Часть области: прямоугольник от `left`, `top` размером `width` на `height` внутри неё.
    /// Рисунок в части не выходит за её края.
    pub fn sub_area(&mut self, left: usize, top: usize, width: usize, height: usize) -> Canvas<'_> {
        let (left, top) = (left.min(self.rect.width), top.min(self.rect.height));
        let rect = PixelRect {
            left: self.rect.left + left,
            top: self.rect.top + top,
            width: width.min(self.rect.width - left),
            height: height.min(self.rect.height - top),
        };

        Canvas {
            pixels: &mut *self.pixels,
            stride: self.stride,
            rect,
        }
    }

    /// Запись в список нарисованного: заливка или растр (`picture`); в обычной сборке её нет.
    #[cfg_attr(not(any(test, feature = "drawn")), allow(unused_variables))]
    fn log_shape(
        &self,
        picture: bool,
        (left, right): (f32, f32),
        top: i32,
        height: usize,
        color: u32,
    ) {
        #[cfg(any(test, feature = "drawn"))]
        {
            use crate::draw::draw_log::{Kind, log_drawn};
            let place = (left, top as f32, right, top as f32 + height as f32);
            let kind = if picture { Kind::Picture } else { Kind::Rect };
            log_drawn(kind, self.rect, place, color);
        }
    }

    fn note(&self, edges: (f32, f32), top: i32, height: usize, color: u32) {
        self.log_shape(false, edges, top, height, color);
    }

    /// Пиксели строки `y` области; ниже её края - пустой срез.
    pub(crate) fn row(&mut self, y: usize) -> &mut [u32] {
        if y >= self.rect.height {
            return &mut [];
        }
        let start = (self.rect.top + y) * self.stride + self.rect.left;

        &mut self.pixels[start..start + self.rect.width]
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
        let columns = width.min(self.rect.width.saturating_sub(left));
        for (row, source) in pixels.chunks_exact(width).take(rows).enumerate() {
            let Ok(y) = usize::try_from(top + row as i64) else {
                continue;
            };
            if let Some(target) = self.row(y).get_mut(left..left + columns) {
                target.copy_from_slice(&source[..columns]);
            }
        }
    }

    /// Кладёт колонки от `left` до `right` полосы цвета `color` долей `alpha` из 255.
    pub(crate) fn fill_alpha(
        &mut self,
        (left, right): (usize, usize),
        (top, height): (usize, usize),
        color: u32,
        alpha: u32,
    ) {
        for y in top..top + height {
            if let Some(pixels) = self.row(y).get_mut(left..right) {
                for pixel in pixels {
                    *pixel = blend(*pixel, color, alpha);
                }
            }
        }
    }

    /// Прямоугольник с полукруглыми концами сверху и снизу цвета `color` долей `alpha` из 255.
    pub(crate) fn pill(
        &mut self,
        (left, right): (usize, usize),
        (top, height): (usize, usize),
        color: u32,
        alpha: u32,
    ) {
        let bottom = top + height;
        let radius = (right - left) as f32 / 2.0;
        for y in top..bottom {
            // Расстояние по вертикали от центра пикселя до центра скругления ближнего конца.
            let depth = (y - top).min(bottom - 1 - y) as f32 + 0.5;
            let rise = (radius - depth).max(0.0);
            let Some(pixels) = self.row(y).get_mut(left..right) else {
                continue;
            };
            for (x, pixel) in pixels.iter_mut().enumerate() {
                let run = x as f32 + 0.5 - radius;
                // Доля пикселя внутри скругления: край сглажен на ширину пикселя.
                let cover = (radius + 0.5 - run.hypot(rise)).clamp(0.0, 1.0);
                *pixel = blend(*pixel, color, (alpha * (cover * 256.0) as u32) >> 8);
            }
        }
    }

    /// Кладёт картинку 0xAARRGGBB шириной `width` левым верхним углом в (`left`, `top`).
    pub(crate) fn draw_image(
        &mut self,
        (pixels, width): (&[u32], usize),
        (left, top): (usize, usize),
    ) {
        for (y, source) in pixels.chunks_exact(width).enumerate() {
            let row = self.row(top + y);
            for (column, &pixel) in source.iter().enumerate() {
                if let Some(target) = row.get_mut(left + column) {
                    *target = blend(*target, pixel & 0xff_ffff, pixel >> 24);
                }
            }
        }
    }

    /// Закрашивает колонки от `left` до `right` в полосе с верхом `top` и высотой `height`.
    pub(crate) fn fill(&mut self, left: f32, right: f32, top: i32, height: usize, color: u32) {
        self.note((left.round(), right.round()), top, height, color);
        let column = |x: f32| (x.round().max(0.0) as usize).min(self.rect.width);
        let columns = column(left)..column(right);
        for y in top.max(0)..top + height as i32 {
            if let Some(pixels) = self.row(y as usize).get_mut(columns.clone()) {
                pixels.fill(color);
            }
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
        self.note((left, right), top, height, color);
        let radius = radius.min((right - left) / 2.0).min(height as f32 / 2.0);
        let (first, last) = (
            left.floor().max(0.0) as usize,
            (right.ceil() as usize).min(self.rect.width),
        );
        let bottom = top as f32 + height as f32;
        for y in top.max(0)..top + height as i32 {
            let middle = y as f32 + 0.5;
            let rise = (top as f32 + radius - middle)
                .max(middle - (bottom - radius))
                .max(0.0);
            // Столбцы, покрытые целиком: середина пикселя не дальше `radius - 0.5` от центра
            // скругления; они закрашиваются без смешения.
            let full = (radius - 0.5).powi(2) - rise * rise;
            let solid = (full >= 0.0).then(|| {
                let reach = full.sqrt();
                let from = (left + radius - reach - 0.5).ceil().max(first as f32) as usize;
                // Фигура у правого края холста: сплошная часть начинается не дальше края.
                let from = from.min(last);
                let to = (right - radius + reach + 0.5).floor().max(0.0) as usize;
                (from, to.min(last).max(from))
            });
            let Some(pixels) = self.row(y as usize).get_mut(first..last) else {
                continue;
            };
            let (from, to) = solid.unwrap_or((last, last));
            let edges = (first..from).chain(to.max(from)..last);
            for column in edges {
                let pixel = &mut pixels[column - first];
                let middle = column as f32 + 0.5;
                let run = (left + radius - middle)
                    .max(middle - (right - radius))
                    .max(0.0);
                let cover = (radius + 0.5 - run.hypot(rise)).clamp(0.0, 1.0);
                *pixel = blend(*pixel, color, (cover * 255.0) as u32);
            }
            if let Some((from, to)) = solid {
                pixels[from - first..to - first].fill(color);
            }
        }
    }

    /// Закрашивает цветом `color` квадрат со стороной `radius` от точки `center` в сторону
    /// `toward` (знаки по осям) вне круга радиуса `radius` с центром в ней: скруглённый угол
    /// снаружи и вогнутый угол изнутри; край сглажен на ширину пикселя.
    pub(crate) fn fillet(
        &mut self,
        (x, y): (f32, f32),
        radius: f32,
        (right, down): (f32, f32),
        color: u32,
    ) {
        let (x0, x1) = (x.min(x + right * radius), x.max(x + right * radius));
        let (y0, y1) = (y.min(y + down * radius), y.max(y + down * radius));
        let first = x0.floor().max(0.0) as usize;
        let last = (x1.ceil().max(0.0) as usize).min(self.rect.width);
        for row in y0.floor().max(0.0) as usize..y1.ceil().max(0.0) as usize {
            let Some(pixels) = self.row(row).get_mut(first..last.max(first)) else {
                continue;
            };
            let rise = row as f32 + 0.5 - y;
            for (column, pixel) in pixels.iter_mut().enumerate() {
                let run = (first + column) as f32 + 0.5 - x;
                let outside = (run.hypot(rise) - radius + 0.5).clamp(0.0, 1.0);
                *pixel = blend(*pixel, color, (outside * 255.0) as u32);
            }
        }
    }
}

/// Скруглённый прямоугольник: левый и правый край, верх, высота, радиус.
pub(crate) type Shape = ((f32, f32), i32, usize, f32);

/// Маска тени: по строкам холста - куски с первым столбцом и долями затемнения от 0 до 255.
/// Считается раз на место и вид окошка и накладывается каждый кадр.
#[derive(Default)]
pub(crate) struct ShadowMask {
    pieces: Vec<(i32, i32, Vec<u8>)>,
}

impl ShadowMask {
    /// Тени под скруглённым прямоугольником `shape`: у каждой сдвиг вниз, размытие в обе
    /// стороны края и непрозрачность у края. Под самим прямоугольником маска пуста: его
    /// закроет то, что отбрасывает тень.
    pub(crate) fn new(shape: Shape, shadows: &[(f32, f32, u32)]) -> Self {
        let ((left, right), top, height, radius) = shape;
        let bottom = top as f32 + height as f32;
        let own = RoundedRect::new((left, right), (top as f32, bottom), radius);
        let casts: Vec<(RoundedRect, f32, f32)> = (shadows.iter())
            .map(|&(drop, blur, alpha)| {
                let cast =
                    RoundedRect::new((left, right), (top as f32 + drop, bottom + drop), radius);
                (cast, blur.max(1.0), alpha as f32 / 255.0)
            })
            .collect();
        let reach = |pick: fn(f32, f32) -> f32, edge: f32, sign: f32| {
            (shadows.iter()).fold(edge, |far, &(drop, blur, _)| {
                pick(far, edge + drop * sign.max(0.0) + sign * blur)
            })
        };
        let (first, last) = (
            reach(f32::min, top as f32, -1.0).floor(),
            reach(f32::max, bottom, 1.0).ceil(),
        );
        let wide = shadows.iter().map(|shadow| shadow.1).fold(0.0, f32::max);
        let (from, to) = ((left - wide).floor() as i32, (right + wide).ceil() as i32);
        let mut pieces = Vec::new();
        for y in first as i32..last as i32 {
            let middle = y as f32 + 0.5;
            // Столбцы целиком под самим прямоугольником пропускаются.
            let hole = own
                .span(middle)
                .map(|(a, b)| ((a + 1.0).ceil() as i32, (b - 1.0).floor() as i32));
            let runs = match hole {
                Some((a, b)) if a < b => vec![(from, a), (b, to)],
                _ => vec![(from, to)],
            };
            for (start, end) in runs {
                let alphas: Vec<u8> = (start..end)
                    .map(|x| {
                        let point = (x as f32 + 0.5, middle);
                        if own.distance(point) < -1.0 {
                            return 0;
                        }
                        let clear = casts.iter().fold(1.0, |clear, (cast, blur, alpha)| {
                            let ramp = (0.5 - cast.distance(point) / (2.0 * blur)).clamp(0.0, 1.0);
                            clear * (1.0 - alpha * ramp * ramp * (3.0 - 2.0 * ramp))
                        });
                        ((1.0 - clear) * 255.0) as u8
                    })
                    .collect();
                pieces.push((y, start, alphas));
            }
        }

        Self { pieces }
    }

    /// Накладывает маску на холст цветом `color`, сдвинув её на `(dx, dy)`.
    pub(crate) fn apply(&self, canvas: &mut Canvas, color: u32, (dx, dy): (i32, i32)) {
        for (y, start, alphas) in &self.pieces {
            let (y, start) = (y + dy, start + dx);
            let Ok(row) = usize::try_from(y) else {
                continue;
            };
            let pixels = canvas.row(row);
            let skip = (-start).max(0) as usize;
            let begin = start.max(0) as usize;
            let Some(pixels) = pixels.get_mut(begin.min(pixels.len())..) else {
                continue;
            };
            for (pixel, &alpha) in pixels.iter_mut().zip(alphas.iter().skip(skip)) {
                if alpha != 0 {
                    *pixel = blend(*pixel, color, u32::from(alpha));
                }
            }
        }
    }
}

impl Canvas<'_> {
    /// Дуга кольца с серединой `center`, радиусом `radius` (до середины черты) и толщиной
    /// `thick`: от доли оборота `from` (ноль - верх, по часовой) на долю `sweep`; край сглажен.
    pub(crate) fn ring(
        &mut self,
        (x, y): (f32, f32),
        (radius, thick): (f32, f32),
        (from, sweep): (f32, f32),
        color: u32,
    ) {
        let reach = radius + thick;
        let (top, bottom) = (
            (y - reach).floor().max(0.0) as usize,
            (y + reach).ceil().max(0.0) as usize,
        );
        let (left, right) = (
            (x - reach).floor().max(0.0) as usize,
            (x + reach).ceil().max(0.0) as usize,
        );
        for row in top..bottom {
            let pixels = self.row(row);
            let dy = row as f32 + 0.5 - y;
            for column in left..right.min(pixels.len()) {
                let dx = column as f32 + 0.5 - x;
                let cover = (thick / 2.0 - ((dx * dx + dy * dy).sqrt() - radius).abs() + 0.5)
                    .clamp(0.0, 1.0);
                let turn = dx.atan2(-dy) / std::f32::consts::TAU;
                if cover > 0.0 && (turn - from).rem_euclid(1.0) <= sweep {
                    let pixel = &mut pixels[column];
                    *pixel = blend(*pixel, color, (cover * 255.0) as u32);
                }
            }
        }
    }

    /// Затемняет всю область цветом `color` с непрозрачностью `alpha`, кроме скруглённого
    /// прямоугольника `hole`: его край сглажен.
    pub(crate) fn scrim(&mut self, (color, alpha): (u32, u32), hole: Option<Shape>) {
        let hole = hole.map(|((left, right), top, height, radius)| {
            RoundedRect::new(
                (left, right),
                (top as f32, top as f32 + height as f32),
                radius,
            )
        });
        for y in 0..self.rect.height {
            let middle = y as f32 + 0.5;
            let span = hole.and_then(|hole| Some((hole, hole.span(middle)?)));
            let row = self.row(y);
            let Some((hole, (a, b))) = span else {
                shade(row, color, alpha);
                continue;
            };
            let (inner, outer) = (
                (
                    (a + 1.0).ceil().max(0.0) as usize,
                    (b - 1.0).floor().max(0.0) as usize,
                ),
                (
                    (a - 1.0).floor().max(0.0) as usize,
                    (b + 1.0).ceil().max(0.0) as usize,
                ),
            );
            // Сглажены только точки у краёв; вне окошка затемнение ровное.
            let (from, to) = (outer.0.min(row.len()), outer.1.min(row.len()));
            let edges = [
                from..inner.0.clamp(from, to),
                inner.1.max(inner.0).clamp(from, to)..to,
            ];
            shade(&mut row[..from], color, alpha);
            shade(&mut row[to..], color, alpha);
            for x in edges.into_iter().flatten() {
                let cover = (0.5 - hole.distance((x as f32 + 0.5, middle))).clamp(0.0, 1.0);
                row[x] = blend(row[x], color, ((1.0 - cover) * alpha as f32) as u32);
            }
        }
    }
}

/// Скруглённый прямоугольник: расстояние от точки до его края, отрицательное внутри.
#[derive(Clone, Copy)]
struct RoundedRect {
    center: (f32, f32),
    half: (f32, f32),
    radius: f32,
}

impl RoundedRect {
    fn new((left, right): (f32, f32), (top, bottom): (f32, f32), radius: f32) -> Self {
        let half = ((right - left) / 2.0, (bottom - top) / 2.0);

        Self {
            center: ((left + right) / 2.0, (top + bottom) / 2.0),
            radius: radius.min(half.0).min(half.1).max(0.0),
            half,
        }
    }

    /// Столбцы, где в строке `y` прямоугольник: левый и правый край; `None` - строка мимо.
    fn span(&self, y: f32) -> Option<(f32, f32)> {
        let rise = (y - self.center.1).abs() - (self.half.1 - self.radius);
        if rise > self.radius {
            return None;
        }
        let inset = match rise > 0.0 {
            true => self.radius - (self.radius * self.radius - rise * rise).max(0.0).sqrt(),
            false => 0.0,
        };

        Some((
            self.center.0 - self.half.0 + inset,
            self.center.0 + self.half.0 - inset,
        ))
    }

    fn distance(&self, (x, y): (f32, f32)) -> f32 {
        let run = (x - self.center.0).abs() - (self.half.0 - self.radius);
        let rise = (y - self.center.1).abs() - (self.half.1 - self.radius);

        run.max(0.0).hypot(rise.max(0.0)) + run.max(rise).min(0.0) - self.radius
    }
}

/// Кладёт на точки `pixels` цвет `color` долей `alpha` из 255.
fn shade(pixels: &mut [u32], color: u32, alpha: u32) {
    for pixel in pixels {
        *pixel = blend(*pixel, color, alpha);
    }
}

/// Смешивает цвета 0x00RRGGBB; `alpha` от 0 (`under`) до 255 (`over`).
pub fn blend(under: u32, over: u32, alpha: u32) -> u32 {
    // Вес от 0 до 256, чтобы делить сдвигом; красный и синий считаются одним умножением.
    let alpha = alpha + (alpha >> 7);
    let mix = |mask: u32| (((under & mask) * (256 - alpha) + (over & mask) * alpha) >> 8) & mask;

    mix(0xff00ff) | mix(0x00ff00)
}

/// Волнистая черта от `left` до `right` над нижним краем строки `bottom`.
/// Зигзаг: по пикселю в столбце, вверх и вниз на `height` за полпериода.
pub(crate) fn squiggle(
    canvas: &mut Canvas,
    left: f32,
    right: f32,
    bottom: i32,
    scale: f32,
    color: u32,
) {
    let height = (2.0 * scale).round().max(2.0) as i32;
    let thick = scale.round().max(1.0) as usize;
    let (left, right) = (left.round() as i32, right.round() as i32);
    for x in left..right {
        let phase = (x - left) % (2 * height);
        let rise = if phase < height {
            phase
        } else {
            2 * height - phase
        };
        let y = bottom - thick as i32 - rise;
        canvas.fill(x as f32, x as f32 + 1.0, y, thick, color);
    }
}

#[cfg(test)]
pub(super) mod tests {

    use super::*;

    /// Область во весь кадр шириной `width`.
    pub(crate) fn whole(pixels: &mut [u32], width: usize) -> Canvas<'_> {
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
        let at = |x: usize, y: usize| pixels[y * 40 + x];

        assert_eq!(
            (at(20, 10), at(5, 10), at(34, 10)),
            (0xffffff, 0xffffff, 0xffffff)
        );
        assert_eq!((at(4, 2), at(35, 17), at(3, 10), at(20, 1)), (0, 0, 0, 0));
        // Край сглажен: на дуге есть полутон.
        assert!((0..40).any(|x| !matches!(at(x, 3), 0 | 0xffffff)));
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
        // Левый край у правого края холста, ровно на нём и за ним.
        for left in [37.3, 39.5, 40.0, 40.7] {
            canvas.round((left, left + 30.0), 2, 16, 4.0, 0xffffff);
        }

        assert_eq!(pixels[10 * 40 + 38], 0xffffff);
    }

    /// Затемнение у краёв, за краями и у окошка уже своих скруглений - то же, что по формуле в каждой
    /// точке.
    #[test]
    fn scrim_covers_every_point_once() {
        let (width, height, alpha) = (40, 30, 140);
        for (edges, top, tall, radius) in [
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
            whole(&mut pixels, width).scrim((0, alpha), Some((edges, top, tall, radius)));
            let hole = RoundedRect::new(edges, (top as f32, top as f32 + tall as f32), radius);
            for (at, pixel) in pixels.into_iter().enumerate() {
                let (x, middle) = (at % width, (at / width) as f32 + 0.5);
                let cover = hole.span(middle).map_or(0.0, |(a, b)| {
                    let at = x as f32;
                    if at >= (a + 1.0).ceil() && at < (b - 1.0).floor() {
                        1.0
                    } else if at >= (a - 1.0).floor() && at < (b + 1.0).ceil() {
                        (0.5 - hole.distance((at + 0.5, middle))).clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                });
                let expected = blend(0xc08040, 0, ((1.0 - cover) * alpha as f32) as u32);
                assert_eq!(pixel, expected, "{edges:?} {x} {middle}");
            }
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
