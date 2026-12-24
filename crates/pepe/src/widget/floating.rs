//! Внутреннее окно поверх редактора: его двигают за шапку и меняют в размере за края и углы.

use pepe_ui::draw::{PixelRect, Rect, parts::clamp_shifted};

use crate::exec::{
    input::{PointerCapture, ResizeDirection},
    view::Point,
};

/// Ширина края, за который меняют размер, при масштабе 1.
pub const RESIZE_BORDER_WIDTH: f32 = 5.0;

/// Что ограничивает окно и где оно стоит, пока его не трогали.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    /// Главное окно: за него внутреннее не выходит.
    pub window: PixelRect,
    /// Место и размер по умолчанию.
    pub home: Rect,
    /// Наименьший размер при масштабе 1.
    pub min_size: (f32, f32),
    pub scale: f32,
}

/// Место и размер окна, которые публикует владелец.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FloatingWindowView {
    /// Сдвиг левого верхнего угла от места по умолчанию.
    pub offset: (f32, f32),
    /// Ширина и высота при масштабе 1; `None` - по умолчанию.
    pub size: (Option<f32>, Option<f32>),
}

#[derive(Clone, Copy, Debug)]
enum Pull {
    /// Место нажатия и сдвиг окна в этот момент: сдвиг округляется до пикселя, и сложенный из мелких
    /// шагов он отставал бы от указателя.
    Move { start: Point, offset: (f32, f32) },
    /// Место нажатия и окно в этот момент.
    Resize {
        direction: ResizeDirection,
        start: Point,
        rect: Rect,
    },
}

#[derive(Debug, Default)]
pub struct FloatingWindow {
    view: FloatingWindowView,
    pull: Option<Pull>,
}

impl FloatingWindow {
    pub fn view(&self) -> FloatingWindowView {
        self.view
    }

    /// Нажали шапку, `clicks`-й раз подряд. Второе нажатие возвращает окну место и размер по
    /// умолчанию. Возвращает, как захватить указатель.
    pub fn press_header(&mut self, at: Point, clicks: usize) -> Option<PointerCapture> {
        if clicks > 1 {
            *self = Self::default();
            return None;
        }
        self.pull = Some(Pull::Move {
            start: at,
            offset: self.view.offset,
        });

        Some(PointerCapture::MoveDialog)
    }

    /// Нажали край `direction`. Возвращает, как захватить указатель.
    pub fn press_edge(
        &mut self,
        direction: ResizeDirection,
        at: Point,
        bounds: &Bounds,
    ) -> PointerCapture {
        self.pull = Some(Pull::Resize {
            direction,
            start: at,
            rect: self.view.rect(bounds),
        });

        PointerCapture::Drag
    }

    /// Указатель перешёл в точку `at`: окно движется или меняет размер вслед за ним.
    pub fn drag(&mut self, at: Point, bounds: &Bounds) {
        match self.pull {
            None => {}
            Some(Pull::Move { start, offset }) => {
                self.view.offset = (
                    offset.0 + (at.x - start.x) as f32,
                    offset.1 + (at.y - start.y) as f32,
                );
                self.view.offset = self.view.placed(bounds).1;
            }
            Some(Pull::Resize {
                direction,
                start,
                rect,
            }) => self.resize(direction, (at.x - start.x, at.y - start.y), rect, bounds),
        }
    }

    pub fn release(&mut self) {
        self.pull = None;
    }

    /// Сдвигает края окна `rect` со стороны `direction` на `distance`; остальные остаются на месте.
    fn resize(
        &mut self,
        direction: ResizeDirection,
        distance: (f64, f64),
        rect: Rect,
        bounds: &Bounds,
    ) {
        use ResizeDirection::*;
        let min_size = |size: f32| (size * bounds.scale).round() as i32;
        let horizontal = match direction {
            West | NorthWest | SouthWest => Some(true),
            East | NorthEast | SouthEast => Some(false),
            North | South => None,
        };
        let vertical = match direction {
            North | NorthEast | NorthWest => Some(true),
            South | SouthEast | SouthWest => Some(false),
            East | West => None,
        };
        let view = &mut self.view;
        if let Some(is_start) = horizontal {
            let span = (rect.left as i32, rect.width as i32);
            let limits = (min_size(bounds.min_size.0), bounds.window.width as i32);
            let (left, width) = resized(span, is_start, distance.0, limits);
            view.offset.0 = left as f32 - bounds.home.left;
            view.size.0 = Some(width as f32 / bounds.scale);
        }
        if let Some(is_start) = vertical {
            let span = (rect.top, rect.height as i32);
            let limits = (min_size(bounds.min_size.1), bounds.window.height as i32);
            let (top, height) = resized(span, is_start, distance.1, limits);
            view.offset.1 = (top - bounds.home.top) as f32;
            view.size.1 = Some(height as f32 / bounds.scale);
        }
    }
}

/// Начало и длина отрезка `span`, у которого начало (`is_start`) или конец сдвинули на `distance`.
/// Он не короче `min_length`, если хватает места, и не выходит за `0..max_end`.
fn resized(
    (start, length): (i32, i32),
    is_start: bool,
    distance: f64,
    (min_length, max_end): (i32, i32),
) -> (i32, i32) {
    let distance = distance.round() as i32;
    let end = start + length;
    if is_start {
        let start = (start + distance).clamp(0, (end - min_length).max(0));

        return (start, end - start);
    }
    let end = (end + distance).clamp((start + min_length).min(max_end), max_end);

    (start, end - start)
}

impl FloatingWindowView {
    /// Место окна в главном.
    pub fn rect(&self, bounds: &Bounds) -> Rect {
        self.placed(bounds).0
    }

    /// Место окна и его сдвиг с учётом того, что за главное окно оно не выходит.
    fn placed(&self, bounds: &Bounds) -> (Rect, (f32, f32)) {
        let Bounds { window, home, .. } = *bounds;
        let length = |size: Option<f32>, min_size: f32, max_length: usize| {
            let size = size?.max(min_size);

            Some(((size * bounds.scale).round() as usize).min(max_length))
        };
        let width = length(self.size.0, bounds.min_size.0, window.width);
        let height = length(self.size.1, bounds.min_size.1, window.height);
        let rect = Rect {
            width: width.map_or(home.width, |width| width as f32),
            height: height.unwrap_or(home.height),
            ..home
        };

        clamp_shifted(rect, self.offset, (window.width, window.height))
    }
}

/// Какой край прямоугольника `(left, top, width, height)` под точкой `at`; `border_width` - ширина
/// краёв. Углы важнее сторон.
pub fn edge_at(
    at: Point,
    (left, top, width, height): (f64, f64, f64, f64),
    border_width: f32,
) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    let (side_width, top_height) = (f64::from(border_width), f64::from(border_width.ceil()));
    let (x, y) = (at.x - left, at.y - top);
    if x < 0.0 || y < 0.0 || x >= width || y >= height {
        return None;
    }
    let (west, east) = (x < side_width, x >= width - side_width);
    let (north, south) = (y < top_height, y >= height - top_height);

    Some(match (north, south, west, east) {
        (_, true, _, true) => SouthEast,
        (_, true, true, _) => SouthWest,
        (true, _, _, true) => NorthEast,
        (true, _, true, _) => NorthWest,
        (_, _, _, true) => East,
        (_, _, true, _) => West,
        (_, true, ..) => South,
        (true, ..) => North,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Указатель с дробным масштабом сдвигается долями пикселя: окно всё равно идёт за ним.
    #[test]
    fn slow_drag_keeps_up_with_the_pointer() {
        let bounds = Bounds {
            window: PixelRect {
                left: 0,
                top: 0,
                width: 1000,
                height: 1000,
            },
            home: Rect {
                left: 100.0,
                top: 100,
                width: 200.0,
                height: 200,
            },
            min_size: (100.0, 100.0),
            scale: 1.0,
        };
        let mut window = FloatingWindow::default();
        let pointer = |y: f64| Point { x: 150.0, y };
        window.press_header(pointer(110.0), 1);
        for step in 1..=50 {
            window.drag(pointer(110.0 + f64::from(step) * 0.4), &bounds);
        }
        assert_eq!(window.view().rect(&bounds).top, 120);
    }
}
