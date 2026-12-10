//! Перенос строк: включён ли он у вкладки (настройка, переключение Alt+Z и пунктом меню,
//! сеанс) и ширина переноса по области, в которой вкладка показана.

use std::path::{Path, PathBuf};

use crate::editor::Tabs;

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

#[cfg(test)]
mod tests {
    use pepe_core::{Cursor, Motion};
    use winit::keyboard::ModifiersState;

    use crate::{app::tests::with_tab, editor::commands::ScrollAfter};
    use pepe_core::Command;
    use winit::keyboard::KeyCode;
    use winit::keyboard::PhysicalKey;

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
