//! Журнал нарисованного за кадр: тесты проверяют по нему, что показано, без картинок и эталонов.
//! Есть только в тестовой сборке (`cfg(test)` или фича `drawn`). Общие примитивы (`Canvas::fill`,
//! `Canvas::round`, `Canvas::blit`, глифы текста, `IconCache::draw`) записывают в него, что
//! нарисовали, где и каким цветом. У каждого потока свой журнал; `clear` начинает его заново.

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
    /// Цветной глиф (эмодзи): он рисуется своими цветами, а не цветом текста.
    ColorGlyph,
}

/// Место в кадре, в пикселях от его левого верхнего угла. Правый и нижний края в него не входят.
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

/// Записывает нарисованное в области `area` холста. Место `bounds` дано от её угла, а в журнал
/// попадает в координатах кадра и обрезанным по области. То, что целиком за её краями, не
/// записывается.
pub(super) fn log_drawn(kind: Kind, area: PixelRect, bounds: (f32, f32, f32, f32), color: u32) {
    let (left, top, right, bottom) = bounds;
    let (x, y) = (area.left as f32, area.top as f32);
    let visible = Bounds {
        left: x + left.max(0.0),
        top: y + top.max(0.0),
        right: x + right.min(area.width as f32),
        bottom: y + bottom.min(area.height as f32),
    };
    if visible.left < visible.right && visible.top < visible.bottom {
        LIST.with(|list| {
            list.borrow_mut().push(DrawnItem {
                kind,
                bounds: visible,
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
