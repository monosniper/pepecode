//! Поднятые поверхности: окошки и меню с тенью, кольцом и верхним светом, затемнение под окном
//! поиска по проекту, подложка открытого окошка, место окошка у точки.

use super::{Area, Canvas, Target, blend, canvas::ShadowMask, hits::Role};
use crate::paint::{FILL_ACTIVE, FILL_HOVER, Painter, Rect, size};

/// Возвышение поднятой поверхности.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Elevation {
    /// Меню, списки у курсора, подсказка, поиск по файлу (`shadow-e1`, `radius-lg`).
    Low,
    /// Окна поиска (`shadow-e2`, `radius-xl`).
    High,
    /// Пилюля сведений просмотра (`shadow-e1`, `radius-md`).
    Chip,
    /// Круглая кнопка проигрывания видео (`shadow-e2`): скругление - половина высоты.
    Round,
    /// Картинка и лист PDF (`shadow-e1`) без скругления.
    Sheet,
}

impl Elevation {
    /// Скругление при масштабе 1.
    pub(crate) fn radius(self) -> f32 {
        match self {
            Elevation::Low => 10.0,
            Elevation::High => 12.0,
            Elevation::Chip | Elevation::Round => 6.0,
            Elevation::Sheet => 0.0,
        }
    }

    /// Скругление поверхности `rect` при масштабе `scale`.
    fn radius_of(self, rect: Rect, scale: f32) -> f32 {
        match self {
            Elevation::Round => rect.height as f32 / 2.0,
            _ => self.radius() * scale,
        }
    }

    /// Тени по токенам: сдвиг вниз, размытие, непрозрачность в тёмной и в светлой теме.
    fn shadows(self) -> [(f32, f32, u32, u32); 2] {
        match self {
            Elevation::Low | Elevation::Chip | Elevation::Sheet => {
                [(4.0, 16.0, 0x66, 0x1c), (1.0, 2.0, 0x59, 0x14)]
            }
            Elevation::High | Elevation::Round => {
                [(16.0, 40.0, 0x8c, 0x2e), (2.0, 6.0, 0x66, 0x1a)]
            }
        }
    }
}

/// Доли поверх `raised`: верхний свет (`shadow-toplight`), черта (`line-hair`).
const TOPLIGHT: u32 = 0x21;
const HAIR: u32 = 0x17;
/// Цвет тени светлых тем и затемнение (`bg-scrim`) в тёмной и светлой теме.
const LIGHT_SHADOW: u32 = 0x2a2014;
const SCRIM: (u32, u32) = (0x8c, 0x47);
/// Сколько масок тени помнит отрисовщик: окошек на экране одновременно немного.
const SHADOWS: usize = 4;

/// Место окошка `width` на `height` у точки `at` в области `area`: под точкой через `away`,
/// а если не влезает - над строкой с точкой; левый край у точки, не ближе `margin` к краям.
pub(in crate::paint) fn anchor(
    scale: f32,
    at: (f64, f64),
    (width, height): (f32, usize),
    area: Area,
    (away, margin): (i32, f32),
) -> Rect {
    let room = area.width as f32 - width;
    let left = (at.0 as f32)
        .min(room - margin)
        .max(margin.min(room).max(0.0));
    let below = at.1 as i32 + away;
    let line = crate::paint::line_height(scale) as i32;
    let top = match below + height as i32 <= area.height as i32 {
        true => below,
        false => (at.1 as i32 - line - height as i32 - away).max(0),
    };

    Rect {
        left,
        top,
        width,
        height,
    }
}

/// Яркость цвета 0x00RRGGBB от 0 до 255.
fn luma(color: u32) -> u32 {
    let channel = |shift: u32| (color >> shift) & 0xff;

    (channel(16) * 54 + channel(8) * 183 + channel(0) * 19) >> 8
}

impl Painter {
    /// Тёмная ли тема: по яркости фона.
    pub(in crate::paint) fn dark(&self) -> bool {
        luma(self.theme.background) < 128
    }

    /// Подложка поверх поднятой поверхности: `text` долей `alpha`.
    pub(in crate::paint) fn on_raised(&self, alpha: u32) -> u32 {
        blend(self.theme.raised, self.theme.text, alpha)
    }

    /// Подложка строки под указателем на поднятой поверхности (`fill-hover`).
    pub(in crate::paint) fn raised_hover(&self) -> u32 {
        self.on_raised(FILL_HOVER)
    }

    /// Нажатая или включённая кнопка на поднятой поверхности (`fill-active`).
    pub(in crate::paint) fn raised_active(&self) -> u32 {
        self.on_raised(FILL_ACTIVE)
    }

    /// Волосяная черта на поднятой поверхности (`line-hair`).
    pub(in crate::paint) fn raised_hair(&self) -> u32 {
        self.on_raised(HAIR)
    }

    /// Рисует поднятую поверхность `rect` возвышения `lift`: тень, кольцо `strong`, заливка
    /// `raised` и верхний свет (в светлых темах - тёмная нижняя кромка). Поверхность, кроме
    /// плашки (`Elevation::Chip`), закрывает в карте кадра всё, что под ней.
    pub(in crate::paint) fn float(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        rect: Rect,
        lift: Elevation,
    ) {
        if lift != Elevation::Chip {
            self.surface(canvas, rect);
        }
        let theme = self.theme;
        let dark = self.dark();
        let radius = lift.radius_of(rect, scale);
        let (left, right, top, height) = (rect.left, rect.right(), rect.top, rect.height);
        self.shadow(canvas, scale, rect, lift);
        let ring = size(1.0, scale);
        let wide = (left - ring as f32, right + ring as f32);
        let outer = (wide, top - ring as i32, height + 2 * ring);
        canvas.round(
            outer.0,
            outer.1,
            outer.2,
            radius + ring as f32,
            theme.strong,
        );
        let edge = self.on_raised(TOPLIGHT);
        canvas.round((left, right), top, height, radius, edge);
        let (inner_top, inner) = match dark {
            true => (top + ring as i32, height.saturating_sub(ring)),
            false => (top, height.saturating_sub(ring)),
        };
        canvas.round((left, right), inner_top, inner, radius, theme.raised);
    }

    /// Тень возвышения `lift` под поверхностью `rect` (саму поверхность рисует вызывающий).
    /// Маска считается раз на размер поверхности и сдвигается к её месту: листы PDF и
    /// картинка при прокрутке и сдвиге её не пересчитывают.
    pub(in crate::paint) fn shadow(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        rect: Rect,
        lift: Elevation,
    ) {
        let dark = self.dark();
        let radius = lift.radius_of(rect, scale);
        let (x, fraction) = (rect.left.floor(), rect.left - rect.left.floor());
        let key = (
            (rect.width.to_bits(), rect.height, fraction.to_bits()),
            lift,
            scale,
            dark,
        );
        let at = match self.shadows.iter().position(|(known, _)| *known == key) {
            Some(at) => at,
            None => {
                let shadows = lift.shadows().map(|(drop, blur, deep, light)| {
                    (drop * scale, blur * scale, if dark { deep } else { light })
                });
                let shape = ((fraction, fraction + rect.width), 0, rect.height, radius);
                let mask = ShadowMask::new(shape, &shadows);
                if self.shadows.len() >= SHADOWS {
                    self.shadows.remove(0);
                }
                self.shadows.push((key, mask));
                self.shadows.len() - 1
            }
        };
        let color = if dark { 0 } else { LIGHT_SHADOW };
        self.shadows[at]
            .1
            .apply(canvas, color, (x as i32, rect.top));
    }

    /// Подложка открытого окошка `rect`: весь холст в карте кадра - `outside`, вокруг окошка
    /// затемнение.
    pub(in crate::paint) fn backdrop(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        rect: Rect,
        outside: Target,
    ) {
        self.hit(canvas, canvas.whole(), outside, Role::Area);
        self.scrim(canvas, scale, Some((rect, Elevation::High)));
    }

    /// Затемняет область `canvas`, кроме окна `hole` возвышения `lift` (`bg-scrim`).
    pub(in crate::paint) fn scrim(
        &self,
        canvas: &mut Canvas,
        scale: f32,
        hole: Option<(Rect, Elevation)>,
    ) {
        let alpha = if self.dark() { SCRIM.0 } else { SCRIM.1 };
        let hole = hole.map(|(rect, lift)| {
            let shape = (rect.left, rect.right());
            (shape, rect.top, rect.height, lift.radius_of(rect, scale))
        });
        canvas.scrim((0, alpha), hole);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::{Area, Target};

    #[test]
    fn shadow_darkens_around_the_shape_and_scrim_spares_the_hole() {
        let (width, height) = (60, 60);
        let mut pixels = vec![0xffffff_u32; width * height];
        let area = Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        let mut canvas = Canvas::new(&mut pixels, width, area);
        ShadowMask::new(((20.0, 40.0), 20, 20, 4.0), &[(4.0, 8.0, 0xff)]).apply(
            &mut canvas,
            0,
            (0, 0),
        );
        let at = |pixels: &[u32], x: usize, y: usize| pixels[y * width + x];
        // Под самим прямоугольником пиксели нетронуты, ниже его края - темнее, вдали - нет.
        assert_eq!(at(&pixels, 30, 30), 0xffffff);
        assert!(at(&pixels, 30, 42) & 0xff < 0x80);
        assert!(at(&pixels, 30, 46) & 0xff > at(&pixels, 30, 42) & 0xff);
        assert_eq!(at(&pixels, 2, 2), 0xffffff);
        let mut pixels = vec![0xffffff_u32; width * height];
        let mut canvas = Canvas::new(&mut pixels, width, area);
        canvas.scrim((0, 0x80), Some(((20.0, 40.0), 20, 20, 4.0)));
        assert_eq!(at(&pixels, 30, 30), 0xffffff);
        assert!((0x7c..=0x80).contains(&(at(&pixels, 2, 2) & 0xff)));
        // Угол дыры скруглён: его самый край затемнён.
        assert!(at(&pixels, 20, 20) & 0xff < 0xff);
    }

    #[test]
    fn anchor_puts_the_window_below_the_point_or_above_its_line() {
        let area = Area {
            left: 0,
            top: 0,
            width: 400,
            height: 300,
        };
        let line = crate::paint::line_height(1.0) as i32;
        let below = anchor(1.0, (390.0, 100.0), (100.0, 50), area, (4, 8.0));
        assert_eq!((below.left, below.top), (292.0, 104));
        let above = anchor(1.0, (0.0, 280.0), (100.0, 50), area, (4, 8.0));
        assert_eq!((above.left, above.top), (8.0, 280 - line - 50 - 4));
        // Шире области: у левого края.
        let wide = anchor(1.0, (50.0, 0.0), (500.0, 50), area, (0, 0.0));
        assert_eq!((wide.left, wide.top), (0.0, 0));
    }

    #[test]
    fn backdrop_takes_the_whole_canvas_and_darkens_around_the_window() {
        let mut painter = Painter::new();
        let width = 100;
        let mut pixels = vec![0xffffff_u32; width * 100];
        let rect = Rect {
            left: 30.0,
            top: 30,
            width: 40.0,
            height: 40,
        };
        painter.begin();
        let canvas = &mut crate::paint::tests::whole(&mut pixels, width);
        painter.backdrop(canvas, 1.0, rect, Target::Info);
        assert_eq!(
            painter.hits().at((2.0, 2.0)).map(|hit| hit.target),
            Some(Target::Info)
        );
        assert_eq!(pixels[50 * width + 50], 0xffffff);
        assert!(pixels[2 * width + 2] & 0xff < 0xff);
    }
}

#[cfg(test)]
mod timing {
    use super::*;
    use crate::paint::Area;

    #[test]
    #[ignore = "замер: cargo test --release -- --ignored --nocapture float_time"]
    fn float_time() {
        let (width, height) = (1440, 900);
        let mut pixels = vec![0x202020_u32; width * height];
        let area = Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        let mut painter = Painter::new();
        let rect = Rect {
            left: 140.0,
            top: 60,
            width: 1160.0,
            height: 740,
        };
        let started = std::time::Instant::now();
        painter.float(
            &mut Canvas::new(&mut pixels, width, area),
            1.0,
            rect,
            Elevation::High,
        );
        println!(
            "первое окно с маской тени: {:.2} мс",
            started.elapsed().as_secs_f64() * 1000.0
        );
        let started = std::time::Instant::now();
        for _ in 0..20 {
            let mut canvas = Canvas::new(&mut pixels, width, area);
            painter.float(&mut canvas, 1.0, rect, Elevation::High);
        }
        println!(
            "окно 1160x740, тень из кэша: {:.2} мс",
            started.elapsed().as_secs_f64() * 1000.0 / 20.0
        );
        let started = std::time::Instant::now();
        for _ in 0..20 {
            let mut canvas = Canvas::new(&mut pixels, width, area);
            painter.scrim(&mut canvas, 1.0, Some((rect, Elevation::High)));
        }
        println!(
            "затемнение: {:.2} мс",
            started.elapsed().as_secs_f64() * 1000.0 / 20.0
        );
    }
}
