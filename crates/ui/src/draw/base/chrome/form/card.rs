//! Карточка темы или стиля и кольцо выбранной.

use super::{Card, HAIR};
use crate::draw::base::{
    Face, Painter, Rect,
    kit::{Canvas, Icon, Size, blend},
    size,
};

impl Painter {
    /// Карточка темы или стиля в месте `(x, y, width, height)`: выбранная - в кольце 2
    /// `accent`, под указателем - кольцо ярче.
    pub(super) fn card(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        card: &Card,
        (x, y, width, height): (f32, f32, f32, f32),
        (chosen, hovered, focus): (bool, bool, bool),
    ) {
        let theme = self.theme;
        let radius = 10.0 * scale;
        let top = y.round() as i32;
        let ring = scale.max(1.0);
        let (edge, thick) = match (chosen, hovered) {
            (true, _) => (theme.accent, 2.0 * ring),
            (false, true) => (theme.dim, ring),
            (false, false) => (blend(theme.background, theme.text, 0x26), ring),
        };
        // Кольцо фокуса - вокруг того, что закрашено: у темы это превью без подписи.
        if focus {
            let tall = if card.code { height } else { 96.0 * scale };
            let rect = Rect {
                left: x,
                top,
                width,
                height: tall as usize,
            };
            self.focus_ring(canvas, scale, rect, radius, theme.background);
        }
        let caption_height = 28.0 * scale;
        match card.code {
            // Стиль: образец кода на фоне темы, подпись снизу на фоне острова.
            true => {
                canvas.ringed(
                    (x, x + width),
                    (top, height as usize),
                    (radius, thick),
                    (edge, theme.background),
                );
                let code_height = (height - caption_height - thick) as usize;
                let inner = (x + thick, x + width - thick);
                canvas.round(
                    inner,
                    top + thick as i32,
                    code_height,
                    radius - thick,
                    card.background,
                );
                canvas.fill(
                    inner.0,
                    inner.1,
                    top + thick as i32 + (code_height / 2) as i32,
                    code_height - code_height / 2,
                    card.background,
                );
                let mut clip = canvas.part(
                    x as usize,
                    top.max(0) as usize,
                    (width - thick) as usize,
                    code_height,
                );
                let line = size(16.0, scale);
                for (number, pieces) in card.sample.iter().enumerate() {
                    let mut at = 12.0 * scale;
                    let row_top = (12.0 * scale) as i32 + (number * line) as i32;
                    for (text, color) in pieces {
                        at +=
                            self.write(&mut clip, scale, Face::Small, text, (at, row_top), *color);
                    }
                }
                let line_top = top + (height - caption_height) as i32;
                canvas.fill(
                    inner.0,
                    inner.1,
                    line_top,
                    size(1.0, scale),
                    blend(theme.background, theme.text, HAIR),
                );
                let text_top = Face::Caption.centered(line_top, caption_height as usize, scale);
                self.write(
                    canvas,
                    scale,
                    Face::Caption,
                    &card.name,
                    (x + 12.0 * scale, text_top),
                    theme.text,
                );
                let note = self.measure(Face::Caption, &card.note, scale);
                self.write(
                    canvas,
                    scale,
                    Face::Caption,
                    &card.note,
                    (x + width - 12.0 * scale - note, text_top),
                    theme.dim,
                );
            }
            // Тема: превью 96 с панелью и строками кода её цветами, подпись ниже.
            false => {
                let preview = (96.0 * scale) as usize;
                canvas.ringed(
                    (x, x + width),
                    (top, preview),
                    (radius, thick),
                    (edge, card.background),
                );
                let inner = (x + thick, x + width - thick);
                let panel = width * 0.3;
                canvas.fill(
                    inner.0 + 6.0 * scale,
                    x + panel,
                    top + (16.0 * scale) as i32,
                    preview - (16.0 * scale + thick) as usize,
                    card.chrome,
                );
                let bar = size(3.0, scale);
                for line in 0..5 {
                    let y = top + (22.0 * scale) as i32 + (line * size(8.0, scale)) as i32;
                    let length = [0.6, 0.45, 0.7, 0.5, 0.4][line];
                    canvas.fill(
                        x + 12.0 * scale,
                        x + 12.0 * scale + (panel - 18.0 * scale) * length,
                        y,
                        bar,
                        blend(card.chrome, card.text, 0x60),
                    );
                }
                for (line, pieces) in card.sample.iter().enumerate() {
                    let y = top + (22.0 * scale) as i32 + (line * size(8.0, scale)) as i32;
                    let mut at = x + panel + 8.0 * scale;
                    for (text, color) in pieces {
                        let length = text.chars().count() as f32 * 3.2 * scale;
                        if at + length > x + width - 8.0 * scale {
                            break;
                        }
                        canvas.fill(at, at + length, y, bar, *color);
                        at += length + 3.0 * scale;
                    }
                }
                let caption_top = top + preview as i32 + (8.0 * scale) as i32;
                let mut at = x + 2.0 * scale;
                if chosen {
                    let sign_top = Size::S16.top(caption_top, Face::Body.line(scale), scale);
                    self.icons.draw(
                        canvas,
                        scale,
                        Icon::Check,
                        Size::S16,
                        (at, sign_top),
                        theme.accent,
                    );
                    at += Size::S16.width(scale) + 4.0 * scale;
                }
                let color = if hovered || chosen {
                    theme.text
                } else {
                    theme.muted
                };
                self.write(
                    canvas,
                    scale,
                    Face::Body,
                    &card.name,
                    (at, caption_top),
                    color,
                );
                let note = self.measure(Face::Caption, &card.note, scale);
                let note_top = caption_top + scale as i32;
                self.write(
                    canvas,
                    scale,
                    Face::Caption,
                    &card.note,
                    (x + width - 2.0 * scale - note, note_top),
                    theme.dim,
                );
            }
        }
    }
}
