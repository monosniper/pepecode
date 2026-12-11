//! Маршрутизация к экрану настроек: открытие и закрытие, разделы, клавиши и щелчки, поле значения.

use std::time::Instant;

use pepe_ui::keys::Act;

use crate::chrome::need::msg::NeedMsg;
use crate::editor::panes::msg::PanesMsg;
use crate::{
    app::{App, Cx, Fx},
    chrome::setup::{
        Setup,
        msg::SetupMsg,
        settings_dialog::{CONNECTIONS, ENVIRONMENT, KEYS, RowAction, SECTIONS, form_frame},
    },
    editor::scroll::WheelInput,
    frame::derive,
    keymap::msg::Press,
    paint,
    paint::Spot,
};

impl App {
    /// Ctrl+запятая (с Shift - раздел подключений) открывает настройки, при открытых -
    /// закрывает их.
    pub(crate) fn setup_shortcut(&mut self, shift: bool) {
        if self.parts.setup.dialog().shown.is_some() {
            return self.close_setup();
        }
        self.open_setup(if shift { CONNECTIONS } else { 0 });
    }

    /// Закрывает настройки любым путём: набранное в поле значения записывается, строка ввода
    /// закрывается вместе с ними.
    pub(crate) fn close_setup(&mut self) {
        self.setup_do(|setup, _, fx| setup.close(fx));
    }

    /// Показывает модалку настроек на разделе `section`.
    pub(crate) fn open_setup(&mut self, section: usize) {
        let acts: Vec<RowAction> = (derive::setup_rows(&self.parts, &self.painter, section).iter())
            .map(|field| field.act)
            .collect();
        let last = acts.len().saturating_sub(1);
        let first = crate::editor::keys::nearest_selectable(0, 1, last, |row| {
            acts.get(row) == Some(&RowAction::Nothing)
        });
        self.parts
            .setup
            .open_setup(section, first, self.parts.config.settings());
        self.send(PanesMsg::Cover(true));
        if section == CONNECTIONS && self.parts.setup.dialog().report.is_empty() {
            self.setup_do(|setup, cx, fx| setup.connect(cx, fx));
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
        let Some((section, row)) = self.parts.setup.dialog().shown else {
            return true;
        };
        let acts: Vec<RowAction> = (derive::setup_rows(&self.parts, &self.painter, section).iter())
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
            _ if let Some(row) = moved => self.parts.setup.pick_setup_row(section, row),
            Some(act @ (Act::FocusNext | Act::FocusPrev)) => {
                let step = if act == Act::FocusPrev {
                    SECTIONS.len() - 1
                } else {
                    1
                };
                self.open_setup((section + step) % SECTIONS.len());
                return true;
            }
            // Строки вкладки "Клавиши" - не значения: стрелки там берёт сама вкладка.
            Some(Act::ChoicePrev | Act::ChoiceNext) if section != KEYS => {
                self.send(SetupMsg::Key(press.clone()));
            }
            Some(Act::ChoicePrev | Act::ChoiceNext) => {}
            _ => return true,
        }
        self.reveal_setup();
        self.redraw();

        true
    }

    /// Колонка раздела сдвигается так, чтобы выбранная строка была видна.
    pub(crate) fn reveal_setup(&mut self) {
        let (Some((section, picked)), Some(surface)) =
            (self.parts.setup.dialog().shown, &self.surface)
        else {
            return;
        };
        let (area, scale) = form_frame(
            surface.window(),
            derive::scale(&self.parts, surface.window()),
        );
        let rows = derive::setup_rows(&self.parts, &self.painter, section);
        let (_, view) = self.setup_extent(scale, &rows, area);
        let span = match section {
            KEYS => (self.parts.setup.keys_view(self.parts.config.settings()))
                .and_then(|view| paint::keys_span(scale, &view, view.picked?)),
            _ => self.painter.form_span(scale, (&rows, 0, picked), area),
        };
        if let Some((from, to)) = span {
            self.parts
                .setup
                .reveal_setup(f64::from(from), f64::from(to), f64::from(view));
        }
    }

    /// Наибольший сдвиг колонки раздела в пикселях; `None` - настройки не показаны.
    pub(crate) fn setup_last(&mut self) -> Option<f64> {
        let (Some((section, _)), Some(surface)) = (self.parts.setup.dialog().shown, &self.surface)
        else {
            return None;
        };
        let (area, scale) = form_frame(
            surface.window(),
            derive::scale(&self.parts, surface.window()),
        );
        let rows = derive::setup_rows(&self.parts, &self.painter, section);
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
        match self.parts.setup.keys_view(self.parts.config.settings()) {
            Some(keys) => paint::keys_extent(scale, &keys, area),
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
            && self.parts.setup.wheel_setup(wheel, Instant::now(), last)
        {
            self.redraw();
        }
    }

    /// Шаг доезда колонки настроек в кадре; `true` - ещё едет.
    pub(crate) fn animate_settings_scroll(&mut self, now: Instant) -> bool {
        self.setup_last()
            .is_some_and(|last| self.parts.setup.step_setup(last, now))
    }

    /// Что на экране настроек под указателем; поле значения - часть своей строки.
    pub(crate) fn setup_spot(&self) -> Option<Spot> {
        match self.parts.mouse.hovered_target() {
            _ if self.parts.setup.dialog().shown.is_none() => None,
            paint::Target::Form(spot) => Some(spot),
            paint::Target::Field(row) => Some(Spot::Row(row, None)),
            _ => None,
        }
    }

    /// Щелчок на экране настроек: раздел открывается, строка под указателем переключается.
    pub(crate) fn setup_click(&mut self) {
        if self.parts.setup.dialog().shown.is_none() {
            return;
        }
        // Нажатие мимо правящегося поля значения записывает набранное.
        self.setup_do(|setup, _, fx| setup.submit_gitlab(fx));
        // Щелчок мимо всплывающей поверхности вкладки "Клавиши" закрывает её.
        let spot = self.setup_spot();
        let float = self.parts.mouse.zone() == paint::Zone::Float;
        if !float && !matches!(spot, Some(Spot::Keys(_))) && self.parts.setup.keys_miss() {
            self.redraw();
        }
        match spot {
            Some(spot @ Spot::Keys(_)) => self.send(SetupMsg::Click(spot)),
            Some(Spot::Section(section)) => self.open_setup(section),
            Some(spot @ Spot::Row(..)) => {
                self.send(SetupMsg::Click(spot));
                // Нажатие в поле значения ставит курсор под указатель.
                self.input_click();
            }
            Some(Spot::Close | Spot::Outside) => self.close_setup(),
            Some(Spot::File) => self.open_settings(),
            Some(Spot::Head) => {
                let (now, at) = (std::time::Instant::now(), self.parts.mouse.window());
                match self.parts.setup.head_press(now, at) {
                    true => self.redraw(),
                    false => self.update_cursor_icon(),
                }
            }
            None => {}
        }
    }

    /// Работа `Setup` старым путём под его границей паник.
    fn setup_do(&mut self, work: impl FnOnce(&mut Setup, &Cx, &mut Fx<Setup>)) {
        self.command_cx(
            |parts| &mut parts.setup,
            |setup, cx, fx| work(setup, cx, fx),
        );
    }
}
