//! Кнопки без рамки и с заливкой, флажок, клавиша-подсказка.

use super::Pen;
use crate::{
    draw::base::{
        FILL_ACTIVE, FILL_HOVER, Rect, blend,
        kit::button::{GAP, LABELED_PAD, LARGE, SOLID_PAD, SOLID_RADIUS},
        kit::kbd::{KBD, KBD_ON, KBD_PAD},
    },
    draw::{Face, Icon, Size},
    keys::Act,
};

pub use crate::draw::base::kit::{CHECK, Fill};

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

#[cfg(test)]
mod tests {
    use super::super::tests::same;
    use super::*;
    use crate::draw::base::{
        Target,
        kit::{self, Role},
    };

    const RECT: Rect = Rect {
        left: 30.5,
        top: 20,
        width: 160.0,
        height: 32,
    };

    fn states() -> impl Iterator<Item = (bool, bool, bool)> {
        (0..8).map(|bits| (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0))
    }

    #[test]
    fn ghost_buttons_are_drawn_as_by_the_painter() {
        for (lit, on, disabled) in states() {
            let ghost = Ghost {
                rect: RECT,
                radius: 4.0,
                surface: 0x202020,
                lit,
                on,
                disabled,
            };
            let theirs = kit::Ghost {
                rect: RECT,
                radius: 4.0,
                surface: 0x202020,
                target: Target::Footer,
                role: Role::Button,
                disabled,
            };
            let hover = if lit { Target::Footer } else { Target::Nothing };
            same(
                |painter, canvas, ui| {
                    painter.hover(hover);
                    painter.icon_button(canvas, ui, (Icon::X, 0x777777), theirs, on);
                },
                |pen| pen.icon_button((Icon::X, 0x777777), ghost),
            );
            if !on {
                let label = (Icon::Folder, "Открыть", Face::Body);
                same(
                    |painter, canvas, ui| {
                        painter.hover(hover);
                        painter.labeled_button(canvas, ui, label, theirs, 0x777777);
                        let width = painter.labeled_width(label.2, label.1, ui);
                        canvas.fill(0.0, width, 100, 1, 1);
                    },
                    |pen| {
                        pen.labeled_button(label, ghost, 0x777777);
                        let width = pen.labeled_width(label.2, label.1);
                        pen.out.fill((0.0, width), 100, 1, 1);
                    },
                );
            }
        }
    }

    #[test]
    fn solid_buttons_are_drawn_as_by_the_painter() {
        for (at, (lit, focus, disabled)) in states().enumerate() {
            for kind in [Fill::Primary, Fill::Secondary] {
                let sign = (at % 2 == 0).then_some(Icon::Folder);
                let key = (at % 3 == 0).then_some(Act::ListAccept);
                let (label, surface) = ("Сохранить", 0x202020);
                let solid = Solid {
                    rect: RECT,
                    kind,
                    surface,
                    lit,
                    disabled,
                    focus,
                    sign,
                    label,
                    key,
                };
                let target = Target::Footer;
                let theirs = kit::Solid {
                    rect: RECT,
                    kind,
                    surface,
                    target,
                    disabled,
                    focus,
                    sign,
                    label,
                    key,
                };
                same(
                    |painter, canvas, ui| {
                        painter.hover(if lit { target } else { Target::Nothing });
                        painter.solid(canvas, ui, theirs);
                        for (at, tall) in [28.0, 32.0].into_iter().enumerate() {
                            let width = painter.solid_width(ui, tall, (sign, label, key));
                            canvas.fill(0.0, width, 100 + at as i32, 1, 1);
                        }
                    },
                    |pen| {
                        pen.solid(solid);
                        for (at, tall) in [28.0, 32.0].into_iter().enumerate() {
                            let width = pen.solid_width(tall, (sign, label, key));
                            pen.out.fill((0.0, width), 100 + at as i32, 1, 1);
                        }
                    },
                );
            }
        }
    }

    #[test]
    fn boxes_and_keys_are_drawn_as_by_the_painter() {
        for (on, lit, _) in states() {
            same(
                |painter, canvas, ui| {
                    painter.check_box(canvas, ui, (20.5, 30), (on, lit), 0x202020)
                },
                |pen| pen.check_box((20.5, 30), (on, lit), 0x202020),
            );
        }
        for on in [None, Some(0x336699)] {
            let spot = (20.0, 10, 40);
            same(
                |painter, canvas, ui| {
                    painter.kbd(canvas, ui, Act::ListAccept, spot, on);
                    let none = painter.kbd(canvas, ui, Act::FileSave, spot, on);
                    assert_eq!(none, 0.0);
                },
                |pen| {
                    pen.kbd(Act::ListAccept, spot, on);
                    assert_eq!(pen.kbd(Act::FileSave, spot, on), 0.0);
                },
            );
        }
    }
}
