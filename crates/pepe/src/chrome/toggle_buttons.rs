//! Кнопки, которые что-то открывают: повторное нажатие на ту же кнопку закрывает открытое ею.

use crate::paint::{Button, EmptyItem, HeadSpot, Target, Zone};
use crate::{app::App, search::prompt::PromptKind};

/// Нажимаемое место, открывшее окошко, меню, список или экран.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Source {
    Title(Button),
    Head(HeadSpot),
    /// Кнопка "Настройки" в подвале панели.
    Footer,
    /// Кнопка "Файлы" на полоске спрятанной панели.
    Rail,
    /// Вкладка (меню по правой кнопке) и строка дерева с этим номером.
    Tab(usize),
    /// Текст редактора (меню по правой кнопке).
    Text,
    Row(usize),
    /// Пункт пустого редактора.
    Empty(EmptyItem),
    /// Кодировка в строке статуса.
    Encoding,
}

/// Что открыто поверх редактора.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum OpenOverlay {
    Menu,
    /// Список дополнения: его открывает набор, а не нажатие.
    Completion,
    Prompt(PromptKind),
    Setup,
    Listing,
}

/// Закрывает ли нажатие на `source` открытое: открыто то же (`now`), что открыло прошлое
/// нажатие на то же место (`opener`).
pub(crate) fn closes(
    opener: Option<(Source, OpenOverlay)>,
    source: Option<Source>,
    now: Option<OpenOverlay>,
) -> bool {
    match (opener, source, now) {
        (Some((by, what)), Some(source), Some(now)) => by == source && what == now,
        _ => false,
    }
}

impl App {
    /// Что открыто сейчас: меню, строка ввода или окошко, экран настроек, список в панели.
    pub(crate) fn opened_now(&self) -> Option<OpenOverlay> {
        match () {
            _ if let Some(menu) = &self.chrome.menu => match menu.completing() {
                true => Some(OpenOverlay::Completion),
                false => Some(OpenOverlay::Menu),
            },
            _ if let Some(prompt) = self.find.prompt() => Some(OpenOverlay::Prompt(prompt.ask)),
            _ if self.chrome.setup.shown.is_some() => Some(OpenOverlay::Setup),
            _ if self.find.listing() => Some(OpenOverlay::Listing),
            _ => None,
        }
    }

    /// Нажатие `act` по месту под указателем: если это место открыло то, что открыто сейчас,
    /// оно закрывается вместо нажатия; если нажатие что-то открыло - место запоминается.
    pub(crate) fn toggling(&mut self, act: impl FnOnce(&mut Self)) {
        self.toggling_from(source_under(self.mouse.hovered_target()), act);
    }

    /// Правая кнопка: меню вкладки, дерева, текста или недавнего проекта; повторное нажатие на то же место
    /// закрывает открытое им меню.
    pub(crate) fn right_press(&mut self) {
        match self.mouse.zone() {
            Zone::Tabs => self.toggling(Self::tab_menu),
            Zone::Panel => self.toggling(Self::tree_menu),
            Zone::Pane if crate::project::welcome::is_welcome(&self.files, &self.tabs) => {
                self.recent_menu()
            }
            Zone::Pane if self.chrome.setup.shown.is_none() => {
                // Место в тексте не важно: повторное нажатие в текст закрывает меню.
                let source = (self.mouse.hovered_target() == Target::Text).then_some(Source::Text);
                self.toggling_from(source, Self::open_menu);
            }
            _ => {}
        }
    }

    /// `toggling` для нажатия на место `source`.
    fn toggling_from(&mut self, source: Option<Source>, act: impl FnOnce(&mut Self)) {
        let before = self.opened_now();
        if closes(self.chrome.opener, source, before) {
            self.chrome.opener = None;
            if let Some(opened) = before {
                self.close_opened(opened);
            }
            return;
        }
        let opener = self.chrome.opener;
        act(self);
        let after = self.opened_now();
        // Открытое заменили тем же видом (другое меню): прежнее место забыто при замене.
        let replaced = self.chrome.opener != opener;
        self.chrome.opener = match (source, after) {
            (Some(source), Some(after)) if Some(after) != before || replaced => {
                Some((source, after))
            }
            (_, after) if after == before => self.chrome.opener,
            _ => None,
        };
    }

    /// Закрывает открытое `opened`.
    fn close_opened(&mut self, opened: OpenOverlay) {
        match opened {
            OpenOverlay::Menu | OpenOverlay::Completion => self.close_menu(),
            OpenOverlay::Prompt(_) => self.dismiss(),
            OpenOverlay::Setup => self.close_setup(),
            OpenOverlay::Listing => self.close_listing(),
        }
        self.redraw();
    }
}

/// Нажимаемое место под указателем, которое может что-то открыть.
fn source_under(hot: Target) -> Option<Source> {
    match hot {
        Target::Title(button) => Some(Source::Title(button)),
        Target::Head(spot) => Some(Source::Head(spot)),
        Target::Footer => Some(Source::Footer),
        Target::Rail => Some(Source::Rail),
        Target::Tab(index, false) => Some(Source::Tab(index)),
        Target::Row(row) => Some(Source::Row(row)),
        Target::Empty(item) => Some(Source::Empty(item)),
        Target::Encoding => Some(Source::Encoding),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_button_closes_what_it_opened() {
        let project = Some(Source::Title(Button::Project));
        let branch = Some(Source::Title(Button::Branch));
        let opener = Some((Source::Title(Button::Project), OpenOverlay::Menu));
        assert!(closes(opener, project, Some(OpenOverlay::Menu)));
        // Другая кнопка, другое открытое или ничего не открыто - нажатие срабатывает как обычно.
        assert!(!closes(opener, branch, Some(OpenOverlay::Menu)));
        assert!(!closes(opener, project, Some(OpenOverlay::Setup)));
        assert!(!closes(opener, project, None));
        assert!(!closes(None, project, Some(OpenOverlay::Menu)));
        assert!(!closes(opener, None, Some(OpenOverlay::Menu)));
    }

    #[test]
    fn second_right_click_closes_the_menu_everywhere() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        // Вкладка, в том числе бывшая в другой панели: после передачи клавиш она в этой.
        app.mouse.set_zone(Zone::Tabs);
        app.mouse.set_hot(Target::Tab(0, false));
        app.right_press();
        assert!(app.chrome.menu.is_some());
        app.right_press();
        assert!(app.chrome.menu.is_none());
        // Текст: второе нажатие в любое его место закрывает меню.
        app.mouse.set_zone(Zone::Pane);
        app.mouse.set_hot(Target::Text);
        app.right_press();
        assert!(app.chrome.menu.is_some());
        app.right_press();
        assert!(app.chrome.menu.is_none() && app.chrome.opener.is_none());
    }

    #[test]
    fn opener_is_remembered_and_forgotten_with_what_it_opened() {
        let (mut app, _events) = crate::app::tests::headless();
        app.mouse.set_hot(Target::Footer);
        app.toggling(|app| app.chrome.setup.shown = Some((0, 0)));
        assert!(app.chrome.opener == Some((Source::Footer, OpenOverlay::Setup)));
        // Повторное нажатие на ту же кнопку закрывает экран настроек.
        app.toggling(|_| panic!("нажатие не должно сработать"));
        assert!(app.chrome.setup.shown.is_none() && app.chrome.opener.is_none());
        // Открытое клавишами другим местом не закрывается.
        app.chrome.setup.shown = Some((0, 0));
        app.mouse.set_hot(Target::Row(3));
        let mut acted = false;
        app.toggling(|_| acted = true);
        assert!(acted && app.chrome.setup.shown.is_some());
    }
}
