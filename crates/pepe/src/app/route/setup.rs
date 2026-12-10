//! Маршрутизация к экрану настроек: открытие и закрытие, разделы, клавиши и щелчки, поле значения.

use std::{path::Path, time::Instant};

use winit::keyboard::{Key, NamedKey};

use crate::{
    app::{App, ChromeEvent, Event},
    chrome::{
        settings,
        settings_dialog::{
            CHECK_TEMPLATE, CONNECTIONS, ENVIRONMENT, KEYS, RowAction, SECTIONS, code_size,
            form_frame, rows::script,
        },
        status::BackgroundWork,
    },
    editor::scroll::WheelInput,
    lang::syntax::Language,
    paint,
    paint::{Part, Spot},
    platform::{environment, environment::Requirement},
    search::prompt::{Prompt, PromptKind},
    text::Phrase,
    theme,
};

impl App {
    /// Ctrl+запятая (с Shift - раздел подключений) открывает настройки, при открытых -
    /// закрывает их.
    pub(crate) fn setup_shortcut(&mut self, shift: bool) {
        if self.chrome.setup().shown.is_some() {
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
        self.chrome.setup_mut().keys.leave();
        if self.chrome.setup_mut().shown.take().is_some() {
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
            acts.get(row) == Some(&RowAction::Nothing)
        });
        self.chrome.setup_mut().shown = Some((section, first));
        self.chrome.setup_mut().scroll.reset();
        self.chrome.setup_mut().keys.leave();
        self.chrome.card_styles();
        self.focus(false);
        if section == CONNECTIONS && self.chrome.setup().report.is_empty() {
            self.connectors();
        }
        if section == ENVIRONMENT && self.chrome.setup().needs.is_none() {
            self.check_environment();
        }
        self.redraw();
    }

    /// Клавиша на экране настроек: вверх и вниз - строки, Tab и Shift+Tab - разделы, влево
    /// и вправо меняют значение, Enter и пробел переключают или открывают, Escape закрывает.
    pub(crate) fn setup_key(&mut self, key: &Key) {
        let Some((section, row)) = self.chrome.setup().shown else {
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
            _ if let Some(row) = moved => self.chrome.setup_mut().shown = Some((section, row)),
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
    pub(crate) fn reveal_setup(&mut self) {
        let (Some((section, picked)), Some(surface)) = (self.chrome.setup().shown, &self.surface)
        else {
            return;
        };
        let (area, scale) = form_frame(surface.window(), self.split);
        let rows = self.setup_rows(section);
        let (_, view) = match self.keys_view() {
            Some(keys) => self.painter.keys_extent(scale, &keys, area),
            None => self.painter.form_extent(scale, (&rows, 0), area),
        };
        let span = match section {
            KEYS => self.keys_reveal(scale),
            _ => self.painter.form_span(scale, (&rows, 0, picked), area),
        };
        if let Some((from, to)) = span {
            let span = (f64::from(from), f64::from(to));
            self.chrome
                .setup_mut()
                .scroll
                .reveal(span.0, span.1, f64::from(view));
        }
    }

    /// Наибольший сдвиг колонки раздела в пикселях; `None` - настройки не показаны.
    pub(crate) fn setup_last(&mut self) -> Option<f64> {
        let (Some((section, _)), Some(surface)) = (self.chrome.setup().shown, &self.surface) else {
            return None;
        };
        let (area, scale) = form_frame(surface.window(), self.split);
        let rows = self.setup_rows(section);
        let (total, view) = match self.keys_view() {
            Some(keys) => self.painter.keys_extent(scale, &keys, area),
            None => self.painter.form_extent(scale, (&rows, 0), area),
        };

        Some(f64::from(total - view))
    }

    /// Сколько строк 32 входит в видимую часть колонки: страница PgUp и PgDn.
    pub(crate) fn setup_page(&mut self) -> usize {
        let Some(surface) = &self.surface else {
            return 1;
        };
        let (area, scale) = form_frame(surface.window(), self.split);
        let (_, view) = self.painter.form_extent::<()>(scale, (&[], 0), area);

        (view / (paint::FORM_ROW * scale)).max(1.0) as usize
    }

    /// Колесо или тачпад над экраном настроек (путь в пикселях) сдвигают колонку раздела
    /// с доездом.
    pub(crate) fn setup_wheel(&mut self, wheel: WheelInput) {
        if let Some(last) = self.setup_last()
            && self
                .chrome
                .setup_mut()
                .scroll
                .wheel_to(wheel, Instant::now(), last)
        {
            self.redraw();
        }
    }

    /// Шаг доезда колонки настроек в кадре; `true` - ещё едет.
    pub(crate) fn animate_settings_scroll(&mut self, now: Instant) -> bool {
        self.setup_last()
            .is_some_and(|last| self.chrome.setup_mut().scroll.step_to(last, now))
    }

    /// Что на экране настроек под указателем; поле значения - часть своей строки.
    pub(crate) fn setup_spot(&self) -> Option<Spot> {
        match self.mouse.hovered_target() {
            _ if self.chrome.setup().shown.is_none() => None,
            paint::Target::Form(spot) => Some(spot),
            paint::Target::Field(row) => Some(Spot::Row(row, None)),
            _ => None,
        }
    }

    /// Щелчок на экране настроек: раздел открывается, строка под указателем переключается.
    pub(crate) fn setup_click(&mut self) {
        let Some((section, _)) = self.chrome.setup().shown else {
            return;
        };
        // Нажатие мимо правящегося поля значения записывает набранное.
        if self.find.asking(&[PromptKind::Gitlab]) {
            self.typed_setting();
        }
        // Щелчок мимо всплывающей поверхности вкладки "Клавиши" закрывает её.
        let spot = self.setup_spot();
        if section == KEYS
            && !matches!(spot, Some(Spot::Keys(_)))
            && self.mouse.zone() != crate::paint::Zone::Float
        {
            self.chrome.setup_mut().keys.close_popup();
            self.redraw();
        }
        match spot {
            Some(Spot::Keys(spot)) => self.keys_click(spot),
            Some(Spot::Section(section)) => self.open_setup(section),
            Some(Spot::Row(row, part)) => {
                self.chrome.setup_mut().shown = Some((section, row));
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
    pub(crate) fn change_setting(
        &mut self,
        section: usize,
        row: usize,
        step: isize,
        card: Option<usize>,
    ) {
        let Some(act) = self.setup_rows(section).get(row).map(|field| field.act) else {
            return;
        };
        let now = self.chrome.settings();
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
    pub(crate) fn add_check(&mut self) {
        let taken = |number: usize| {
            let name = format!("check-{number}");
            self.chrome
                .settings()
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
            (
                format!("check.{name}"),
                Some(format!("sh {shown} {{files}}")),
            ),
            (format!("check.{name}.files"), Some("php".into())),
        ]);
        // Каталог проверок создаёт поток, который пишет образец.
        self.close_setup();
        self.load(script, Some(CHECK_TEMPLATE.into()));
    }

    /// Открывает строку ввода значения настройки с нынешним значением.
    pub(crate) fn edit(&mut self, ask: PromptKind, text: String) {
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
        self.chrome.setup_mut().report.clear();
        self.redraw();
    }

    /// Ctrl+колесо над текстом: размер кода на `step` пунктов крупнее или мельче (`None` -
    /// как у интерфейса, Ctrl+0); сразу на экране и в файле настроек. Интерфейс не меняется.
    pub(crate) fn zoom_code(&mut self, step: Option<i32>) {
        let now = self.chrome.settings().code_size();
        let ui = (self.chrome.settings().zoom * paint::FONT_SIZE).round();
        let size = step.map_or(ui, |step| code_size(now, step));
        if size == now.round() && step.is_some() {
            return;
        }
        self.chrome.settings_mut().code_size = Some(size);
        self.painter
            .set_code_zoom(self.chrome.settings().code_zoom());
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
        let (gitlab, proxy) = (self.chrome.settings().gitlab.clone(), self.proxy.clone());
        self.begin(BackgroundWork::Connecting);
        proxy.spawn(move || {
            let report = crate::vcs::connections::connectors(root.as_deref(), &gitlab);
            Event::Chrome(ChromeEvent::ConnectionsReport(report))
        });
    }

    /// Применяет настройки из вкладки `index` с их файлом: записан ровно её текст.
    pub(crate) fn configure(&mut self, index: usize) {
        let text = self.tabs[index].buffer().snapshot().text();
        if text == self.chrome.setup().applied {
            return;
        }
        let (settings, problems) = settings::parse(&text);
        self.apply_settings(settings, problems);
        self.chrome.setup_mut().applied = text;
    }
}

impl App {
    /// Проверяет окружение в фоне; итог приходит событием `EnvironmentChecked` и помнится до конца
    /// работы редактора.
    pub(crate) fn check_environment(&mut self) {
        if self.busy.has(BackgroundWork::CheckingEnvironment) {
            return;
        }
        let claude = self.chrome.settings().claude.clone();
        let servers = crate::lsp::registry::entries(&self.chrome.settings().servers);
        let home = crate::platform::home().unwrap_or_default();
        let data = crate::platform::data().unwrap_or_default();
        self.begin(BackgroundWork::CheckingEnvironment);
        self.proxy.clone().spawn(move || {
            let look = |name: &str| crate::infra::process::tool(name, &home);
            Event::Chrome(ChromeEvent::EnvironmentChecked(
                environment::check_environment(&claude, &servers, look, Path::is_file, &data),
            ))
        });
    }

    /// Открыт проект: окружение проверяется один раз, нехватки проекта спрашиваются по нему.
    pub(crate) fn survey_project(&mut self) {
        match self.chrome.setup().needs.is_some() {
            true => self.needs_surveyed(),
            false => self.check_environment(),
        }
    }

    /// Пришёл итог проверки окружения.
    pub(crate) fn environment_checked(&mut self, needs: Vec<Requirement>) {
        self.chrome.setup_mut().needs = Some(needs);
        self.needs_surveyed();
        self.redraw();
    }

    /// Строка `index` раздела окружения нажата: в буфер обмена - найденный путь или команда
    /// установки.
    pub(crate) fn copy_need(&mut self, index: usize) {
        let Some(need) = (self.chrome.setup().needs.as_ref()).and_then(|needs| needs.get(index))
        else {
            return;
        };
        let text = match &need.found {
            Some(path) => path.display().to_string(),
            None => need.install.clone(),
        };
        if let Some(clipboard) = &self.clipboard {
            clipboard.copy(text.clone());
        }
        self.done(Phrase::CopiedText(&text).to_string());
    }
}
