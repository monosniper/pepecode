//! Кнопки - один элемент на вид для всех мест. Без рамки (`pc-btn-ghost`): подложка по
//! состоянию (под указателем `fill-hover`, включённая `fill-active`) и цвет знака или надписи на
//! ней; кнопка-значок и кнопка "значок и подпись" поверх неё. С заливкой (`pc-btn-primary`,
//! `pc-btn-secondary`): заливка по виду и состоянию, кольцо фокуса, значок, надпись и клавиша.
//! Кнопка сама оставляет своё место в карте кадра со своей ролью; подсвечена, когда она под
//! указателем.

use super::{Canvas, Icon, Size, Target, blend, hits::Role};
use crate::paint::{FILL_ACTIVE, FILL_HOVER, Face, Painter, Rect, size};

/// Промежуток между значком, надписью и клавишей на кнопке (`space-1-5`).
const GAP: f32 = 6.0;
/// Поля кнопки "значок и подпись".
const LABELED_PAD: f32 = 8.0;
/// Кнопка с заливкой: скругление (`radius-md`), высота большой (`pc-btn-lg`), поля обычной и
/// большой.
const SOLID_RADIUS: f32 = 6.0;
const LARGE: f32 = 32.0;
const SOLID_PAD: (f32, f32) = (12.0, 16.0);
/// Сторона флажка при масштабе 1.
pub(in crate::paint) const CHECK: f32 = 16.0;

/// Место кнопки: прямоугольник, скругление при масштабе 1, цвет поверхности под кнопкой, что
/// это за кнопка в карте кадра, её роль (кнопка или переключатель) и отключена ли она.
#[derive(Clone, Copy)]
pub(in crate::paint) struct Ghost {
    pub(crate) rect: Rect,
    pub(crate) radius: f32,
    pub(crate) surface: u32,
    pub(crate) target: Target,
    pub(crate) role: Role,
    pub(crate) disabled: bool,
}

/// Вид кнопки с заливкой.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::paint) enum Fill {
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
pub(in crate::paint) struct Solid<'a> {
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
    pub(in crate::paint) fn ghost(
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
    pub(in crate::paint) fn icon_button(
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
    pub(in crate::paint) fn labeled_width(&mut self, face: Face, label: &str, scale: f32) -> f32 {
        (2.0 * LABELED_PAD + GAP) * scale
            + Size::S16.width(scale)
            + self.measure(face, label, scale)
    }

    /// Рисует кнопку `ghost` со значком `sign` и надписью `label` начертания `face` слева;
    /// без подсветки они цвета `rest`.
    pub(in crate::paint) fn labeled_button(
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
    pub(in crate::paint) fn solid_width(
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
    pub(in crate::paint) fn solid(&mut self, canvas: &mut Canvas, scale: f32, solid: Solid) {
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

    /// Флажок от левого верхнего угла `left`, `top`: включённый (`on`) - заливка `primary`
    /// (под указателем, `lit`, - `primary-hover`) с галочкой, выключенный - рамка (под
    /// указателем `dim`) на подложке `under`. В карту кадра его кладёт строка с ним.
    pub(in crate::paint) fn check_box(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (left, top): (f32, i32),
        (on, lit): (bool, bool),
        under: u32,
    ) {
        let theme = self.theme;
        let check = size(CHECK, scale);
        let span = (left, left + check as f32);
        if !on {
            let edge = if lit { theme.dim } else { theme.control };
            canvas.ringed(span, (top, check), (4.0 * scale, 1.0), (edge, under));
            return;
        }
        let fill = if lit {
            theme.primary_hover
        } else {
            theme.primary
        };
        canvas.round(span, top, check, 4.0 * scale, fill);
        let sign = Size::S12.width(scale);
        let at = (
            left + (check as f32 - sign) / 2.0,
            Size::S12.top(top, check, scale),
        );
        self.icons
            .draw(canvas, scale, Icon::Check, Size::S12, at, theme.on_primary);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{Act, KeyName, Labels, Mods, Stroke};
    use crate::paint::Area;

    #[test]
    fn ghost_fills_only_when_lit_or_on_and_leaves_its_place() {
        let mut painter = Painter::new();
        let theme = painter.theme;
        let (width, height) = (40, 30);
        let area = Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        let ghost = Ghost {
            rect: Rect {
                left: 5.0,
                top: 5,
                width: 30.0,
                height: 20,
            },
            radius: 4.0,
            surface: theme.raised,
            target: Target::Footer,
            role: Role::Button,
            disabled: false,
        };
        let mut paint = |(lit, on)| {
            let hover = if lit { Target::Footer } else { Target::Nothing };
            painter.hover(hover);
            painter.begin();
            let mut pixels = vec![theme.raised; width * height];
            let color = painter.ghost(
                &mut Canvas::new(&mut pixels, width, area),
                1.0,
                ghost,
                on,
                theme.dim,
            );
            let hit = painter.hits().at((20.0, 15.0)).cloned();
            assert_eq!(
                hit.map(|hit| (hit.target, hit.role)),
                Some((Target::Footer, Role::Button))
            );
            (color, pixels[15 * width + 20])
        };
        assert_eq!(paint((false, false)), (theme.dim, theme.raised));
        let hover = paint((true, false));
        let on = paint((false, true));
        assert_eq!((hover.0, on.0), (theme.text, theme.text));
        assert_eq!(hover.1, blend(theme.raised, theme.text, FILL_HOVER));
        assert_eq!(on.1, blend(theme.raised, theme.text, FILL_ACTIVE));
    }

    #[test]
    fn solid_fills_by_kind_and_state_rings_focus_and_leaves_its_place() {
        let mut painter = Painter::new();
        let theme = painter.theme;
        let width = 200;
        let rect = Rect {
            left: 20.0,
            top: 10,
            width: 120.0,
            height: 32,
        };
        let paint = |painter: &mut Painter, kind, (lit, disabled, focus)| {
            let hover = if lit { Target::Unpack } else { Target::Nothing };
            painter.hover(hover);
            painter.begin();
            let mut pixels = vec![theme.raised; width * 60];
            let solid = Solid {
                rect,
                kind,
                surface: theme.raised,
                target: Target::Unpack,
                disabled,
                focus,
                sign: Some(Icon::Folder),
                label: "Открыть",
                key: Some(Act::ListAccept),
            };
            painter.solid(
                &mut crate::paint::tests::whole(&mut pixels, width),
                1.0,
                solid,
            );
            let hit = painter.hits().at((60.0, 20.0)).cloned();
            assert_eq!(
                hit.map(|hit| (hit.target, hit.role, hit.disabled)),
                Some((Target::Unpack, Role::Button, disabled))
            );
            // Пиксель заливки у края, рамки и кольца фокуса снаружи.
            let at = |x: usize, y: usize| pixels[y * width + x];
            (at(23, 26), at(20, 26), at(18, 26))
        };
        let hover = blend(theme.raised, theme.text, FILL_HOVER);
        let rest = paint(&mut painter, Fill::Primary, (false, false, false));
        assert_eq!((rest.0, rest.2), (theme.primary, theme.raised));
        let lit = paint(&mut painter, Fill::Primary, (true, false, false));
        assert_eq!(lit.0, theme.primary_hover);
        let off = paint(&mut painter, Fill::Primary, (true, true, false));
        assert_eq!(off.0, hover);
        let secondary = paint(&mut painter, Fill::Secondary, (false, false, false));
        assert_eq!((secondary.0, secondary.1), (theme.raised, theme.control));
        let secondary = paint(&mut painter, Fill::Secondary, (true, false, false));
        assert_eq!(secondary.0, hover);
        let focus = paint(&mut painter, Fill::Primary, (false, false, true));
        assert_eq!(focus.2, theme.accent);
        // Ширина по содержимому: значок, надпись и клавиша с полями большой кнопки.
        painter.set_keys(Labels::new([(
            Act::ListAccept,
            Stroke::new(Mods::NONE, KeyName::Enter),
        )]));
        let wide = painter.solid_width(
            1.0,
            LARGE,
            (Some(Icon::Folder), "Открыть", Some(Act::ListAccept)),
        );
        let bare = painter.solid_width(1.0, 28.0, (None, "Открыть", None));
        let label = painter.measure(Face::Strong, "Открыть", 1.0);
        assert_eq!(bare, label + 24.0);
        assert_eq!(
            wide,
            label + 32.0 + 16.0 + 2.0 * GAP + painter.kbd_width(Act::ListAccept, 1.0)
        );
    }

    #[test]
    fn labeled_button_lights_icon_and_label_together() {
        let mut painter = Painter::new();
        let theme = painter.theme;
        let width = 200;
        let ghost = Ghost {
            rect: Rect {
                left: 0.0,
                top: 0,
                width: painter.labeled_width(Face::Caption, "Вписать", 1.0),
                height: 24,
            },
            radius: 4.0,
            surface: theme.raised,
            target: Target::Footer,
            role: Role::Button,
            disabled: false,
        };
        let lit_pixels = |painter: &mut Painter, lit: bool| {
            painter.hover(if lit { Target::Footer } else { Target::Nothing });
            painter.begin();
            let mut pixels = vec![theme.raised; width * 24];
            let canvas = &mut crate::paint::tests::whole(&mut pixels, width);
            painter.labeled_button(
                canvas,
                1.0,
                (Icon::Fit, "Вписать", Face::Caption),
                ghost,
                theme.dim,
            );
            pixels
        };
        let rest = lit_pixels(&mut painter, false);
        let lit = lit_pixels(&mut painter, true);
        assert!(!rest.contains(&theme.text));
        assert!(lit.contains(&theme.text));
        assert_eq!(
            lit[12 * width + 2],
            blend(theme.raised, theme.text, FILL_HOVER)
        );
    }
}
