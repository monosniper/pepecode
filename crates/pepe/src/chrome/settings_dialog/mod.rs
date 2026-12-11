//! Настройки модалкой посреди окна: разделы и строки с переключателями. Выбор записывается
//! в файл настроек и применяется сразу.

use winit::window::Window;

use crate::config::settings;
use crate::paint;
use crate::text::{Text, t};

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
/// Образец своей проверки: что она получает и что печатает.
pub(crate) const CHECK_TEMPLATE: &str = t(Text::CheckTemplate);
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

pub(crate) mod environment;
pub(crate) mod keys;
pub(crate) mod keys_view;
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
pub(crate) struct Setup {
    /// Выбранные раздел и строка экрана настроек, пока он показан.
    pub(crate) shown: Option<(usize, usize)>,
    /// Сдвиг модалки от места посреди окна: помнится между открытиями.
    pub(crate) shift: (f32, f32),
    /// Сдвиг колонки раздела вверх: список в пикселях.
    pub(crate) scroll: crate::editor::scroll::List,
    /// Карточки стилей подсветки и тема, для которой они собраны.
    pub(crate) style_cards: Option<(String, Vec<paint::Card>)>,
    /// Запись вкладок (всех либо выбранных), ждущая конца идущей записи файла настроек.
    pub(crate) save_after: Option<crate::guard::Scope>,
    /// Итог проверки окружения: помнится до конца работы редактора.
    pub(crate) needs: Option<Vec<crate::platform::environment::Requirement>>,
    /// Строки последнего отчёта о подключениях.
    pub(crate) report: Vec<String>,
    /// Вкладка "Клавиши".
    pub(crate) keys: keys::KeysTab,
}

/// Место модалки настроек в окне `window` при масштабе `scale` и масштаб.
pub(crate) fn form_frame(window: &Window, scale: f32) -> (paint::Area, f32) {
    let size = window.inner_size();
    let window = (size.width as usize, size.height as usize);

    (paint::form_area(window, scale), scale)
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
    use crate::paint::Spot;
    use crate::search::prompt::msg::PromptKind;

    #[test]
    fn settings_modal_closes_every_way() {
        use crate::paint::Target;
        let (mut app, _events) = crate::app::tests::headless();
        app.setup_shortcut(false);
        assert!(app.parts.chrome.setup.shown.is_some());
        app.setup_shortcut(false);
        assert!(app.parts.chrome.setup.shown.is_none());
        app.open_setup(0);
        crate::app::tests::press(&mut app, "Esc");
        assert!(app.parts.chrome.setup.shown.is_none());
        for spot in [Spot::Close, Spot::Outside] {
            app.open_setup(0);
            app.parts.mouse.set_hot(Target::Form(spot));
            app.setup_click();
            assert!(app.parts.chrome.setup.shown.is_none());
        }
        // Кнопка "Настройки" открывает модалку; повторный щелчок по ней приходится на
        // затемнение над ней и закрывает модалку вместе с запомненным местом.
        app.parts.mouse.set_hot(Target::Footer);
        app.toggling(App::pick);
        assert!(app.parts.chrome.setup.shown.is_some() && app.parts.chrome.opener.is_some());
        app.parts.mouse.set_hot(Target::Form(Spot::Outside));
        app.toggling(App::setup_click);
        assert!(app.parts.chrome.setup.shown.is_none() && app.parts.chrome.opener.is_none());
        // Нажатие в самой модалке её не закрывает.
        app.open_setup(0);
        app.parts.mouse.set_hot(Target::Form(Spot::Section(1)));
        app.setup_click();
        assert_eq!(
            app.parts.chrome.setup.shown.map(|(section, _)| section),
            Some(1)
        );
    }

    #[test]
    fn closing_settings_keeps_the_typed_value_and_closes_the_field() {
        use crate::paint::Target;
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        // Запись в файл настроек ждёт идущей: значения остаются в очереди `Config`.
        app.parts.config.hold_writes();
        let closes: [fn(&mut App); 4] = [
            |app| crate::app::tests::switch(app, 0),
            |app| app.setup_shortcut(false),
            |app| {
                let act = Some(pepe_ui::keys::Act::CommonCancel);
                let press = crate::keymap::msg::Press {
                    act,
                    ..Default::default()
                };
                app.setup_key(&press);
            },
            |app| {
                app.parts.mouse.set_hot(Target::Form(Spot::Close));
                app.setup_click();
            },
        ];
        for (number, close) in closes.into_iter().enumerate() {
            app.open_setup(0);
            app.edit(PromptKind::Gitlab, format!("git{number}.example"));
            close(&mut app);
            assert!(
                app.parts.chrome.setup.shown.is_none() && app.parts.prompt.line().is_none(),
                "путь {number}"
            );
            assert_eq!(
                app.parts.config.pending().last(),
                Some(&("gitlab".into(), Some(format!("git{number}.example")))),
                "путь {number}"
            );
        }
    }
}
