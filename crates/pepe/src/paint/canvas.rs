//! Холст кадра: область рисования, заливка, скругление, копирование, смешение цветов и волна.

/// Прямоугольник кадра, в пикселях.
#[derive(Clone, Copy)]
pub struct Area {
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub height: usize,
}

/// Область кадра, в которую рисуют: координаты отсчитываются от её левого верхнего угла,
/// за её края рисунок не выходит.
pub struct Canvas<'a> {
    pub(super) pixels: &'a mut [u32],
    /// Ширина кадра.
    pub(super) stride: usize,
    pub(super) area: Area,
}

impl<'a> Canvas<'a> {
    /// `pixels` - кадр шириной `stride` в формате 0x00RRGGBB; `area` лежит внутри него.
    pub fn new(pixels: &'a mut [u32], stride: usize, area: Area) -> Self {
        debug_assert!(area.left + area.width <= stride);
        debug_assert!((area.top + area.height) * stride <= pixels.len());
        Self {
            pixels,
            stride,
            area,
        }
    }

    /// Часть области: прямоугольник от `left`, `top` размером `width` на `height` внутри неё.
    /// Рисунок в части не выходит за её края.
    pub fn part(&mut self, left: usize, top: usize, width: usize, height: usize) -> Canvas<'_> {
        let (left, top) = (left.min(self.area.width), top.min(self.area.height));
        let area = Area {
            left: self.area.left + left,
            top: self.area.top + top,
            width: width.min(self.area.width - left),
            height: height.min(self.area.height - top),
        };

        Canvas {
            pixels: &mut *self.pixels,
            stride: self.stride,
            area,
        }
    }

    /// Пиксели строки `y` области; ниже её края - пустой срез.
    pub(super) fn row(&mut self, y: usize) -> &mut [u32] {
        if y >= self.area.height {
            return &mut [];
        }
        let start = (self.area.top + y) * self.stride + self.area.left;

        &mut self.pixels[start..start + self.area.width]
    }

    /// Прямоугольник от `left` до `right` с верхом `top` и высотой `height` цветом `fill` в
    /// рамке толщиной в пиксель цветом `border`.
    pub(super) fn framed(
        &mut self,
        (left, right): (f32, f32),
        top: i32,
        height: usize,
        border: u32,
        fill: u32,
    ) {
        self.fill(left - 1.0, right + 1.0, top - 1, height + 2, border);
        self.fill(left, right, top, height, fill);
    }

    /// Копирует первые `rows` строк картинки `pixels` шириной `width` так, что её левый верхний
    /// угол встаёт в `left`, `top`; что не попало в область, отрезается.
    pub(super) fn blit(
        &mut self,
        (pixels, width): (&[u32], usize),
        rows: usize,
        left: usize,
        top: i64,
    ) {
        let columns = width.min(self.area.width.saturating_sub(left));
        for (row, source) in pixels.chunks_exact(width).take(rows).enumerate() {
            let Ok(y) = usize::try_from(top + row as i64) else {
                continue;
            };
            if let Some(target) = self.row(y).get_mut(left..left + columns) {
                target.copy_from_slice(&source[..columns]);
            }
        }
    }

    /// Закрашивает колонки от `left` до `right` в полосе с верхом `top` и высотой `height`.
    pub(super) fn fill(&mut self, left: f32, right: f32, top: i32, height: usize, color: u32) {
        let column = |x: f32| (x.round().max(0.0) as usize).min(self.area.width);
        let columns = column(left)..column(right);
        for y in top.max(0)..top + height as i32 {
            if let Some(pixels) = self.row(y as usize).get_mut(columns.clone()) {
                pixels.fill(color);
            }
        }
    }

    /// Закрашивает прямоугольник со скруглёнными углами радиуса `radius`; край сглажен
    /// на ширину пикселя.
    pub(super) fn round(
        &mut self,
        (left, right): (f32, f32),
        top: i32,
        height: usize,
        radius: f32,
        color: u32,
    ) {
        let radius = radius.min((right - left) / 2.0).min(height as f32 / 2.0);
        let (first, last) = (
            left.floor().max(0.0) as usize,
            (right.ceil() as usize).min(self.area.width),
        );
        let bottom = top as f32 + height as f32;
        for y in top.max(0)..top + height as i32 {
            let middle = y as f32 + 0.5;
            let rise = (top as f32 + radius - middle)
                .max(middle - (bottom - radius))
                .max(0.0);
            let Some(pixels) = self.row(y as usize).get_mut(first..last) else {
                continue;
            };
            for (x, pixel) in pixels.iter_mut().enumerate() {
                let middle = (first + x) as f32 + 0.5;
                let run = (left + radius - middle)
                    .max(middle - (right - radius))
                    .max(0.0);
                let cover = (radius + 0.5 - run.hypot(rise)).clamp(0.0, 1.0);
                *pixel = blend(*pixel, color, (cover * 255.0) as u32);
            }
        }
    }

    /// Закрашивает цветом `color` квадрат со стороной `radius` от точки `center` в сторону
    /// `toward` (знаки по осям) вне круга радиуса `radius` с центром в ней: скруглённый угол
    /// снаружи и вогнутый угол изнутри; край сглажен на ширину пикселя.
    pub(super) fn fillet(
        &mut self,
        (x, y): (f32, f32),
        radius: f32,
        (right, down): (f32, f32),
        color: u32,
    ) {
        let (x0, x1) = (x.min(x + right * radius), x.max(x + right * radius));
        let (y0, y1) = (y.min(y + down * radius), y.max(y + down * radius));
        let first = x0.floor().max(0.0) as usize;
        let last = (x1.ceil().max(0.0) as usize).min(self.area.width);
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

/// Смешивает цвета 0x00RRGGBB; `alpha` от 0 (`under`) до 255 (`over`).
pub fn blend(under: u32, over: u32, alpha: u32) -> u32 {
    // Вес от 0 до 256, чтобы делить сдвигом; красный и синий считаются одним умножением.
    let alpha = alpha + (alpha >> 7);
    let mix = |mask: u32| (((under & mask) * (256 - alpha) + (over & mask) * alpha) >> 8) & mask;

    mix(0xff00ff) | mix(0x00ff00)
}

/// Волнистая черта от `left` до `right` над нижним краем строки `bottom`.
/// Зигзаг: по пикселю в столбце, вверх и вниз на `height` за полпериода.
pub(crate) fn wave(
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
