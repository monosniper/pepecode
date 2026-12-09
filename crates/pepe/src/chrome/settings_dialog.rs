//! Настройки модалкой посреди окна: разделы и строки с переключателями. Выбор записывается
//! в файл настроек и применяется сразу.

use std::{fs, io, path::Path, thread::JoinHandle, time::Instant};

use winit::{
    keyboard::{Key, NamedKey},
    window::Window,
};

use crate::{
    app::{App, Event},
    chrome::status::Work,
    editor::layout::{Split, scale},
    search::prompt::{Ask, Prompt},
};
use crate::{
    chrome::settings,
    editor::scroll::Wheel,
    lang::syntax::Language,
    paint::{self, Control, Field, Part, Spot},
    theme::{self, Theme},
};

pub(crate) const SECTIONS: [&str; 4] = ["Вид", "Языки", "Подключения", "Проверки"];
/// Номер раздела своих проверок.
const CHECKS: usize = 3;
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
pub(crate) const CONNECTIONS: usize = 2;
/// Подписи тем на карточках: имя и пояснение, по порядку `theme::NAMES`.
const THEMES: [(&str, &str); 5] = [
    ("Графит", "тёмная"),
    ("Бумага", "светлая"),
    ("Полночь", "для OLED"),
    ("Песок", "тёплая"),
    ("Лес", "тёмная зелёная"),
];

/// Что делает строка настроек.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Act {
    Theme,
    Style,
    FontSize,
    CodeSize,
    OpenSettings,
    Language(usize),
    Gitlab,
    Connectors,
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
    /// Строки последнего отчёта о подключениях.
    pub(crate) report: Vec<String>,
    /// Поток, пишущий файл настроек.
    pub(crate) tuner: Option<JoinHandle<()>>,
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
        if self.setup.shown.is_some() {
            return self.close_setup();
        }
        self.open_setup(if shift { CONNECTIONS } else { 0 });
    }

    /// Закрывает настройки любым путём: набранное в поле значения записывается, строка ввода
    /// закрывается вместе с ними.
    pub(crate) fn close_setup(&mut self) {
        if self.find.asking(&[Ask::Gitlab]) {
            self.typed_setting();
        }
        if self.setup.shown.take().is_some() {
            self.redraw();
        }
    }

    /// Показывает модалку настроек на разделе `section`.
    pub(crate) fn open_setup(&mut self, section: usize) {
        let acts: Vec<Act> = (self.setup_rows(section).iter())
            .map(|field| field.act)
            .collect();
        let last = acts.len().saturating_sub(1);
        let first = crate::editor::keys::settle(0, 1, last, |row| acts[row] == Act::Nothing);
        self.setup.shown = Some((section, first));
        self.setup.scroll.reset();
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
    pub(crate) fn setup_rows(&self, section: usize) -> Vec<Field<Act>> {
        let now = &self.settings;
        let row = |label: &str, caption: &str, control, act| Field {
            label: label.to_owned(),
            caption: caption.to_owned(),
            control,
            act,
        };
        let group = |label: &str, caption: &str| row(label, caption, Control::Group, Act::Nothing);
        let note = |text: &str| row(text, "", Control::Note, Act::Nothing);
        match section {
            VIEW => {
                let cards = theme::NAMES
                    .iter()
                    .zip(THEMES)
                    .filter_map(|(name, (title, kind))| {
                        let theme = Theme::named(name)?;
                        let color = |class: crate::lang::syntax::Class| theme.syntax[class.index()];
                        use crate::lang::syntax::Class;

                        Some(paint::Card {
                            name: title.to_owned(),
                            note: kind.to_owned(),
                            background: theme.background,
                            chrome: theme.chrome,
                            text: theme.text,
                            sample: vec![
                                vec![
                                    ("public", color(Class::Keyword)),
                                    ("function", color(Class::Keyword)),
                                    ("logout", color(Class::Function)),
                                ],
                                vec![
                                    ("$ttl", theme.text),
                                    ("=", theme.dim),
                                    ("config", color(Class::Function)),
                                ],
                                vec![
                                    ("// TTL", color(Class::Comment)),
                                    ("из", color(Class::Comment)),
                                ],
                                vec![
                                    ("return", color(Class::Keyword)),
                                    ("'ok'", color(Class::String)),
                                ],
                            ],
                            code: false,
                        })
                    });
                let chosen = theme::NAMES.iter().position(|name| *name == now.theme_name);
                let size = (now.zoom * paint::FONT_SIZE).round();
                let palettes = (self.setup.style_cards.as_ref())
                    .filter(|(theme, _)| *theme == now.theme_name)
                    .map_or_else(Vec::new, |(_, cards)| cards.clone());
                let style = (theme::STYLES.iter()).position(|(name, _)| *name == now.syntax_name);
                vec![
                    group("Тема", ""),
                    row(
                        "",
                        "",
                        Control::Cards(cards.collect(), chosen.unwrap_or(0)),
                        Act::Theme,
                    ),
                    group("Стиль подсветки", "поверх любой темы"),
                    row(
                        "",
                        "",
                        Control::Cards(palettes, style.unwrap_or(0)),
                        Act::Style,
                    ),
                    group("Шрифт", ""),
                    row(
                        "Размер шрифта",
                        "Весь интерфейс крупнее или мельче вместе с ним · от 8 до 40",
                        Control::Stepper(size.to_string(), at_ends(size)),
                        Act::FontSize,
                    ),
                    row(
                        "Размер шрифта кода",
                        "Только текст в редакторе · Ctrl+колесо, Ctrl+0 - как у интерфейса",
                        Control::Stepper(now.code_size().to_string(), at_ends(now.code_size())),
                        Act::CodeSize,
                    ),
                    row(
                        "Свои цвета поверх темы",
                        "Ключи color.* в файле настроек",
                        Control::Button("Открыть файл".into()),
                        Act::OpenSettings,
                    ),
                ]
            }
            LANGUAGES => {
                let switch = |module: usize| {
                    let on = now.languages[module];
                    let state = language_state(&self.lsp, module, on);
                    let name = Language::MODULES[module];

                    row(name, state, Control::Tile(on), Act::Language(module))
                };
                let (served, plain): (Vec<usize>, Vec<usize>) = (0..Language::MODULES.len())
                    .partition(|&module| crate::lsp::has_server(module));
                let mut rows = vec![group(
                    "С языковым сервером",
                    "переходы, использования, ошибки",
                )];
                rows.extend(served.into_iter().map(switch));
                rows.push(group("Только подсветка", ""));
                rows.extend(plain.into_iter().map(switch));
                rows.push(note("Сервер даёт переход к определению (Ctrl+B), к реализации (Ctrl+Alt+B) и использования (Alt+F7)."));
                rows.push(note("Сервера нет - редактор ставит его сам."));

                rows
            }
            CONNECTIONS => {
                // Пока значение правится, в поле - набранное.
                let editing =
                    (self.find.prompt.as_ref()).filter(|prompt| prompt.ask == Ask::Gitlab);
                let host = match editing {
                    Some(prompt) => prompt.field.text.clone(),
                    None if now.gitlab.is_empty() => "не задан".to_owned(),
                    None => now.gitlab.clone(),
                };
                let mut rows = vec![
                    group("GitLab", ""),
                    row(
                        "Узел GitLab",
                        "Токен берётся из переменной GITLAB_TOKEN и уходит только на этот узел",
                        Control::Value(host),
                        Act::Gitlab,
                    ),
                    row(
                        "Подключения",
                        "git, GitHub, GitLab и ключи SSH",
                        Control::Button("Проверить".into()),
                        Act::Connectors,
                    ),
                ];
                if !self.setup.report.is_empty() {
                    rows.push(group("Отчёт", ""));
                    rows.extend(self.setup.report.iter().map(|line| note(line)));
                }

                rows
            }
            CHECKS => {
                let segments = vec!["Изменённые строки".to_owned(), "Весь проект".to_owned()];
                let mut rows = vec![
                    group("Когда и что", ""),
                    row(
                        "Что проверять в фоне",
                        "Изменённые от HEAD строки или все файлы проекта",
                        Control::Segments(segments, usize::from(now.whole_project)),
                        Act::Scope,
                    ),
                    group(
                        "Проверки",
                        "команды: получают пути файлов, печатают \"файл:строка: сообщение\"",
                    ),
                ];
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
                    let code = script(&check.command).unwrap_or_else(|| check.command.clone());
                    rows.push(row(
                        &check.name,
                        &format!("{files} · {code}"),
                        Control::Toggle(check.enabled),
                        Act::CheckSwitch(number),
                    ));
                    rows.push(row(
                        &format!("Код проверки {}", check.name),
                        &code,
                        Control::Button("Открыть".into()),
                        Act::CheckCode(number),
                    ));
                }
                rows.push(row(
                    "Новая проверка",
                    "Образец на sh откроется вкладкой",
                    Control::Button("Добавить".into()),
                    Act::AddCheck,
                ));
                rows.push(note(
                    "Замечания - жёлтая волна, отметки у полосы прокрутки и подсказка.",
                ));
                rows.push(note("В файле настроек: check.имя = команда {files}."));

                rows
            }
            _ => Vec::new(),
        }
    }

    /// Клавиша на экране настроек: вверх и вниз - строки, Tab и Shift+Tab - разделы, влево
    /// и вправо меняют значение, Enter и пробел переключают или открывают, Escape закрывает.
    pub(crate) fn setup_key(&mut self, key: &Key) {
        let Some((section, row)) = self.setup.shown else {
            return;
        };
        let acts: Vec<Act> = (self.setup_rows(section).iter())
            .map(|field| field.act)
            .collect();
        let shape = (acts.len(), self.setup_page());
        let moved = crate::editor::keys::pick(key, row, shape, true, |at| acts[at] == Act::Nothing);
        match key {
            Key::Named(NamedKey::Escape) => return self.close_setup(),
            _ if let Some(row) = moved => self.setup.shown = Some((section, row)),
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
        self.reveal_setup();
        self.redraw();
    }

    /// Колонка раздела сдвигается так, чтобы выбранная строка была видна.
    fn reveal_setup(&mut self) {
        let (Some((section, picked)), Some(surface)) = (self.setup.shown, &self.surface) else {
            return;
        };
        let (area, scale) = form_frame(surface.window(), self.split);
        let rows = self.setup_rows(section);
        let (_, view) = self.painter.form_extent(scale, &rows, area);
        if let Some((from, to)) = self.painter.form_span(scale, (&rows, picked), area) {
            let span = (f64::from(from), f64::from(to));
            self.setup.scroll.reveal(span.0, span.1, f64::from(view));
        }
    }

    /// Наибольший сдвиг колонки раздела в пикселях; `None` - настройки не показаны.
    fn setup_last(&mut self) -> Option<f64> {
        let (Some((section, _)), Some(surface)) = (self.setup.shown, &self.surface) else {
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
    pub(crate) fn setup_wheel(&mut self, wheel: Wheel) {
        if let Some(last) = self.setup_last()
            && self.setup.scroll.wheel_to(wheel, Instant::now(), last)
        {
            self.redraw();
        }
    }

    /// Шаг доезда колонки настроек в кадре; `true` - ещё едет.
    pub(crate) fn glide_setup(&mut self, now: Instant) -> bool {
        self.setup_last()
            .is_some_and(|last| self.setup.scroll.step_to(last, now))
    }

    /// Что на экране настроек под указателем; поле значения - часть своей строки.
    pub(crate) fn setup_spot(&self) -> Option<Spot> {
        match self.mouse.hot {
            _ if self.setup.shown.is_none() => None,
            paint::Target::Form(spot) => Some(spot),
            paint::Target::Field(row) => Some(Spot::Row(row, None)),
            _ => None,
        }
    }

    /// Щелчок на экране настроек: раздел открывается, строка под указателем переключается.
    pub(crate) fn setup_click(&mut self) {
        let Some((section, _)) = self.setup.shown else {
            return;
        };
        // Нажатие мимо правящегося поля значения записывает набранное.
        if self.find.asking(&[Ask::Gitlab]) {
            self.typed_setting();
        }
        match self.setup_spot() {
            Some(Spot::Section(section)) => self.open_setup(section),
            Some(Spot::Row(row, part)) => {
                self.setup.shown = Some((section, row));
                let (step, card) = match part {
                    Some(Part::Less) => (-1, None),
                    Some(Part::More) | None => (1, None),
                    Some(Part::Pick(card)) => (1, Some(card)),
                };
                self.tune(section, row, step, card);
                // Нажатие в поле значения ставит курсор под указатель.
                self.input_click();
                self.redraw();
            }
            Some(Spot::Close | Spot::Outside) => self.close_setup(),
            Some(Spot::File) => self.open_settings(),
            Some(Spot::Head) => self.head_press(crate::chrome::modal::Moving::Setup),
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
            Act::FontSize | Act::CodeSize => {
                let (key, now) = match act {
                    Act::FontSize => ("font_size", (now.zoom * paint::FONT_SIZE).round()),
                    _ => ("code_size", now.code_size()),
                };
                let size = now + step as f32;
                let size = size.clamp(*settings::FONT_SIZES.start(), *settings::FONT_SIZES.end());

                (key.into(), size.to_string())
            }
            Act::OpenSettings => return self.open_settings(),
            Act::Language(module) => (
                format!("language.{}", Language::MODULES[module]),
                switch(now.languages[module]),
            ),
            Act::Gitlab => return self.edit(Ask::Gitlab, now.gitlab.clone()),
            Act::Connectors => return self.connectors(),
            Act::Scope => {
                let whole = card.map_or(!now.whole_project, |segment| segment == 1);
                let scope = if whole { "project" } else { "changed" };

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
                let home = crate::platform::home().unwrap_or_default();
                return match script(&now.checks[number].command) {
                    Some(path) => {
                        // Проверка запускается в каталоге проекта: относительный путь - от него.
                        let path = self
                            .tree
                            .root()
                            .join(crate::infra::dirs::expand_home(&path, &home));
                        self.close_setup();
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
    fn edit(&mut self, ask: Ask, text: String) {
        self.find.prompt = Some(Prompt::new(ask, text));
        self.redraw();
    }

    /// Enter в строке ввода значения настройки.
    pub(crate) fn typed_setting(&mut self) {
        let Some(prompt) = self.find.prompt.take() else {
            return;
        };
        self.store("gitlab".into(), prompt.field.text.trim().to_owned());
        // Отчёт о подключениях относился к прежнему узлу.
        self.setup.report.clear();
        self.redraw();
    }

    /// Ctrl+колесо над текстом: размер кода на `step` пунктов крупнее или мельче (`None` -
    /// как у интерфейса, Ctrl+0); сразу на экране и в файле настроек. Интерфейс не меняется.
    pub(crate) fn zoom_code(&mut self, step: Option<i32>) {
        let now = self.settings.code_size();
        let ui = (self.settings.zoom * paint::FONT_SIZE).round();
        let size = step.map_or(ui, |step| code_size(now, step));
        if size == now.round() && step.is_some() {
            return;
        }
        self.settings.code_size = Some(size);
        self.painter.set_code_zoom(self.settings.code_zoom());
        self.say(format!("размер шрифта кода: {size}"));
        self.store("code_size".into(), size.to_string());
        self.redraw();
    }

    /// Записывает значение в файл настроек в фоновом потоке; новый текст файла приходит
    /// событием `Tuned`.
    fn store(&mut self, key: String, value: String) {
        self.store_all(vec![(key, value)]);
    }

    /// Записывает несколько значений в файл настроек одной записью.
    pub(crate) fn store_all(&mut self, values: Vec<(String, String)>) {
        // Прошлая запись настроек или запись вкладок ещё идёт: новая прочла бы файл без неё
        // или затёрла бы записанное вкладкой. Значения ждут её конца.
        if self.busy.has(Work::Tuning) || self.busy.has(Work::Saving) {
            return self.setup.pending.extend(values);
        }
        let Some(path) = settings::path() else {
            return self.fail("не найден каталог настроек: не задан HOME".into());
        };
        let proxy = self.proxy.clone();
        self.begin(Work::Tuning);
        self.setup.tuner = Some(crate::infra::guard::spawn(
            "запись настроек",
            move || {
                let written = write_settings(&path, &values);
                // Ошибка отправки означает, что цикл событий уже завершён.
                let _ = proxy.send_event(Event::Tuned(written));
            },
        ));
    }

    /// Окно закрывается: идущая запись настроек дописывается, отложенные значения пишутся сразу.
    pub(crate) fn finish_tuning(&mut self) {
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
    pub(crate) fn tuned(&mut self, written: Result<String, String>) {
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
            Err(error) => self.fail(error),
        }
    }

    /// Собирает в фоновом потоке отчёт о подключениях (git, GitHub, GitLab, ключи SSH) для
    /// раздела подключений; он приходит событием `Connected`.
    pub(crate) fn connectors(&mut self) {
        if self.busy.has(Work::Connecting) {
            return;
        }
        let root = self.has_project().then(|| self.tree.root().to_owned());
        let (gitlab, proxy) = (self.settings.gitlab.clone(), self.proxy.clone());
        self.begin(Work::Connecting);
        proxy.spawn(move || {
            let report = crate::vcs::connections::connectors(root.as_deref(), &gitlab);
            Event::Connected(report)
        });
    }

    /// Применяет настройки из вкладки `index` с их файлом: записан ровно её текст.
    pub(crate) fn configure(&mut self, index: usize) {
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
    pub(crate) fn adopt(&mut self, settings: settings::Settings, problems: Vec<String>) {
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
        self.painter.set_code_zoom(self.settings.code_zoom());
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

/// Путь файла настроек для подвала разделов: дом - `~`.
pub(crate) fn settings_file() -> String {
    let home = crate::platform::home().unwrap_or_default();
    settings::path().map_or_else(String::new, |path| {
        crate::infra::dirs::shorten_home(&path, &home)
    })
}

/// Подпись строки языка `module` на экране настроек: включён ли он (`on`) и что с его
/// сервером.
fn language_state(
    lsp: &crate::lsp::language_servers::Servers,
    module: usize,
    on: bool,
) -> &'static str {
    match (on, lsp.provided.get(&module)) {
        (false, _) => "выключен",
        _ if !crate::lsp::has_server(module) => "",
        _ if lsp.providing.contains(&module) => "готовлю сервер…",
        (_, Some(command)) if command.is_empty() => "только подсветка",
        (_, Some(command)) if lsp.services.contains_key(command) => "сервер запущен",
        _ => "сервер - с первым файлом",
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
        crate::files::save::replace(path, |writer| writer.write_all(text.as_bytes()))?;

        Ok(text)
    });

    written.map_err(|error| format!("настройки не записаны: {error}"))
}

/// Карточки стилей подсветки поверх темы `base`: фон темы и образец кода цветами стиля.
fn style_cards(base: Theme) -> Vec<paint::Card> {
    let cards = theme::STYLES.iter().map(|(name, style)| {
        let styled = base.styled(style);
        let color = |scope| {
            crate::lang::syntax::Class::of(scope)
                .map_or(styled.text, |class| styled.syntax[class.index()])
        };
        let (keyword, function, punct, variable, comment, string) = (
            color("keyword"),
            color("function"),
            color("punctuation"),
            color("variable"),
            color("comment"),
            color("string"),
        );
        let sample = vec![
            vec![
                ("public ", keyword),
                ("function ", keyword),
                ("logout", function),
                ("(", punct),
                ("$s", variable),
                (")", punct),
            ],
            vec![("{", punct)],
            vec![("    // TTL из конфига", comment)],
            vec![
                ("    $ttl", variable),
                (" = ", punct),
                ("config", function),
                ("(", punct),
                ("'session'", string),
                (");", punct),
            ],
            vec![("}", punct)],
        ];
        let note = match *name {
            "theme" => "PepeCode",
            "idea" => "IDEA",
            _ => "Helix",
        };

        paint::Card {
            name: theme::label(style).to_owned(),
            note: note.to_owned(),
            background: base.background,
            chrome: base.chrome,
            text: base.text,
            sample,
            code: true,
        }
    });

    cards.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_modal_closes_every_way() {
        use crate::paint::Target;
        let (mut app, _events) = crate::app::tests::headless();
        app.setup_shortcut(false);
        assert!(app.setup.shown.is_some());
        app.setup_shortcut(false);
        assert!(app.setup.shown.is_none());
        app.open_setup(0);
        app.setup_key(&Key::Named(NamedKey::Escape));
        assert!(app.setup.shown.is_none());
        for spot in [Spot::Close, Spot::Outside] {
            app.open_setup(0);
            app.mouse.hot = Target::Form(spot);
            app.setup_click();
            assert!(app.setup.shown.is_none());
        }
        // Кнопка "Настройки" открывает модалку; повторный щелчок по ней приходится на
        // затемнение над ней и закрывает модалку вместе с запомненным местом.
        app.mouse.hot = Target::Footer;
        app.toggling(App::pick);
        assert!(app.setup.shown.is_some() && app.opener.is_some());
        app.mouse.hot = Target::Form(Spot::Outside);
        app.toggling(App::setup_click);
        assert!(app.setup.shown.is_none() && app.opener.is_none());
        // Нажатие в самой модалке её не закрывает.
        app.open_setup(0);
        app.mouse.hot = Target::Form(Spot::Section(1));
        app.setup_click();
        assert_eq!(app.setup.shown.map(|(section, _)| section), Some(1));
    }

    #[test]
    fn closing_settings_keeps_the_typed_value_and_closes_the_field() {
        use crate::paint::Target;
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        // Запись в файл настроек ждёт идущей: значения остаются в очереди теста.
        app.begin(Work::Tuning);
        let closes: [fn(&mut App); 4] = [
            |app| app.show_tab(0),
            |app| app.setup_shortcut(false),
            |app| app.setup_key(&Key::Named(NamedKey::Escape)),
            |app| {
                app.mouse.hot = Target::Form(Spot::Close);
                app.setup_click();
            },
        ];
        for (number, close) in closes.into_iter().enumerate() {
            app.open_setup(0);
            app.edit(Ask::Gitlab, format!("git{number}.example"));
            close(&mut app);
            assert!(
                app.setup.shown.is_none() && app.find.prompt.is_none(),
                "путь {number}"
            );
            assert_eq!(
                app.setup.pending.pop(),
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

    #[test]
    fn settings_are_written_over_the_template() {
        let dir = crate::infra::util::TempDir::new("tune");
        let path = dir.join("settings.conf");
        let values = [("theme".to_owned(), "forest".to_owned())];
        let written = write_settings(&path, &values).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), written);
        assert_eq!(settings::parse(&written).0.theme_name, "forest");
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
    fn language_row_tells_what_its_server_is_doing() {
        let php = Language::Php.module();
        let mut lsp = crate::lsp::language_servers::Servers::default();
        assert_eq!(language_state(&lsp, php, false), "выключен");
        assert_eq!(language_state(&lsp, php, true), "сервер - с первым файлом");
        lsp.providing.insert(php);
        assert_eq!(language_state(&lsp, php, true), "готовлю сервер…");
        lsp.providing.clear();
        lsp.provided.insert(php, Vec::new());
        assert_eq!(language_state(&lsp, php, true), "только подсветка");
        let markdown = Language::Markdown.module();
        assert_eq!(language_state(&lsp, markdown, true), "");
    }
}
