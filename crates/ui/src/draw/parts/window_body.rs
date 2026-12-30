//! Тело окошка между шапкой и кнопками. Если окошку мало высоты окна редактора, тело прокручивается
//! целиком, а шапка и кнопки остаются на месте.

use super::Painter;
use crate::draw::{PixelRect, Rect};

/// Поле между окошком и краями окна редактора и ширина ползунка при масштабе 1.
pub(super) const WINDOW_MARGIN: f32 = 8.0;
const THUMB_WIDTH: f32 = 4.0;

/// Видимая часть тела в окне и то, на сколько прокручено его содержимое.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowBody {
    pub(super) rect: Rect,
    /// Высота всего содержимого.
    pub(super) height: usize,
    scroll_top: usize,
}

impl WindowBody {
    /// Тело с содержимым высотой `height`, которому досталось не больше `max_height`; на своё место
    /// его ставит `placed`.
    pub(super) fn new(height: usize, max_height: usize, scroll_top: f32) -> Self {
        let visible_height = height.min(max_height);
        let max_scroll = height - visible_height;

        WindowBody {
            rect: Rect {
                left: 0.0,
                top: 0,
                width: 0.0,
                height: visible_height,
            },
            height,
            scroll_top: (scroll_top.max(0.0).round() as usize).min(max_scroll),
        }
    }

    /// То же тело с верхом `top` в окошке `window`.
    pub(super) fn placed(self, window: Rect, top: i32) -> Self {
        let rect = Rect {
            left: window.left,
            top,
            width: window.width,
            ..self.rect
        };

        WindowBody { rect, ..self }
    }

    /// На сколько пикселей содержимое можно прокрутить самое большее.
    pub fn max_scroll(&self) -> f32 {
        (self.height - self.rect.height) as f32
    }

    /// Высота видимой части.
    pub fn page(&self) -> f32 {
        self.rect.height as f32
    }

    /// Прокручивает ли тело колесо в точке `at` окна.
    pub fn takes_wheel(&self, at: (f64, f64)) -> bool {
        self.max_scroll() > 0.0 && self.rect.contains(at)
    }

    /// Верх видимой части от верха содержимого.
    pub(super) fn scroll_top(&self) -> usize {
        self.scroll_top
    }

    /// Точка `at` окна от угла содержимого; `None` - она не в теле.
    pub(super) fn point_inside(&self, at: (f64, f64)) -> Option<(f64, f64)> {
        let top = f64::from(self.rect.top) - self.scroll_top as f64;

        (self.rect.contains(at)).then(|| (at.0 - f64::from(self.rect.left), at.1 - top))
    }

    /// Место `rect`, отсчитанное от угла содержимого, в окне.
    pub(super) fn in_window(&self, rect: Rect) -> Rect {
        Rect {
            left: self.rect.left + rect.left,
            top: self.rect.top + rect.top - self.scroll_top as i32,
            ..rect
        }
    }

    /// Рисует видимую часть. `draw` получает точку, в которую встал угол содержимого.
    pub(super) fn paint(&self, painter: &mut Painter, draw: impl FnOnce(&mut Painter, (f32, i32))) {
        let rect = self.rect;
        let left = rect.left as usize;
        let area = PixelRect {
            left,
            top: rect.top.max(0) as usize,
            width: (rect.right().ceil() as usize).saturating_sub(left),
            height: rect.height,
        };
        if rect.height == 0 {
            return;
        }
        let corner = (rect.left.fract(), -(self.scroll_top as i32));
        if self.max_scroll() == 0.0 {
            return painter.part(area, |painter| draw(painter, corner));
        }
        painter.viewport(area, |painter| draw(painter, corner));
        let page = self.page();
        let thumb_height = (page * page / self.height as f32).max(1.0);
        let thumb_top = self.scroll_top as f32 / self.max_scroll() * (page - thumb_height);
        let width = painter.scaled(THUMB_WIDTH);
        let right = rect.right() - width;
        painter.out.round(
            (right - width, right),
            (rect.top + thumb_top as i32, thumb_height as usize),
            width / 2.0,
            painter.style.theme.strong,
        );
    }

    /// Видна ли хоть часть полосы содержимого с верхом `top` и высотой `height`.
    pub(super) fn is_shown(&self, (top, height): (i32, usize)) -> bool {
        let top = top - self.scroll_top as i32;

        height > 0 && top < self.rect.height as i32 && top + height as i32 > 0
    }
}
