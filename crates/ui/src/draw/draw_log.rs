//! Список нарисованного за кадр - для проверок смысла вида в тестах, без картинок и эталонов.
//! Есть только в тестовой сборке (`cfg(test)` или фича `drawn`): общие примитивы (`Canvas::fill`,
//! `Canvas::round`, `Canvas::blit`, глифы текста, `IconCache::draw`) пишут в него, что нарисовали, где и каким
//! цветом. Список свой у потока, начинается заново с `clear`.

use std::cell::RefCell;

use crate::draw::{Icon, PixelRect};

/// Что нарисовано.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Заливка прямоугольника или скруглённого прямоугольника.
    Rect,
    /// Строка текста шрифтом `family` веса `weight`.
    Text {
        text: String,
        family: &'static str,
        weight: u16,
    },
    Icon(Icon),
    /// Растр картинки.
    Picture,
    /// Цветной глиф (эмодзи): своими цветами, не маской цвета текста.
    ColorGlyph,
}

/// Место в кадре, в пикселях от его левого верхнего угла; правый и нижний края - снаружи.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl From<PixelRect> for Bounds {
    fn from(rect: PixelRect) -> Self {
        Bounds {
            left: rect.left as f32,
            top: rect.top as f32,
            right: (rect.left + rect.width) as f32,
            bottom: (rect.top + rect.height) as f32,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawnItem {
    pub kind: Kind,
    pub bounds: Bounds,
    pub color: u32,
}

thread_local! {
    static LIST: RefCell<Vec<DrawnItem>> = const { RefCell::new(Vec::new()) };
}

/// Записывает нарисованное в области `rect` холста: `bounds` - от её угла, запись - обрезанная
/// по области, в координатах кадра; вне области - не пишется.
pub(super) fn log_drawn(kind: Kind, rect: PixelRect, place_rect: (f32, f32, f32, f32), color: u32) {
    let (left, top, right, bottom) = place_rect;
    let (x, y) = (rect.left as f32, rect.top as f32);
    let bounds = Bounds {
        left: x + left.max(0.0),
        top: y + top.max(0.0),
        right: x + right.min(rect.width as f32),
        bottom: y + bottom.min(rect.height as f32),
    };
    if bounds.left < bounds.right && bounds.top < bounds.bottom {
        LIST.with(|list| {
            list.borrow_mut().push(DrawnItem {
                kind,
                bounds,
                color,
            })
        });
    }
}

pub fn clear() {
    LIST.with(|list| list.borrow_mut().clear());
}

/// Нарисованное с начала кадра, по порядку рисования.
pub fn list() -> Vec<DrawnItem> {
    LIST.with(|list| list.borrow().clone())
}
