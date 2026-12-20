//! Список нарисованного за кадр - для проверок смысла вида в тестах, без картинок и эталонов.
//! Есть только в тестовой сборке (`cfg(test)` или фича `drawn`): общие примитивы (`Canvas::fill`,
//! `Canvas::round`, `Canvas::blit`, глифы текста, `Rasters::draw`) пишут в него, что нарисовали, где и каким
//! цветом. Список свой у потока, начинается заново с `clear`.

use std::cell::RefCell;

use crate::draw::{Area, Icon};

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
pub struct Place {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl From<Area> for Place {
    fn from(area: Area) -> Self {
        Place {
            left: area.left as f32,
            top: area.top as f32,
            right: (area.left + area.width) as f32,
            bottom: (area.top + area.height) as f32,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub kind: Kind,
    pub place: Place,
    pub color: u32,
}

thread_local! {
    static LIST: RefCell<Vec<Drawn>> = const { RefCell::new(Vec::new()) };
}

/// Записывает нарисованное в области `area` холста: `place` - от её угла, запись - обрезанная
/// по области, в координатах кадра; вне области - не пишется.
pub(super) fn note(kind: Kind, area: Area, place: (f32, f32, f32, f32), color: u32) {
    let (left, top, right, bottom) = place;
    let (x, y) = (area.left as f32, area.top as f32);
    let place = Place {
        left: x + left.max(0.0),
        top: y + top.max(0.0),
        right: x + right.min(area.width as f32),
        bottom: y + bottom.min(area.height as f32),
    };
    if place.left < place.right && place.top < place.bottom {
        LIST.with(|list| list.borrow_mut().push(Drawn { kind, place, color }));
    }
}

pub fn clear() {
    LIST.with(|list| list.borrow_mut().clear());
}

/// Нарисованное с начала кадра, по порядку рисования.
pub fn list() -> Vec<Drawn> {
    LIST.with(|list| list.borrow().clone())
}

/// Смешение цветов, как у отрисовки: `over` долей `alpha` из 255 поверх `under`.
pub fn blend(under: u32, over: u32, alpha: u32) -> u32 {
    crate::draw::canvas::blend(under, over, alpha)
}
