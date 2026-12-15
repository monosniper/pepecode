//! Список нарисованного за кадр - для проверок смысла вида в тестах, без картинок и эталонов.
//! Есть только в тестовой сборке (`cfg(test)` или фича `drawn`): общие примитивы (`Canvas::fill`,
//! `Canvas::round`, `Canvas::blit`, глифы текста, `Rasters::draw`) пишут в него, что нарисовали, где и каким
//! цветом. Список свой у потока, начинается заново с `Painter::begin`.

use std::cell::RefCell;

use super::{Icon, kit::Area};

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

impl Kind {
    /// Словами, для сравнения кадров.
    pub fn told(&self) -> String {
        match self {
            Kind::Rect => "прямоугольник".into(),
            Kind::Text {
                text,
                family,
                weight,
            } => format!("текст {text:?} {family} {weight}"),
            Kind::Icon(icon) => format!("значок {icon:?}"),
            Kind::Picture => "картинка".into(),
            Kind::ColorGlyph => "цветной знак".into(),
        }
    }
}

/// Место в кадре, в пикселях от его левого верхнего угла; правый и нижний края - снаружи.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Place {
    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    /// Пересекаются ли места площадью.
    pub fn meets(&self, other: &Place) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }

    /// Лежит ли место целиком внутри `other`.
    pub fn within(&self, other: &Place) -> bool {
        self.left >= other.left
            && self.right <= other.right
            && self.top >= other.top
            && self.bottom <= other.bottom
    }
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

/// Строки текста `text`, по порядку рисования.
pub fn texts<'a>(list: &'a [Drawn], text: &str) -> Vec<&'a Drawn> {
    (list.iter())
        .filter(|drawn| matches!(&drawn.kind, Kind::Text { text: own, .. } if own == text))
        .collect()
}

/// Последняя нарисованная строка `text`: она видна поверх прежних.
pub fn text<'a>(list: &'a [Drawn], text: &str) -> Option<&'a Drawn> {
    texts(list, text).pop()
}

/// Цвет надписи `text`.
pub fn text_color(list: &[Drawn], text_of: &str) -> Option<u32> {
    text(list, text_of).map(|drawn| drawn.color)
}

/// Значок у надписи `label`: ближайший слева от неё в той же полосе не дальше её высоты.
pub fn icon_at(list: &[Drawn], label: &Drawn) -> Option<Icon> {
    let reach = label.place.bottom - label.place.top;
    let middle = (label.place.top + label.place.bottom) / 2.0;
    (list.iter())
        .filter_map(|drawn| match drawn.kind {
            Kind::Icon(icon) => Some((icon, drawn.place)),
            _ => None,
        })
        .filter(|(_, place)| place.top <= middle && middle <= place.bottom)
        .map(|(icon, place)| (icon, label.place.left - place.right))
        .filter(|&(_, gap)| (-1.0..=reach).contains(&gap))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(icon, _)| icon)
}

/// Смешение цветов, как у отрисовки: `over` долей `alpha` из 255 поверх `under`.
pub fn blend(under: u32, over: u32, alpha: u32) -> u32 {
    super::blend(under, over, alpha)
}

/// Прямоугольники цвета `color`, задевающие место `area`.
pub fn rects<'a>(list: &'a [Drawn], color: u32, area: &Place) -> Vec<&'a Drawn> {
    (list.iter())
        .filter(|drawn| drawn.kind == Kind::Rect && drawn.color == color)
        .filter(|drawn| drawn.place.meets(area))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> Area {
        Area {
            left: 10,
            top: 20,
            width: 100,
            height: 50,
        }
    }

    #[test]
    fn notes_are_clipped_to_the_area_in_frame_coordinates() {
        clear();
        note(Kind::Rect, area(), (-5.0, 5.0, 30.0, 80.0), 1);
        note(Kind::Rect, area(), (200.0, 0.0, 300.0, 10.0), 2);
        let list = list();
        assert_eq!(list.len(), 1);
        let place = Place {
            left: 10.0,
            top: 25.0,
            right: 40.0,
            bottom: 70.0,
        };
        assert_eq!(list[0].place, place);
        assert_eq!(rects(&list, 1, &place).len(), 1);
        assert!(rects(&list, 2, &place).is_empty());
    }

    #[test]
    fn icon_at_takes_the_nearest_icon_left_of_the_label() {
        clear();
        let text = |text: &str| Kind::Text {
            text: text.into(),
            family: "Onest",
            weight: 400,
        };
        note(Kind::Icon(Icon::File), area(), (0.0, 0.0, 16.0, 16.0), 1);
        note(Kind::Icon(Icon::Folder), area(), (20.0, 0.0, 36.0, 16.0), 1);
        note(text("a.rs"), area(), (40.0, 0.0, 70.0, 18.0), 2);
        note(text("b.rs"), area(), (40.0, 30.0, 70.0, 48.0), 3);
        let list = list();
        assert_eq!(icon_at(&list, text_of(&list, "a.rs")), Some(Icon::Folder));
        assert_eq!(icon_at(&list, text_of(&list, "b.rs")), None);
        assert_eq!(text_color(&list, "b.rs"), Some(3));
    }

    fn text_of<'a>(list: &'a [Drawn], label: &str) -> &'a Drawn {
        text(list, label).unwrap()
    }
}
