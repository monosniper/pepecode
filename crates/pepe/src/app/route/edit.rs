//! Маршрутизация команд редактору: правка, прокрутка, переходы, раскладка.

use pepe_core::{Command, Editor};
use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    app::{App, screen},
    editor::{
        panes::msg::{PanesMsg, Pick},
        scroll::{WheelInput, wheel_of},
        texts::msg::ScrollAfter,
        texts::msg::{On, TextsMsg},
    },
    frame::derive,
    search::prompt::msg::PromptKind,
};

impl App {
    /// Команда показанному тексту от ввода старого пути: отложенное закрытие окна отменяется. При
    /// окошке поиска по проекту - тексту в области предпросмотра (`On::Peek`).
    pub(crate) fn edit_shown(&mut self, command: Command, scroll: ScrollAfter) {
        self.acted();
        let on = match self.parts.prompt.grepping() {
            true => On::Peek,
            false => On::Shown,
        };
        self.send(TextsMsg::Apply {
            on,
            command,
            scroll,
        });
    }

    /// Правка показанного текста по его номеру (`On::At`) от старого пути дополнения, исправлений
    /// и замены; `true` - текст сменился.
    pub(crate) fn edit_at(&mut self, command: Command, scroll: ScrollAfter) -> bool {
        let Some(buffer) = self.parts.texts.shown().map(Editor::buffer) else {
            return false;
        };
        let (path, revision) = (buffer.path().to_owned(), buffer.revision());
        self.acted();
        self.send(TextsMsg::Apply {
            on: On::At {
                path: path.clone(),
                revision,
            },
            command,
            scroll,
        });

        (self.parts.texts.get(&path)).is_some_and(|editor| editor.buffer().revision() != revision)
    }
}

impl App {
    /// Действие пользователя старого пути ввода (переход, выбор вкладки): отложенное закрытие
    /// окна отменяется.
    pub(crate) fn acted(&mut self) {
        if self.parts.guard.acted() {
            self.redraw();
        }
    }

    /// Уход с показанного места пишется в историю: переходы предпросмотра поиска по проекту и
    /// шаги поиска в файле в неё не попадают (поиск в файле записывает место, с которого
    /// начался).
    pub(crate) fn records(&self) -> bool {
        !self.parts.prompt.grepping() && !self.parts.prompt.asking(&[PromptKind::Find])
    }

    /// Пользователь выбрал вкладку `pick` (Ctrl+Tab, Ctrl+1/2, щелчок): отложенное закрытие
    /// окна отменяется.
    pub(crate) fn pick_tab(&mut self, pick: Pick) {
        self.acted();
        let record = self.records();
        self.send(PanesMsg::Switch { pick, record });
    }
}

impl App {
    /// Событие колеса или тачпада в строках при нынешнем масштабе.
    pub(crate) fn wheel(&self, delta: MouseScrollDelta, phase: TouchPhase) -> WheelInput {
        wheel_of(
            delta,
            phase,
            derive::line_px(&self.parts, screen(&self.surface)),
        )
    }
}
