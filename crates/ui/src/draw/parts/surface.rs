//! Поверхности и отметки: окошки с тенью, затемнение вокруг окошка, кольцо фокуса, значок типа
//! файла, подчёркивание символов.

use super::Painter;
use crate::draw::{
    FILL_ACTIVE, FILL_HOVER, Face, FloatingShape, HAIRLINE_ALPHA, Icon, Item, Rect,
    canvas::blend,
    file_icon,
    icons::file_kind,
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

    /// Затемняет всю область, кроме окошка `hole` вида `shape`.
    pub fn scrim(&mut self, hole: Rect, shape: FloatingShape) {
        self.out.push(Item::Scrim {
            edges: (hole.left, hole.right()),
            top: hole.top,
            height: hole.height,
            shape,
        });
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
        let color =
            file_kind(name).map_or(default_color, |kind| self.style.theme.files[kind as usize]);

        (file_icon(name), color)
    }

    /// Подчёркивает символы `marks` подписи `text`, написанной от точки `at`.
    pub fn underline(&mut self, face: Face, (text, marks): (&str, &[usize]), at: (f32, i32)) {
        if marks.is_empty() {
            return;
        }
        let scale = self.style.scale;
        let line = self.fonts.lay(face, text, scale);
        let rule_top = at.1 + line.baseline().round() as i32 + scale.size(3.0) as i32 - 1;
        let count = text.chars().count();
        for &mark in marks.iter().filter(|&&mark| mark < count) {
            if let [left, right] = line.stops()[mark..mark + 2] {
                let edges = (at.0 + left, at.0 + right);
                self.out
                    .fill(edges, rule_top, scale.size(1.0), self.style.theme.accent);
            }
        }
    }
}

/// На сколько кольцо фокуса выступает за элемент: зазор 1 и кольцо 2.
pub(crate) const FOCUS_OUTSET: f32 = 3.0;
