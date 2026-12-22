//! Окошки с тенью, затемнение под окошком, кольцо фокуса, значок файла, подчёркивание.

use super::Painter;
use crate::draw::{
    FILL_ACTIVE, FILL_HOVER, Face, FloatingShape, HAIRLINE_ALPHA, Icon, Item, Rect,
    canvas::blend,
    file_icon,
    icons::file_kind,
    overlays::{TOPLIGHT, is_dark},
};

impl Painter<'_> {
    /// Цвет фона окошка с подложкой `text` долей `alpha`.
    fn on_raised(&self, alpha: u32) -> u32 {
        blend(self.style.theme.raised, self.style.theme.text, alpha)
    }

    /// Подложка в окошке: клавиша, подпись имени на фоне, строка под указателем.
    pub fn raised_hover(&self) -> u32 {
        self.on_raised(FILL_HOVER)
    }

    /// Нажатая или включённая кнопка в окошке.
    pub fn raised_active(&self) -> u32 {
        self.on_raised(FILL_ACTIVE)
    }

    /// Волосяная черта в окошке.
    pub fn raised_hair(&self) -> u32 {
        self.on_raised(HAIRLINE_ALPHA)
    }

    /// Окошко `rect` возвышения `shape`: тень, кольцо, верхний свет.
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
        let ring = self.style.scale.size(1.0);
        let wide = (edges.0 - ring as f32, edges.1 + ring as f32);
        let outer = (top - ring as i32, height + 2 * ring);
        self.out
            .round(wide, outer, radius + ring as f32, theme.strong);
        self.out
            .round(edges, (top, height), radius, self.on_raised(TOPLIGHT));
        let inner = match is_dark(theme.background) {
            true => top + ring as i32,
            false => top,
        };
        let rest = height.saturating_sub(ring);
        self.out.round(edges, (inner, rest), radius, theme.raised);
    }

    /// Затемняет всю область, кроме окошка `hole` возвышения `shape`.
    pub fn scrim(&mut self, hole: Rect, shape: FloatingShape) {
        self.out.push(Item::Scrim {
            edges: (hole.left, hole.right()),
            top: hole.top,
            height: hole.height,
            shape,
        });
    }

    /// Кольцо фокуса вокруг элемента `rect` со скруглением `radius` в пикселях на поверхности
    /// `under`; рисуется до элемента.
    pub fn focus_ring(&mut self, rect: Rect, radius: f32, under: u32) {
        let ring = self.style.scale.size(FOCUS);
        let wide = ring as f32;
        let gap = self.style.scale.size(1.0) as f32;
        self.bordered_rect(
            (rect.left - wide, rect.right() + wide),
            (rect.top - ring as i32, rect.height + 2 * ring),
            (radius + wide, wide - gap),
            (self.style.theme.accent, under),
        );
    }

    /// Значок типа файла `name` и его цвет; без своего цвета - `plain`.
    pub fn file_icon(&self, name: &str, plain: u32) -> (Icon, u32) {
        let color = file_kind(name).map_or(plain, |kind| self.style.theme.files[kind as usize]);

        (file_icon(name), color)
    }

    /// Подчёркивает символы `marks` подписи `text`, написанной от точки `at`.
    pub fn underline(&mut self, face: Face, (text, marks): (&str, &[usize]), at: (f32, i32)) {
        if marks.is_empty() {
            return;
        }
        let scale = self.style.scale;
        let line = self.fonts.lay(face, text, scale);
        let under = at.1 + line.baseline().round() as i32 + scale.size(3.0) as i32 - 1;
        let count = text.chars().count();
        for &mark in marks.iter().filter(|&&mark| mark < count) {
            if let [from, to] = line.stops()[mark..mark + 2] {
                let edges = (at.0 + from, at.0 + to);
                self.out
                    .fill(edges, under, scale.size(1.0), self.style.theme.accent);
            }
        }
    }
}

/// Кольцо фокуса от края элемента: зазор 1 и кольцо 2.
pub(crate) const FOCUS: f32 = 3.0;
