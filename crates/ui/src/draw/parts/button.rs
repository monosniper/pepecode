//! Кнопки без рамки и с заливкой, флажок, клавиша-подсказка.

use super::Painter;
use crate::{
    draw::{FILL_ACTIVE, FILL_HOVER, Face, Icon, Rect, Size, canvas::blend},
    keys::KeyAction,
};

/// Кнопка без рамки: место, скругление при масштабе 1, цвет поверхности под ней.
#[derive(Clone, Copy)]
pub struct GhostButton {
    pub rect: Rect,
    pub radius: f32,
    pub surface: u32,
    /// Под указателем.
    pub hovered: bool,
    /// Включена.
    pub is_on: bool,
    pub disabled: bool,
}

/// Кнопка с заливкой: значок, надпись, подпись сочетания действия `key`.
#[derive(Clone, Copy)]
pub struct FilledButton<'a> {
    pub rect: Rect,
    pub kind: FilledButtonKind,
    pub surface: u32,
    pub hovered: bool,
    pub disabled: bool,
    /// Выбрана клавишами.
    pub focus: bool,
    pub icon: Option<Icon>,
    pub label: &'a str,
    pub key: Option<KeyAction>,
}

impl Painter<'_> {
    /// Подложка кнопки по её состоянию; возвращает цвет значка или надписи на ней, в покое -
    /// `rest`.
    pub fn ghost(&mut self, ghost: GhostButton, rest: u32) -> u32 {
        let theme = &self.style.theme;
        let alpha = match (ghost.hovered, ghost.is_on) {
            (_, true) => FILL_ACTIVE,
            (true, false) => FILL_HOVER,
            _ if ghost.disabled => return theme.disabled,
            _ => return rest,
        };
        let rect = ghost.rect;
        let fill = blend(ghost.surface, theme.text, alpha);
        let edges = (rect.left, rect.right());
        self.out.round(
            edges,
            (rect.top, rect.height),
            self.scaled(ghost.radius),
            fill,
        );

        theme.text
    }

    /// Кнопка-значок; значок в покое - `rest`.
    pub fn icon_button(&mut self, (icon, rest): (Icon, u32), ghost: GhostButton) {
        let color = self.ghost(ghost, rest);
        let rect = ghost.rect;
        let x = rect.left + (rect.width - self.style.scale.icon(Size::S16)) / 2.0;
        self.icon(icon, Size::S16, (x, rect.top, rect.height), color);
    }

    /// Ширина кнопки "значок и подпись".
    pub fn labeled_width(&self, face: Face, label: &str) -> f32 {
        self.scaled(2.0 * LABELED_PAD + GAP)
            + self.style.scale.icon(Size::S16)
            + self.width(face, label)
    }

    /// Кнопка со значком и надписью слева; в покое они цвета `rest`.
    pub fn labeled_button(
        &mut self,
        (icon, label, face): (Icon, &str, Face),
        ghost: GhostButton,
        rest: u32,
    ) {
        let color = self.ghost(ghost, rest);
        let Rect {
            left, top, height, ..
        } = ghost.rect;
        let x = left + self.scaled(LABELED_PAD);
        self.icon(icon, Size::S16, (x, top, height), color);
        let x = x + self.style.scale.icon(Size::S16) + self.scaled(GAP);
        self.write(
            face,
            label,
            (x, self.style.scale.centered(face, top, height)),
            color,
        );
    }

    /// Ширина кнопки с заливкой высотой `tall` при масштабе 1.
    pub fn solid_width(
        &self,
        tall: f32,
        (icon, label, key): (Option<Icon>, &str, Option<KeyAction>),
    ) -> f32 {
        let pad = if tall >= LARGE {
            SOLID_PAD.1
        } else {
            SOLID_PAD.0
        };
        let icon = icon.map_or(0.0, |_| self.style.scale.icon(Size::S16) + self.scaled(GAP));
        let key = key.map_or(0.0, |key| self.kbd_width(key));
        let key = if key > 0.0 {
            self.scaled(GAP) + key
        } else {
            0.0
        };

        self.scaled(2.0 * pad) + icon + self.width(Face::Strong, label) + key
    }

    pub fn solid(&mut self, solid: FilledButton) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let rect = solid.rect;
        let radius = self.scaled(SOLID_RADIUS);
        if solid.focus {
            self.focus_ring(rect, radius, solid.surface);
        }
        let hover = blend(solid.surface, theme.text, FILL_HOVER);
        let (fill, color) = match solid.kind {
            _ if solid.disabled => (hover, theme.disabled),
            FilledButtonKind::Primary if solid.hovered => (theme.primary_hover, theme.on_primary),
            FilledButtonKind::Primary => (theme.primary, theme.on_primary),
            FilledButtonKind::Secondary if solid.hovered => (hover, theme.text),
            FilledButtonKind::Secondary => (solid.surface, theme.text),
        };
        let (edges, place) = ((rect.left, rect.right()), (rect.top, rect.height));
        match solid.kind {
            FilledButtonKind::Secondary if !solid.disabled => {
                let ring = scale.size(1.0) as f32;
                self.bordered_rect(edges, place, (radius, ring), (theme.control, fill));
            }
            _ => self.out.round(edges, place, radius, fill),
        }
        let large = rect.height >= scale.size(LARGE);
        let mut x = rect.left + self.scaled(if large { SOLID_PAD.1 } else { SOLID_PAD.0 });
        if let Some(sign) = solid.icon {
            self.icon(sign, Size::S16, (x, rect.top, rect.height), color);
            x += scale.icon(Size::S16) + self.scaled(GAP);
        }
        let at = (x, scale.centered(Face::Strong, rect.top, rect.height));
        x += self.write(Face::Strong, solid.label, at, color);
        if let Some(key) = solid.key {
            let on = (solid.kind == FilledButtonKind::Primary && !solid.disabled).then_some(fill);
            self.kbd(key, (x + self.scaled(GAP), rect.top, rect.height), on);
        }
    }

    /// Флажок с левым верхним углом `left`, `top` на подложке `under`.
    pub fn check_box(&mut self, (left, top): (f32, i32), (on, hovered): (bool, bool), under: u32) {
        let theme = &self.style.theme;
        let side = self.style.scale.size(CHECK);
        let (edges, radius) = ((left, left + side as f32), self.scaled(4.0));
        if !on {
            let edge = if hovered { theme.dim } else { theme.control };
            return self.bordered_rect(edges, (top, side), (radius, 1.0), (edge, under));
        }
        let fill = match hovered {
            true => theme.primary_hover,
            false => theme.primary,
        };
        self.out.round(edges, (top, side), radius, fill);
        let x = left + (side as f32 - self.style.scale.icon(Size::S12)) / 2.0;
        self.icon(Icon::Check, Size::S12, (x, top, side), theme.on_primary);
    }

    /// Сочетание действия `act` клавишей посередине полосы; на основной кнопке с заливкой `on` -
    /// обводкой. Возвращает ширину, без сочетания - 0.
    pub fn kbd(
        &mut self,
        act: KeyAction,
        (x, top, height): (f32, i32, usize),
        on: Option<u32>,
    ) -> f32 {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let key = self.style.keys.get(act);
        if key.is_empty() {
            return 0.0;
        }
        let (pad, width) = (self.scaled(KBD_PAD), self.kbd_width(act));
        let (tall, ring) = (scale.size(KBD), scale.size(1.0));
        let y = top + (height as i32 - tall as i32) / 2;
        let edges = (x, x + width);
        let color = match on {
            Some(fill) => {
                let edge = blend(fill, theme.on_primary, KBD_ON);
                self.bordered_rect(edges, (y, tall), (pad, ring as f32), (edge, fill));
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
    pub fn kbd_width(&self, act: KeyAction) -> f32 {
        match self.style.keys.get(act) {
            "" => 0.0,
            key => self.width(Face::Small, key) + 2.0 * self.scaled(KBD_PAD),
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
pub enum FilledButtonKind {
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
