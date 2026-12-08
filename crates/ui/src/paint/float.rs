//! Поднятые поверхности: окошки и меню с тенью, кольцом и верхним светом, затемнение под окном
//! поиска по проекту; общие части окошек: клавиша-подсказка, подвал с клавишами.

use super::{
    Area, Canvas, FILL_ACTIVE, FILL_HOVER, Face, Layer, Painter, Rect, Target, blend,
    canvas::Mask,
    hits::{Role, Tip},
    size,
};

/// Возвышение поднятой поверхности.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Lift {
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

impl Lift {
    /// Скругление при масштабе 1.
    pub(crate) fn radius(self) -> f32 {
        match self {
            Lift::Low => 10.0,
            Lift::High => 12.0,
            Lift::Chip | Lift::Round => 6.0,
            Lift::Sheet => 0.0,
        }
    }

    /// Скругление поверхности `rect` при масштабе `scale`.
    fn radius_of(self, rect: Rect, scale: f32) -> f32 {
        match self {
            Lift::Round => rect.height as f32 / 2.0,
            _ => self.radius() * scale,
        }
    }

    /// Тени по токенам: сдвиг вниз, размытие, непрозрачность в тёмной и в светлой теме.
    fn shadows(self) -> [(f32, f32, u32, u32); 2] {
        match self {
            Lift::Low | Lift::Chip | Lift::Sheet => {
                [(4.0, 16.0, 0x66, 0x1c), (1.0, 2.0, 0x59, 0x14)]
            }
            Lift::High | Lift::Round => [(16.0, 40.0, 0x8c, 0x2e), (2.0, 6.0, 0x66, 0x1a)],
        }
    }
}

/// Доли поверх `raised`: верхний свет (`shadow-toplight`), черта (`line-hair`).
const TOPLIGHT: u32 = 0x21;
const HAIR: u32 = 0x17;
/// Цвет тени светлых тем и затемнение (`bg-scrim`) в тёмной и светлой теме.
const LIGHT_SHADOW: u32 = 0x2a2014;
const SCRIM: (u32, u32) = (0x8c, 0x47);
/// Высота клавиши-подсказки, её поля и скругление (`Kbd`).
const KBD: f32 = 18.0;
const KBD_PAD: f32 = 4.0;
/// Доля цвета надписи в клавише на основной кнопке (`opacity: .7`).
const KBD_ON: u32 = 0xb3;
/// Кольцо фокуса от края элемента: зазор 1 и кольцо 2.
const FOCUS: f32 = 3.0;
/// Плашка-подсказка: высота, поля, промежуток между текстом и подписью.
pub(crate) const CHIP: f32 = 24.0;
const CHIP_PAD: f32 = 8.0;
const CHIP_GAP: f32 = 6.0;
/// Подвал списка (`pc-list-foot`): высота, поля, промежуток между пунктами.
pub(crate) const FOOT: f32 = 28.0;
const FOOT_PAD: f32 = 12.0;
const FOOT_GAP: f32 = 12.0;
/// Сколько масок тени помнит отрисовщик: окошек на экране одновременно немного.
const SHADOWS: usize = 4;

/// Место окошка `width` на `height` у точки `at` в области `area`: под точкой через `away`,
/// а если не влезает - над строкой с точкой; левый край у точки, не ближе `margin` к краям.
pub(super) fn anchor(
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
    let line = super::line_height(scale) as i32;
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
    pub(super) fn dark(&self) -> bool {
        luma(self.theme.background) < 128
    }

    /// Подложка поверх поднятой поверхности: `text` долей `alpha`.
    pub(super) fn on_raised(&self, alpha: u32) -> u32 {
        blend(self.theme.raised, self.theme.text, alpha)
    }

    /// Подложка строки под указателем на поднятой поверхности (`fill-hover`).
    pub(super) fn raised_hover(&self) -> u32 {
        self.on_raised(FILL_HOVER)
    }

    /// Нажатая или включённая кнопка на поднятой поверхности (`fill-active`).
    pub(super) fn raised_active(&self) -> u32 {
        self.on_raised(FILL_ACTIVE)
    }

    /// Волосяная черта на поднятой поверхности (`line-hair`).
    pub(super) fn raised_hair(&self) -> u32 {
        self.on_raised(HAIR)
    }

    /// Рисует поднятую поверхность `rect` возвышения `lift`: тень, кольцо `strong`, заливка
    /// `raised` и верхний свет (в светлых темах - тёмная нижняя кромка). Поверхность, кроме
    /// плашки (`Lift::Chip`), закрывает в карте кадра всё, что под ней.
    pub(super) fn float(&mut self, canvas: &mut Canvas, scale: f32, rect: Rect, lift: Lift) {
        if lift != Lift::Chip {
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
    pub(super) fn shadow(&mut self, canvas: &mut Canvas, scale: f32, rect: Rect, lift: Lift) {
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
                let mask = Mask::new(shape, &shadows);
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
    pub(super) fn backdrop(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        rect: Rect,
        outside: Target,
    ) {
        self.hit(canvas, canvas.whole(), outside, Role::Area);
        self.scrim(canvas, scale, Some((rect, Lift::High)));
    }

    /// Затемняет область `canvas`, кроме окна `hole` возвышения `lift` (`bg-scrim`).
    pub(super) fn scrim(&self, canvas: &mut Canvas, scale: f32, hole: Option<(Rect, Lift)>) {
        let alpha = if self.dark() { SCRIM.0 } else { SCRIM.1 };
        let hole = hole.map(|(rect, lift)| {
            let shape = (rect.left, rect.right());
            (shape, rect.top, rect.height, lift.radius_of(rect, scale))
        });
        canvas.scrim((0, alpha), hole);
    }

    /// Рисует клавишу-подсказку `key` с левым краем `x`, посередине полосы с верхом `top` и
    /// высотой `height`; возвращает её ширину. На основной кнопке с заливкой `on` клавиша -
    /// обводка и надпись цветом надписи кнопки, приглушённо.
    pub(super) fn kbd(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        key: &str,
        (x, top, height): (f32, i32, usize),
        on: Option<u32>,
    ) -> f32 {
        let pad = KBD_PAD * scale;
        let width = self.measure(Face::Small, key, scale) + 2.0 * pad;
        let tall = size(KBD, scale);
        let y = top + (height as i32 - tall as i32) / 2;
        let ring = size(1.0, scale);
        let color = match on {
            Some(fill) => {
                let edge = blend(fill, self.theme.on_primary, KBD_ON);
                canvas.ringed((x, x + width), (y, tall), (pad, ring as f32), (edge, fill));
                edge
            }
            None => {
                canvas.round((x, x + width), y, tall, pad, self.raised_hover());
                let bottom = y + (tall - ring) as i32;
                canvas.fill(x + pad, x + width - pad, bottom, ring, self.raised_hair());
                self.theme.dim
            }
        };
        let at = (x + pad, Face::Small.centered(y, tall, scale));
        self.write(canvas, scale, Face::Small, key, at, color);

        width
    }

    /// Кольцо фокуса (`focus-ring`) вокруг места `rect` со скруглением `radius` в пикселях на
    /// поверхности `under`: зазор в пиксель цветом поверхности и кольцо `accent` в 2 пикселя.
    /// Рисуется до самого элемента: он ложится поверх.
    pub(super) fn focus_ring(
        &self,
        canvas: &mut Canvas,
        scale: f32,
        rect: Rect,
        radius: f32,
        under: u32,
    ) {
        let ring = size(FOCUS, scale);
        let edges = (rect.left - ring as f32, rect.right() + ring as f32);
        let place = (rect.top - ring as i32, rect.height + 2 * ring);
        let gap = size(1.0, scale) as f32;
        let accent = self.theme.accent;
        canvas.ringed(
            edges,
            place,
            (radius + ring as f32, ring as f32 - gap),
            (accent, under),
        );
    }

    /// Плашка-подсказка (`Lift::Chip`) с левым верхним углом `at`: текст `text` начертанием
    /// `face` и приглушённая подпись `hint` через промежуток (пустая не рисуется).
    pub(super) fn chip(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        at: (f32, i32),
        (face, text): (Face, &str),
        hint: &str,
    ) {
        let pad = CHIP_PAD * scale;
        let space = if hint.is_empty() {
            0.0
        } else {
            CHIP_GAP * scale
        };
        let wide =
            self.measure(face, text, scale) + space + self.measure(Face::Caption, hint, scale);
        let tall = size(CHIP, scale);
        let rect = Rect {
            left: at.0.round(),
            top: at.1,
            width: (wide + 2.0 * pad).round(),
            height: tall,
        };
        self.float(canvas, scale, rect, Lift::Chip);
        let x = rect.left + pad;
        let at = (x, face.centered(rect.top, tall, scale));
        let wrote = self.write(canvas, scale, face, text, at, self.theme.text);
        let at = (
            x + wrote + space,
            Face::Caption.centered(rect.top, tall, scale),
        );
        self.write(canvas, scale, Face::Caption, hint, at, self.theme.dim);
    }

    /// Подсказка кнопки под указателем из карты кадра (`Tip::Button`): плашка справа от кнопки
    /// поверх всего на холсте окна `canvas`.
    pub fn button_tip(&mut self, canvas: &mut Canvas, scale: f32) {
        let Some((rect, name, key)) = self.hits().find(self.hover).and_then(|hit| match hit.tip {
            Some(Tip::Button { name, key }) => Some((hit.rect, name, key)),
            _ => None,
        }) else {
            return;
        };
        let tall = size(CHIP, scale) as i32;
        let at = (
            rect.right() + CHIP_GAP * scale,
            rect.top + (rect.height as i32 - tall) / 2,
        );
        let canvas = &mut canvas.above(Layer::Over);
        self.chip(canvas, scale, at, (Face::Caption, name), key);
    }

    /// Ширина клавиши-подсказки `key`.
    pub(super) fn kbd_width(&mut self, key: &str, scale: f32) -> f32 {
        self.measure(Face::Small, key, scale) + 2.0 * KBD_PAD * scale
    }

    /// Рисует подвал списка в полосе `rect`: волосяная черта сверху, слева клавиши с
    /// подписями, справа `aside`.
    pub(super) fn list_foot(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        rect: Rect,
        keys: &[(&str, &str)],
        aside: &str,
    ) {
        let theme = self.theme;
        let ring = size(1.0, scale);
        canvas.fill(rect.left, rect.right(), rect.top, ring, self.raised_hair());
        let (pad, gap) = (FOOT_PAD * scale, FOOT_GAP * scale);
        let top = Face::Caption.centered(rect.top, rect.height, scale);
        let mut x = rect.left + pad;
        for (key, text) in keys {
            x += self.kbd(canvas, scale, key, (x, rect.top, rect.height), None) + 4.0 * scale;
            x += self.write(canvas, scale, Face::Caption, text, (x, top), theme.dim) + gap;
        }
        let width = self.measure(Face::Caption, aside, scale);
        let right = rect.right() - pad - width;
        self.write(canvas, scale, Face::Caption, aside, (right, top), theme.dim);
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
        Mask::new(((20.0, 40.0), 20, 20, 4.0), &[(4.0, 8.0, 0xff)]).apply(&mut canvas, 0, (0, 0));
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

    #[test]
    fn focus_ring_is_accent_around_a_gap_of_the_surface() {
        let painter = Painter::new();
        let theme = painter.theme;
        let width = 100;
        let mut pixels = vec![0; width * 60];
        let rect = Rect {
            left: 20.0,
            top: 10,
            width: 60.0,
            height: 32,
        };
        let canvas = &mut crate::paint::tests::whole(&mut pixels, width);
        painter.focus_ring(canvas, 1.0, rect, 6.0, theme.raised);
        let at = |x: usize| pixels[26 * width + x];
        // Зазор в пиксель цветом поверхности, дальше кольцо `accent` шириной в два.
        assert_eq!(
            (at(19), at(18), at(17), at(16)),
            (theme.raised, theme.accent, theme.accent, 0)
        );
    }

    #[test]
    fn chip_without_hint_is_as_wide_as_its_text() {
        let mut painter = Painter::new();
        let theme = painter.theme;
        let width = 300;
        let mut pixels = vec![theme.chrome; width * 40];
        let canvas = &mut crate::paint::tests::whole(&mut pixels, width);
        painter.chip(canvas, 1.0, (10.0, 8), (Face::Small, "1920 × 1080"), "");
        let text = painter.measure(Face::Small, "1920 × 1080", 1.0);
        let right = (10.0 + text + 2.0 * CHIP_PAD).round() as usize;
        let row = 20 * width;
        assert_eq!(pixels[row + right - 2], theme.raised);
        assert_ne!(pixels[row + right + 4], theme.raised);
    }

    #[test]
    fn button_tip_comes_from_the_map_right_of_the_lit_button() {
        let mut painter = Painter::new();
        let theme = painter.theme;
        let width = 300;
        let mut pixels = vec![theme.chrome; width * 60];
        let rect = Rect {
            left: 10.0,
            top: 20,
            width: 24.0,
            height: 24,
        };
        let frame = |painter: &mut Painter, pixels: &mut [u32], lit: bool| {
            painter.hover(if lit { Target::Rail } else { Target::Nothing });
            painter.begin();
            let canvas = &mut crate::paint::tests::whole(pixels, width);
            painter.hit(canvas, rect, Target::Rail, crate::paint::hits::Role::Button);
            let tip = Tip::Button {
                name: "Файлы",
                key: "· Alt+1",
            };
            painter.tip(Target::Rail, tip.clone());
            painter.button_tip(canvas, 1.0);
            assert_eq!(painter.hits().aim((20.0, 30.0)).tip, Some(tip));
        };
        frame(&mut painter, &mut pixels, false);
        assert!(pixels.iter().all(|&pixel| pixel == theme.chrome));
        frame(&mut painter, &mut pixels, true);
        // Плашка - справа от кнопки на её высоте, кнопку не закрывает.
        let x = (rect.right() + CHIP_GAP + 4.0) as usize;
        assert_eq!(pixels[32 * width + x], theme.raised);
        assert_eq!(pixels[32 * width + 20], theme.chrome);
    }

    #[test]
    fn tip_goes_only_to_the_element_just_left() {
        let mut painter = Painter::new();
        let mut pixels = vec![0; 100 * 40];
        let canvas = crate::paint::tests::whole(&mut pixels, 100);
        let rect = Rect {
            left: 0.0,
            top: 0,
            width: 20.0,
            height: 20,
        };
        painter.begin();
        painter.hit(
            &canvas,
            rect,
            Target::Footer,
            crate::paint::hits::Role::Button,
        );
        let tip = Tip::Button {
            name: "a",
            key: "b",
        };
        painter.tip(Target::Rail, tip.clone());
        assert_eq!(painter.hits().aim((5.0, 5.0)).tip, None);
        painter.tip(Target::Footer, tip.clone());
        assert_eq!(painter.hits().aim((5.0, 5.0)).tip, Some(tip));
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
            Lift::High,
        );
        println!(
            "первое окно с маской тени: {:.2} мс",
            started.elapsed().as_secs_f64() * 1000.0
        );
        let started = std::time::Instant::now();
        for _ in 0..20 {
            let mut canvas = Canvas::new(&mut pixels, width, area);
            painter.float(&mut canvas, 1.0, rect, Lift::High);
        }
        println!(
            "окно 1160x740, тень из кэша: {:.2} мс",
            started.elapsed().as_secs_f64() * 1000.0 / 20.0
        );
        let started = std::time::Instant::now();
        for _ in 0..20 {
            let mut canvas = Canvas::new(&mut pixels, width, area);
            painter.scrim(&mut canvas, 1.0, Some((rect, Lift::High)));
        }
        println!(
            "затемнение: {:.2} мс",
            started.elapsed().as_secs_f64() * 1000.0 / 20.0
        );
    }
}
