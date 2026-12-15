//! Экран настроек (C21 шаги 7-9, 13, 14, 17, 18): открытие на разделе и закрытие, клавиши и
//! щелчки, протяжка шапки, колонка раздела - выбор строки, страница, сдвиг к строке, колесо и
//! доезд. Раздел "Окружение" выбирает строку и листает у `Need` (его строки, issues И9, И110).

use std::time::{Duration, Instant};

use pepe_ui::keys::Act;

use crate::app::ask::{Never, Pending};
use crate::app::{Answer, Cx, Fact, Fx};
use crate::chrome::need::msg::NeedMsg;
use crate::chrome::setup::msg::{HeadDrag, SetupMsg};
use crate::chrome::setup::settings_dialog::{
    CONNECTIONS, ENVIRONMENT, KEYS, RowAction, SECTIONS, sections::Around,
};
use crate::config::msg::ConfigMsg;
use crate::editor::panes::msg::PanesMsg;
use crate::keymap::msg::Press;
use crate::paint::{self, Part, Spot};
use crate::{chrome::setup::Setup, editor::scroll::WheelInput};
use pepe_lib::config::settings::Settings;

/// Имя срока доезда колонки раздела.
const GLIDE_DEADLINE: &str = "доезд колонки";
/// Шаг доезда колонки: кадр.
const GLIDE_FRAME: Duration = Duration::from_millis(16);

impl Setup {
    /// Ctrl+, (C21 шаг 7): показан - закрыть, иначе открыть на разделе 0 или "Подключения".
    fn toggle(&mut self, connections: bool, cx: &Cx, fx: &mut Fx<Self>) {
        match self.dialog.shown {
            Some(_) => self.close(fx),
            None => self.open(if connections { CONNECTIONS } else { 0 }, cx, fx),
        }
    }

    /// Экран на разделе `section` (C21 шаг 8): первая выбираемая строка, колонка с начала; был
    /// закрыт - область редактора закрыта; "Подключения" без отчёта - отчёт; "Окружение" -
    /// `Need` (выбор, колонка, проверка без итога).
    pub(super) fn open(&mut self, section: usize, cx: &Cx, fx: &mut Fx<Self>) {
        let was = self.dialog.shown.is_some();
        let acts = self.acts(section, &cx.settings);
        let last = acts.len().saturating_sub(1);
        let first = crate::editor::keys::nearest_selectable(0, 1, last, |row| {
            acts.get(row) == Some(&RowAction::Nothing)
        });
        self.dialog.shown = Some((section, first));
        self.dialog.scroll.reset();
        self.glide = None;
        self.dialog.keys.leave();
        self.card_styles(&cx.settings);
        if !was {
            fx.to(PanesMsg::Cover(true));
        }
        if section == CONNECTIONS && self.dialog.report.is_empty() {
            self.connect(cx, fx);
        }
        if section == ENVIRONMENT {
            fx.to(NeedMsg::Survey);
        }
        fx.redraw();
    }

    /// Экран закрывается (C21 шаг 14): набранное в поле значения записывается, был открыт -
    /// область редактора открыта.
    pub(super) fn close(&mut self, fx: &mut Fx<Self>) {
        if self.hide(fx) {
            fx.to(PanesMsg::Cover(false));
        }
    }

    /// Экран снят без открытия области (её открыл показ вкладки); `true` - был показан.
    fn hide(&mut self, fx: &mut Fx<Self>) -> bool {
        if self.dialog.shown.take().is_none() {
            return false;
        }
        self.submit_gitlab(fx);
        self.dialog.keys.leave();
        (self.moving, self.glide) = (None, None);
        fx.redraw();

        true
    }

    /// Клавиша слоя `Setup` (C21 шаг 9): Escape закрывает, Tab и Shift+Tab - разделы, стрелки и
    /// страницы - выбор строки, влево - значение на шаг назад, вправо, Enter и пробел - вперёд
    /// или действие строки (шаг 10); колонка сдвигается к выбранной строке.
    fn setup_key(&mut self, pressed: &Press, cx: &Cx, fx: &mut Fx<Self>) {
        let Some((section, row)) = self.dialog.shown else {
            return;
        };
        let act = pressed.act;
        match act {
            Some(Act::CommonCancel) => return self.close(fx),
            Some(act @ (Act::FocusNext | Act::FocusPrev)) => {
                let step = match act {
                    Act::FocusPrev => SECTIONS.len() - 1,
                    _ => 1,
                };
                return self.open((section + step) % SECTIONS.len(), cx, fx);
            }
            _ if section == ENVIRONMENT => return fx.to(NeedMsg::Key(pressed.clone())),
            _ => {}
        }
        let acts = self.acts(section, &cx.settings);
        let shape = (acts.len(), page(cx));
        let skip = |at: usize| acts[at] == RowAction::Nothing;
        match crate::editor::keys::pick(act, row, shape, true, skip) {
            Some(row) => self.dialog.shown = Some((section, row)),
            // Строки вкладки "Клавиши" - не значения.
            None if section == KEYS => return,
            None => match act {
                Some(Act::ChoicePrev) => self.change((section, row), (-1, None), cx, fx),
                Some(Act::ChoiceNext) => self.change((section, row), (1, None), cx, fx),
                _ => return,
            },
        }
        self.reveal(cx);
        fx.redraw();
    }

    /// Нажатие по месту `spot` экрана (C21 шаг 13): идёт правка поля GitLab - набранное
    /// записывается; мимо вкладки "Клавиши" - её поверхность закрыта; раздел, строка, закрытие,
    /// файл настроек.
    fn click(&mut self, spot: Option<Spot>, cx: &Cx, fx: &mut Fx<Self>) {
        if self.dialog.shown.is_none() {
            return;
        }
        self.submit_gitlab(fx);
        if !matches!(spot, Some(Spot::Keys(_))) && self.keys_miss() {
            fx.redraw();
        }
        match spot {
            Some(Spot::Keys(spot)) => self.keys_spot(spot, cx, fx),
            Some(Spot::Section(section)) => self.open(section, cx, fx),
            Some(Spot::Row(row, part)) => self.row_click(row, part, cx, fx),
            Some(Spot::Close | Spot::Outside) => self.close(fx),
            Some(Spot::File) => fx.to(ConfigMsg::OpenFile),
            Some(Spot::Head) | None => {}
        }
    }

    /// Щелчок по строке `row`: строка выбрана, "−" - значение на шаг назад, "+" и сама строка -
    /// вперёд, карточка - её значение (шаг 10).
    fn row_click(&mut self, row: usize, part: Option<Part>, cx: &Cx, fx: &mut Fx<Self>) {
        let Some((section, _)) = self.dialog.shown else {
            return;
        };
        self.dialog.shown = Some((section, row));
        let change = match part {
            Some(Part::Less) => (-1, None),
            Some(Part::More) | None => (1, None),
            Some(Part::Pick(card)) => (1, Some(card)),
        };
        self.change((section, row), change, cx, fx);
        fx.redraw();
    }

    /// Протяжка шапки: нажатие (двойное возвращает экран посреди окна), шаг указателя, конец.
    fn head(&mut self, drag: HeadDrag, cx: &Cx, fx: &mut Fx<Self>) {
        match drag {
            HeadDrag::Press { at } => {
                if self.head_press(cx.now, at) {
                    fx.redraw();
                }
            }
            HeadDrag::Pull { at } => {
                if self.head_pull(at, cx) {
                    fx.redraw();
                }
            }
            HeadDrag::Release => self.moving = None,
        }
    }

    /// Колесо над колонкой раздела (C21 шаг 17): сдвиг с доездом до края колонки.
    fn wheel(&mut self, wheel: WheelInput, cx: &Cx, fx: &mut Fx<Self>) {
        match self.dialog.shown {
            Some((ENVIRONMENT, _)) => fx.to(NeedMsg::Wheel(wheel)),
            Some(_) => {
                if let Some(last) = self.last(cx)
                    && self.dialog.scroll.wheel_to(wheel, cx.now, last)
                {
                    fx.redraw();
                }
            }
            None => {}
        }
    }

    /// Кадр (C21 шаг 18): шаг доезда колонки; едет - срок следующего шага.
    fn glide_step(&mut self, cx: &Cx) {
        let gliding = (self.last(cx)).is_some_and(|last| self.dialog.scroll.step_to(last, cx.now));
        self.glide = gliding.then(|| cx.now + GLIDE_FRAME);
    }

    /// Срок доезда колонки: нужен кадр.
    fn glide_due(&mut self, now: Instant, fx: &mut Fx<Self>) {
        if self.glide.take_if(|at| *at <= now).is_some() {
            fx.redraw();
        }
    }

    /// Действия строк раздела `section` по своим строкам (чужое строкам действий не меняет).
    fn acts(&self, section: usize, now: &Settings) -> Vec<RowAction> {
        let rows = self.bare_rows(section, now);

        rows.iter().map(|field| field.act).collect()
    }

    /// Строки раздела без чужого: подписи клавиш, состояние серверов, набранное - пустые; место
    /// и высота строк от них не зависят.
    pub(super) fn bare_rows(&self, section: usize, now: &Settings) -> Vec<paint::Field<RowAction>> {
        let bare = Around {
            keys: &|_| String::new(),
            lsp: None,
            typed_gitlab: None,
        };

        self.setup_rows(section, now, &bare)
    }

    /// Колонка сдвигается так, чтобы выбранная строка была видна.
    fn reveal(&mut self, cx: &Cx) {
        let Some((section, picked)) = self.dialog.shown else {
            return;
        };
        let (area, scale) = frame(cx);
        let rows = self.bare_rows(section, &cx.settings);
        let (_, view) = paint::form_extent(scale, (&rows, 0), area);
        if let Some((from, to)) = paint::form_span(scale, (&rows, 0, picked), area) {
            let (from, to, view) = (f64::from(from), f64::from(to), f64::from(view));
            self.dialog.scroll.reveal(from, to, view);
        }
    }

    /// Наибольший сдвиг колонки раздела в пикселях; `None` - экран не показан или раздел
    /// "Окружение" (листает `Need`).
    fn last(&self, cx: &Cx) -> Option<f64> {
        let (section, _) = self.dialog.shown?;
        let (area, scale) = frame(cx);
        let (total, view) = match self.keys_view(&cx.settings) {
            Some(keys) => paint::keys_extent(scale, &keys, area),
            None if section == ENVIRONMENT => return None,
            None => paint::form_extent(scale, (&self.bare_rows(section, &cx.settings), 0), area),
        };

        Some(f64::from(total - view))
    }
}

/// Окно в пикселях и масштаб интерфейса.
fn window(cx: &Cx) -> ((usize, usize), f32) {
    let window = (cx.screen.width as usize, cx.screen.height as usize);

    (window, cx.geometry.scale as f32)
}

/// Модалка экрана настроек в окне и масштаб.
pub(super) fn frame(cx: &Cx) -> (paint::Area, f32) {
    let (window, scale) = window(cx);

    (paint::form_area(window, scale), scale)
}

/// Сколько строк 32 входит в видимую часть колонки: страница PgUp и PgDn.
fn page(cx: &Cx) -> usize {
    let (area, scale) = frame(cx);
    let (_, view) = paint::form_extent::<()>(scale, (&[], 0), area);

    (view / (paint::FORM_ROW * scale)).max(1.0) as usize
}

impl crate::app::Component for Setup {
    const PART: crate::app::Part = crate::app::Part::Setup;
    type Msg = SetupMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            SetupMsg::Toggle { connections } => self.toggle(connections, cx, fx),
            SetupMsg::Open(section) => self.open(section, cx, fx),
            SetupMsg::Close => self.close(fx),
            SetupMsg::Key(pressed) if self.keys_shown() => self.keys_key(&pressed, cx, fx),
            SetupMsg::Key(pressed) => self.setup_key(&pressed, cx, fx),
            SetupMsg::Click(spot) => self.click(spot, cx, fx),
            SetupMsg::Head(drag) => self.head(drag, cx, fx),
            SetupMsg::Wheel(wheel) => self.wheel(wheel, cx, fx),
            SetupMsg::FieldPress { at, clicks, extend } => {
                if self.keys_field_press(at, clicks, extend) {
                    fx.redraw();
                }
            }
            SetupMsg::FieldPull { at } => {
                if self.keys_field_pull(at) {
                    fx.redraw();
                }
            }
            SetupMsg::Answered(ticket, Answer::Prompt(answer)) => self.typed(ticket, *answer, fx),
            SetupMsg::Answered(ticket, answer) => self.keys_answered(ticket, answer, cx, fx),
            SetupMsg::Connections(report) => self.reported(report, fx),
        }
    }

    /// Новые настройки - карточки стилей показанного экрана, новые сочетания - на вкладке
    /// "Клавиши"; зажатые модификаторы - там же; потеря фокуса прерывает запись сочетания;
    /// показ вкладки (область открыта) и смена проекта закрывают экран; кадр - шаг доезда
    /// колонки; сброшенные `Board`, `Popup` и
    /// `Prompt` больше не ответят.
    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Configured(settings, diff) => {
                if self.dialog.shown.is_some() {
                    self.card_styles(settings);
                }
                if diff.keymap && self.keys_shown() {
                    fx.redraw();
                }
            }
            Fact::Focused(false) if self.keys_unfocused() => fx.redraw(),
            Fact::Modifiers(mods) => {
                self.mods = *mods;
                if self.keys_capturing() {
                    fx.redraw();
                }
            }
            Fact::Reset(part) => {
                self.asked.forget(*part);
                self.editing.forget(*part);
            }
            Fact::Shown { covered: false, .. } => {
                self.hide(fx);
            }
            Fact::ProjectClosing => self.close(fx),
            Fact::Frame if self.dialog.shown.is_some() => self.glide_step(cx),
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        use crate::app::{Layer, Layers};
        let mut layers = Layers::default();
        if self.dialog.shown.is_some() {
            layers = layers.with(Layer::Setup);
        }
        if self.keys_shown() {
            let keys = &self.dialog.keys;
            let taking = keys.recording() || keys.by_press().is_some() || keys.popup().is_some();
            layers = layers.with(if taking {
                Layer::KeysRecording
            } else {
                Layer::Keys
            });
        }

        layers
    }

    fn waits_on(&self, part: crate::app::Part) -> bool {
        self.asked.waits_on(part) || self.editing.waits_on(part)
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.glide.map(|at| (at, GLIDE_DEADLINE))
    }

    fn on_deadline(&mut self, now: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
        self.glide_due(now, fx);
    }

    /// Экран настроек закрывается, вопросы `Board`, `Popup` и `Prompt` забываются, ответ идущего
    /// потока отчёта о подключениях отбрасывается.
    fn reset_after_panic(&mut self) {
        (self.moving, self.glide) = (None, None);
        (self.asked, self.editing) = (Pending::default(), Pending::default());
        self.connecting = false;
        self.dialog.shown = None;
        self.dialog.keys.leave();
    }
}
