//! Кнопки без рамки и с заливкой, флажок, переключатель и подпись сочетания клавиш.

use super::Painter;
use crate::{
    draw::{FILL_ACTIVE, FILL_HOVER, Face, Icon, Rect, Size, canvas::blend},
    keys::KeyAction,
};

/// Кнопка без рамки. `radius` - скругление при масштабе 1, `surface` - цвет поверхности под
/// кнопкой.
#[derive(Clone, Copy)]
pub struct GhostButton {
    pub rect: Rect,
    pub radius: f32,
    pub surface: u32,
    /// Под указателем.
    pub hovered: bool,
    /// Включена, как переключатель.
    pub is_on: bool,
    pub disabled: bool,
}

/// Кнопка с заливкой: значок, надпись и подпись сочетания действия `key`.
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

/// Небольшая кнопка без рамки (`pc-btn-quiet`, `pc-btn-sm`): значок, надпись и подпись сочетания
/// действия `key`.
#[derive(Clone, Copy)]
pub(super) struct QuietButton<'a> {
    pub icon: Option<Icon>,
    pub label: &'a str,
    pub key: KeyAction,
}

impl Painter<'_> {
    /// Рисует подложку кнопки по её состоянию. Возвращает цвет значка или надписи на ней: в покое
    /// это `idle_color`.
    pub fn ghost(&mut self, ghost: GhostButton, idle_color: u32) -> u32 {
        let theme = &self.style.theme;
        let alpha = match (ghost.hovered, ghost.is_on) {
            (_, true) => FILL_ACTIVE,
            (true, false) => FILL_HOVER,
            _ if ghost.disabled => return theme.disabled,
            _ => return idle_color,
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

    /// Рисует кнопку-значок; в покое значок цвета `idle_color`.
    pub fn icon_button(&mut self, (icon, idle_color): (Icon, u32), ghost: GhostButton) {
        let color = self.ghost(ghost, idle_color);
        let rect = ghost.rect;
        let x = rect.left + (rect.width - self.style.scale.icon(Size::S16)) / 2.0;
        self.icon(icon, Size::S16, (x, rect.top, rect.height), color);
    }

    /// Ширина кнопки со значком и надписью.
    pub fn labeled_width(&self, face: Face, label: &str) -> f32 {
        self.scaled(2.0 * LABELED_PAD + GAP)
            + self.style.scale.icon(Size::S16)
            + self.width(face, label)
    }

    /// Рисует кнопку со значком и надписью слева; в покое они цвета `idle_color`.
    pub fn labeled_button(
        &mut self,
        (icon, label, face): (Icon, &str, Face),
        ghost: GhostButton,
        idle_color: u32,
    ) {
        let color = self.ghost(ghost, idle_color);
        let Rect {
            left, top, height, ..
        } = ghost.rect;
        let x = left + self.scaled(LABELED_PAD);
        self.icon(icon, Size::S16, (x, top, height), color);
        let scale = self.style.scale;
        let x = x + scale.icon(Size::S16) + self.scaled(GAP);
        let label = (self.fonts).fit(face, label, ghost.rect.right() - x, scale);
        self.out
            .text(&label, (x, scale.centered(face, top, height)), color);
    }

    /// Ширина кнопки с заливкой, высота которой при масштабе 1 - `height`.
    pub fn solid_width(
        &self,
        height: f32,
        (icon_width, label, key): (Option<Icon>, &str, Option<KeyAction>),
    ) -> f32 {
        let padding = if height >= LARGE {
            SOLID_PAD.1
        } else {
            SOLID_PAD.0
        };
        let icon_width =
            icon_width.map_or(0.0, |_| self.style.scale.icon(Size::S16) + self.scaled(GAP));
        let key_width = key.map_or(0.0, |key| self.kbd_width(key));
        let key_width = if key_width > 0.0 {
            self.scaled(GAP) + key_width
        } else {
            0.0
        };

        self.scaled(2.0 * padding) + icon_width + self.width(Face::Strong, label) + key_width
    }

    pub fn solid(&mut self, solid: FilledButton) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let rect = solid.rect;
        let radius = self.scaled(SOLID_RADIUS);
        if solid.focus {
            self.focus_ring(rect, radius, solid.surface);
        }
        let hover_fill = blend(solid.surface, theme.text, FILL_HOVER);
        let (fill, color) = match solid.kind {
            _ if solid.disabled => (hover_fill, theme.disabled),
            FilledButtonKind::Primary if solid.hovered => (theme.primary_hover, theme.on_primary),
            FilledButtonKind::Primary => (theme.primary, theme.on_primary),
            FilledButtonKind::Secondary if solid.hovered => (hover_fill, theme.text),
            FilledButtonKind::Secondary => (solid.surface, theme.text),
        };
        let (edges, rows) = ((rect.left, rect.right()), (rect.top, rect.height));
        match solid.kind {
            FilledButtonKind::Secondary if !solid.disabled => {
                let border = scale.size(1.0) as f32;
                self.bordered_rect(edges, rows, (radius, border), (theme.control, fill));
            }
            _ => self.out.round(edges, rows, radius, fill),
        }
        let is_large = rect.height >= scale.size(LARGE);
        let mut x = rect.left + self.scaled(if is_large { SOLID_PAD.1 } else { SOLID_PAD.0 });
        if let Some(icon) = solid.icon {
            self.icon(icon, Size::S16, (x, rect.top, rect.height), color);
            x += scale.icon(Size::S16) + self.scaled(GAP);
        }
        let at = (x, scale.centered(Face::Strong, rect.top, rect.height));
        x += self.write(Face::Strong, solid.label, at, color);
        if let Some(key) = solid.key {
            let button_fill =
                (solid.kind == FilledButtonKind::Primary && !solid.disabled).then_some(fill);
            self.kbd(
                key,
                (x + self.scaled(GAP), rect.top, rect.height),
                button_fill,
            );
        }
    }

    /// Ширина кнопки `button`.
    pub(super) fn quiet_width(&self, button: QuietButton) -> f32 {
        let icon_width = (button.icon).map_or(0.0, |_| self.style.scale.icon(Size::S16));
        let key_width = self.kbd_width(button.key);
        let gaps = [icon_width, key_width].map(|width| match width > 0.0 {
            true => width + self.scaled(QUIET_GAP),
            false => 0.0,
        });

        self.scaled(2.0 * LABELED_PAD)
            + self.width(Face::Label, button.label)
            + gaps.iter().sum::<f32>()
    }

    /// Рисует кнопку `button` на поверхности цвета `surface`.
    pub(super) fn quiet_button(
        &mut self,
        button: QuietButton,
        rect: Rect,
        (surface, hovered): (u32, bool),
    ) {
        let (text, scale) = (self.style.theme.text, self.style.scale);
        let ghost = GhostButton {
            rect,
            radius: 4.0,
            surface,
            hovered,
            is_on: false,
            disabled: false,
        };
        self.ghost(ghost, text);
        let mut left = rect.left + self.scaled(LABELED_PAD);
        if let Some(icon) = button.icon {
            self.icon(icon, Size::S16, (left, rect.top, rect.height), text);
            left += scale.icon(Size::S16) + self.scaled(QUIET_GAP);
        }
        let text_top = scale.centered(Face::Label, rect.top, rect.height);
        left += self.write(Face::Label, button.label, (left, text_top), text);
        let key_left = left + self.scaled(QUIET_GAP);
        self.kbd(button.key, (key_left, rect.top, rect.height), None);
    }

    /// Рисует переключатель `rect` с кругом стороной `knob`.
    pub(super) fn switch(&mut self, rect: Rect, knob: usize, (is_on, hovered): (bool, bool)) {
        let theme = &self.style.theme;
        let (border_color, track_color, knob_color) = match (is_on, hovered) {
            (true, true) => (theme.primary_hover, theme.primary_hover, theme.on_primary),
            (true, false) => (theme.primary, theme.primary, theme.on_primary),
            (false, true) => (theme.dim, theme.inset, theme.text),
            (false, false) => (theme.control, theme.inset, theme.muted),
        };
        let border = self.style.scale.size(1.0) as f32;
        self.bordered_rect(
            (rect.left, rect.right()),
            (rect.top, rect.height),
            (rect.height as f32 / 2.0, border),
            (border_color, track_color),
        );
        let inset = (rect.height as i32 - knob as i32) / 2;
        let knob_left = match is_on {
            true => rect.right() - (inset as f32 + knob as f32),
            false => rect.left + inset as f32,
        };
        self.out.round(
            (knob_left, knob_left + knob as f32),
            (rect.top + inset, knob),
            knob as f32 / 2.0,
            knob_color,
        );
    }

    /// Рисует флажок с левым верхним углом (`left`, `top`) на подложке цвета `surface`.
    pub fn check_box(
        &mut self,
        (left, top): (f32, i32),
        (is_checked, hovered): (bool, bool),
        surface: u32,
    ) {
        let theme = &self.style.theme;
        let box_side = self.style.scale.size(CHECK);
        let (edges, radius) = ((left, left + box_side as f32), self.scaled(4.0));
        if !is_checked {
            let border_color = if hovered { theme.dim } else { theme.control };
            return self.bordered_rect(
                edges,
                (top, box_side),
                (radius, 1.0),
                (border_color, surface),
            );
        }
        let fill = match hovered {
            true => theme.primary_hover,
            false => theme.primary,
        };
        self.out.round(edges, (top, box_side), radius, fill);
        let x = left + (box_side as f32 - self.style.scale.icon(Size::S12)) / 2.0;
        self.icon(Icon::Check, Size::S12, (x, top, box_side), theme.on_primary);
    }

    /// Рисует сочетание действия `action` клавишей посередине полосы. На основной кнопке с заливкой
    /// `button_fill` клавиша обведена контуром. Возвращает ширину; если сочетания нет, она нулевая.
    pub fn kbd(
        &mut self,
        action: KeyAction,
        (x, top, height): (f32, i32, usize),
        button_fill: Option<u32>,
    ) -> f32 {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let key = self.style.keys.get(action);
        if key.is_empty() {
            return 0.0;
        }
        let (padding, width) = (self.scaled(KBD_PAD), self.kbd_width(action));
        let (key_height, border) = (scale.size(KBD), scale.size(1.0));
        let key_top = top + (height as i32 - key_height as i32) / 2;
        let edges = (x, x + width);
        let color = match button_fill {
            Some(fill) => {
                let key_color = blend(fill, theme.on_primary, KBD_ON_PRIMARY_ALPHA);
                self.bordered_rect(
                    edges,
                    (key_top, key_height),
                    (padding, border as f32),
                    (key_color, fill),
                );
                key_color
            }
            None => {
                self.out
                    .round(edges, (key_top, key_height), padding, self.raised_hover());
                let bottom = key_top + (key_height - border) as i32;
                let border_color = self.raised_hair();
                self.out.fill(
                    (x + padding, x + width - padding),
                    bottom,
                    border,
                    border_color,
                );
                theme.dim
            }
        };
        self.write(
            Face::Small,
            key,
            (
                x + padding,
                scale.centered(Face::Small, key_top, key_height),
            ),
            color,
        );

        width
    }

    /// Ширина клавиши действия `action`; без сочетания она нулевая.
    pub fn kbd_width(&self, action: KeyAction) -> f32 {
        match self.style.keys.get(action) {
            "" => 0.0,
            key => self.width(Face::Small, key) + 2.0 * self.scaled(KBD_PAD),
        }
    }
}

/// Промежуток между значком, надписью и клавишей на кнопке (`space-1-5`).
pub(crate) const GAP: f32 = 6.0;
/// То же на небольшой кнопке (`space-1`) и её высота.
const QUIET_GAP: f32 = 4.0;
pub(super) const QUIET: f32 = 24.0;
/// Поля кнопки "значок и подпись".
pub(crate) const LABELED_PAD: f32 = 8.0;
/// Размеры кнопки с заливкой: скругление (`radius-md`), с какой высоты она считается большой
/// (`pc-btn-lg`), поля обычной и большой.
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
    /// Вторичная (`pc-btn-secondary`): цвета поверхности, в рамке `line-control`, под указателем -
    /// `fill-hover`.
    Secondary,
}

/// Высота клавиши и её поля; они же - скругление (`Kbd`).
pub(crate) const KBD: f32 = 18.0;
pub(crate) const KBD_PAD: f32 = 4.0;
/// Доля цвета надписи у клавиши на основной кнопке (`opacity: .7`).
pub(crate) const KBD_ON_PRIMARY_ALPHA: u32 = 0xb3;
