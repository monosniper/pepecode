//! Окошко вопроса посреди редактора по доскам "Файл изменён на диске" и "Файл удалён":
//! затемнение, поднятое окно 540 с тенью e2, значок и заголовок 16/22, пояснение 13/20 с
//! переносом по измеренной ширине, кнопки справа - выбранная клавишами основная.

use winit::window::CursorIcon;

use super::{
    Area, Canvas, Face, Layer, Painter, Rect, Target, blend, button::Ghost, float::Lift, icons,
    size,
};

/// Размеры доски при масштабе 1: ширина 540, поля 20/24/16, шапка 24, промежутки 8 и 20,
/// строка пояснения 20, кнопки 32 с полями 16 через 8.
const WIDTH: f32 = 540.0;
const PAD_TOP: f32 = 20.0;
const PAD_SIDE: f32 = 24.0;
const PAD_BOTTOM: f32 = 16.0;
const HEAD: f32 = 24.0;
const HEAD_GAP: f32 = 8.0;
const BODY_LINE: f32 = 20.0;
const FOOT_GAP: f32 = 20.0;
const BUTTON: f32 = 32.0;
const BUTTON_PAD: f32 = 16.0;
const BUTTON_GAP: f32 = 8.0;

/// Вопрос для отрисовки: заголовок, имя файла, пояснение после него, кнопки.
pub type Dialog<'a> = (&'a str, &'a str, &'a str, &'a [&'a str]);

/// Где стоит окошко, строки пояснения и кнопки.
struct Place {
    rect: Rect,
    /// Строки пояснения: первая начинается после имени файла.
    lines: Vec<String>,
    /// Ширина плашки имени файла.
    chip: f32,
    /// Левый и правый край каждой кнопки.
    buttons: Vec<(f32, f32)>,
    /// Верх ряда кнопок.
    foot: i32,
}

impl Painter {
    fn place(&mut self, scale: f32, (_, name, text, buttons): Dialog, area: Area) -> Place {
        let width = (WIDTH * scale)
            .min(area.width as f32 - 16.0 * scale)
            .max(0.0);
        let room = width - 2.0 * PAD_SIDE * scale;
        let chip = self.measure(Face::Mono, name, scale) + 8.0 * scale;
        // Пояснение переносится по словам; первая строка - после плашки имени.
        let mut lines = vec![String::new()];
        let mut used = chip + 4.0 * scale;
        for word in text.split_inclusive(' ') {
            let wide = self.measure(Face::Body, word, scale);
            if used + wide > room && !lines.last().is_some_and(String::is_empty) {
                lines.push(String::new());
                used = 0.0;
            }
            lines.last_mut().expect("строк хотя бы одна").push_str(word);
            used += wide;
        }
        let body = lines.len() as f32 * BODY_LINE * scale;
        let height = (PAD_TOP + HEAD + HEAD_GAP + FOOT_GAP + BUTTON + PAD_BOTTOM) * scale + body;
        let left = ((area.width as f32 - width) / 2.0).max(0.0);
        let top = ((area.height as f32 - height) / 3.0).max(0.0) as i32;
        let foot = top + (height - (PAD_BOTTOM + BUTTON) * scale) as i32;
        // Кнопки прижаты к правому краю.
        let mut right = left + width - PAD_SIDE * scale;
        let mut places: Vec<(f32, f32)> = (buttons.iter().rev())
            .map(|label| {
                let size = self.measure(Face::Strong, label, scale) + 2.0 * BUTTON_PAD * scale;
                let place = (right - size, right);
                right -= size + BUTTON_GAP * scale;

                place
            })
            .collect();
        places.reverse();

        Place {
            rect: Rect {
                left,
                top,
                width,
                height: height as usize,
            },
            lines,
            chip,
            buttons: places,
            foot,
        }
    }

    /// Рисует окошко над затемнённым редактором: кнопка `focused` выбрана клавишами (основная,
    /// в кольце фокуса), под указателем - подсвечена.
    pub fn question(&mut self, canvas: &mut Canvas, scale: f32, dialog: Dialog, focused: usize) {
        let theme = self.theme;
        let place = self.place(scale, dialog, canvas.area);
        let (title, name, _, buttons) = dialog;
        let canvas = &mut canvas.above(Layer::Modal);
        // Затемнённый редактор под окошком не нажимается.
        let whole = Rect {
            left: 0.0,
            top: 0,
            width: canvas.area.width as f32,
            height: canvas.area.height,
        };
        self.surface(canvas, whole);
        self.scrim(canvas, scale, Some((place.rect, Lift::High)));
        self.float(canvas, scale, place.rect, Lift::High);
        let Rect { left, top, .. } = place.rect;
        let x = left + PAD_SIDE * scale;
        let head = top + (PAD_TOP * scale) as i32;
        let head_tall = size(HEAD, scale);
        let sign_top = Face::Icon.centered(head, head_tall, scale);
        self.sign(canvas, scale, icons::WARNING, x, sign_top, theme.warning);
        let title_left = x + self.sign_width(scale, icons::WARNING) + 8.0 * scale;
        let title_top = Face::Dialog.centered(head, head_tall, scale);
        self.write(
            canvas,
            scale,
            Face::Dialog,
            title,
            (title_left, title_top),
            theme.text,
        );
        let line = size(BODY_LINE, scale);
        let body = head + (head_tall as f32 + HEAD_GAP * scale) as i32;
        // Имя файла - плашкой кода, пояснение - следом.
        let chip_top = body + (line as i32 - size(18.0, scale) as i32) / 2;
        let fill = blend(theme.raised, theme.text, super::FILL_HOVER);
        canvas.round(
            (x, x + place.chip),
            chip_top,
            size(18.0, scale),
            4.0 * scale,
            fill,
        );
        let name_top = Face::Mono.centered(body, line, scale);
        self.write(
            canvas,
            scale,
            Face::Mono,
            name,
            (x + 4.0 * scale, name_top),
            theme.text,
        );
        for (index, text) in place.lines.iter().enumerate() {
            let y = body + (index * line) as i32;
            let from = if index == 0 {
                x + place.chip + 4.0 * scale
            } else {
                x
            };
            let at = (from, Face::Body.centered(y, line, scale));
            self.write(canvas, scale, Face::Body, text.trim_end(), at, theme.muted);
        }
        let tall = size(BUTTON, scale);
        for (index, (&(from, to), label)) in place.buttons.iter().zip(buttons).enumerate() {
            let hovered = self.hover == Target::Question(index);
            let radius = 6.0 * scale;
            let button = Rect {
                left: from,
                top: place.foot,
                width: to - from,
                height: tall,
            };
            let color = match index == focused {
                true => {
                    let target = Target::Question(index);
                    self.hit(canvas, button, target, CursorIcon::Pointer);
                    let ring = 3.0 * scale;
                    let glow = (from - ring, to + ring);
                    let outer = tall + 2 * ring as usize;
                    canvas.round(
                        glow,
                        place.foot - ring as i32,
                        outer,
                        radius + ring,
                        theme.accent,
                    );
                    let gap = (from - 1.0, to + 1.0);
                    canvas.round(gap, place.foot - 1, tall + 2, radius + 1.0, theme.raised);
                    let fill = if hovered {
                        theme.primary_hover
                    } else {
                        theme.primary
                    };
                    canvas.round((from, to), place.foot, tall, radius, fill);
                    theme.on_primary
                }
                false => {
                    let ghost = Ghost {
                        rect: button,
                        radius: 6.0,
                        surface: theme.raised,
                        target: Target::Question(index),
                    };
                    self.ghost(canvas, scale, ghost, false, theme.text)
                }
            };
            let text_top = Face::Strong.centered(place.foot, tall, scale);
            let at = (from + BUTTON_PAD * scale, text_top);
            self.write(canvas, scale, Face::Strong, *label, at, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_are_hit_where_they_are_drawn_and_text_wraps() {
        let mut painter = Painter::new();
        let area = Area {
            left: 0,
            top: 0,
            width: 1000,
            height: 700,
        };
        let long = "изменён на диске; во вкладке несохранённые правки, и их можно записать поверх или взять текст с диска вместо них.";
        let dialog = (
            "Файл изменён на диске",
            "SessionService.php",
            long,
            &["Взять с диска", "Записать мои"][..],
        );
        let place = painter.place(1.0, dialog, area);
        assert!(place.lines.len() >= 2);
        assert_eq!(place.rect.width, WIDTH);
        let (from, to) = place.buttons[1];
        assert_eq!(to, place.rect.left + WIDTH - PAD_SIDE);
        let mut pixels = vec![0; 1000 * 700];
        let mut canvas = crate::paint::tests::whole(&mut pixels, 1000);
        let text = Target::Zone(super::super::Zone::Pane);
        painter.zone(&canvas, super::super::Zone::Pane, CursorIcon::Text);
        painter.question(&mut canvas, 1.0, dialog, 1);
        let y = f64::from(place.foot) + 10.0;
        let hit = |x: f32| painter.hits().at((f64::from(x), y)).map(|hit| hit.target);
        assert_eq!(hit(from + 5.0), Some(Target::Question(1)));
        assert_eq!(hit(place.buttons[0].0 + 5.0), Some(Target::Question(0)));
        // Мимо кнопок, и даже мимо окошка, редактор под затемнением не нажимается.
        let float = Some(Target::Zone(super::super::Zone::Float));
        assert_eq!(hit(from - 4.0), float);
        assert_eq!(hit(2.0), float);
        assert_ne!(hit(2.0), Some(text));
        // Внутри окна - заливка поднятой поверхности, кнопка выбрана основной.
        let inside = pixels[(place.rect.top as usize + 4) * 1000 + place.rect.left as usize + 40];
        assert_eq!(inside, painter.theme.raised);
        let button = pixels[(place.foot as usize + 2) * 1000 + from as usize + 2];
        assert_eq!(button, painter.theme.primary);
    }
}
