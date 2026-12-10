//! Колонка номеров строк и её знаки: реализации и наследование, git-полоса, свёртка.

use super::VisibleRow;
use crate::paint::{
    kit::{Icon, Size},
    *,
};

/// Колонки слева от текста при масштабе 1: номера (не уже `NUMBERS`, номер прижат к правому
/// краю с отступом), знак реализаций, git-полоса, знак свёртки, отступ текста.
const NUMBERS: f32 = 44.0;
const NUMBER_PAD: f32 = 2.0;
pub(in crate::paint) const MARK: f32 = 18.0;
pub(in crate::paint) const GIT: f32 = 8.0;
pub(in crate::paint) const FOLD: f32 = 14.0;
pub(in crate::paint) const TEXT_PAD: f32 = 6.0;

/// Знак у метода: вверх - к методу родителя (интерфейса или класса), вниз - к наследникам,
/// которые его переопределяют; синий - есть наследование классов, зелёный - только
/// интерфейсы. Подсказка - что знак значит.
#[derive(Clone, Debug, PartialEq)]
pub struct MethodSign {
    pub line: usize,
    pub up: bool,
    pub inherited: bool,
    pub tip: std::sync::Arc<str>,
}

impl TextDecorations {
    /// Знак у метода на строке `line`.
    pub fn method_sign(&self, line: usize) -> Option<&MethodSign> {
        let at = (self.method_signs).binary_search_by_key(&line, |sign| sign.line);

        at.ok().map(|at| &self.method_signs[at])
    }
}

/// Ширина колонки номеров строк файла с номерами из `digits` цифр шириной `cell`.
fn numbers(digits: usize, scale: f32, cell: f32) -> f32 {
    (NUMBERS * scale).max(digits as f32 * cell + NUMBER_PAD * scale)
}

/// Левый край текста: ширина колонок номеров и знаков.
pub(in crate::paint) fn gutter_width(digits: usize, scale: f32, cell: f32) -> f32 {
    numbers(digits, scale, cell) + (MARK + GIT + FOLD + TEXT_PAD) * scale
}

/// Число цифр в номерах строк редактора.
pub(in crate::paint) fn digits(editor: &Editor) -> usize {
    editor.buffer().line_count().ilog10() as usize + 1
}

/// Колонки номеров и знаков строки поверх уехавших под них текста, выделения и курсора: номер
/// (у строки курсора - цветом `accent`, слева черта), знак перехода между интерфейсом и
/// реализацией и знак свёртки (вниз - развёрнуто, вправо - свёрнуто); `lit` - знак строки под
/// указателем. У рядов продолжения перенесённой строки номера и знаков нет.
pub(in crate::paint) fn margin(
    canvas: &mut Canvas,
    (fonts, glyphs): (&mut FontSystem, &mut SwashCache),
    at: &VisibleRow,
    (editor, decor): (&Editor, &TextDecorations),
    (theme, icons, lit): (&Theme, &mut crate::paint::kit::Rasters, bool),
    scale: f32,
) {
    let (index, top, height) = (at.index, at.top, at.height);
    let current = index == editor.cursor().line;
    let fill = if current {
        theme.current
    } else {
        theme.background
    };
    canvas.fill(0.0, at.gutter, top, height, fill);
    let number_color = if current {
        let thick = crate::paint::size(2.0, scale);
        canvas.fill(0.0, thick as f32, top, height, theme.accent);

        theme.accent
    } else {
        theme.dim
    };
    if !at.first {
        return;
    }
    let column = at.gutter - (MARK + GIT + FOLD + TEXT_PAD) * scale;
    let number = column - NUMBER_PAD * scale - at.row.number.width;
    draw(
        canvas,
        fonts,
        glyphs,
        &at.row.number,
        number,
        top,
        number_color,
    );
    let folded = (editor.folds())
        .binary_search_by_key(&index, |fold| fold.head)
        .ok();
    let foldable = (decor.foldable)
        .binary_search_by_key(&index, |fold| fold.0)
        .is_ok();
    // Знак под указателем - на подложке, цветом текста.
    let mut sign =
        |canvas: &mut Canvas, (icon, size): (Icon, Size), left: f32, room: f32, color: u32| {
            let color = match lit {
                true => {
                    let place = (left, left + room * scale);
                    canvas.round(place, top, height, 4.0 * scale, theme.active);

                    theme.text
                }
                false => color,
            };
            let x = left + (room * scale - size.width(scale)) / 2.0;
            icons.draw(
                canvas,
                scale,
                icon,
                size,
                (x, size.top(top, height, scale)),
                color,
            );
        };
    // Стрелка вниз - к реализациям и наследникам, вверх - к методу родителя.
    let down = (decor
        .contracts
        .get(decor.contracts.partition_point(|mark| mark.line < index)))
    .is_some_and(|mark| mark.line == index);
    let shown = match (decor.method_sign(index), down) {
        (Some(method), _) => Some((
            if method.up {
                Icon::ImplUp
            } else {
                Icon::ImplDown
            },
            if method.inherited {
                theme.info
            } else {
                theme.success
            },
        )),
        (None, true) => Some((Icon::ImplDown, theme.success)),
        (None, false) => None,
    };
    if let Some((icon, color)) = shown {
        sign(canvas, (icon, Size::S16), column, MARK, color);
    }
    if folded.is_some() || foldable {
        let icon = match folded {
            Some(_) => Icon::ChevronRight,
            None => Icon::ChevronDown,
        };
        let at = column + (MARK + GIT) * scale;
        sign(canvas, (icon, Size::S12), at, FOLD, theme.dim);
    }
}

impl Painter {
    /// Левый край текста в редакторе `editor`.
    pub fn gutter(&mut self, editor: &Editor, scale: f32) -> f32 {
        gutter_width(digits(editor), scale, self.cell_width(scale))
    }

    /// Левый край текста, при котором разложены строки.
    pub(in crate::paint) fn laid_gutter(&self) -> f32 {
        let (_, scale, digits, cell) = self.rows_for;

        gutter_width(digits, scale, cell)
    }
}
