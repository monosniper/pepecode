//! Перенос строк: включён ли он у вкладки (настройка, переключение Alt+Z и пунктом меню,
//! сеанс) и ширина переноса по области, в которой вкладка показана.

use std::path::{Path, PathBuf};

use pepe_core::Command;
use winit::keyboard::{KeyCode, PhysicalKey};

use crate::{app::App, editor::Tabs};

impl Tabs {
    /// Переносятся ли строки вкладки файла `path`; `default` - настройка для вкладок, у которых
    /// перенос не переключали.
    pub(crate) fn wraps(&self, path: &Path, default: bool) -> bool {
        self.wrapped.get(path).copied().unwrap_or(default)
    }

    /// Вкладки, у которых перенос переключали, и включён ли он: для сеанса.
    pub(crate) fn wrap_states(&self) -> impl Iterator<Item = (&Path, bool)> {
        (self.list.iter()).filter_map(|editor| {
            let path = editor.buffer().path();
            Some((path, *self.wrapped.get(path)?))
        })
    }

    /// Перенос у вкладок прошлого сеанса.
    pub(crate) fn resume_wraps(&mut self, wraps: impl IntoIterator<Item = (PathBuf, bool)>) {
        self.wrapped.extend(wraps);
    }
}

impl App {
    /// Перед кадром: строки вкладки `index` переносятся по ширине области `width`, если перенос
    /// у неё включён, иначе не переносятся.
    pub(crate) fn lay_wrap(&mut self, index: usize, width: usize, scale: f32) {
        let Some(editor) = self.tabs.list.get(index) else {
            return;
        };
        let on = (self.tabs).wraps(editor.buffer().path(), self.chrome.settings().wrap);
        // Ячейка справа остаётся курсору в конце ряда.
        let columns = match on {
            true => (self.painter.text_columns(width, scale, editor) as usize - 1).max(1),
            false => 0,
        };
        if editor.wrap_width() != columns {
            self.tabs.list[index].apply(Command::Wrap(columns));
        }
    }

    /// Alt+Z по месту клавиши; `true` - клавиша взята.
    pub(super) fn wrap_key(&mut self, place: PhysicalKey) -> bool {
        let modifiers = self.mouse.modifiers();
        let alt = modifiers.alt_key() && !modifiers.control_key() && !modifiers.shift_key();
        if !alt || place != PhysicalKey::Code(KeyCode::KeyZ) || self.tabs.shown().is_none() {
            return false;
        }
        self.toggle_wrap();

        true
    }

    /// Перенос строк показанной вкладки включается или выключается; помнится в сеансе.
    pub(crate) fn toggle_wrap(&mut self) {
        let Some(path) = self.tabs.shown_path().map(Path::to_owned) else {
            return;
        };
        let on = self.tabs.wraps(&path, self.chrome.settings().wrap);
        self.tabs.wrapped.insert(path, !on);
        self.session.touch();
        self.redraw();
    }

    /// Переносятся ли строки показанной вкладки.
    pub(crate) fn shown_wraps(&self) -> bool {
        (self.tabs.shown_path())
            .is_some_and(|path| (self.tabs).wraps(path, self.chrome.settings().wrap))
    }
}

#[cfg(test)]
mod tests {
    use pepe_core::{Cursor, Motion};
    use winit::keyboard::ModifiersState;

    use super::*;
    use crate::{app::tests::with_tab, editor::commands::ScrollAfter};

    #[test]
    fn alt_z_toggles_the_wrap_of_the_shown_tab_by_the_key_place() {
        let (mut app, _events) = with_tab("wrap.txt", &"слово ".repeat(40));
        assert!(!app.shown_wraps());
        app.lay_wrap(0, 400, 1.0);
        assert_eq!(app.tabs[0].wrap_width(), 0);
        app.mouse.modifiers_changed(ModifiersState::ALT);
        assert!(app.wrap_key(PhysicalKey::Code(KeyCode::KeyZ)));
        assert!(app.shown_wraps());
        app.lay_wrap(0, 400, 1.0);
        let width = app.tabs[0].wrap_width();
        assert!(width > 0 && app.tabs[0].rows() > 1);
        // Узкая панель - ряды уже.
        app.lay_wrap(0, 300, 1.0);
        assert!(app.tabs[0].wrap_width() < width);
        // Курсор идёт по рядам строки.
        let motion = Motion::Lines(1);
        app.apply_silently(
            Command::Move {
                motion,
                select: false,
            },
            ScrollAfter::Stay,
        );
        assert_eq!(app.tabs[0].cursor().line, 0);
        assert!(app.tabs[0].cursor() > Cursor { line: 0, column: 0 });
        app.toggle_wrap();
        app.lay_wrap(0, 300, 1.0);
        assert_eq!((app.tabs[0].wrap_width(), app.tabs[0].rows()), (0, 1));
        app.mouse
            .modifiers_changed(ModifiersState::CONTROL | ModifiersState::ALT);
        assert!(!app.wrap_key(PhysicalKey::Code(KeyCode::KeyZ)));
    }
}
