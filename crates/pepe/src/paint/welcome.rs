//! Стартовый экран: пункт "Открыть папку" и недавние проекты.

use std::path::PathBuf;

use super::{Area, Canvas, Face, Hover, Painter, line_height, text_height};

const OPEN: &str = "Открыть папку…    Ctrl+O";
const HEADING: &str = "Недавние проекты";

/// Строки стартового экрана, считая от верха редактора: заголовок, пункт "Открыть папку",
/// подпись списка и первый недавний проект.
const WELCOME_TITLE: usize = 1;
const WELCOME_OPEN: usize = 3;
const WELCOME_RECENT: usize = 6;

/// Отступ строк стартового экрана от левого края, в символах.
const WELCOME_LEFT: f32 = 4.0;

/// Сколько недавних проектов помещается на стартовом экране в редакторе высотой `height`:
/// строки, не поместившиеся целиком над строкой статуса, не показаны.
pub fn welcome_fit(height: usize, scale: f32) -> usize {
    (text_height(height, scale) / line_height(scale)).saturating_sub(WELCOME_RECENT)
}

/// Строка списка стартового экрана под точкой на высоте `y` от верха редактора высотой `height`:
/// ноль - пункт "Открыть папку", дальше недавние проекты по порядку.
pub fn welcome_row(y: f64, height: usize, scale: f32) -> Option<usize> {
    let row = (y / line_height(scale) as f64) as usize;
    match row {
        // Строка статуса и всё ниже неё - не список.
        _ if row >= text_height(height, scale) / line_height(scale) => None,
        WELCOME_OPEN => Some(0),
        WELCOME_RECENT.. => {
            Some(row - WELCOME_RECENT + 1).filter(|&row| row <= welcome_fit(height, scale))
        }
        _ => None,
    }
}

impl Painter {
    /// Рисует стартовый экран поверх пустого редактора: пункт "Открыть папку" и недавние
    /// проекты `recent` с подписями; строка `picked` выделена.
    pub fn welcome(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        recent: &[(PathBuf, String)],
        picked: usize,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let width = width as f32;
        let line_height = line_height(scale);
        let recent = &recent[..recent.len().min(welcome_fit(height, scale))];
        let left = WELCOME_LEFT * self.cell_width(scale);
        let heading = (!recent.is_empty()).then_some((WELCOME_RECENT - 1, HEADING, theme.dim));
        let fixed = [
            (WELCOME_TITLE, "PepeCode", theme.dim),
            (WELCOME_OPEN, OPEN, theme.text),
        ];
        let projects = recent.iter().enumerate();
        let projects =
            projects.map(|(index, (_, label))| (WELCOME_RECENT + index, &**label, theme.text));
        let chosen = match picked.checked_sub(1) {
            Some(index) => WELCOME_RECENT + index,
            None => WELCOME_OPEN,
        };
        let pointed = match self.hover {
            Hover::Welcome(0) => Some(WELCOME_OPEN),
            Hover::Welcome(index) => Some(WELCOME_RECENT + index - 1),
            _ => None,
        };
        for (row, text, color) in fixed.into_iter().chain(heading).chain(projects) {
            // Строка, не поместившаяся над строкой статуса, не рисуется.
            if (row + 1) * line_height > text_height(height, scale) {
                continue;
            }
            let top = (row * line_height) as i32;
            if row == chosen {
                canvas.fill(0.0, width, top, line_height, theme.selection);
            } else if pointed == Some(row) {
                let lit = theme.hover;
                canvas.fill(0.0, width, top, line_height, lit);
            }
            self.write(canvas, scale, Face::Code, text, (left, top), color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;

    const SELECTION: u32 = Theme::DARK.selection;

    fn height_of_status() -> usize {
        1000 - text_height(1000, 1.0)
    }
    const WIDTH: usize = 1000;
    const HEIGHT: usize = 200;

    #[test]
    fn welcome_rows_are_found_and_the_picked_one_is_highlighted() {
        let row = line_height(1.0) as f64;
        // Редактор в 10 строк: девять строк текста и строка статуса.
        let status = height_of_status();
        let height = line_height(1.0) * 9 + status;
        let at = |rows: f64| welcome_row(row * rows, height, 1.0);
        assert_eq!(at(1.5), None);
        assert_eq!(at(3.5), Some(0));
        assert_eq!(at(5.5), None);
        assert_eq!(at(6.5), Some(1));
        assert_eq!(at(8.5), Some(3));
        // Строка статуса и всё ниже неё - не список.
        assert_eq!(at(9.5), None);
        assert_eq!(welcome_fit(height, 1.0), 3);
        assert_eq!(welcome_fit(line_height(1.0) * 3 + status, 1.0), 0);
        // Редактор в 4 строки: на строке пункта "Открыть папку" стоит строка статуса.
        assert_eq!(
            welcome_row(row * 3.5, line_height(1.0) * 3 + status, 1.0),
            None
        );

        let area = Area {
            left: 0,
            top: 0,
            width: WIDTH,
            height: HEIGHT,
        };
        let recent = [
            ("/p/a".into(), "~/a".to_owned()),
            ("/p/b".into(), "~/b".to_owned()),
        ];
        let mut pixels = vec![0; WIDTH * HEIGHT];
        Painter::new().welcome(&mut Canvas::new(&mut pixels, WIDTH, area), 1.0, &recent, 2);
        let row = line_height(1.0);

        // Выделен второй недавний проект, а не пункт "Открыть папку" и не первый проект.
        // В области в 200 пикселей над строкой статуса помещаются оба проекта.
        assert_eq!(pixels[7 * row * WIDTH], SELECTION);
        assert_eq!(pixels[8 * row * WIDTH], 0);
        assert_eq!(pixels[6 * row * WIDTH], 0);
        assert_eq!(pixels[3 * row * WIDTH], 0);
        let open = &pixels[3 * row * WIDTH..4 * row * WIDTH];
        assert!(open.iter().any(|&pixel| pixel != 0));
    }
}
