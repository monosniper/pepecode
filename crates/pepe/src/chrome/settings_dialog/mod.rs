//! Настройки модалкой посреди окна: разделы и строки с переключателями. Выбор записывается
//! в файл настроек и применяется сразу.

use crate::app::ChromeEvent;
use std::{thread::JoinHandle, time::Instant};

use winit::{
    keyboard::{Key, NamedKey},
    window::Window,
};

use crate::text::{Phrase, Text, t};
use crate::{
    app::{App, Event},
    chrome::status::BackgroundWork,
    editor::layout::{Split, scale},
    search::prompt::{Prompt, PromptKind},
};
use crate::{
    chrome::settings,
    editor::scroll::WheelInput,
    lang::syntax::Language,
    paint::{self, Part, Spot},
    theme::{self},
};
use rows::script;

pub(crate) const SECTIONS: [&str; 5] = [
    t(Text::SectionView),
    t(Text::SectionLanguages),
    t(Text::SectionConnections),
    t(Text::SectionChecks),
    t(Text::SectionEnvironment),
];
/// Номер раздела своих проверок.
const CHECKS: usize = 3;
/// Образец своей проверки: что она получает и что печатает.
const CHECK_TEMPLATE: &str = t(Text::CheckTemplate);
/// Номера разделов, по порядку `SECTIONS`.
const VIEW: usize = 0;
const LANGUAGES: usize = 1;
pub(crate) const CONNECTIONS: usize = 2;
const ENVIRONMENT: usize = 4;
/// Подписи тем на карточках: имя и пояснение, по порядку `theme::NAMES`.
const THEMES: [(&str, &str); 5] = [
    (t(Text::ThemeGraphite), t(Text::ThemeDark)),
    (t(Text::ThemePaper), t(Text::ThemeLight)),
    (t(Text::ThemeMidnight), t(Text::ThemeForOled)),
    (t(Text::ThemeSand), t(Text::ThemeWarm)),
    (t(Text::ThemeForest), t(Text::ThemeDarkGreen)),
];

mod environment;
mod rows;
mod store;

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

/// Экран настроек и запись файла настроек.
#[derive(Default)]
pub(crate) struct Setup {
    /// Выбранные раздел и строка экрана настроек, пока он показан.
    pub(crate) shown: Option<(usize, usize)>,
    /// Сдвиг модалки от места посреди окна: помнится между открытиями.
    pub(crate) shift: (f32, f32),
    /// Сдвиг колонки раздела вверх: список в пикселях.
    pub(crate) scroll: crate::editor::scroll::List,
    /// Карточки стилей подсветки и тема, для которой они собраны.
    pub(crate) style_cards: Option<(String, Vec<paint::Card>)>,
    /// Значения настроек, ждущие конца идущей записи файла настроек или вкладок.
    pub(crate) pending: Vec<(String, String)>,
    /// Запись вкладок (всех либо выбранных), ждущая конца идущей записи файла настроек.
    pub(crate) save_after: Option<crate::files::save_and_close::Scope>,
    /// Итог проверки окружения: помнится до конца работы редактора.
    pub(crate) needs: Option<Vec<crate::platform::environment::Requirement>>,
    /// Уведомление о нехватке окружения, сказанное для открытого проекта.
    pub(crate) environment_notice: Option<String>,
    /// Строки последнего отчёта о подключениях.
    pub(crate) report: Vec<String>,
    /// Поток, пишущий файл настроек.
    pub(crate) settings_writer: Option<JoinHandle<()>>,
    /// Текст файла настроек, применённый последним: тот же текст второй раз не применяется.
    pub(crate) applied: String,
}

/// Место модалки настроек в окне `window` и масштаб.
fn form_frame(window: &Window, split: Split) -> (paint::Area, f32) {
    let (size, scale) = (window.inner_size(), scale(window, split));
    let window = (size.width as usize, size.height as usize);

    (paint::form_area(window, scale), scale)
}

impl App {
    /// Ctrl+запятая (с Shift - раздел подключений) открывает настройки, при открытых -
    /// закрывает их.
    pub(crate) fn setup_shortcut(&mut self, shift: bool) {
        if self.chrome.setup.shown.is_some() {
            return self.close_setup();
        }
        self.open_setup(if shift { CONNECTIONS } else { 0 });
    }

    /// Закрывает настройки любым путём: набранное в поле значения записывается, строка ввода
    /// закрывается вместе с ними.
    pub(crate) fn close_setup(&mut self) {
        if self.find.asking(&[PromptKind::Gitlab]) {
            self.typed_setting();
        }
        if self.chrome.setup.shown.take().is_some() {
            self.chrome
                .forget_opener(crate::chrome::toggle_buttons::OpenOverlay::Setup);
            self.redraw();
        }
    }

    /// Показывает модалку настроек на разделе `section`.
    pub(crate) fn open_setup(&mut self, section: usize) {
        let acts: Vec<RowAction> = (self.setup_rows(section).iter())
            .map(|field| field.act)
            .collect();
        let last = acts.len().saturating_sub(1);
        let first = crate::editor::keys::nearest_selectable(0, 1, last, |row| {
            acts[row] == RowAction::Nothing
        });
        self.chrome.setup.shown = Some((section, first));
        self.chrome.setup.scroll.reset();
        self.chrome.card_styles();
        self.focus(false);
        if section == CONNECTIONS && self.chrome.setup.report.is_empty() {
            self.connectors();
        }
        if section == ENVIRONMENT && self.chrome.setup.needs.is_none() {
            self.check_environment();
        }
        self.redraw();
    }

    /// Клавиша на экране настроек: вверх и вниз - строки, Tab и Shift+Tab - разделы, влево
    /// и вправо меняют значение, Enter и пробел переключают или открывают, Escape закрывает.
    pub(crate) fn setup_key(&mut self, key: &Key) {
        let Some((section, row)) = self.chrome.setup.shown else {
            return;
        };
        let acts: Vec<RowAction> = (self.setup_rows(section).iter())
            .map(|field| field.act)
            .collect();
        let shape = (acts.len(), self.setup_page());
        let moved =
            crate::editor::keys::pick(key, row, shape, true, |at| acts[at] == RowAction::Nothing);
        match key {
            Key::Named(NamedKey::Escape) => return self.close_setup(),
            _ if let Some(row) = moved => self.chrome.setup.shown = Some((section, row)),
            Key::Named(NamedKey::Tab) => {
                let step = if self.mouse.modifiers().shift_key() {
                    SECTIONS.len() - 1
                } else {
                    1
                };

                return self.open_setup((section + step) % SECTIONS.len());
            }
            Key::Named(NamedKey::ArrowLeft) => self.change_setting(section, row, -1, None),
            Key::Named(NamedKey::ArrowRight | NamedKey::Enter | NamedKey::Space) => {
                self.change_setting(section, row, 1, None);
            }
            _ => return,
        }
        self.reveal_setup();
        self.redraw();
    }

    /// Колонка раздела сдвигается так, чтобы выбранная строка была видна.
    fn reveal_setup(&mut self) {
        let (Some((section, picked)), Some(surface)) = (self.chrome.setup.shown, &self.surface)
        else {
            return;
        };
        let (area, scale) = form_frame(surface.window(), self.split);
        let rows = self.setup_rows(section);
        let (_, view) = self.painter.form_extent(scale, &rows, area);
        if let Some((from, to)) = self.painter.form_span(scale, (&rows, picked), area) {
            let span = (f64::from(from), f64::from(to));
            self.chrome
                .setup
                .scroll
                .reveal(span.0, span.1, f64::from(view));
        }
    }

    /// Наибольший сдвиг колонки раздела в пикселях; `None` - настройки не показаны.
    fn setup_last(&mut self) -> Option<f64> {
        let (Some((section, _)), Some(surface)) = (self.chrome.setup.shown, &self.surface) else {
            return None;
        };
        let (area, scale) = form_frame(surface.window(), self.split);
        let rows = self.setup_rows(section);
        let (total, view) = self.painter.form_extent(scale, &rows, area);

        Some(f64::from(total - view))
    }

    /// Сколько строк 32 входит в видимую часть колонки: страница PgUp и PgDn.
    fn setup_page(&mut self) -> usize {
        let Some(surface) = &self.surface else {
            return 1;
        };
        let (area, scale) = form_frame(surface.window(), self.split);
        let (_, view) = self.painter.form_extent::<()>(scale, &[], area);

        (view / (paint::FORM_ROW * scale)).max(1.0) as usize
    }

    /// Колесо или тачпад над экраном настроек (путь в пикселях) сдвигают колонку раздела
    /// с доездом.
    pub(crate) fn setup_wheel(&mut self, wheel: WheelInput) {
        if let Some(last) = self.setup_last()
            && self
                .chrome
                .setup
                .scroll
                .wheel_to(wheel, Instant::now(), last)
        {
            self.redraw();
        }
    }

    /// Шаг доезда колонки настроек в кадре; `true` - ещё едет.
    pub(crate) fn animate_settings_scroll(&mut self, now: Instant) -> bool {
        self.setup_last()
            .is_some_and(|last| self.chrome.setup.scroll.step_to(last, now))
    }

    /// Что на экране настроек под указателем; поле значения - часть своей строки.
    pub(crate) fn setup_spot(&self) -> Option<Spot> {
        match self.mouse.hovered_target() {
            _ if self.chrome.setup.shown.is_none() => None,
            paint::Target::Form(spot) => Some(spot),
            paint::Target::Field(row) => Some(Spot::Row(row, None)),
            _ => None,
        }
    }

    /// Щелчок на экране настроек: раздел открывается, строка под указателем переключается.
    pub(crate) fn setup_click(&mut self) {
        let Some((section, _)) = self.chrome.setup.shown else {
            return;
        };
        // Нажатие мимо правящегося поля значения записывает набранное.
        if self.find.asking(&[PromptKind::Gitlab]) {
            self.typed_setting();
        }
        match self.setup_spot() {
            Some(Spot::Section(section)) => self.open_setup(section),
            Some(Spot::Row(row, part)) => {
                self.chrome.setup.shown = Some((section, row));
                let (step, card) = match part {
                    Some(Part::Less) => (-1, None),
                    Some(Part::More) | None => (1, None),
                    Some(Part::Pick(card)) => (1, Some(card)),
                };
                self.change_setting(section, row, step, card);
                // Нажатие в поле значения ставит курсор под указатель.
                self.input_click();
                self.redraw();
            }
            Some(Spot::Close | Spot::Outside) => self.close_setup(),
            Some(Spot::File) => self.open_settings(),
            Some(Spot::Head) => self.head_press(crate::chrome::modal::ModalDrag::Setup),
            None => {}
        }
    }

    /// Меняет значение строки `row` раздела `section` на шаг `step` (или на карточку `card`)
    /// либо выполняет её действие.
    fn change_setting(&mut self, section: usize, row: usize, step: isize, card: Option<usize>) {
        let Some(act) = self.setup_rows(section).get(row).map(|field| field.act) else {
            return;
        };
        let now = &self.chrome.settings;
        let switch = |on: bool| if on { "off" } else { "on" }.to_owned();
        // Следующее (или выбранное карточкой) имя из списка `names` после нынешнего `now`.
        let next = |names: &[&str], now: &str| {
            let at = names.iter().position(|name| *name == now).unwrap_or(0);
            let next = (at as isize + step).rem_euclid(names.len() as isize) as usize;

            names[card.unwrap_or(next)].to_owned()
        };
        let (key, value) = match act {
            RowAction::Theme => ("theme".to_owned(), next(&theme::NAMES, &now.theme_name)),
            RowAction::Style => {
                let names: Vec<&str> = theme::STYLES.iter().map(|(name, _)| *name).collect();

                ("syntax".to_owned(), next(&names, &now.syntax_name))
            }
            RowAction::FontSize | RowAction::CodeSize => {
                let (key, now) = match act {
                    RowAction::FontSize => ("font_size", (now.zoom * paint::FONT_SIZE).round()),
                    _ => ("code_size", now.code_size()),
                };
                let size = now + step as f32;
                let size = size.clamp(*settings::FONT_SIZES.start(), *settings::FONT_SIZES.end());

                (key.into(), size.to_string())
            }
            RowAction::OpenSettings => return self.open_settings(),
            RowAction::Wrap => ("wrap".into(), switch(now.wrap)),
            RowAction::Inlays => ("inlay_hints".into(), switch(now.inlays)),
            RowAction::ChangedFolders => ("changed_folders".into(), switch(now.changed_folders)),
            RowAction::Language(module) => (
                format!("language.{}", Language::MODULES[module]),
                switch(now.languages[module]),
            ),
            RowAction::Gitlab => return self.edit(PromptKind::Gitlab, now.gitlab.clone()),
            RowAction::Connectors => return self.connectors(),
            RowAction::Scope => {
                let whole = card.map_or(!now.whole_project, |segment| segment == 1);
                let scope = if whole { "project" } else { "changed" };

                ("checks.scope".into(), scope.into())
            }
            RowAction::CheckSwitch(number) => {
                let check = &now.checks[number];

                (
                    format!("check.{}.enabled", check.name),
                    switch(check.enabled),
                )
            }
            RowAction::CheckCode(number) => {
                let home = crate::platform::home().unwrap_or_default();
                return match script(&now.checks[number].command) {
                    Some(path) => {
                        // Проверка запускается в каталоге проекта: относительный путь - от него.
                        let path = self
                            .files
                            .tree()
                            .root()
                            .join(crate::infra::dirs::expand_home(&path, &home));
                        self.close_setup();
                        self.load(path, None);
                    }
                    None => self.open_settings(),
                };
            }
            RowAction::AddCheck => return self.add_check(),
            RowAction::Survey => return self.check_environment(),
            RowAction::Copy(index) => return self.copy_need(index),
            RowAction::Nothing => return,
        };
        self.store(key, value);
    }

    /// Новая своя проверка: образец её кода во вкладке и строки в настройках.
    fn add_check(&mut self) {
        let taken = |number: usize| {
            let name = format!("check-{number}");
            self.chrome
                .settings
                .checks
                .iter()
                .any(|check| check.name == name)
        };
        let number = (1..).find(|&number| !taken(number)).unwrap_or(1);
        let name = format!("check-{number}");
        let Some(folder) = settings::path().and_then(|path| Some(path.parent()?.join("checks")))
        else {
            return;
        };
        let script = folder.join(format!("{name}.sh"));
        let home = crate::platform::home().unwrap_or_default();
        let shown = crate::infra::dirs::shorten_home(&script, &home);
        self.store_all(vec![
            (format!("check.{name}"), format!("sh {shown} {{files}}")),
            (format!("check.{name}.files"), "php".into()),
        ]);
        // Каталог проверок создаёт поток, который пишет образец.
        self.close_setup();
        self.load(script, Some(CHECK_TEMPLATE.into()));
    }

    /// Открывает строку ввода значения настройки с нынешним значением.
    fn edit(&mut self, ask: PromptKind, text: String) {
        self.open_prompt(Prompt::new(ask, text));
        self.redraw();
    }

    /// Enter в строке ввода значения настройки.
    pub(crate) fn typed_setting(&mut self) {
        let Some(prompt) = self.take_prompt() else {
            return;
        };
        self.store("gitlab".into(), prompt.field.text.trim().to_owned());
        // Отчёт о подключениях относился к прежнему узлу.
        self.chrome.setup.report.clear();
        self.redraw();
    }

    /// Ctrl+колесо над текстом: размер кода на `step` пунктов крупнее или мельче (`None` -
    /// как у интерфейса, Ctrl+0); сразу на экране и в файле настроек. Интерфейс не меняется.
    pub(crate) fn zoom_code(&mut self, step: Option<i32>) {
        let now = self.chrome.settings.code_size();
        let ui = (self.chrome.settings.zoom * paint::FONT_SIZE).round();
        let size = step.map_or(ui, |step| code_size(now, step));
        if size == now.round() && step.is_some() {
            return;
        }
        self.chrome.settings.code_size = Some(size);
        self.painter.set_code_zoom(self.chrome.settings.code_zoom());
        self.show_notice(Phrase::CodeSizeIs(&size).to_string());
        self.store("code_size".into(), size.to_string());
        self.redraw();
    }

    /// Собирает в фоновом потоке отчёт о подключениях (git, GitHub, GitLab, ключи SSH) для
    /// раздела подключений; он приходит событием `ConnectionsReport`.
    pub(crate) fn connectors(&mut self) {
        if self.busy.has(BackgroundWork::Connecting) {
            return;
        }
        let root = self
            .files
            .has_project()
            .then(|| self.files.tree().root().to_owned());
        let (gitlab, proxy) = (self.chrome.settings.gitlab.clone(), self.proxy.clone());
        self.begin(BackgroundWork::Connecting);
        proxy.spawn(move || {
            let report = crate::vcs::connections::connectors(root.as_deref(), &gitlab);
            Event::Chrome(ChromeEvent::ConnectionsReport(report))
        });
    }

    /// Применяет настройки из вкладки `index` с их файлом: записан ровно её текст.
    pub(crate) fn configure(&mut self, index: usize) {
        let text = self.tabs[index].buffer().snapshot().text();
        if text == self.chrome.setup.applied {
            return;
        }
        let (settings, problems) = settings::parse(&text);
        self.apply_settings(settings, problems);
        self.chrome.setup.applied = text;
    }
}

/// Путь файла настроек для подвала разделов: дом - `~`.
pub(crate) fn settings_file() -> String {
    let home = crate::platform::home().unwrap_or_default();
    settings::path().map_or_else(String::new, |path| {
        crate::infra::dirs::shorten_home(&path, &home)
    })
}

/// Отключены ли "−" и "+" у размера шрифта `size`: он на пределе `FONT_SIZES`.
fn at_ends(size: f32) -> [bool; 2] {
    let sizes = settings::FONT_SIZES;

    [size <= *sizes.start(), size >= *sizes.end()]
}

/// Размер кода после шага `step` от `now`: целые пункты в пределах `CODE_SIZES`.
fn code_size(now: f32, step: i32) -> f32 {
    (now.round() + step as f32).clamp(*CODE_SIZES.start(), *CODE_SIZES.end())
}

/// Пределы размера кода, до которых его меняет Ctrl+колесо.
const CODE_SIZES: std::ops::RangeInclusive<f32> = 8.0..=32.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_modal_closes_every_way() {
        use crate::paint::Target;
        let (mut app, _events) = crate::app::tests::headless();
        app.setup_shortcut(false);
        assert!(app.chrome.setup.shown.is_some());
        app.setup_shortcut(false);
        assert!(app.chrome.setup.shown.is_none());
        app.open_setup(0);
        app.setup_key(&Key::Named(NamedKey::Escape));
        assert!(app.chrome.setup.shown.is_none());
        for spot in [Spot::Close, Spot::Outside] {
            app.open_setup(0);
            app.mouse.set_hot(Target::Form(spot));
            app.setup_click();
            assert!(app.chrome.setup.shown.is_none());
        }
        // Кнопка "Настройки" открывает модалку; повторный щелчок по ней приходится на
        // затемнение над ней и закрывает модалку вместе с запомненным местом.
        app.mouse.set_hot(Target::Footer);
        app.toggling(App::pick);
        assert!(app.chrome.setup.shown.is_some() && app.chrome.opener.is_some());
        app.mouse.set_hot(Target::Form(Spot::Outside));
        app.toggling(App::setup_click);
        assert!(app.chrome.setup.shown.is_none() && app.chrome.opener.is_none());
        // Нажатие в самой модалке её не закрывает.
        app.open_setup(0);
        app.mouse.set_hot(Target::Form(Spot::Section(1)));
        app.setup_click();
        assert_eq!(app.chrome.setup.shown.map(|(section, _)| section), Some(1));
    }

    #[test]
    fn closing_settings_keeps_the_typed_value_and_closes_the_field() {
        use crate::paint::Target;
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        // Запись в файл настроек ждёт идущей: значения остаются в очереди теста.
        app.begin(BackgroundWork::SavingSettings);
        let closes: [fn(&mut App); 4] = [
            |app| app.show_tab(0),
            |app| app.setup_shortcut(false),
            |app| app.setup_key(&Key::Named(NamedKey::Escape)),
            |app| {
                app.mouse.set_hot(Target::Form(Spot::Close));
                app.setup_click();
            },
        ];
        for (number, close) in closes.into_iter().enumerate() {
            app.open_setup(0);
            app.edit(PromptKind::Gitlab, format!("git{number}.example"));
            close(&mut app);
            assert!(
                app.chrome.setup.shown.is_none() && app.find.prompt().is_none(),
                "путь {number}"
            );
            assert_eq!(
                app.chrome.setup.pending.pop(),
                Some(("gitlab".into(), format!("git{number}.example"))),
                "путь {number}"
            );
        }
    }

    #[test]
    fn code_size_steps_by_a_point_within_limits() {
        assert_eq!(code_size(13.0, 1), 14.0);
        assert_eq!(code_size(13.0, -1), 12.0);
        assert_eq!(code_size(12.7, 1), 14.0);
        assert_eq!(code_size(8.0, -1), 8.0);
        assert_eq!(code_size(32.0, 3), 32.0);
        assert_eq!(code_size(31.0, 5), 32.0);
    }
}
