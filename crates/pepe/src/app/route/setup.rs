//! Маршрутизация к экрану настроек: открытие и закрытие, разделы, клавиши и щелчки, поле значения.

use std::time::Instant;

use pepe_ui::keys::Act;

use crate::chrome::busy::msg::BusyMsg;
use crate::chrome::need::msg::NeedMsg;
use crate::editor::panes::msg::PanesMsg;
use crate::editor::texts::msg::{How, TextsMsg};
use crate::{
    app::{App, ChromeEvent, Event},
    chrome::setting_change::Change,
    chrome::{
        settings_dialog::{
            CHECK_TEMPLATE, CONNECTIONS, ENVIRONMENT, KEYS, RowAction, SECTIONS, form_frame,
        },
        status::BackgroundWork,
    },
    config::{msg::ConfigMsg, settings},
    editor::scroll::WheelInput,
    frame::derive,
    keymap::msg::Press,
    paint,
    paint::{Part, Spot},
    search::prompt::{
        Line,
        msg::{PromptKind, PromptMsg},
    },
};

impl App {
    /// Ctrl+запятая (с Shift - раздел подключений) открывает настройки, при открытых -
    /// закрывает их.
    pub(crate) fn setup_shortcut(&mut self, shift: bool) {
        if self.parts.chrome.setup().shown.is_some() {
            return self.close_setup();
        }
        self.open_setup(if shift { CONNECTIONS } else { 0 });
    }

    /// Закрывает настройки любым путём: набранное в поле значения записывается, строка ввода
    /// закрывается вместе с ними.
    pub(crate) fn close_setup(&mut self) {
        if let Some(text) = self.parts.prompt.take_setting() {
            self.typed_setting(text);
        }
        if self.parts.chrome.close_setup() {
            self.parts
                .chrome
                .forget_opener(crate::chrome::toggle_buttons::OpenOverlay::Setup);
            self.send(PanesMsg::Cover(false));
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
        (self.parts.chrome).open_setup(section, first, self.parts.config.settings());
        self.send(PanesMsg::Cover(true));
        if section == CONNECTIONS && self.parts.chrome.setup().report.is_empty() {
            self.connectors();
        }
        if section == ENVIRONMENT && self.parts.need.surveyed().is_none() {
            self.send(NeedMsg::Survey);
        }
        self.redraw();
    }

    /// Клавиша на экране настроек: вверх и вниз - строки, Tab и Shift+Tab - разделы, влево
    /// и вправо меняют значение, Enter и пробел переключают или открывают, Escape закрывает.
    pub(crate) fn setup_key(&mut self, press: &Press) -> bool {
        let act = press.act;
        let Some((section, row)) = self.parts.chrome.setup().shown else {
            return true;
        };
        let acts: Vec<RowAction> = (self.setup_rows(section).iter())
            .map(|field| field.act)
            .collect();
        let shape = (acts.len(), self.setup_page());
        let moved =
            crate::editor::keys::pick(act, row, shape, true, |at| acts[at] == RowAction::Nothing);
        match act {
            Some(Act::CommonCancel) => {
                self.close_setup();
                return true;
            }
            _ if let Some(row) = moved => self.parts.chrome.pick_setup_row(section, row),
            Some(act @ (Act::FocusNext | Act::FocusPrev)) => {
                let step = if act == Act::FocusPrev {
                    SECTIONS.len() - 1
                } else {
                    1
                };
                self.open_setup((section + step) % SECTIONS.len());
                return true;
            }
            Some(Act::ChoicePrev) => self.change_setting(section, row, -1, None),
            Some(Act::ChoiceNext) => self.change_setting(section, row, 1, None),
            _ => return true,
        }
        self.reveal_setup();
        self.redraw();

        true
    }

    /// Колонка раздела сдвигается так, чтобы выбранная строка была видна.
    pub(crate) fn reveal_setup(&mut self) {
        let (Some((section, picked)), Some(surface)) =
            (self.parts.chrome.setup().shown, &self.surface)
        else {
            return;
        };
        let (area, scale) = form_frame(
            surface.window(),
            derive::scale(&self.parts, surface.window()),
        );
        let rows = self.setup_rows(section);
        let (_, view) = self.setup_extent(scale, &rows, area);
        let span = match section {
            KEYS => (self.keys_view())
                .and_then(|view| self.painter.keys_span(scale, &view, view.picked?)),
            _ => self.painter.form_span(scale, (&rows, 0, picked), area),
        };
        if let Some((from, to)) = span {
            (self.parts.chrome).reveal_setup(f64::from(from), f64::from(to), f64::from(view));
        }
    }

    /// Наибольший сдвиг колонки раздела в пикселях; `None` - настройки не показаны.
    pub(crate) fn setup_last(&mut self) -> Option<f64> {
        let (Some((section, _)), Some(surface)) = (self.parts.chrome.setup().shown, &self.surface)
        else {
            return None;
        };
        let (area, scale) = form_frame(
            surface.window(),
            derive::scale(&self.parts, surface.window()),
        );
        let rows = self.setup_rows(section);
        let (total, view) = self.setup_extent(scale, &rows, area);

        Some(f64::from(total - view))
    }

    /// Высота колонки раздела со строками `rows` (или вкладки "Клавиши") и её видимой части.
    fn setup_extent(
        &mut self,
        scale: f32,
        rows: &[paint::Field<RowAction>],
        area: paint::Area,
    ) -> (f32, f32) {
        match self.keys_view() {
            Some(keys) => self.painter.keys_extent(scale, &keys, area),
            None => self.painter.form_extent(scale, (rows, 0), area),
        }
    }

    /// Сколько строк 32 входит в видимую часть колонки: страница PgUp и PgDn.
    pub(crate) fn setup_page(&mut self) -> usize {
        let Some(surface) = &self.surface else {
            return 1;
        };
        let (area, scale) = form_frame(
            surface.window(),
            derive::scale(&self.parts, surface.window()),
        );
        let (_, view) = self.painter.form_extent::<()>(scale, (&[], 0), area);

        (view / (paint::FORM_ROW * scale)).max(1.0) as usize
    }

    /// Колесо или тачпад над экраном настроек (путь в пикселях) сдвигают колонку раздела
    /// с доездом.
    pub(crate) fn setup_wheel(&mut self, wheel: WheelInput) {
        if let Some(last) = self.setup_last()
            && self.parts.chrome.wheel_setup(wheel, Instant::now(), last)
        {
            self.redraw();
        }
    }

    /// Шаг доезда колонки настроек в кадре; `true` - ещё едет.
    pub(crate) fn animate_settings_scroll(&mut self, now: Instant) -> bool {
        self.setup_last()
            .is_some_and(|last| self.parts.chrome.step_setup(last, now))
    }

    /// Что на экране настроек под указателем; поле значения - часть своей строки.
    pub(crate) fn setup_spot(&self) -> Option<Spot> {
        match self.parts.mouse.hovered_target() {
            _ if self.parts.chrome.setup().shown.is_none() => None,
            paint::Target::Form(spot) => Some(spot),
            paint::Target::Field(row) => Some(Spot::Row(row, None)),
            _ => None,
        }
    }

    /// Щелчок на экране настроек: раздел открывается, строка под указателем переключается.
    pub(crate) fn setup_click(&mut self) {
        let Some((section, _)) = self.parts.chrome.setup().shown else {
            return;
        };
        // Нажатие мимо правящегося поля значения записывает набранное.
        if let Some(text) = self.parts.prompt.take_setting() {
            self.typed_setting(text);
        }
        // Щелчок мимо всплывающей поверхности вкладки "Клавиши" закрывает её.
        let spot = self.setup_spot();
        let float = self.parts.mouse.zone() == paint::Zone::Float;
        if !float && !matches!(spot, Some(Spot::Keys(_))) && self.parts.chrome.keys_miss() {
            self.redraw();
        }
        match spot {
            Some(Spot::Keys(spot)) => self.keys_click(spot),
            Some(Spot::Section(section)) => self.open_setup(section),
            Some(Spot::Row(row, part)) => {
                self.parts.chrome.pick_setup_row(section, row);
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
            Some(Spot::Head) => {
                let (now, at) = (std::time::Instant::now(), self.parts.mouse.window());
                match self.parts.chrome.head_press(now, at) {
                    true => self.redraw(),
                    false => self.update_cursor_icon(),
                }
            }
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
        let change =
            (self.parts.chrome).setting_change(act, step, card, self.parts.config.settings());
        match change {
            Change::Store(key, value) => self.send(ConfigMsg::Store(vec![(key, Some(value))])),
            Change::OpenSettings => self.open_settings(),
            Change::Edit(ask, text) => self.edit(ask, text),
            Change::Connectors => self.connectors(),
            Change::CheckCode(Some(path)) => {
                // Проверка запускается в каталоге проекта: относительный путь - от него.
                let home = crate::platform::home().unwrap_or_default();
                let root = self.parts.files.tree().root();
                let path = root.join(crate::infra::dirs::expand_home(&path, &home));
                self.close_setup();
                let how = How::jump(self.records(), false);
                self.send(TextsMsg::Open {
                    path,
                    at: None,
                    how,
                });
            }
            Change::CheckCode(None) => self.open_settings(),
            Change::AddCheck => self.add_check(),
            Change::Survey => self.send(NeedMsg::Survey),
            Change::Copy(row) => self.send(NeedMsg::Row { row }),
            Change::Nothing => {}
        }
    }

    /// Новая своя проверка: образец её кода во вкладке и строки в настройках.
    pub(crate) fn add_check(&mut self) {
        let taken = |number: usize| {
            let name = format!("check-{number}");
            let checks = &self.parts.config.settings().checks;

            checks.iter().any(|check| check.name == name)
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
        self.send(ConfigMsg::Store(vec![
            (
                format!("check.{name}"),
                Some(format!("sh {shown} {{files}}")),
            ),
            (format!("check.{name}.files"), Some("php".into())),
        ]));
        // Каталог проверок создаёт поток, который пишет образец.
        self.close_setup();
        let how = How {
            template: Some(CHECK_TEMPLATE.into()),
            ..How::jump(self.records(), false)
        };
        self.send(TextsMsg::Open {
            path: script,
            at: None,
            how,
        });
    }

    /// Открывает строку ввода значения настройки с нынешним значением.
    pub(crate) fn edit(&mut self, ask: PromptKind, text: String) {
        self.send(PromptMsg::Dismiss);
        self.parts.prompt.replace_line(Line::new(ask, text));
        self.redraw();
    }

    /// Набранное в строке ввода значения настройки `text` записывается.
    pub(crate) fn typed_setting(&mut self, text: String) {
        let gitlab = text.trim().to_owned();
        self.send(ConfigMsg::Store(vec![("gitlab".into(), Some(gitlab))]));
        // Отчёт о подключениях относился к прежнему узлу.
        self.parts.chrome.forget_report();
        self.redraw();
    }

    /// Ctrl+колесо над текстом: размер кода на `step` пунктов крупнее или мельче (`None` -
    /// как у интерфейса, Ctrl+0); сразу на экране и в файле настроек. Интерфейс не меняется.
    pub(crate) fn zoom_code(&mut self, step: Option<i32>) {
        self.send(ConfigMsg::CodeSize { step });
    }

    /// Собирает в фоновом потоке отчёт о подключениях (git, GitHub, GitLab, ключи SSH) для
    /// раздела подключений; он приходит событием `ConnectionsReport`.
    pub(crate) fn connectors(&mut self) {
        if self.parts.busy.has(BackgroundWork::Connecting) {
            return;
        }
        let root = self
            .parts
            .files
            .has_project()
            .then(|| self.parts.files.tree().root().to_owned());
        let (gitlab, proxy) = (
            self.parts.config.settings().gitlab.clone(),
            self.proxy.clone(),
        );
        let by = crate::app::ask::by(crate::app::Part::Chrome);
        self.send(BusyMsg::Begin {
            work: BackgroundWork::Connecting,
            by,
        });
        proxy.spawn(move || {
            let report = crate::vcs::connections::connectors(root.as_deref(), &gitlab);
            Event::Chrome(ChromeEvent::ConnectionsReport(report))
        });
    }
}
