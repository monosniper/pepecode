//! Экран настроек на месте редактора: разделы и строки с переключателями. Выбор записывается
//! в файл настроек и применяется сразу.

use std::{
    fs, io,
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
};

use winit::keyboard::{Key, NamedKey};

use super::{App, Ask, Event, Prompt, Work, pane, scale};
use crate::{
    paint::{self, Control, Field, Spot},
    settings,
    syntax::Language,
    theme::{self, Theme},
};

pub(super) const SECTIONS: [&str; 5] = ["Вид", "Языки", "Подключения", "Claude Code", "Проверки"];
/// Номер раздела своих проверок.
const CHECKS: usize = 4;
/// Образец своей проверки: что она получает и что печатает.
const CHECK_TEMPLATE: &str = "#!/bin/sh
# Своя проверка PepeCode. Получает пути файлов, печатает замечания строками
#   файл:строка: сообщение
# Редактор показывает их жёлтой волной по ходу набора и в фоне - по изменённым файлам
# или всему проекту (настройки, раздел \"Проверки\").
# Пример: строки длиннее 120 символов.
for file in \"$@\"; do
    awk -v file=\"$file\" 'length > 120 { print file \":\" NR \": строка длиннее 120 символов\" }' \"$file\"
done
";
/// Номера разделов, по порядку `SECTIONS`.
const VIEW: usize = 0;
const LANGUAGES: usize = 1;
pub(super) const CONNECTIONS: usize = 2;
const CLAUDE: usize = 3;

/// Что делает строка настроек.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Act {
    Theme,
    Style,
    FontSize,
    OpenSettings,
    Language(usize),
    Gitlab,
    Connectors,
    Claude,
    Scope,
    /// Включить или выключить проверку с этим номером.
    CheckSwitch(usize),
    /// Открыть код проверки с этим номером.
    CheckCode(usize),
    AddCheck,
    /// Строка только сообщает.
    Nothing,
}

/// Экран настроек и запись файла настроек.
#[derive(Default)]
pub(super) struct Setup {
    /// Выбранные раздел и строка экрана настроек, пока он показан.
    pub(super) shown: Option<(usize, usize)>,
    /// Карточки стилей подсветки и тема, для которой они собраны.
    pub(super) style_cards: Option<(String, Vec<paint::Card>)>,
    /// Значения настроек, ждущие конца идущей записи файла настроек или вкладок.
    pub(super) pending: Vec<(String, String)>,
    /// Запись вкладок (всех либо одной), ждущая конца идущей записи файла настроек.
    pub(super) save_after: Option<Option<PathBuf>>,
    /// Строки последнего отчёта о подключениях.
    pub(super) report: Vec<String>,
    /// Поток, пишущий файл настроек.
    pub(super) tuner: Option<JoinHandle<()>>,
    /// Текст файла настроек, применённый последним: тот же текст второй раз не применяется.
    pub(super) applied: String,
}

impl App {
    /// Показывает экран настроек на разделе `section`.
    pub(super) fn open_setup(&mut self, section: usize) {
        let acts: Vec<Act> = (self.setup_rows(section).iter())
            .map(|field| field.act)
            .collect();
        let first = match acts.first() {
            Some(Act::Nothing) => pickable(&acts, 0, 1),
            _ => 0,
        };
        self.setup.shown = Some((section, first));
        self.card_styles();
        self.focus(false);
        if section == CONNECTIONS && self.setup.report.is_empty() {
            self.connectors();
        }
        self.redraw();
    }

    /// Стили подсветки для экрана настроек: карточка - фон темы и образец кода цветами стиля.
    /// Собираются на смену темы, а не на каждый кадр экрана.
    fn card_styles(&mut self) {
        let now = &self.settings;
        if (self.setup.style_cards.as_ref()).is_none_or(|(theme, _)| *theme != now.theme_name) {
            let cards = style_cards(Theme::named(&now.theme_name).unwrap_or(now.theme));
            self.setup.style_cards = Some((now.theme_name.clone(), cards));
        }
    }

    /// Строки раздела `section` с нынешними значениями.
    pub(super) fn setup_rows(&self, section: usize) -> Vec<Field<Act>> {
        let now = &self.settings;
        let row = |label: &str, control, act| Field {
            label: label.to_owned(),
            control,
            act,
        };
        let info = |text: &str| row(text, Control::Info, Act::Nothing);
        match section {
            VIEW => {
                let cards = theme::NAMES.iter().filter_map(|name| {
                    let theme = Theme::named(name)?;

                    Some(paint::Card {
                        name: (*name).to_owned(),
                        background: theme.background,
                        text: theme.text,
                        sample: vec![("fn", theme.syntax[0])],
                    })
                });
                let chosen = theme::NAMES.iter().position(|name| *name == now.theme_name);
                let size = (now.zoom * paint::FONT_SIZE).round();
                let palettes = (self.setup.style_cards.as_ref())
                    .filter(|(theme, _)| *theme == now.theme_name)
                    .map_or_else(Vec::new, |(_, cards)| cards.clone());
                let style = (theme::STYLES.iter()).position(|(name, _)| *name == now.syntax_name);
                vec![
                    row(
                        "",
                        Control::Swatches(cards.collect(), chosen.unwrap_or(0)),
                        Act::Theme,
                    ),
                    info("Подсветка синтаксиса"),
                    row(
                        "",
                        Control::Swatches(palettes, style.unwrap_or(0)),
                        Act::Style,
                    ),
                    row(
                        "Размер шрифта",
                        Control::Value(format!("‹ {size} ›   от 8 до 40")),
                        Act::FontSize,
                    ),
                    row(
                        "Свои цвета поверх темы",
                        Control::Value("открыть файл настроек…".into()),
                        Act::OpenSettings,
                    ),
                ]
            }
            LANGUAGES => {
                let languages = Language::MODULES.iter().enumerate();
                let rows = languages.map(|(module, name)| {
                    let on = now.languages[module];
                    let state = language_state(&self.lsp, module, on);

                    row(
                        name,
                        Control::Toggle(on, state.into()),
                        Act::Language(module),
                    )
                });
                let mut rows: Vec<Field<Act>> = rows.collect();
                rows.push(info(""));
                rows.push(info(
                    "Язык - это подсветка и языковой сервер: Ctrl+B, Ctrl+Alt+B, Alt+F7.",
                ));
                rows.push(info("Сервера нет - редактор ставит его сам."));

                rows
            }
            CONNECTIONS => {
                let host = if now.gitlab.is_empty() {
                    "не задан"
                } else {
                    &now.gitlab
                };
                let mut rows = vec![
                    row(
                        "Узел GitLab",
                        Control::Value(format!("{host}   Enter - изменить")),
                        Act::Gitlab,
                    ),
                    row(
                        "Проверить подключения",
                        Control::Value(String::new()),
                        Act::Connectors,
                    ),
                    info(""),
                ];
                rows.extend(self.setup.report.iter().map(|line| info(line)));

                rows
            }
            CHECKS => {
                let scope = match now.whole_project {
                    true => "‹ весь проект ›",
                    false => "‹ изменённые файлы: только изменённые строки ›",
                };
                let mut rows = vec![row(
                    "Что проверять",
                    Control::Value(scope.into()),
                    Act::Scope,
                )];
                for (number, check) in now.checks.iter().enumerate() {
                    let files = match check.extensions.is_empty() {
                        true => "любые файлы".to_owned(),
                        false => check
                            .extensions
                            .iter()
                            .map(|ext| format!("*.{ext}"))
                            .collect::<Vec<_>>()
                            .join(", "),
                    };
                    let toggle = Control::Toggle(check.enabled, files);
                    rows.push(row(&check.name, toggle, Act::CheckSwitch(number)));
                    let code = script(&check.command).unwrap_or_else(|| check.command.clone());
                    rows.push(row(
                        "    код",
                        Control::Value(format!("{code}   Enter - открыть")),
                        Act::CheckCode(number),
                    ));
                }
                rows.push(row(
                    "Добавить проверку",
                    Control::Value("образец откроется вкладкой".into()),
                    Act::AddCheck,
                ));
                rows.push(info(""));
                rows.push(info(
                    "Проверка - команда: получает пути файлов, печатает замечания строками",
                ));
                rows.push(info(
                    "\"файл:строка: сообщение\". В настройках - check.имя = команда {files}.",
                ));
                rows.push(info(
                    "Замечания - жёлтая волна, отметки у полосы прокрутки и подсказка.",
                ));

                rows
            }
            CLAUDE => vec![
                row(
                    "Команда запуска",
                    Control::Value(format!("{}   Enter - изменить", now.claude)),
                    Act::Claude,
                ),
                info(""),
                info("Ctrl+L - сообщение Claude, из вкладки чата - в этот чат."),
                info("Ctrl+Shift+L - сохранённые чаты."),
                info("Ctrl+Enter и Ctrl+Delete - ответ на запрос разрешения."),
                info("Режим разрешений и модель задаются аргументами команды."),
            ],
            _ => Vec::new(),
        }
    }

    /// Клавиша на экране настроек: вверх и вниз - строки, Tab и Shift+Tab - разделы, влево
    /// и вправо меняют значение, Enter и пробел переключают или открывают, Escape закрывает.
    pub(super) fn setup_key(&mut self, key: &Key) {
        let Some((section, row)) = self.setup.shown else {
            return;
        };
        let acts: Vec<Act> = (self.setup_rows(section).iter())
            .map(|field| field.act)
            .collect();
        match key {
            Key::Named(NamedKey::Escape) => self.setup.shown = None,
            Key::Named(NamedKey::ArrowDown) => {
                self.setup.shown = Some((section, pickable(&acts, row, 1)))
            }
            Key::Named(NamedKey::ArrowUp) => {
                self.setup.shown = Some((section, pickable(&acts, row, -1)))
            }
            Key::Named(NamedKey::Tab) => {
                let step = if self.mouse.modifiers.shift_key() {
                    SECTIONS.len() - 1
                } else {
                    1
                };

                return self.open_setup((section + step) % SECTIONS.len());
            }
            Key::Named(NamedKey::ArrowLeft) => self.tune(section, row, -1, None),
            Key::Named(NamedKey::ArrowRight | NamedKey::Enter | NamedKey::Space) => {
                self.tune(section, row, 1, None);
            }
            _ => return,
        }
        self.redraw();
    }

    /// Щелчок на экране настроек: раздел открывается, строка под указателем переключается.
    pub(super) fn setup_click(&mut self) {
        let (Some((section, picked)), Some(surface)) = (self.setup.shown, &self.surface) else {
            return;
        };
        let window = surface.window();
        let (area, scale) = (pane(window, self.split), scale(window, self.split));
        let rows = self.setup_rows(section);
        let point = (self.mouse.at.x, self.mouse.at.y);
        match self
            .painter
            .form_spot(point, scale, SECTIONS.len(), (&rows, picked), area)
        {
            Some(Spot::Section(section)) => self.open_setup(section),
            Some(Spot::Row(row, card)) => {
                self.setup.shown = Some((section, row));
                self.tune(section, row, 1, card);
                self.redraw();
            }
            None => {}
        }
    }

    /// Меняет значение строки `row` раздела `section` на шаг `step` (или на карточку `card`)
    /// либо выполняет её действие.
    fn tune(&mut self, section: usize, row: usize, step: isize, card: Option<usize>) {
        let Some(act) = self.setup_rows(section).get(row).map(|field| field.act) else {
            return;
        };
        let now = &self.settings;
        let switch = |on: bool| if on { "off" } else { "on" }.to_owned();
        // Следующее (или выбранное карточкой) имя из списка `names` после нынешнего `now`.
        let next = |names: &[&str], now: &str| {
            let at = names.iter().position(|name| *name == now).unwrap_or(0);
            let next = (at as isize + step).rem_euclid(names.len() as isize) as usize;

            names[card.unwrap_or(next)].to_owned()
        };
        let (key, value) = match act {
            Act::Theme => ("theme".to_owned(), next(&theme::NAMES, &now.theme_name)),
            Act::Style => {
                let names: Vec<&str> = theme::STYLES.iter().map(|(name, _)| *name).collect();

                ("syntax".to_owned(), next(&names, &now.syntax_name))
            }
            Act::FontSize => {
                let size = (now.zoom * paint::FONT_SIZE).round() + step as f32;
                let size = size.clamp(*settings::FONT_SIZES.start(), *settings::FONT_SIZES.end());

                ("font_size".into(), size.to_string())
            }
            Act::OpenSettings => return self.open_settings(),
            Act::Language(module) => (
                format!("language.{}", Language::MODULES[module]),
                switch(now.languages[module]),
            ),
            Act::Gitlab => return self.edit(Ask::Gitlab, now.gitlab.clone()),
            Act::Connectors => return self.connectors(),
            Act::Claude => return self.edit(Ask::Claude, now.claude.clone()),
            Act::Scope => {
                let scope = if now.whole_project {
                    "changed"
                } else {
                    "project"
                };

                ("checks.scope".into(), scope.into())
            }
            Act::CheckSwitch(number) => {
                let check = &now.checks[number];

                (
                    format!("check.{}.enabled", check.name),
                    switch(check.enabled),
                )
            }
            Act::CheckCode(number) => {
                let home = crate::dirs::home().unwrap_or_default();
                return match script(&now.checks[number].command) {
                    Some(path) => {
                        // Проверка запускается в каталоге проекта: относительный путь - от него.
                        let path = self
                            .tree
                            .root()
                            .join(crate::dirs::expand_home(&path, &home));
                        self.setup.shown = None;
                        self.load(path, None);
                    }
                    None => self.open_settings(),
                };
            }
            Act::AddCheck => return self.add_check(),
            Act::Nothing => return,
        };
        self.store(key, value);
    }

    /// Новая своя проверка: образец её кода во вкладке и строки в настройках.
    fn add_check(&mut self) {
        let taken = |number: usize| {
            let name = format!("check-{number}");
            self.settings.checks.iter().any(|check| check.name == name)
        };
        let number = (1..).find(|&number| !taken(number)).unwrap_or(1);
        let name = format!("check-{number}");
        let Some(folder) = settings::path().and_then(|path| Some(path.parent()?.join("checks")))
        else {
            return;
        };
        let script = folder.join(format!("{name}.sh"));
        let home = crate::dirs::home().unwrap_or_default();
        let shown = crate::dirs::shorten_home(&script, &home);
        self.store_all(vec![
            (format!("check.{name}"), format!("sh {shown} {{files}}")),
            (format!("check.{name}.files"), "php".into()),
        ]);
        // Каталог проверок создаёт поток, который пишет образец.
        self.setup.shown = None;
        self.load(script, Some(CHECK_TEMPLATE.into()));
    }

    /// Открывает строку ввода значения настройки с нынешним значением.
    fn edit(&mut self, ask: Ask, text: String) {
        self.find.prompt = Some(Prompt::new(ask, text));
        self.redraw();
    }

    /// Enter в строке ввода значения настройки.
    pub(super) fn typed_setting(&mut self) {
        let Some(prompt) = self.find.prompt.take() else {
            return;
        };
        let key = if prompt.ask == Ask::Gitlab {
            "gitlab"
        } else {
            "claude"
        };
        self.store(key.into(), prompt.field.text.trim().to_owned());
        // Отчёт о подключениях относился к прежнему узлу.
        self.setup.report.clear();
        self.redraw();
    }

    /// Записывает значение в файл настроек в фоновом потоке; новый текст файла приходит
    /// событием `Tuned`.
    fn store(&mut self, key: String, value: String) {
        self.store_all(vec![(key, value)]);
    }

    /// Записывает несколько значений в файл настроек одной записью.
    pub(super) fn store_all(&mut self, values: Vec<(String, String)>) {
        // Прошлая запись настроек или запись вкладок ещё идёт: новая прочла бы файл без неё
        // или затёрла бы записанное вкладкой. Значения ждут её конца.
        if self.busy.has(Work::Tuning) || self.busy.has(Work::Saving) {
            return self.setup.pending.extend(values);
        }
        let Some(path) = settings::path() else {
            return self.say("не найден каталог настроек: не задан HOME".into());
        };
        let proxy = self.proxy.clone();
        self.begin(Work::Tuning);
        self.setup.tuner = Some(thread::spawn(move || {
            let written = write_settings(&path, &values);
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Tuned(written));
        }));
    }

    /// Окно закрывается: идущая запись настроек дописывается, отложенные значения пишутся сразу.
    pub(super) fn finish_tuning(&mut self) {
        if let Some(tuner) = self.setup.tuner.take() {
            let _ = tuner.join();
        }
        let pending = std::mem::take(&mut self.setup.pending);
        if let (false, Some(path)) = (pending.is_empty(), settings::path())
            && let Err(error) = write_settings(&path, &pending)
        {
            log!("{error}");
        }
    }

    /// Файл настроек записан: его текст применяется, открытая вкладка файла перечитывается.
    pub(super) fn tuned(&mut self, written: Result<String, String>) {
        let pending = std::mem::take(&mut self.setup.pending);
        if !pending.is_empty() {
            self.store_all(pending);
        }
        match written {
            Ok(text) => {
                let (settings, problems) = settings::parse(&text);
                self.adopt(settings, problems);
                self.setup.applied = text;
                let tab = settings::path().and_then(|path| self.tab_of(&path));
                if let Some(index) = tab {
                    self.recheck(index);
                }
            }
            Err(error) => self.say(error),
        }
    }

    /// Собирает в фоновом потоке отчёт о подключениях (git, GitHub, GitLab, ключи SSH) для
    /// раздела подключений; он приходит событием `Connected`.
    pub(super) fn connectors(&mut self) {
        if self.busy.has(Work::Connecting) {
            return;
        }
        let root = self.has_project().then(|| self.tree.root().to_owned());
        let (gitlab, proxy) = (self.settings.gitlab.clone(), self.proxy.clone());
        self.begin(Work::Connecting);
        proxy.spawn(move || {
            let report = crate::connections::connectors(root.as_deref(), &gitlab);
            Event::Connected(report)
        });
    }

    /// Применяет настройки из вкладки `index` с их файлом: записан ровно её текст.
    pub(super) fn configure(&mut self, index: usize) {
        let text = self.tabs[index].buffer().snapshot().text();
        if text == self.setup.applied {
            return;
        }
        let (settings, problems) = settings::parse(&text);
        self.adopt(settings, problems);
        self.setup.applied = text;
    }

    /// Применяет настройки; первая из строк `problems` о том, что в них не разобрано,
    /// показывается в строке статуса.
    pub(super) fn adopt(&mut self, settings: settings::Settings, problems: Vec<String>) {
        let checks = (self.settings.checks.clone(), self.settings.whole_project);
        let servers = std::mem::replace(&mut self.settings, settings.clone()).servers;
        let languages = self.settings.languages;
        // Проверки или их область сменились: замечания собираются заново.
        if checks != (settings.checks.clone(), settings.whole_project) {
            self.checks.checked.clear();
            self.remerge_all();
            self.check_scope();
        }
        self.painter.set_theme(settings.theme);
        if self.setup.shown.is_some() {
            self.card_styles();
        }
        self.split.zoom = settings.zoom;
        // Модуль со сменённой командой сервера готовит её заново.
        let forgotten = servers != settings.servers;
        (self.lsp.provided).retain(|&module, _| servers[module] == settings.servers[module]);
        (self.lsp.held).retain(|&module| servers[module] == settings.servers[module]);
        let retired = self.retire(&settings.languages);
        if languages != settings.languages {
            // Выключенный язык теряет цвета, включённый разбирается и получает свой сервер.
            (0..self.tabs.len()).for_each(|index| self.text_changed(index));
        }
        if forgotten || retired || languages != settings.languages {
            self.warm_open();
        }
        for problem in problems.iter().skip(1) {
            log!("{problem}");
        }
        match problems.into_iter().next() {
            Some(problem) => self.say(problem),
            None => self.redraw(),
        }
    }
}

/// Подпись строки языка `module` на экране настроек: включён ли он (`on`) и что с его
/// сервером.
fn language_state(lsp: &super::servers::Servers, module: usize, on: bool) -> &'static str {
    match (on, lsp.provided.get(&module)) {
        (false, _) => "выключен",
        _ if !crate::lsp::has_server(module) => "только подсветка",
        _ if lsp.providing.contains(&module) => "готовлю языковой сервер…",
        (_, Some(command)) if command.is_empty() => "только подсветка",
        (_, Some(command)) if lsp.services.contains_key(command) => "сервер запущен",
        _ => "сервер запустится с первым открытым файлом",
    }
}

/// Путь к файлу кода проверки в её команде: первое слово с расширением скрипта.
fn script(command: &str) -> Option<String> {
    let scripts = [".php", ".sh", ".py", ".rb", ".js", ".pl"];

    command
        .split_whitespace()
        .find(|word| scripts.iter().any(|extension| word.ends_with(extension)))
        .map(str::to_owned)
}

/// Пишет значения `values` в файл настроек `path`; возвращает новый текст файла.
fn write_settings(path: &Path, values: &[(String, String)]) -> Result<String, String> {
    let text = match fs::read_to_string(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(settings::TEMPLATE.to_owned()),
        read => read,
    };
    let written = text.and_then(|text| {
        let text = values
            .iter()
            .fold(text, |text, (key, value)| settings::set(&text, key, value));
        path.parent().map_or(Ok(()), fs::create_dir_all)?;
        crate::save::replace(path, |writer| writer.write_all(text.as_bytes()))?;

        Ok(text)
    });

    written.map_err(|error| format!("настройки не записаны: {error}"))
}

/// Карточки стилей подсветки поверх темы `base`: фон темы и образец кода цветами стиля.
fn style_cards(base: Theme) -> Vec<paint::Card> {
    let cards = theme::STYLES.iter().map(|(_, style)| {
        let styled = base.styled(style);
        let color = |scope| {
            crate::syntax::Class::of(scope)
                .map_or(styled.text, |class| styled.syntax[class.index()])
        };
        let sample = vec![
            ("fn ", color("keyword")),
            ("go", color("function")),
            ("(", color("punctuation")),
            ("$s", color("variable")),
            (")", color("punctuation")),
        ];

        paint::Card {
            name: theme::label(style).to_owned(),
            background: base.background,
            text: base.text,
            sample,
        }
    });

    cards.collect()
}

/// Строка, на которую встаёт выбор со строки `row` шагом `step`: строки без действия
/// пропускаются; дальше такой нет - выбор остаётся.
fn pickable(acts: &[Act], row: usize, step: isize) -> usize {
    let mut at = row as isize + step;
    while let Some(act) = usize::try_from(at).ok().and_then(|at| acts.get(at)) {
        if *act != Act::Nothing {
            return at as usize;
        }
        at += step;
    }

    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_written_over_the_template() {
        let dir = std::env::temp_dir().join(format!("pepe-tune-{}", std::process::id()));
        let path = dir.join("settings.conf");
        let values = [("theme".to_owned(), "forest".to_owned())];
        let written = write_settings(&path, &values).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), written);
        assert_eq!(settings::parse(&written).0.theme_name, "forest");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn script_is_the_first_word_with_a_script_extension() {
        assert_eq!(
            script("php tools/check.php --all"),
            Some("tools/check.php".into())
        );
        assert_eq!(script("./lint.sh"), Some("./lint.sh".into()));
        assert_eq!(script("phpcs --standard=x"), None);
    }

    #[test]
    fn changed_server_command_keeps_other_languages() {
        let (mut app, _events) = crate::app::tests::headless();
        let (php, rust) = (Language::Php.module(), Language::Rust.module());
        app.lsp.provided.insert(php, vec!["phpantom".into()]);
        app.lsp.provided.insert(rust, vec!["rust-analyzer".into()]);
        let mut settings = app.settings.clone();
        settings.servers[rust] = "ra-custom".into();
        app.adopt(settings, Vec::new());
        assert!(app.lsp.provided.contains_key(&php));
        assert!(!app.lsp.provided.contains_key(&rust));
    }

    #[test]
    fn same_settings_text_is_applied_once() {
        let text = "theme = нет-такой\n";
        let (mut app, _events) = crate::app::tests::with_tab("settings.conf", text);
        app.tuned(Ok(text.into()));
        assert!(app.notice.is_some());
        app.notice = None;
        app.configure(0);
        assert_eq!(app.notice, None);
        app.setup.applied.clear();
        app.configure(0);
        assert!(app.notice.is_some());
    }

    #[test]
    fn arrows_skip_rows_without_an_action() {
        let acts = [
            Act::Nothing,
            Act::Theme,
            Act::Nothing,
            Act::Nothing,
            Act::Style,
        ];
        assert_eq!(pickable(&acts, 1, 1), 4);
        assert_eq!(pickable(&acts, 4, -1), 1);
        assert_eq!(pickable(&acts, 1, -1), 1);
        assert_eq!(pickable(&acts, 4, 1), 4);
        assert_eq!(pickable(&acts, 0, 1), 1);
    }

    #[test]
    fn language_row_tells_what_its_server_is_doing() {
        let php = Language::Php.module();
        let mut lsp = super::super::servers::Servers::default();
        assert_eq!(language_state(&lsp, php, false), "выключен");
        assert_eq!(
            language_state(&lsp, php, true),
            "сервер запустится с первым открытым файлом"
        );
        lsp.providing.insert(php);
        assert_eq!(language_state(&lsp, php, true), "готовлю языковой сервер…");
        lsp.providing.clear();
        lsp.provided.insert(php, Vec::new());
        assert_eq!(language_state(&lsp, php, true), "только подсветка");
        let markdown = Language::Markdown.module();
        assert_eq!(language_state(&lsp, markdown, true), "только подсветка");
    }
}
