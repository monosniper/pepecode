//! Поднятые поверхности: окошки и меню с тенью, кольцом и верхним светом, затемнение под окном
//! поиска по проекту; общие части окошек: клавиша-подсказка, подвал с клавишами, поле ввода по
//! измеренной ширине, кнопка-значок.

use super::{
    Canvas, FILL_ACTIVE, FILL_HOVER, Face, Input, Painter, Rect, blend, canvas::Mask, labels, size,
};

/// Возвышение поднятой поверхности.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lift {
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
    pub fn radius(self) -> f32 {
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

/// Доли поверх `raised`: выбор в списке с фокусом (`snout-row`, доля `accent`), верхний свет
/// (`shadow-toplight`), черта (`line-hair`).
const PICKED: u32 = 0x29;
const TOPLIGHT: u32 = 0x21;
const HAIR: u32 = 0x17;
/// Цвет тени светлых тем и затемнение (`bg-scrim`) в тёмной и светлой теме.
const LIGHT_SHADOW: u32 = 0x2a2014;
const SCRIM: (u32, u32) = (0x8c, 0x47);
/// Высота клавиши-подсказки, её поля и скругление (`Kbd`).
const KBD: f32 = 18.0;
const KBD_PAD: f32 = 4.0;
/// Подвал списка (`pc-list-foot`): высота, поля, промежуток между пунктами.
pub const FOOT: f32 = 28.0;
const FOOT_PAD: f32 = 12.0;
const FOOT_GAP: f32 = 12.0;
/// Сколько масок тени помнит отрисовщик: окошек на экране одновременно немного.
const SHADOWS: usize = 4;
/// Курсор поля - брусок шириной 2.
const CARET: f32 = 2.0;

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

    /// Выбранная строка на поднятой поверхности (`snout-row`).
    pub(super) fn raised_picked(&self) -> u32 {
        blend(self.theme.raised, self.theme.accent, PICKED)
    }

    /// Волосяная черта на поднятой поверхности (`line-hair`).
    pub(super) fn raised_hair(&self) -> u32 {
        self.on_raised(HAIR)
    }

    /// Рисует поднятую поверхность `rect` возвышения `lift`: тень, кольцо `strong`, заливка
    /// `raised` и верхний свет (в светлых темах - тёмная нижняя кромка).
    pub(super) fn float(&mut self, canvas: &mut Canvas, scale: f32, rect: Rect, lift: Lift) {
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
    /// высотой `height`; возвращает её ширину.
    pub(super) fn kbd(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        key: &str,
        (x, top, height): (f32, i32, usize),
    ) -> f32 {
        let pad = KBD_PAD * scale;
        let width = self.measure(Face::Small, key, scale) + 2.0 * pad;
        let tall = size(KBD, scale);
        let y = top + (height as i32 - tall as i32) / 2;
        canvas.round((x, x + width), y, tall, pad, self.raised_hover());
        let ring = size(1.0, scale);
        let hair = self.raised_hair();
        canvas.fill(
            x + pad,
            x + width - pad,
            y + (tall - ring) as i32,
            ring,
            hair,
        );
        let at = (x + pad, Face::Small.centered(y, tall, scale));
        self.write(canvas, scale, Face::Small, key, at, self.theme.dim);

        width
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
            x += self.kbd(canvas, scale, key, (x, rect.top, rect.height)) + 4.0 * scale;
            x += self.write(canvas, scale, Face::Caption, text, (x, top), theme.dim) + gap;
        }
        let width = self.measure(Face::Caption, aside, scale);
        let right = rect.right() - pad - width;
        self.write(canvas, scale, Face::Caption, aside, (right, top), theme.dim);
    }

    /// Сдвиг текста поля шириной `width` влево: курсор всегда виден.
    fn field_shift(&mut self, face: Face, scale: f32, width: f32, input: Input) -> f32 {
        let laid = labels::label(&mut self.labels, &mut self.fonts, face, input.text, scale);
        let at = stop(&laid.stops, input.caret);

        (at + CARET * scale - width).max(0.0)
    }

    /// Рисует текст поля `input` моноширинным начертанием `face` с левого края `x` и верха
    /// строки начертания `y`, не шире `width`: выделение на подложке, курсор - брусок 2.
    pub(super) fn field(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        face: Face,
        (x, y, width): (f32, i32, f32),
        input: Input,
    ) {
        let theme = self.theme;
        let shift = self.field_shift(face, scale, width, input);
        let line = face.line(scale);
        let left = x.max(0.0);
        let mut clip = canvas.part(left as usize, 0, width.ceil() as usize, usize::MAX);
        let origin = x - left.floor() - shift;
        let laid = labels::label(&mut self.labels, &mut self.fonts, face, input.text, scale);
        let stops = laid.stops.clone();
        if let Some((from, to)) = input.selection {
            let (from, to) = (stop(&stops, from), stop(&stops, to));
            clip.fill(origin + from, origin + to, y, line, theme.selection);
        }
        let laid = labels::label(&mut self.labels, &mut self.fonts, face, input.text, scale);
        super::draw(
            &mut clip,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            origin,
            y,
            theme.text,
        );
        let caret = origin + stop(&stops, input.caret);
        let thick = (CARET * scale).round().max(1.0);
        clip.fill(caret, caret + thick, y, line, theme.cursor);
    }

    /// Символ поля `input` (как в `field`) у точки `dx` от левого края поля: ближайшая граница.
    pub(super) fn field_at(
        &mut self,
        face: Face,
        scale: f32,
        width: f32,
        input: Input,
        dx: f64,
    ) -> usize {
        let shift = self.field_shift(face, scale, width, input);
        let laid = labels::label(&mut self.labels, &mut self.fonts, face, input.text, scale);
        let x = dx as f32 + shift;
        let count = input.text.chars().count();

        (0..=count)
            .min_by(|&a, &b| {
                let (a, b) = (stop(&laid.stops, a) - x, stop(&laid.stops, b) - x);
                a.abs().total_cmp(&b.abs())
            })
            .unwrap_or(0)
    }

    /// Рисует кнопку-значок `sign` в квадрате `rect`: под указателем (`lit`) - подложка и
    /// цвет текста, включённая (`on`) - подложка `fill-active`.
    pub(super) fn icon_button(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        sign: char,
        rect: Rect,
        (lit, on): (bool, bool),
    ) {
        let theme = self.theme;
        let fill = match (lit, on) {
            (_, true) => Some(self.raised_active()),
            (true, false) => Some(self.raised_hover()),
            _ => None,
        };
        if let Some(fill) = fill {
            canvas.round(
                (rect.left, rect.right()),
                rect.top,
                rect.height,
                4.0 * scale,
                fill,
            );
        }
        let width = self.sign_width(scale, sign);
        let x = rect.left + (rect.width - width) / 2.0;
        let y = Face::Icon.centered(rect.top, rect.height, scale);
        let color = if lit || on { theme.text } else { theme.dim };
        self.sign(canvas, scale, sign, x, y, color);
    }
}

/// Граница символа `index` по границам `stops` разложенной строки; за концом - её конец.
fn stop(stops: &[f32], index: usize) -> f32 {
    stops
        .get(index)
        .or(stops.last())
        .copied()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::Area;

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
    fn field_keeps_the_caret_in_view_and_hits_the_nearest_boundary() {
        let mut painter = Painter::new();
        let text = "a".repeat(100);
        let input = |caret| Input {
            text: &text,
            caret,
            selection: None,
        };
        let cell = painter.measure(Face::Mono, "a", 1.0);
        assert_eq!(painter.field_shift(Face::Mono, 1.0, 50.0, input(0)), 0.0);
        let shift = painter.field_shift(Face::Mono, 1.0, 50.0, input(100));
        assert!(shift > 0.0 && 100.0 * cell - shift <= 50.0);
        assert_eq!(
            painter.field_at(Face::Mono, 1.0, 500.0, input(0), f64::from(3.4 * cell)),
            3
        );
        let end = painter.field_at(Face::Mono, 1.0, 50.0, input(100), 49.0);
        assert!((97..=100).contains(&end));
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
