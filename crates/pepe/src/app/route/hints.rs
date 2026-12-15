//! Маршрутизация к подсказкам языка: место под указателем, щелчок по ссылке.

use crate::{
    app::{App, screen},
    frame::derive,
    lang::{hints::msg::HintsMsg, nav::msg::NavMsg},
    paint,
};
use pepe_lib::keymap::Gesture;

impl App {
    /// Указатель двинулся или сменились модификаторы: место под ним - переходам (ссылка под
    /// Ctrl, подсказка о переходе), при `hints` - и подсказкам (слово под указателем).
    pub(crate) fn tell_pointer(&mut self, hints: bool) {
        let mouse = &self.parts.mouse;
        let (ctrl, dragging) = (Gesture::Link.held(mouse.mods()), mouse.dragging());
        let held = ctrl
            && mouse.hovered_target() == paint::Target::Text
            && !dragging
            && !self.parts.prompt.grepping()
            && !crate::frame::derive::setup_shown(&self.parts);
        let at = (mouse.window().x, mouse.window().y);
        let pointed = (self.painter.locate_at(at))
            .and_then(|(sheet, cursor)| (sheet == paint::Sheet::Own).then_some(cursor));
        self.send(NavMsg::Pointer { at, pointed, held });
        if !hints {
            return;
        }
        let mouse = &self.parts.mouse;
        // Указатель на карточке подсказки: она остаётся, по её ссылкам можно щёлкнуть.
        let over_card = match mouse.hovered_target() {
            paint::Target::Info => true,
            paint::Target::Link(index) => {
                (self.painter.link(index)).is_some_and(|link| link.doc.is_none())
            }
            _ => false,
        };
        let calm = self.pane_free() && !dragging && !ctrl && !mouse.hovered();
        self.send(HintsMsg::Pointer {
            pointed,
            calm,
            over_card,
        });
    }

    /// Щелчок по ссылке кадра с номером `index` (карточка подсказки, оформленный докблок):
    /// ссылка из карты прошлого кадра и точка под строкой щелчка - `Hints`.
    pub(crate) fn link_press(&mut self, index: usize) {
        let Some(link) = self.painter.link(index).cloned() else {
            return;
        };
        let active = self.parts.panes.active();
        let scale = derive::sheet(&self.parts, screen(&self.surface), active);
        let line = paint::line_height(scale.map_or(1.0, |(_, scale)| scale)) as f64;
        let at = (
            self.parts.mouse.at().x,
            self.parts.mouse.at().y + line / 2.0,
        );
        self.send(HintsMsg::OpenLink { link, at });
    }
}
