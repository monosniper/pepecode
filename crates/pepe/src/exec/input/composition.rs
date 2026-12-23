//! Набор через метод ввода (IME): какая область его получает и когда он прерывается.

use pepe_lib::keymap::Bindings;

use super::{
    Input, Preedit, TextInput,
    keys::{KeyLookup, KeyMeaning, Unhandled, key_handlers, shortcut_capturer},
};
use crate::exec::{
    Exec,
    component::{Step, UserInputKind},
    view::{Area, AreaKey, Rect},
};
use crate::registry::Keymap;

/// Идущий набор.
#[derive(Default)]
pub(in crate::exec) struct CompositionState {
    /// Область, которая показывает неподтверждённый текст.
    area: Option<AreaKey>,
    /// Набор прерван редактором: система ещё о нём помнит.
    was_dropped: bool,
}

impl Exec {
    /// Пришёл текст от метода ввода.
    pub fn compose(&mut self, input: TextInput) {
        let is_empty = matches!(&input, TextInput::Preedit(preedit) if preedit.text.is_empty());
        if !self.takes_input() || is_empty && self.composition.area.is_none() {
            return;
        }
        self.begin();
        self.pointer.note_key();
        self.announce_user_input(UserInputKind::Key);
        let is_composing = matches!(input, TextInput::Preedit(_)) && !is_empty;
        if let Some(area) = self.text_input_area() {
            // Перед подтверждением система не обязана стирать неподтверждённое.
            if matches!(input, TextInput::Composed(_)) {
                self.clear_preedit();
            }
            self.composition.area = is_composing.then(|| area.clone());
            self.push(Step::Input(area, Input::Text(input)));
        }
        self.finish();
    }

    /// Ждёт ли кто-нибудь текста.
    pub fn awaits_text(&self) -> bool {
        self.text_input_area().is_some()
    }

    /// Место курсора, у которого метод ввода показывает свои окна; `None` - курсора не видно.
    pub fn text_caret(&self) -> Option<Rect> {
        let mut lists = self.frame.iter().rev();

        lists.find_map(|(_, list)| {
            let (left, top, width, height) = list.text_caret()?;

            Some(Rect::new(
                left.into(),
                top.into(),
                width.into(),
                height as f64,
            ))
        })
    }

    /// Прерван ли набор с прошлого вызова: система должна начать его заново.
    pub fn take_dropped_composition(&mut self) -> bool {
        std::mem::take(&mut self.composition.was_dropped)
    }

    /// Прерывает набор: курсор уходит из-под него.
    pub(in crate::exec) fn drop_composition(&mut self) {
        if self.composition.area.is_some() {
            self.composition.was_dropped = true;
            self.clear_preedit();
        }
    }

    /// Прерывает набор, если его область больше не ждёт текста.
    pub(in crate::exec) fn drop_lost_composition(&mut self) {
        if self.composition.area.is_some() && self.composition.area != self.text_input_area() {
            self.drop_composition();
        }
    }

    fn clear_preedit(&mut self) {
        let Some(area) = self.composition.area.take() else {
            return;
        };
        if self.read::<Area>(&area).is_some() {
            let preedit = TextInput::Preedit(Preedit::default());
            self.push(Step::Input(area, Input::Text(preedit)));
            self.run();
        }
    }

    /// Область, которой достаётся набранный текст.
    fn text_input_area(&self) -> Option<AreaKey> {
        let views = self.views();
        let no_bindings = Bindings::default();
        let key_lookup = KeyLookup {
            bindings: views.read::<Keymap>(&()).map_or(&no_bindings, |it| it),
            shortcut: None,
        };
        let handlers = key_handlers(&views);
        if shortcut_capturer(&handlers).is_some() {
            return None;
        }
        for (area, view) in handlers {
            let Some(key_handling) = view.key_handling else {
                continue;
            };
            if key_handling.accepts_text {
                return Some(area.clone());
            }
            let unhandled = key_lookup.route_unhandled(key_handling.context, &KeyMeaning::Nothing);
            if unhandled != Unhandled::Down {
                return None;
            }
        }

        None
    }
}
