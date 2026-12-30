//! Поверхности и отметки: окошки с тенью, затемнение вокруг окошка, кольцо фокуса, значок типа
//! файла, подчёркивание символов.

use super::{Painter, Run};
use crate::draw::{
    Align, FILL_ACTIVE, FILL_HOVER, Fit, FloatingShape, HAIRLINE_ALPHA, Icon, Item, Label, Rect,
    Row,
    canvas::blend,
    icons::file_look,
    overlays::{TOPLIGHT, is_dark},
};

impl Painter<'_> {
    /// Цвет подложки в окошке: цвет `text` с непрозрачностью `alpha` из 255 поверх его фона.
    fn on_raised(&self, alpha: u32) -> u32 {
        blend(self.style.theme.raised, self.style.theme.text, alpha)
    }

    /// Цвет подложки в окошке: у клавиши, подписи имени, строки под указателем.
    pub fn raised_hover(&self) -> u32 {
        self.on_raised(FILL_HOVER)
    }

    /// Цвет нажатой или включённой кнопки в окошке.
    pub fn raised_active(&self) -> u32 {
        self.on_raised(FILL_ACTIVE)
    }

    /// Цвет волосяной черты в окошке.
    pub fn raised_hair(&self) -> u32 {
        self.on_raised(HAIRLINE_ALPHA)
    }

    /// Рисует окошко `rect` вида `shape`: тень, обводку и свет по верхнему краю.
    pub fn float(&mut self, rect: Rect, shape: FloatingShape) {
        let theme = &self.style.theme;
        let radius = shape.radius_of(rect, self.style.scale.ui);
        let (edges, top, height) = ((rect.left, rect.right()), rect.top, rect.height);
        self.out.push(Item::Shadow {
            edges,
            top,
            height,
            shape,
        });
        let border = self.style.scale.size(1.0);
        let outer_edges = (edges.0 - border as f32, edges.1 + border as f32);
        let outer_rows = (top - border as i32, height + 2 * border);
        self.out.round(
            outer_edges,
            outer_rows,
            radius + border as f32,
            theme.strong,
        );
        self.out
            .round(edges, (top, height), radius, self.on_raised(TOPLIGHT));
        let inner_top = match is_dark(theme.background) {
            true => top + border as i32,
            false => top,
        };
        let inner_height = height.saturating_sub(border);
        self.out
            .round(edges, (inner_top, inner_height), radius, theme.raised);
    }

    /// Рисует кольцо фокуса вокруг элемента `rect` со скруглением `radius` в пикселях, который
    /// стоит на поверхности цвета `surface`. Само кольцо рисуется до элемента.
    pub fn focus_ring(&mut self, rect: Rect, radius: f32, surface: u32) {
        let outset_px = self.style.scale.size(FOCUS_OUTSET);
        let outset = outset_px as f32;
        let gap = self.style.scale.size(1.0) as f32;
        self.bordered_rect(
            (rect.left - outset, rect.right() + outset),
            (rect.top - outset_px as i32, rect.height + 2 * outset_px),
            (radius + outset, outset - gap),
            (self.style.theme.accent, surface),
        );
    }

    /// Значок типа файла `name` и его цвет. Если у типа нет своего цвета, это `default_color`.
    pub fn file_icon(&self, name: &str, default_color: u32) -> (Icon, u32) {
        let (icon, kind) = file_look(name);

        (
            icon,
            kind.map_or(default_color, |kind| self.style.theme.files[kind as usize]),
        )
    }

    /// Рисует текст `text` одной строкой посередине полосы `row`, как `write_row`, и подчёркивает
    /// его символы `marks`. Возвращает ширину нарисованного.
    pub fn write_marked(
        &mut self,
        (run, marks): (Run, &[usize]),
        row: Row,
        fit: Fit,
        color: u32,
    ) -> f32 {
        let frame = self.style.scale.row_frame(run.0, row);
        let label = self.fonts.label(run.0, run.1, frame, fit, self.style.scale);

        self.marked_label((run.1, marks), label, color)
    }

    /// То же, что `write_marked`, но текст прижат к правому краю полосы.
    pub(super) fn write_marked_aside(
        &mut self,
        (run, marks): (Run, &[usize]),
        row: Row,
        fit: Fit,
        color: u32,
    ) -> f32 {
        let frame = self.style.scale.row_frame(run.0, row);
        let label = self.fonts.label(run.0, run.1, frame, fit, self.style.scale);

        self.marked_label((run.1, marks), label.aligned(Align::Right), color)
    }

    /// Рисует надпись `label` текста `text`, подчёркивая его символы `marks`; возвращает её ширину.
    fn marked_label(&mut self, (text, marks): (&str, &[usize]), label: Label, color: u32) -> f32 {
        let scale = self.style.scale;
        self.out.label(&label, color);
        for (line, at) in label.lines() {
            let rule_top = at.1 + line.baseline().round() as i32 + scale.size(3.0) as i32 - 1;
            for mark in shown_marks(line.text(), text, marks) {
                let (left, right) = line.char_box(mark);
                let edges = (at.0 + left, at.0 + right);
                self.out
                    .fill(edges, rule_top, scale.size(1.0), self.style.theme.accent);
            }
        }

        label.width()
    }
}

/// Номера символов `marks` подписи `full` в показанном от неё тексте `text`. Многоточие и то, что им
/// заменено, не входит.
fn shown_marks(text: &str, full: &str, marks: &[usize]) -> Vec<usize> {
    let count = |text: &str| text.chars().count();
    let shown_start = text
        .strip_suffix('…')
        .filter(|start| full.starts_with(start));
    let (kept_range, moved_left, moved_right) = match (shown_start, text.strip_prefix('…')) {
        _ if text == full => (0..count(full), 0, 0),
        (Some(start), _) => (0..count(start), 0, 0),
        (None, Some(end)) => {
            let hidden_count = count(full).saturating_sub(count(end));

            (hidden_count..count(full), hidden_count, 1)
        }
        (None, None) => (0..0, 0, 0),
    };
    let kept_marks = marks.iter().filter(|mark| kept_range.contains(mark));

    kept_marks
        .map(|mark| mark - moved_left + moved_right)
        .collect()
}

/// На сколько кольцо фокуса выступает за элемент: зазор 1 и кольцо 2.
pub(crate) const FOCUS_OUTSET: f32 = 3.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_follow_the_shown_part_of_a_label() {
        let marks = [0, 2, 5];
        assert_eq!(shown_marks("abcdef", "abcdef", &marks), marks);
        assert_eq!(shown_marks("abc…", "abcdef", &marks), [0, 2]);
        assert_eq!(shown_marks("ab…", "abcdef", &marks), [0], "многоточие");
        assert_eq!(shown_marks("…cdef", "abcdef", &marks), [1, 4]);
        assert_eq!(shown_marks("…", "abcdef", &marks), []);
        assert_eq!(shown_marks("", "abcdef", &marks), []);
    }
}
