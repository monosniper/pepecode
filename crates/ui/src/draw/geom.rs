//! Прямоугольники на холсте - с дробными краями и целиком в пикселях - и пересчёт размера по
//! масштабу.

/// Прямоугольник на холсте: левый край и ширина в пикселях (дробные - для сглаживания), верх и
/// высота в целых пикселях. Одни и те же прямоугольники берут отрисовка и определение того, что под
/// указателем.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: i32,
    pub width: f32,
    pub height: usize,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.left + self.width
    }

    /// Лежит ли точка внутри. Левый и верхний края входят в прямоугольник, правый и нижний - нет.
    pub fn contains(&self, (x, y): (f64, f64)) -> bool {
        x >= f64::from(self.left)
            && x < f64::from(self.right())
            && y >= f64::from(self.top)
            && y < f64::from(self.top) + self.height as f64
    }

    /// Есть ли у прямоугольников общая часть; касание краями ею не считается.
    pub fn intersects(&self, other: &Rect) -> bool {
        self.left < other.right()
            && other.left < self.right()
            && self.top < other.top + other.height as i32
            && other.top < self.top + self.height as i32
    }
}

/// Размер `pixels` при масштабе 1 в пикселях при масштабе `scale`, не меньше пикселя.
pub fn scaled(pixels: f32, scale: f32) -> usize {
    ((pixels * scale).round() as usize).max(1)
}

/// Прямоугольник кадра, в пикселях.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PixelRect {
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub height: usize,
}

impl PixelRect {
    pub fn right(&self) -> usize {
        self.left + self.width
    }

    pub fn bottom(&self) -> usize {
        self.top + self.height
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Общая часть; у прямоугольников, которые не пересекаются, она пустая и лежит внутри `self`.
    pub fn intersection(self, other: PixelRect) -> PixelRect {
        let left = other.left.clamp(self.left, self.right());
        let top = other.top.clamp(self.top, self.bottom());

        PixelRect {
            left,
            top,
            width: other.right().clamp(left, self.right()) - left,
            height: other.bottom().clamp(top, self.bottom()) - top,
        }
    }

    /// Наименьший прямоугольник, в котором лежат оба.
    pub fn union(self, other: PixelRect) -> PixelRect {
        let (left, top) = (self.left.min(other.left), self.top.min(other.top));

        PixelRect {
            left,
            top,
            width: self.right().max(other.right()) - left,
            height: self.bottom().max(other.bottom()) - top,
        }
    }
}

impl From<PixelRect> for Rect {
    fn from(rect: PixelRect) -> Self {
        Rect {
            left: rect.left as f32,
            top: rect.top as i32,
            width: rect.width as f32,
            height: rect.height,
        }
    }
}
