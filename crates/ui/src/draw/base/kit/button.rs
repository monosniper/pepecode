//! Кнопки - один элемент на вид для всех мест. Без рамки (`pc-btn-ghost`): подложка по
//! состоянию (под указателем `fill-hover`, включённая `fill-active`) и цвет знака или надписи на
//! ней; кнопка-значок и кнопка "значок и подпись" поверх неё. С заливкой (`pc-btn-primary`,
//! `pc-btn-secondary`): заливка по виду и состоянию, кольцо фокуса, значок, надпись и клавиша.
//! Кнопка сама оставляет своё место в карте кадра со своей ролью; подсвечена, когда она под
//! указателем.

use super::{Canvas, Icon, Size, Target, blend, hits::Role};
use crate::draw::base::{FILL_ACTIVE, FILL_HOVER, Face, Painter, Rect, size};

/// Промежуток между значком, надписью и клавишей на кнопке (`space-1-5`).
pub(crate) const GAP: f32 = 6.0;
/// Поля кнопки "значок и подпись".
pub(crate) const LABELED_PAD: f32 = 8.0;
/// Кнопка с заливкой: скругление (`radius-md`), высота большой (`pc-btn-lg`), поля обычной и
/// большой.
pub(crate) const SOLID_RADIUS: f32 = 6.0;
pub(crate) const LARGE: f32 = 32.0;
pub(crate) const SOLID_PAD: (f32, f32) = (12.0, 16.0);
/// Сторона флажка при масштабе 1.
pub const CHECK: f32 = 16.0;

/// Место кнопки: прямоугольник, скругление при масштабе 1, цвет поверхности под кнопкой, что
/// это за кнопка в карте кадра, её роль (кнопка или переключатель) и отключена ли она.
#[derive(Clone, Copy)]
pub(crate) struct Ghost {
    pub(crate) rect: Rect,
    pub(crate) radius: f32,
    pub(crate) surface: u32,
    pub(crate) target: Target,
    pub(crate) role: Role,
    pub(crate) disabled: bool,
}

/// Вид кнопки с заливкой.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fill {
    /// Основная (`pc-btn-primary`): заливка `primary`, под указателем `primary-hover`.
    Primary,
    /// Вторичная (`pc-btn-secondary`): цвет поверхности в рамке `line-control`, под указателем
    /// `fill-hover`.
    Secondary,
}

/// Кнопка с заливкой: место, вид, цвет поверхности под ней, что это за кнопка в карте кадра,
/// отключена ли (заливка `fill-hover`, надпись `ink-disabled`), выбрана ли клавишами (кольцо
/// фокуса); значок слева, надпись и клавиша-подсказка справа от неё.
#[derive(Clone, Copy)]
pub(crate) struct Solid<'a> {
    pub(crate) rect: Rect,
    pub(crate) kind: Fill,
    pub(crate) surface: u32,
    pub(crate) target: Target,
    pub(crate) disabled: bool,
    pub(crate) focus: bool,
    pub(crate) sign: Option<Icon>,
    pub(crate) label: &'a str,
    /// Действие, сочетание которого подписано справа.
    pub(crate) key: Option<crate::keys::Act>,
}

impl Painter {
    /// Рисует подложку кнопки `ghost` под указателем или включённой (`on`) и оставляет её
    /// в карте кадра; возвращает цвет её знака или надписи: `text` у подсвеченной и включённой,
    /// `disabled` темы у отключённой, `rest` у остальных.
    pub(crate) fn ghost(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        ghost: Ghost,
        on: bool,
        rest: u32,
    ) -> u32 {
        let (target, disabled) = (ghost.target, ghost.disabled);
        self.hit_off(canvas, ghost.rect, target, ghost.role, disabled);
        let alpha = match (self.hover == target, on) {
            (_, true) => FILL_ACTIVE,
            (true, false) => FILL_HOVER,
            _ if disabled => return self.theme.disabled,
            _ => return rest,
        };
        let rect = ghost.rect;
        let fill = blend(ghost.surface, self.theme.text, alpha);
        canvas.round(
            (rect.left, rect.right()),
            rect.top,
            rect.height,
            ghost.radius * scale,
            fill,
        );

        self.theme.text
    }

    /// Рисует кнопку-значок `sign` посередине кнопки `ghost`; знак без подсветки - `rest`.
    pub(crate) fn icon_button(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (sign, rest): (Icon, u32),
        ghost: Ghost,
        on: bool,
    ) {
        let color = self.ghost(canvas, scale, ghost, on, rest);
        let rect = ghost.rect;
        let width = Size::S16.width(scale);
        let x = rect.left + (rect.width - width) / 2.0;
        let y = Size::S16.top(rect.top, rect.height, scale);
        self.icons
            .draw(canvas, scale, sign, Size::S16, (x, y), color);
    }

    /// Ширина кнопки "значок и подпись" с надписью `label` начертания `face`.
    pub(crate) fn labeled_width(&mut self, face: Face, label: &str, scale: f32) -> f32 {
        (2.0 * LABELED_PAD + GAP) * scale
            + Size::S16.width(scale)
            + self.measure(face, label, scale)
    }

    /// Рисует кнопку `ghost` со значком `sign` и надписью `label` начертания `face` слева;
    /// без подсветки они цвета `rest`.
    pub(crate) fn labeled_button(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (sign, label, face): (Icon, &str, Face),
        ghost: Ghost,
        rest: u32,
    ) {
        let color = self.ghost(canvas, scale, ghost, false, rest);
        let rect = ghost.rect;
        let x = rect.left + LABELED_PAD * scale;
        let top = Size::S16.top(rect.top, rect.height, scale);
        self.icons
            .draw(canvas, scale, sign, Size::S16, (x, top), color);
        let x = x + Size::S16.width(scale) + GAP * scale;
        let y = face.centered(rect.top, rect.height, scale);

        self.write(canvas, scale, face, label, (x, y), color);
    }

    /// Ширина кнопки с заливкой высотой `tall` (при масштабе 1) со значком `sign`, надписью
    /// `label` и клавишей `key`.
    pub(crate) fn solid_width(
        &mut self,
        scale: f32,
        tall: f32,
        (sign, label, key): (Option<Icon>, &str, Option<crate::keys::Act>),
    ) -> f32 {
        let pad = if tall >= LARGE {
            SOLID_PAD.1
        } else {
            SOLID_PAD.0
        };
        let sign = sign.map_or(0.0, |_| Size::S16.width(scale) + GAP * scale);
        let key = key.map_or(0.0, |key| self.kbd_width(key, scale));
        let key = if key > 0.0 { GAP * scale + key } else { 0.0 };

        2.0 * pad * scale + sign + self.measure(Face::Strong, label, scale) + key
    }

    /// Рисует кнопку с заливкой `solid` и оставляет её в карте кадра.
    pub(crate) fn solid(&mut self, canvas: &mut Canvas, scale: f32, solid: Solid) {
        let theme = self.theme;
        let rect = solid.rect;
        self.hit_off(canvas, rect, solid.target, Role::Button, solid.disabled);
        let radius = SOLID_RADIUS * scale;
        if solid.focus {
            self.focus_ring(canvas, scale, rect, radius, solid.surface);
        }
        let lit = self.hover == solid.target;
        let hover = blend(solid.surface, theme.text, FILL_HOVER);
        let (fill, color) = match solid.kind {
            _ if solid.disabled => (hover, theme.disabled),
            Fill::Primary if lit => (theme.primary_hover, theme.on_primary),
            Fill::Primary => (theme.primary, theme.on_primary),
            Fill::Secondary => (if lit { hover } else { solid.surface }, theme.text),
        };
        let edges = (rect.left, rect.right());
        match solid.kind {
            Fill::Secondary if !solid.disabled => {
                let ring = size(1.0, scale) as f32;
                let place = (rect.top, rect.height);
                canvas.ringed(edges, place, (radius, ring), (theme.control, fill));
            }
            _ => canvas.round(edges, rect.top, rect.height, radius, fill),
        }
        let large = rect.height >= size(LARGE, scale);
        let mut x = rect.left + if large { SOLID_PAD.1 } else { SOLID_PAD.0 } * scale;
        if let Some(sign) = solid.sign {
            let top = Size::S16.top(rect.top, rect.height, scale);
            self.icons
                .draw(canvas, scale, sign, Size::S16, (x, top), color);
            x += Size::S16.width(scale) + GAP * scale;
        }
        let at = (x, Face::Strong.centered(rect.top, rect.height, scale));
        x += self.write(canvas, scale, Face::Strong, solid.label, at, color);
        if let Some(key) = solid.key {
            let on = (solid.kind == Fill::Primary && !solid.disabled).then_some(fill);
            let spot = (x + GAP * scale, rect.top, rect.height);
            self.kbd(canvas, scale, key, spot, on);
        }
    }
}
