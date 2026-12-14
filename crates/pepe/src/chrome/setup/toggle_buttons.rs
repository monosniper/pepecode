//! Кнопки, которые что-то открывают: повторное нажатие на ту же кнопку закрывает открытое ею.

use crate::paint::{Button, EmptyItem, HeadSpot, Target};
use crate::search::prompt::msg::PromptKind;

/// Нажимаемое место, открывшее окошко, меню, список или экран.
#[derive(Debug, Clone, Copy, PartialEq)]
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
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum OpenOverlay {
    /// Всплывающий список с этим номером открытия: другой список - не то же открытое.
    Menu(u64),
    /// Список дополнения: его открывает набор, а не нажатие.
    Completion(u64),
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

/// Нажимаемое место под указателем, которое может что-то открыть.
pub(crate) fn source_under(hot: Target) -> Option<Source> {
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
    use crate::paint::Zone;

    #[test]
    fn the_same_button_closes_what_it_opened() {
        let project = Some(Source::Title(Button::Project));
        let branch = Some(Source::Title(Button::Branch));
        let opener = Some((Source::Title(Button::Project), OpenOverlay::Menu(1)));
        assert!(closes(opener, project, Some(OpenOverlay::Menu(1))));
        // Другая кнопка, другое открытое или ничего не открыто - нажатие срабатывает как обычно.
        assert!(!closes(opener, branch, Some(OpenOverlay::Menu(1))));
        assert!(!closes(opener, project, Some(OpenOverlay::Setup)));
        assert!(!closes(opener, project, None));
        assert!(!closes(None, project, Some(OpenOverlay::Menu(1))));
        assert!(!closes(opener, None, Some(OpenOverlay::Menu(1))));
    }

    #[test]
    fn second_right_click_closes_the_menu_everywhere() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        // Вкладка, в том числе бывшая в другой панели: после передачи клавиш она в этой.
        app.parts.mouse.set_zone(Zone::Tabs);
        app.parts.mouse.set_hot(Target::Tab(0, false));
        app.right_press();
        assert!(app.parts.popup.menu().is_some());
        app.right_press();
        assert!(app.parts.popup.menu().is_none());
        // Текст: второе нажатие в любое его место закрывает меню.
        app.parts.mouse.set_zone(Zone::Pane);
        app.parts.mouse.set_hot(Target::Text);
        app.right_press();
        assert!(app.parts.popup.menu().is_some());
        app.right_press();
        assert!(
            app.parts.popup.menu().is_none()
                && crate::app::component::Has::<crate::editor::pointer::Mouse>::part(&app.parts)
                    .opener
                    .is_none()
        );
    }

    #[test]
    fn opener_is_remembered_and_forgotten_with_what_it_opened() {
        use crate::chrome::setup::msg::SetupMsg;
        let shown = |app: &crate::app::App| {
            crate::app::component::Has::<crate::chrome::setup::Setup>::part(&app.parts)
                .setup_shown()
        };
        let (mut app, _events) = crate::app::tests::headless();
        app.parts.mouse.set_hot(Target::Footer);
        app.toggling(|app| app.send(SetupMsg::Open(0)));
        assert!(
            crate::app::component::Has::<crate::editor::pointer::Mouse>::part(&app.parts).opener
                == Some((Source::Footer, OpenOverlay::Setup))
        );
        // Повторное нажатие на ту же кнопку закрывает экран настроек.
        app.toggling(|_| panic!("нажатие не должно сработать"));
        assert!(
            !shown(&app)
                && crate::app::component::Has::<crate::editor::pointer::Mouse>::part(&app.parts)
                    .opener
                    .is_none()
        );
        // Открытое клавишами другим местом не закрывается.
        app.send(SetupMsg::Open(0));
        app.parts.mouse.set_hot(Target::Row(3));
        let mut acted = false;
        app.toggling(|_| acted = true);
        assert!(acted && shown(&app));
    }
}
