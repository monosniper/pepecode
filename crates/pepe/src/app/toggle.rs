//! Кнопки, которые что-то открывают: повторное нажатие на ту же кнопку закрывает открытое ею.

use super::{App, prompt::Ask};
use crate::paint::{Button, HeadSpot, Target};

/// Нажимаемое место, открывшее окошко, меню, список или экран.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Source {
    Title(Button),
    Head(HeadSpot),
    /// Кнопка "Настройки" в подвале панели.
    Footer,
    /// Кнопка "Файлы" на полоске спрятанной панели.
    Rail,
    /// Вкладка (меню по правой кнопке) и строка дерева с этим номером.
    Tab(usize),
    Row(usize),
    /// Пункт пустого редактора.
    Empty(usize),
}

/// Что открыто поверх редактора.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Opened {
    Menu,
    Prompt(Ask),
    Setup,
    Listing,
}

/// Закрывает ли нажатие на `source` открытое: открыто то же (`now`), что открыло прошлое
/// нажатие на то же место (`opener`).
pub(super) fn closes(
    opener: Option<(Source, Opened)>,
    source: Option<Source>,
    now: Option<Opened>,
) -> bool {
    match (opener, source, now) {
        (Some((by, what)), Some(source), Some(now)) => by == source && what == now,
        _ => false,
    }
}

impl App {
    /// Нажимаемое место под указателем, которое может что-то открыть.
    pub(super) fn source_under(&self) -> Option<Source> {
        match self.mouse.hot {
            Target::Title(button) => Some(Source::Title(button)),
            Target::Head(spot) => Some(Source::Head(spot)),
            Target::Footer => Some(Source::Footer),
            Target::Rail => Some(Source::Rail),
            Target::Tab(index, false) => Some(Source::Tab(index)),
            Target::Row(row) => Some(Source::Row(row)),
            Target::Empty(item) => Some(Source::Empty(item)),
            _ => None,
        }
    }

    /// Что открыто сейчас: меню, строка ввода или окошко, экран настроек, список в панели.
    pub(super) fn opened_now(&self) -> Option<Opened> {
        match () {
            _ if self.menu.is_some() => Some(Opened::Menu),
            _ if let Some(prompt) = &self.find.prompt => Some(Opened::Prompt(prompt.ask)),
            _ if self.setup.shown.is_some() => Some(Opened::Setup),
            _ if self.find.listing => Some(Opened::Listing),
            _ => None,
        }
    }

    /// Нажатие `act` по месту под указателем: если это место открыло то, что открыто сейчас,
    /// оно закрывается вместо нажатия; если нажатие что-то открыло - место запоминается.
    pub(super) fn toggling(&mut self, act: impl FnOnce(&mut Self)) {
        let (source, before) = (self.source_under(), self.opened_now());
        if closes(self.opener, source, before) {
            self.opener = None;
            if let Some(opened) = before {
                self.close_opened(opened);
            }
            return;
        }
        act(self);
        let after = self.opened_now();
        self.opener = match (source, after) {
            (Some(source), Some(after)) if Some(after) != before => Some((source, after)),
            (_, after) if after == before => self.opener,
            _ => None,
        };
    }

    /// Закрывает открытое `opened`.
    fn close_opened(&mut self, opened: Opened) {
        match opened {
            Opened::Menu => self.menu = None,
            Opened::Prompt(_) => self.dismiss(),
            Opened::Setup => self.setup.shown = None,
            Opened::Listing => self.find.listing = false,
        }
        self.redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_button_closes_what_it_opened() {
        let project = Some(Source::Title(Button::Project));
        let branch = Some(Source::Title(Button::Branch));
        let opener = Some((Source::Title(Button::Project), Opened::Menu));
        assert!(closes(opener, project, Some(Opened::Menu)));
        // Другая кнопка, другое открытое или ничего не открыто - нажатие срабатывает как обычно.
        assert!(!closes(opener, branch, Some(Opened::Menu)));
        assert!(!closes(opener, project, Some(Opened::Setup)));
        assert!(!closes(opener, project, None));
        assert!(!closes(None, project, Some(Opened::Menu)));
        assert!(!closes(opener, None, Some(Opened::Menu)));
    }

    #[test]
    fn opener_is_remembered_and_forgotten_with_what_it_opened() {
        let (mut app, _events) = crate::app::tests::headless();
        app.mouse.hot = Target::Footer;
        app.toggling(|app| app.setup.shown = Some((0, 0)));
        assert!(app.opener == Some((Source::Footer, Opened::Setup)));
        // Повторное нажатие на ту же кнопку закрывает экран настроек.
        app.toggling(|_| panic!("нажатие не должно сработать"));
        assert!(app.setup.shown.is_none() && app.opener.is_none());
        // Открытое клавишами другим местом не закрывается.
        app.setup.shown = Some((0, 0));
        app.mouse.hot = Target::Row(3);
        let mut acted = false;
        app.toggling(|_| acted = true);
        assert!(acted && app.setup.shown.is_some());
    }
}
