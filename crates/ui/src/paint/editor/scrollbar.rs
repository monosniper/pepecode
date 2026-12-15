//! Полоса прокрутки редактора: черта, ползунок, отметки строки курсора и замечаний.

use crate::paint::{kit, *};

/// Ширина полосы прокрутки у правого края кадра и ширина ползунка посередине неё.
const BAR_WIDTH: f32 = 14.0;
const THUMB_WIDTH: f32 = 6.0;
/// Отметки у правого края: толщина, длина отметки замечания, отступ отметки строки курсора
/// от краёв полосы.
const MARK_THICK: f32 = 2.0;
const PROBLEM_MARK: f32 = 4.0;
/// Сколько пикселей над и под отметкой замечания ещё ловят указатель, при масштабе 1.
const MARK_REACH: f32 = 2.0;
const CARET_MARK_INSET: f32 = 2.0;
/// Наименьшая длина ползунка.
const THUMB_MIN: f32 = 24.0;

impl Painter {
    /// Рисует полосу прокрутки поверх редактора: волосяную черту у её левого края и ползунок
    /// посередине; `alpha` - её видимость от 0 до 255.
    pub fn bar(&self, canvas: &mut Canvas, scale: f32, editor: &Editor, alpha: u32) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let Some((top, length)) = thumb(height, scale, editor) else {
            return;
        };
        let track = bar_left(width, scale);
        let hair = (track + size(1.0, scale)).min(width);
        for y in 0..height {
            for pixel in &mut canvas.row(y)[track..hair] {
                *pixel = blend(*pixel, theme.hair, alpha);
            }
        }
        let (left, right) = thumb_columns(width, scale);
        let (top, bottom) = (top as usize, (top + length) as usize);
        let radius = (right - left) as f32 / 2.0;
        for y in top..bottom {
            // Расстояние по вертикали от центра пикселя до центра скругления ближнего конца.
            let depth = (y - top).min(bottom - 1 - y) as f32 + 0.5;
            let rise = (radius - depth).max(0.0);
            for (x, pixel) in canvas.row(y)[left..right].iter_mut().enumerate() {
                let run = x as f32 + 0.5 - radius;
                // Доля пикселя внутри скругления: край сглажен на ширину пикселя.
                let cover = (radius + 0.5 - run.hypot(rise)).clamp(0.0, 1.0);
                *pixel = blend(*pixel, theme.thumb, (alpha * (cover * 256.0) as u32) >> 8);
            }
        }
    }

    /// Рисует у правого края отметку строки курсора и отметки строк с ошибками и
    /// предупреждениями: место отметки по высоте отвечает месту строки в файле. Видны всегда, и
    /// когда полоса прокрутки скрыта.
    /// В карте попаданий: отметки - `Target::Mark` (роль `Marker`, подсказка - замечание), полоса -
    /// `Target::Scrollbar` (`Scrollbar`).
    pub fn marks(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        editor: &Editor,
        decor: &TextDecorations,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let right = width as f32;
        let thick = size(MARK_THICK, scale);
        let inset = CARET_MARK_INSET * scale;
        let caret = mark_top(editor.cursor().line, height, scale, editor);
        let track = bar_left(width, scale) as f32;
        if thumb(height, scale, editor).is_some() {
            let bar = Rect {
                left: track,
                top: 0,
                width: right - track,
                height,
            };
            self.hit(canvas, bar, Target::Scrollbar, kit::Role::Scrollbar);
        }
        canvas.fill(track + inset, right - inset, caret, thick, theme.accent);
        // Ошибки поверх предупреждений; отметка ловит указатель на полосу шире себя.
        let reach = size(MARK_REACH, scale);
        for error in [false, true] {
            let lines = decor.starts.iter().filter(|start| start.error == error);
            for start in lines {
                let color = if error { theme.error } else { theme.warning };
                let top = mark_top(start.line, height, scale, editor);
                let left = right - PROBLEM_MARK * scale;
                canvas.fill(left, right, top, thick, color);
                let place = Rect {
                    left,
                    top: top - reach as i32,
                    width: right - left,
                    height: thick + 2 * reach,
                };
                let tip = kit::Tip::Problem {
                    text: start.text.clone(),
                    error,
                };
                let target = Target::Mark(start.line);
                self.hit_tip(canvas, place, target, kit::Role::Marker, tip);
            }
        }
    }
}

/// Левый край полосы прокрутки в редакторе шириной `width`.
pub fn bar_left(width: usize, scale: f32) -> usize {
    width.saturating_sub((BAR_WIDTH * scale) as usize)
}

/// Левый и правый край ползунка в редакторе шириной `width`.
fn thumb_columns(width: usize, scale: f32) -> (usize, usize) {
    let left = bar_left(width, scale) + ((BAR_WIDTH - THUMB_WIDTH) * scale / 2.0) as usize;

    (
        left.min(width),
        (left + size(THUMB_WIDTH, scale)).min(width),
    )
}

/// Верх отметки строки `line` у правого края редактора высотой `height`.
/// Масштаб тот же, что у ползунка (`thumb`): высота делится на все ряды прокрутки и ряды
/// экрана, поэтому строка с отметкой, когда она видна, стоит внутри ползунка на своём месте.
pub(crate) fn mark_top(line: usize, height: usize, scale: f32, editor: &Editor) -> i32 {
    let text = height as f64;
    let visible = text / line_height(scale) as f64;
    let rows = (editor.rows().saturating_sub(1)) as f64 + visible;
    let y = editor.row_of(line) as f64 / rows.max(1.0) * text;

    y.min(text - f64::from(MARK_THICK * scale)) as i32
}

/// Верх и длина ползунка в редакторе высотой `height`, в пикселях: ход ползунка по области текста
/// отвечает прокрутке от первой строки до последней. `None`, если прокручивать нечего.
pub fn thumb(height: usize, scale: f32, editor: &Editor) -> Option<(f64, f64)> {
    thumb_at(
        height,
        scale,
        line_height(scale),
        (editor.top(), editor.rows()),
    )
}

/// Ползунок текста из `rows` рядов высотой `line` с верхом `top`.
pub fn thumb_at(
    height: usize,
    scale: f32,
    line: usize,
    (top, rows): (f64, usize),
) -> Option<(f64, f64)> {
    let height = height as f64;
    let page = height / line as f64;
    let last = (rows - 1) as f64;
    let length = (height * page / (last + page)).max(f64::from(THUMB_MIN * scale));

    (last > 0.0 && length < height).then(|| ((height - length) * top / last, length))
}

/// Прокрутка в строках, после которой верх ползунка встанет на высоту `y` или на ближайший
/// к ней край своего хода.
pub fn thumb_scroll(y: f64, height: usize, scale: f32, editor: &Editor) -> f64 {
    let rows = editor.rows();

    thumb(height, scale, editor).map_or(0.0, |thumb| thumb_path(y, height, thumb, rows))
}

/// Прокрутка текста из `rows` рядов, после которой верх ползунка `thumb` встанет на высоту `y`.
pub fn thumb_path(y: f64, height: usize, (top, length): (f64, f64), rows: usize) -> f64 {
    let travel = height as f64 - length;
    let last = (rows - 1) as f64;

    (y.clamp(0.0, travel) - top) / travel * last
}

#[cfg(test)]
mod tests {
    use pepe_core::Command;

    use super::*;
    use crate::paint::editor::text::tests::{ROW, WIDTH, paint, tall};
    use crate::paint::tests::{editor, whole};

    const THUMB: u32 = Theme::DARK.thumb;

    #[test]
    fn error_mark_stands_inside_the_thumb_when_its_line_is_shown() {
        let text = "x\n".repeat(432);
        let mut editor = editor("marks", &text);
        editor.apply(Command::Scroll(340.0));
        let height = 1000;
        let (top, length) = thumb(height, 1.0, &editor).unwrap();
        // Строка 368 видна на экране с 340-й - отметка внутри ползунка.
        let mark = f64::from(mark_top(367, height, 1.0, &editor));
        assert!(
            mark >= top && mark <= top + length,
            "{mark} не в {top}..{}",
            top + length
        );
    }

    #[test]
    fn thumb_travels_the_text_height_and_follows_the_pointer() {
        // 13 строк текста; файл в 100 строк.
        let (height, text) = (tall(13), (ROW * 13) as f64);
        let mut editor = editor("thumb", &"строка\n".repeat(99));
        let (top, length) = thumb(height, 1.0, &editor).unwrap();
        assert_eq!((top, length), (0.0, text * 13.0 / 112.0));

        // Ползунок ведут в середину хода и за нижний край.
        let middle = (text - length) / 2.0;
        editor.apply(Command::Scroll(thumb_scroll(middle, height, 1.0, &editor)));
        assert_eq!(editor.top(), 49.5);
        assert_eq!(thumb(height, 1.0, &editor).unwrap().0, middle);
        editor.apply(Command::Scroll(thumb_scroll(1e6, height, 1.0, &editor)));
        assert_eq!(editor.top(), 99.0);
        assert_eq!(thumb(height, 1.0, &editor).unwrap().0, text - length);

        // Короткий ползунок не короче наименьшего; в файле из одной строки его нет.
        let long = self::editor("thumb-long", &"строка\n".repeat(9999));
        assert_eq!(thumb(height, 1.0, &long).unwrap().1, f64::from(THUMB_MIN));
        let one = self::editor("thumb-one", "строка");
        assert_eq!(thumb(height, 1.0, &one), None);
        // В окне ниже наименьшего ползунка его тоже нет.
        assert_eq!(thumb(tall(1), 1.0, &long), None);
        assert_eq!(thumb_scroll(5.0, tall(1), 1.0, &long), 0.0);
    }

    #[test]
    fn bar_tints_only_the_thumb() {
        let mut editor = editor("bar", &"строка\n".repeat(99));
        editor.apply(Command::Scroll(99.0));
        let plain = paint(&editor, 12);
        let mut pixels = plain.clone();
        Painter::new().bar(&mut whole(&mut pixels, WIDTH), 1.0, &editor, 255);
        let (top, _) = thumb(tall(12), 1.0, &editor).unwrap();
        let (top, track) = (top as usize, bar_left(WIDTH, 1.0));
        let (left, right) = thumb_columns(WIDTH, 1.0);
        assert_eq!(right - left, 6);

        // Левее полосы ничего не тронуто; у её края - волосяная черта, справа от ползунка пусто.
        for y in [0, top - 1, top + 4, ROW * 12 - 1] {
            let row = y * WIDTH..(y + 1) * WIDTH;
            assert_eq!(pixels[row.clone()][..track], plain[row.clone()][..track]);
            assert_eq!(pixels[row.start + track], Theme::DARK.hair);
            assert_eq!(pixels[row.clone()][right..], plain[row][right..]);
        }
        // Концы ползунка скруглены: угол не закрашен, строка ниже скругления закрашена целиком.
        assert_eq!(pixels[top * WIDTH + left], plain[top * WIDTH + left]);
        let row = (top + 4) * WIDTH..(top + 5) * WIDTH;
        assert!(pixels[row][left..right].iter().all(|&pixel| pixel == THUMB));
        let mut hidden = plain.clone();
        Painter::new().bar(&mut whole(&mut hidden, WIDTH), 1.0, &editor, 0);
        assert_eq!(hidden, plain);
    }
}
