//! Старый путь мыши у окошка поиска по проекту (до Т21а, Т21б): нажатие в окошко и в
//! предпросмотр, протяжка выделения в предпросмотре.

use std::time::Instant;

use pepe_core::{Command, Cursor};

use crate::{
    app::App,
    app::screen,
    editor::texts::msg::{On, ScrollAfter, TextsMsg},
    frame::derive,
    paint::{Target, Zone},
    search::msg::SearchMsg,
    search::prompt::msg::PromptMsg,
};

impl App {
    /// Нажатие при открытом окошке поиска по проекту мимо его кнопок: строка списка,
    /// предпросмотр (клавиши - ему, нажатие - тексту, как в редакторе), поле (клавиши - ему);
    /// мимо окошка - оно закрыто, нажатие идёт дальше. `true` - нажатие взято.
    pub(crate) fn grep_press(&mut self) -> bool {
        match self.parts.mouse.hovered_target() {
            Target::Peek => {
                let (Some(cursor), letter) = self.locate_peek() else {
                    return true;
                };
                let Some(clicks) = self.parts.search.peek_press(cursor, Instant::now()) else {
                    return true;
                };
                self.send(PromptMsg::KeysTo { field: false });
                let dragging = self.click_text(cursor, letter, clicks);
                self.parts.search.peek_dragging(dragging);
                self.redraw();
            }
            Target::Line(row) => {
                let shift = self.parts.mouse.modifiers().shift_key();
                self.send(PromptMsg::KeysTo { field: true });
                self.send(SearchMsg::LinePress { row, shift });
            }
            _ if self.parts.mouse.zone() == Zone::Float => {
                self.send(PromptMsg::KeysTo { field: true });
            }
            _ => {
                self.send(PromptMsg::Dismiss);
                return false;
            }
        }

        true
    }

    /// Указатель двинулся при зажатой кнопке в предпросмотре: выделение тянется за ним.
    pub(crate) fn pull_peek(&mut self) {
        if !self.parts.search.peek_dragged() {
            return;
        }
        if let (Some(cursor), _) = self.locate_peek() {
            self.send(TextsMsg::Apply {
                on: On::Peek,
                command: Command::Place {
                    cursor,
                    select: true,
                },
                scroll: ScrollAfter::Stay,
            });
        }
    }

    /// Место в тексте предпросмотра под указателем (граница символов) и символ под ним - по
    /// карте прошлого кадра (`Measure::locate` с `Place::Peek` - Т21а).
    fn locate_peek(&mut self) -> (Option<Cursor>, Option<Cursor>) {
        let mut found = || {
            let scale = derive::sheet(
                &self.parts,
                screen(&self.surface),
                self.parts.panes.active(),
            )?
            .1;
            let peek = self.painter.hits().find(Target::Peek)?.rect;
            let editor = self.parts.texts.shown()?;
            let (x, y) = (
                self.parts.mouse.window().x - f64::from(peek.left),
                self.parts.mouse.window().y - f64::from(peek.top),
            );

            Some(self.painter.peek_locate((x, y), peek.height, scale, editor))
        };

        found().unwrap_or((None, None))
    }
}
