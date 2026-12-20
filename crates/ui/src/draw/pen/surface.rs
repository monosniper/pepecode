//! Поднятые поверхности, затемнение под окошком, кольцо фокуса, плашка кода.

use super::Pen;
use crate::{
    draw::base::{
        FILL_ACTIVE, FILL_HOVER, Rect, blend,
        kit::{HAIR, TOPLIGHT, dark, file_icon, focus_ring::FOCUS, kind},
    },
    draw::{Elevation, Face, Icon, Item},
};

impl Pen<'_> {
    /// Цвет поверхности окошка с подложкой `text` долей `alpha`.
    fn on_raised(&self, alpha: u32) -> u32 {
        blend(self.look.theme.raised, self.look.theme.text, alpha)
    }

    /// Подложка на поднятой поверхности: клавиша, имя плашкой, строка под указателем.
    pub fn raised_hover(&self) -> u32 {
        self.on_raised(FILL_HOVER)
    }

    /// Нажатая или включённая кнопка на поднятой поверхности.
    pub fn raised_active(&self) -> u32 {
        self.on_raised(FILL_ACTIVE)
    }

    /// Волосяная черта на поднятой поверхности.
    pub fn raised_hair(&self) -> u32 {
        self.on_raised(HAIR)
    }

    /// Поверхность `rect` возвышения `lift`: тень, кольцо, верхний свет.
    pub fn float(&mut self, rect: Rect, lift: Elevation) {
        let theme = &self.look.theme;
        let radius = lift.radius_of(rect, self.look.scale.ui);
        let (edges, top, height) = ((rect.left, rect.right()), rect.top, rect.height);
        self.out.push(Item::Shadow {
            edges,
            top,
            height,
            lift,
        });
        let ring = self.look.scale.size(1.0);
        let wide = (edges.0 - ring as f32, edges.1 + ring as f32);
        let outer = (top - ring as i32, height + 2 * ring);
        self.out
            .round(wide, outer, radius + ring as f32, theme.strong);
        self.out
            .round(edges, (top, height), radius, self.on_raised(TOPLIGHT));
        let inner = match dark(theme.background) {
            true => top + ring as i32,
            false => top,
        };
        let rest = height.saturating_sub(ring);
        self.out.round(edges, (inner, rest), radius, theme.raised);
    }

    /// Затемняет всю область, кроме поверхности `hole` возвышения `lift`.
    pub fn scrim(&mut self, hole: Rect, lift: Elevation) {
        self.out.push(Item::Scrim {
            edges: (hole.left, hole.right()),
            top: hole.top,
            height: hole.height,
            lift,
        });
    }

    /// Кольцо фокуса вокруг элемента `rect` со скруглением `radius` в пикселях на поверхности
    /// `under`; рисуется до элемента.
    pub fn focus_ring(&mut self, rect: Rect, radius: f32, under: u32) {
        let ring = self.look.scale.size(FOCUS);
        let wide = ring as f32;
        let gap = self.look.scale.size(1.0) as f32;
        self.ringed(
            (rect.left - wide, rect.right() + wide),
            (rect.top - ring as i32, rect.height + 2 * ring),
            (radius + wide, wide - gap),
            (self.look.theme.accent, under),
        );
    }

    /// Значок типа файла `name` и его цвет; без своего цвета - `plain`.
    pub fn file_icon(&self, name: &str, plain: u32) -> (Icon, u32) {
        let color = kind(name).map_or(plain, |kind| self.look.theme.files[kind as usize]);

        (file_icon(name), color)
    }

    /// Подчёркивает символы `marks` подписи `text`, написанной от точки `at`.
    pub fn underline(&mut self, face: Face, (text, marks): (&str, &[usize]), at: (f32, i32)) {
        if marks.is_empty() {
            return;
        }
        let scale = self.look.scale;
        let line = self.fonts.lay(face, text, scale);
        let under = at.1 + line.baseline().round() as i32 + scale.size(3.0) as i32 - 1;
        let count = text.chars().count();
        for &mark in marks.iter().filter(|&&mark| mark < count) {
            if let [from, to] = line.stops()[mark..mark + 2] {
                let edges = (at.0 + from, at.0 + to);
                self.out
                    .fill(edges, under, scale.size(1.0), self.look.theme.accent);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::same;
    use super::*;
    use crate::draw::base::Target;

    const RECT: Rect = Rect {
        left: 40.5,
        top: 30,
        width: 200.25,
        height: 90,
    };

    #[test]
    fn surfaces_and_the_shade_around_them_are_drawn_as_by_the_painter() {
        for lift in [Elevation::Low, Elevation::High, Elevation::Chip] {
            same(
                |painter, canvas, ui| painter.float(canvas, ui, RECT, lift),
                |pen| pen.float(RECT, lift),
            );
        }
        same(
            |painter, canvas, ui| painter.backdrop(canvas, ui, RECT, Target::Nothing),
            |pen| pen.scrim(RECT, Elevation::High),
        );
        same(
            |painter, canvas, ui| painter.focus_ring(canvas, ui, RECT, 6.0 * ui, 0x123456),
            |pen| pen.focus_ring(RECT, 6.0 * pen.look.scale.ui, 0x123456),
        );
    }

    #[test]
    fn found_letters_are_underlined_as_by_the_painter() {
        let marks = [0, 3, 4, 40];
        let at = (20.0, 40);
        same(
            |painter, canvas, ui| {
                painter.underline(canvas, ui, Face::Body, ("Строка", &marks), at);
            },
            |pen| pen.underline(Face::Body, ("Строка", &marks), at),
        );
    }
}
