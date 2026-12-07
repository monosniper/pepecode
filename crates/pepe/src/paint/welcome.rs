//! Стартовый экран по доске "Стартовый экран": колонка 680 посередине области редактора -
//! знак и имя, кнопка "Открыть папку" и недавние проекты строками 52.

use std::path::PathBuf;

use winit::window::CursorIcon;

use super::{Area, Canvas, Face, Painter, Rect, Target, blend, icons, size, title::shrink};

/// Размеры доски при масштабе 1: колонка 680 с полями 24, отступ сверху 48, знак 88, кнопка
/// 32 через 116 от верха, заголовок списка через 184, строки 52 через 218 (поиска проекта
/// нет), поле снизу 24.
const COLUMN: f32 = 680.0;
const SIDE: f32 = 24.0;
const TOP: f32 = 48.0;
const LOGO: f32 = 88.0;
const BUTTON_TOP: f32 = 116.0;
const BUTTON: f32 = 32.0;
const BUTTON_PAD: f32 = 16.0;
const HEADING_TOP: f32 = 184.0;
const ROWS_TOP: f32 = 218.0;
const ROW: f32 = 52.0;
const BOTTOM: f32 = 24.0;
const OPEN: &str = "Открыть папку";
const OPEN_KEY: &str = "Ctrl+O";

/// Левый край текста колонки и верх экрана в области шириной `width`.
fn origin(width: usize, scale: f32) -> (f32, f32) {
    let column = (COLUMN * scale).min(width as f32);

    ((width as f32 - column) / 2.0 + SIDE * scale, TOP * scale)
}

/// Сколько недавних проектов помещается в области высотой `height`.
pub fn welcome_fit(height: usize, scale: f32) -> usize {
    let room = height as f32 - (TOP + ROWS_TOP + BOTTOM) * scale;

    (room / (ROW * scale)).max(0.0) as usize
}

impl Painter {
    /// Края кнопки "Открыть папку" с левым краем `left`.
    fn open_button(&mut self, left: f32, scale: f32) -> (f32, f32) {
        let pad = BUTTON_PAD * scale;
        let width = pad
            + self.sign_width(scale, icons::FOLDER)
            + 8.0 * scale
            + self.measure(Face::Body, OPEN, scale)
            + 8.0 * scale
            + self.kbd_width(OPEN_KEY, scale)
            + pad;

        (left, left + width)
    }

    /// Рисует стартовый экран поверх пустого редактора: знак, кнопку "Открыть папку" и недавние
    /// проекты `recent` (путь и подпись); строка `picked` выбрана клавишами.
    pub fn welcome(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        recent: &[(PathBuf, String)],
        picked: usize,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let (left, top) = origin(width, scale);
        let pointed = match self.hover {
            Target::Welcome(row) => Some(row),
            _ => None,
        };
        // Знак: значок приложения 88.
        let side = size(LOGO, scale);
        let stale = (self.logo_scaled.as_ref()).is_none_or(|(known, _)| *known != side);
        if let Some(picture) = self.favicon.as_ref().filter(|_| stale) {
            self.logo_scaled = Some((side, shrink(picture, side)));
        }
        if let Some((_, pixels)) = &self.logo_scaled {
            for (y, source) in pixels.chunks_exact(side).enumerate() {
                let row = canvas.row(top as usize + y);
                for (column, &pixel) in source.iter().enumerate() {
                    if let Some(target) = row.get_mut(left as usize + column) {
                        *target = blend(*target, pixel & 0xff_ffff, pixel >> 24);
                    }
                }
            }
        }
        let name_left = left + (LOGO + 12.0) * scale;
        let name_top = top as i32 + (17.0 * scale) as i32;
        self.write(
            canvas,
            scale,
            Face::Display,
            "PepeCode",
            (name_left, name_top),
            theme.text,
        );
        let version = concat!("версия ", env!("CARGO_PKG_VERSION"));
        let version_top = top as i32 + (53.0 * scale) as i32;
        self.write(
            canvas,
            scale,
            Face::Small,
            version,
            (name_left, version_top),
            theme.dim,
        );

        // Кнопка "Открыть папку": основная, клавиша-подсказка внутри.
        let (from, to) = self.open_button(left, scale);
        let button_top = (top + BUTTON_TOP * scale) as i32;
        let tall = size(BUTTON, scale);
        let button = Rect {
            left: from,
            top: button_top,
            width: to - from,
            height: tall,
        };
        self.hit(canvas, button, Target::Welcome(0), CursorIcon::Pointer);
        let fill = match pointed == Some(0) {
            true => theme.primary_hover,
            false => theme.primary,
        };
        if picked == 0 {
            let glow = blend(theme.background, theme.accent, 0x29);
            let ring = 3.0 * scale;
            canvas.round(
                (from - ring, to + ring),
                button_top - ring as i32,
                tall + 2 * ring as usize,
                6.0 * scale + ring,
                glow,
            );
        }
        canvas.round((from, to), button_top, tall, 6.0 * scale, fill);
        let mut x = from + BUTTON_PAD * scale;
        let sign_top = Face::Icon.centered(button_top, tall, scale);
        self.sign(canvas, scale, icons::FOLDER, x, sign_top, theme.on_primary);
        x += self.sign_width(scale, icons::FOLDER) + 8.0 * scale;
        let text_top = Face::Body.centered(button_top, tall, scale);
        x += self.write(
            canvas,
            scale,
            Face::Body,
            OPEN,
            (x, text_top),
            theme.on_primary,
        ) + 8.0 * scale;
        let key = self.measure(Face::Small, OPEN_KEY, scale) + 8.0 * scale;
        let key_tall = size(18.0, scale);
        let key_top = button_top + (tall as i32 - key_tall as i32) / 2;
        canvas.round(
            (x, x + key),
            key_top,
            key_tall,
            4.0 * scale,
            theme.on_primary,
        );
        canvas.round(
            (x + 1.0, x + key - 1.0),
            key_top + 1,
            key_tall - 2,
            3.0 * scale,
            fill,
        );
        let key_text = Face::Small.centered(key_top, key_tall, scale);
        self.write(
            canvas,
            scale,
            Face::Small,
            OPEN_KEY,
            (x + 4.0 * scale, key_text),
            theme.on_primary,
        );

        let fit = welcome_fit(height, scale);
        let recent = &recent[..recent.len().min(fit)];
        if recent.is_empty() {
            return;
        }
        let heading_top = (top + HEADING_TOP * scale) as i32;
        self.write(
            canvas,
            scale,
            Face::Title,
            "Недавние проекты",
            (left, heading_top),
            theme.text,
        );
        let hint = "Enter - открыть";
        let right = left + (COLUMN - 2.0 * SIDE) * scale;
        let hint_left = right - self.measure(Face::Caption, hint, scale);
        let hint_top = heading_top + (2.0 * scale) as i32;
        self.write(
            canvas,
            scale,
            Face::Caption,
            hint,
            (hint_left, hint_top),
            theme.dim,
        );
        let row = size(ROW, scale);
        let place = (
            left - 8.0 * scale,
            left - 8.0 * scale + (COLUMN - 32.0) * scale,
        );
        for (index, (path, label)) in recent.iter().enumerate() {
            let y = (top + ROWS_TOP * scale) as i32 + (index * row) as i32;
            let line = Rect {
                left: place.0,
                top: y,
                width: place.1 - place.0,
                height: row,
            };
            self.hit(
                canvas,
                line,
                Target::Welcome(index + 1),
                CursorIcon::Pointer,
            );
            let fill = match () {
                _ if picked == index + 1 => Some(blend(theme.background, theme.accent, 0x29)),
                _ if pointed == Some(index + 1) => {
                    Some(blend(theme.background, theme.text, super::FILL_HOVER))
                }
                _ => None,
            };
            if let Some(fill) = fill {
                canvas.round(place, y, row, 6.0 * scale, fill);
            }
            let name = path
                .file_name()
                .map_or_else(|| label.clone(), |name| name.to_string_lossy().into_owned());
            let room = place.1 - place.0 - 16.0 * scale;
            let name = self.fit(Face::Strong, &name, room, scale).into_owned();
            self.write(
                canvas,
                scale,
                Face::Strong,
                &name,
                (left, y + (7.0 * scale) as i32),
                theme.text,
            );
            let label = self.fit(Face::Small, label, room, scale).into_owned();
            let color = if picked == index + 1 {
                theme.muted
            } else {
                theme.dim
            };
            self.write(
                canvas,
                scale,
                Face::Small,
                &label,
                (left, y + (29.0 * scale) as i32),
                color,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welcome_rows_are_found_where_they_are_drawn() {
        let mut painter = Painter::new();
        let area = Area {
            left: 0,
            top: 0,
            width: 1150,
            height: 600,
        };
        let (left, top) = origin(area.width, 1.0);
        // Высоты хватает на пять строк: шестой нет.
        assert_eq!(welcome_fit(600, 1.0), 5);
        assert_eq!(welcome_fit(100, 1.0), 0);
        let recent: Vec<(PathBuf, String)> = (0..7)
            .map(|index| (format!("/p/{index}").into(), format!("~/{index}")))
            .collect();
        let mut pixels = vec![0; 1150 * 600];
        let mut canvas = Canvas::new(&mut pixels, 1150, area);
        painter.welcome(&mut canvas, 1.0, &recent, 2);
        let at = |x: f32, y: f32| {
            let hit = painter.hits().at((f64::from(x), f64::from(y)));
            hit.map(|hit| hit.target)
        };
        assert_eq!(
            at(left + 10.0, top + BUTTON_TOP + 10.0),
            Some(Target::Welcome(0))
        );
        // Правее кнопки - мимо.
        assert_eq!(at(left + 600.0, top + BUTTON_TOP + 10.0), None);
        assert_eq!(
            at(left + 10.0, top + ROWS_TOP + 5.0),
            Some(Target::Welcome(1))
        );
        let second = top + ROWS_TOP + ROW + 5.0;
        assert_eq!(at(left + 300.0, second), Some(Target::Welcome(2)));
        assert_eq!(at(left + 10.0, top + ROWS_TOP + 5.0 * ROW + 5.0), None);
        // Выбрана вторая строка: её подложка есть, у первой - нет.
        let pixel = |row: usize| {
            pixels[(top + ROWS_TOP + ROW * row as f32 + 2.0) as usize * 1150 + left as usize]
        };
        assert_ne!(pixel(1), 0);
        assert_eq!(pixel(0), 0);
    }
}
