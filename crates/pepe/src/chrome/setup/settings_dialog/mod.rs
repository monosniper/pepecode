//! Настройки модалкой посреди окна: разделы и строки с переключателями. Выбор записывается
//! в файл настроек и применяется сразу.

use crate::paint;
use crate::text::{Text, t};
use pepe_lib::config::settings;

pub(crate) const SECTIONS: [&str; 6] = [
    t(Text::SectionView),
    t(Text::SectionKeys),
    t(Text::SectionLanguages),
    t(Text::SectionConnections),
    t(Text::SectionChecks),
    t(Text::SectionEnvironment),
];
/// Номер раздела своих проверок.
pub(crate) const CHECKS: usize = 4;
/// Номера разделов, по порядку `SECTIONS`.
pub(crate) const VIEW: usize = 0;
pub(crate) const KEYS: usize = 1;
pub(crate) const LANGUAGES: usize = 2;
pub(crate) const CONNECTIONS: usize = 3;
pub(crate) const ENVIRONMENT: usize = 5;
/// Подписи тем на карточках: имя и пояснение, по порядку `theme::NAMES`.
pub(crate) const THEMES: [(&str, &str); 5] = [
    (t(Text::ThemeGraphite), t(Text::ThemeDark)),
    (t(Text::ThemePaper), t(Text::ThemeLight)),
    (t(Text::ThemeMidnight), t(Text::ThemeForOled)),
    (t(Text::ThemeSand), t(Text::ThemeWarm)),
    (t(Text::ThemeForest), t(Text::ThemeDarkGreen)),
];

pub(crate) use pepe_lib::keymap::{tab as keys, tab_view as keys_view};
pub(crate) mod rows;
pub(crate) mod sections;

/// Что делает строка настроек.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RowAction {
    Theme,
    Style,
    FontSize,
    CodeSize,
    OpenSettings,
    Wrap,
    Inlays,
    ChangedFolders,
    Language(usize),
    Gitlab,
    Connectors,
    Scope,
    /// Включить или выключить проверку с этим номером.
    CheckSwitch(usize),
    /// Открыть код проверки с этим номером.
    CheckCode(usize),
    AddCheck,
    /// Проверить окружение заново.
    Survey,
    /// Скопировать путь или команду установки нужного с этим номером.
    Copy(usize),
    /// Строка только сообщает.
    Nothing,
}

/// Экран настроек.
#[derive(Debug, Default)]
pub(crate) struct Dialog {
    /// Выбранные раздел и строка экрана настроек, пока он показан.
    pub(crate) shown: Option<(usize, usize)>,
    /// Сдвиг модалки от места посреди окна: помнится между открытиями.
    pub(crate) shift: (f32, f32),
    /// Сдвиг колонки раздела вверх: список в пикселях.
    pub(crate) scroll: crate::editor::scroll::List,
    /// Карточки стилей подсветки и тема, для которой они собраны.
    pub(crate) style_cards: Option<(String, Vec<paint::Card>)>,
    /// Строки последнего отчёта о подключениях.
    pub(crate) report: Vec<String>,
    /// Вкладка "Клавиши".
    pub(crate) keys: keys::KeysTab,
}

/// Путь файла настроек для подвала разделов: дом - `~`.
pub(crate) fn settings_file() -> String {
    let home = crate::platform::home().unwrap_or_default();
    settings::path().map_or_else(String::new, |path| {
        crate::infra::dirs::shorten_home(&path, &home)
    })
}

/// Отключены ли "−" и "+" у размера шрифта `size`: он на пределе `FONT_SIZES`.
pub(crate) fn at_ends(size: f32) -> [bool; 2] {
    let sizes = settings::FONT_SIZES;

    [size <= *sizes.start(), size >= *sizes.end()]
}

#[cfg(test)]
mod tests {
    use crate::app::App;
    use crate::chrome::setup::{Setup, msg::SetupMsg};
    use crate::paint::{Spot, Target};

    /// Раздел показанного экрана настроек.
    fn shown(app: &App) -> Option<usize> {
        let setup = crate::app::component::Has::<Setup>::part(&app.parts);

        setup.setup_place().map(|(section, _)| section)
    }

    #[test]
    fn settings_modal_closes_every_way() {
        let (mut app, _events) = crate::app::tests::headless();
        let toggle = SetupMsg::Toggle { connections: false };
        app.send(toggle);
        assert!(shown(&app).is_some());
        app.send(SetupMsg::Toggle { connections: false });
        assert!(shown(&app).is_none());
        app.send(SetupMsg::Open(0));
        crate::app::tests::press(&mut app, "Esc");
        assert!(shown(&app).is_none());
        for spot in [Spot::Close, Spot::Outside] {
            app.send(SetupMsg::Open(0));
            app.send(SetupMsg::Click(Some(spot)));
            assert!(shown(&app).is_none());
        }
        // Кнопка "Настройки" открывает модалку; повторный щелчок по ней приходится на
        // затемнение над ней и закрывает модалку вместе с запомненным местом.
        app.parts.mouse.set_zone(crate::paint::Zone::Panel);
        app.parts.mouse.set_hot(Target::Footer);
        app.toggling(App::left_press);
        assert!(
            shown(&app).is_some()
                && crate::app::component::Has::<crate::editor::pointer::Mouse>::part(&app.parts)
                    .opener
                    .is_some()
        );
        app.parts.mouse.set_hot(Target::Form(Spot::Outside));
        app.toggling(|app| app.send(SetupMsg::Click(Some(Spot::Outside))));
        assert!(
            shown(&app).is_none()
                && crate::app::component::Has::<crate::editor::pointer::Mouse>::part(&app.parts)
                    .opener
                    .is_none()
        );
        // Нажатие в самой модалке её не закрывает.
        app.send(SetupMsg::Open(0));
        app.send(SetupMsg::Click(Some(Spot::Section(1))));
        assert_eq!(shown(&app), Some(1));
    }
}
