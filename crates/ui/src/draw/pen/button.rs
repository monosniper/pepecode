//! Кнопки без рамки и с заливкой, флажок, клавиша-подсказка.

use super::Pen;
use crate::{
    draw::{FILL_ACTIVE, FILL_HOVER, Face, Icon, Rect, Size, canvas::blend},
    keys::Act,
};

/// Кнопка без рамки: место, скругление при масштабе 1, цвет поверхности под ней.
#[derive(Clone, Copy)]
pub struct Ghost {
    pub rect: Rect,
    pub radius: f32,
    pub surface: u32,
    /// Под указателем.
    pub lit: bool,
    /// Включена.
    pub on: bool,
    pub disabled: bool,
}

/// Кнопка с заливкой: значок, надпись, подпись сочетания действия `key`.
#[derive(Clone, Copy)]
pub struct Solid<'a> {
    pub rect: Rect,
    pub kind: Fill,
    pub surface: u32,
    pub lit: bool,
    pub disabled: bool,
    /// Выбрана клавишами.
    pub focus: bool,
    pub sign: Option<Icon>,
    pub label: &'a str,
    pub key: Option<Act>,
}

impl Pen<'_> {
    /// Подложка кнопки по её состоянию; возвращает цвет знака или надписи на ней, в покое - `rest`.
    pub fn ghost(&mut self, ghost: Ghost, rest: u32) -> u32 {
        let theme = &self.look.theme;
        let alpha = match (ghost.lit, ghost.on) {
            (_, true) => FILL_ACTIVE,
            (true, false) => FILL_HOVER,
            _ if ghost.disabled => return theme.disabled,
            _ => return rest,
        };
        let rect = ghost.rect;
        let fill = blend(ghost.surface, theme.text, alpha);
        let edges = (rect.left, rect.right());
        self.out
            .round(edges, (rect.top, rect.height), self.ui(ghost.radius), fill);

        theme.text
    }

    /// Кнопка-значок; знак в покое - `rest`.
    pub fn icon_button(&mut self, (sign, rest): (Icon, u32), ghost: Ghost) {
        let color = self.ghost(ghost, rest);
        let rect = ghost.rect;
        let x = rect.left + (rect.width - self.look.scale.icon(Size::S16)) / 2.0;
        self.icon(sign, Size::S16, (x, rect.top, rect.height), color);
    }

    /// Ширина кнопки "значок и подпись".
    pub fn labeled_width(&self, face: Face, label: &str) -> f32 {
        self.ui(2.0 * LABELED_PAD + GAP) + self.look.scale.icon(Size::S16) + self.width(face, label)
    }

    /// Кнопка со значком и надписью слева; в покое они цвета `rest`.
    pub fn labeled_button(
        &mut self,
        (sign, label, face): (Icon, &str, Face),
        ghost: Ghost,
        rest: u32,
    ) {
        let color = self.ghost(ghost, rest);
        let Rect {
            left, top, height, ..
        } = ghost.rect;
        let x = left + self.ui(LABELED_PAD);
        self.icon(sign, Size::S16, (x, top, height), color);
        let x = x + self.look.scale.icon(Size::S16) + self.ui(GAP);
        self.write(
            face,
            label,
            (x, self.look.scale.centered(face, top, height)),
            color,
        );
    }

    /// Ширина кнопки с заливкой высотой `tall` при масштабе 1.
    pub fn solid_width(
        &self,
        tall: f32,
        (sign, label, key): (Option<Icon>, &str, Option<Act>),
    ) -> f32 {
        let pad = if tall >= LARGE {
            SOLID_PAD.1
        } else {
            SOLID_PAD.0
        };
        let sign = sign.map_or(0.0, |_| self.look.scale.icon(Size::S16) + self.ui(GAP));
        let key = key.map_or(0.0, |key| self.kbd_width(key));
        let key = if key > 0.0 { self.ui(GAP) + key } else { 0.0 };

        self.ui(2.0 * pad) + sign + self.width(Face::Strong, label) + key
    }

    pub fn solid(&mut self, solid: Solid) {
        let (theme, scale) = (&self.look.theme, self.look.scale);
        let rect = solid.rect;
        let radius = self.ui(SOLID_RADIUS);
        if solid.focus {
            self.focus_ring(rect, radius, solid.surface);
        }
        let hover = blend(solid.surface, theme.text, FILL_HOVER);
        let (fill, color) = match solid.kind {
            _ if solid.disabled => (hover, theme.disabled),
            Fill::Primary if solid.lit => (theme.primary_hover, theme.on_primary),
            Fill::Primary => (theme.primary, theme.on_primary),
            Fill::Secondary if solid.lit => (hover, theme.text),
            Fill::Secondary => (solid.surface, theme.text),
        };
        let (edges, place) = ((rect.left, rect.right()), (rect.top, rect.height));
        match solid.kind {
            Fill::Secondary if !solid.disabled => {
                let ring = scale.size(1.0) as f32;
                self.ringed(edges, place, (radius, ring), (theme.control, fill));
            }
            _ => self.out.round(edges, place, radius, fill),
        }
        let large = rect.height >= scale.size(LARGE);
        let mut x = rect.left + self.ui(if large { SOLID_PAD.1 } else { SOLID_PAD.0 });
        if let Some(sign) = solid.sign {
            self.icon(sign, Size::S16, (x, rect.top, rect.height), color);
            x += scale.icon(Size::S16) + self.ui(GAP);
        }
        let at = (x, scale.centered(Face::Strong, rect.top, rect.height));
        x += self.write(Face::Strong, solid.label, at, color);
        if let Some(key) = solid.key {
            let on = (solid.kind == Fill::Primary && !solid.disabled).then_some(fill);
            self.kbd(key, (x + self.ui(GAP), rect.top, rect.height), on);
        }
    }

    /// Флажок с левым верхним углом `left`, `top` на подложке `under`.
    pub fn check_box(&mut self, (left, top): (f32, i32), (on, lit): (bool, bool), under: u32) {
        let theme = &self.look.theme;
        let side = self.look.scale.size(CHECK);
        let (edges, radius) = ((left, left + side as f32), self.ui(4.0));
        if !on {
            let edge = if lit { theme.dim } else { theme.control };
            return self.ringed(edges, (top, side), (radius, 1.0), (edge, under));
        }
        let fill = match lit {
            true => theme.primary_hover,
            false => theme.primary,
        };
        self.out.round(edges, (top, side), radius, fill);
        let x = left + (side as f32 - self.look.scale.icon(Size::S12)) / 2.0;
        self.icon(Icon::Check, Size::S12, (x, top, side), theme.on_primary);
    }

    /// Сочетание действия `act` клавишей посередине полосы; на основной кнопке с заливкой `on` -
    /// обводкой. Возвращает ширину, без сочетания - 0.
    pub fn kbd(&mut self, act: Act, (x, top, height): (f32, i32, usize), on: Option<u32>) -> f32 {
        let (theme, scale) = (&self.look.theme, self.look.scale);
        let key = self.look.keys.get(act);
        if key.is_empty() {
            return 0.0;
        }
        let (pad, width) = (self.ui(KBD_PAD), self.kbd_width(act));
        let (tall, ring) = (scale.size(KBD), scale.size(1.0));
        let y = top + (height as i32 - tall as i32) / 2;
        let edges = (x, x + width);
        let color = match on {
            Some(fill) => {
                let edge = blend(fill, theme.on_primary, KBD_ON);
                self.ringed(edges, (y, tall), (pad, ring as f32), (edge, fill));
                edge
            }
            None => {
                self.out.round(edges, (y, tall), pad, self.raised_hover());
                let bottom = y + (tall - ring) as i32;
                let hair = self.raised_hair();
                self.out
                    .fill((x + pad, x + width - pad), bottom, ring, hair);
                theme.dim
            }
        };
        self.write(
            Face::Small,
            key,
            (x + pad, scale.centered(Face::Small, y, tall)),
            color,
        );

        width
    }

    /// Ширина клавиши действия `act`; без сочетания - 0.
    pub fn kbd_width(&self, act: Act) -> f32 {
        match self.look.keys.get(act) {
            "" => 0.0,
            key => self.width(Face::Small, key) + 2.0 * self.ui(KBD_PAD),
        }
    }
}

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

/// Вид кнопки с заливкой.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fill {
    /// Основная (`pc-btn-primary`): заливка `primary`, под указателем `primary-hover`.
    Primary,
    /// Вторичная (`pc-btn-secondary`): цвет поверхности в рамке `line-control`, под указателем
    /// `fill-hover`.
    Secondary,
}

/// Высота клавиши-подсказки, её поля и скругление (`Kbd`).
pub(crate) const KBD: f32 = 18.0;
pub(crate) const KBD_PAD: f32 = 4.0;
/// Доля цвета надписи в клавише на основной кнопке (`opacity: .7`).
pub(crate) const KBD_ON: u32 = 0xb3;
