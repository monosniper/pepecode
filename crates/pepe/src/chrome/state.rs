//! Состояние обвязки окна: экран настроек и его протяжка, место, открывшее открытое.

use winit::dpi::PhysicalPosition;

use crate::chrome::{
    settings_dialog::Setup,
    toggle_buttons::{OpenOverlay, Source},
};
use crate::editor::pointer::Clicks;

#[derive(Debug)]
pub(crate) struct Chrome {
    /// Экран настроек.
    pub(super) setup: Setup,
    /// Нехватки программ: отменённые до перезапуска, разрешённые установки.
    pub(super) need: super::need::Needs,
    /// Нажимаемое место, открывшее то, что открыто сейчас: повторное нажатие закрывает.
    pub(super) opener: Option<(Source, OpenOverlay)>,
    /// Прошлая точка указателя, пока экран настроек тянут за шапку.
    pub(super) moving: Option<PhysicalPosition<f64>>,
    /// Нажатия по шапке экрана настроек: двойное возвращает его на место.
    pub(super) head_clicks: Clicks<()>,
}

impl Chrome {
    pub(crate) fn new() -> Self {
        Self {
            setup: Setup::default(),
            need: Default::default(),
            opener: None,
            moving: None,
            head_clicks: Clicks::default(),
        }
    }

    /// Открыт экран настроек.
    pub(crate) fn setup_shown(&self) -> bool {
        self.setup.shown.is_some()
    }

    /// Раздел и строка открытого экрана настроек.
    pub(crate) fn setup_place(&self) -> Option<(usize, usize)> {
        self.setup.shown
    }

    #[cfg(test)]
    pub(crate) fn set_setup(&mut self, shown: Option<(usize, usize)>) {
        self.setup.shown = shown;
    }

    /// Верхняя строка прокрутки экрана настроек.
    pub(crate) fn setup_top(&self) -> f64 {
        self.setup.scroll.top()
    }

    /// Сдвиг окна настроек от места посреди.
    pub(crate) fn setup_shift(&self) -> (f32, f32) {
        self.setup.shift
    }

    /// Окно настроек нарисовано со сдвигом `shift`, подправленным под окно.
    pub(crate) fn setup_drawn(&mut self, shift: (f32, f32)) {
        self.setup.shift = shift;
    }

    /// Запись вкладок ждёт конца записи настроек: обе пишут файл настроек.
    pub(crate) fn save_after_settings_write(&mut self, only: crate::guard::Scope) {
        self.setup.save_after = Some(only);
    }

    /// Запись вкладок, ждавшая конца записи настроек.
    pub(crate) fn take_save_after(&mut self) -> Option<crate::guard::Scope> {
        self.setup.save_after.take()
    }

    /// Пришёл отчёт о подключениях для экрана настроек.
    pub(crate) fn connections_reported(&mut self, report: &str) {
        self.setup.report = report.lines().map(str::to_owned).collect();
    }

    /// Закрылось открытое `closed`: открывшее его место забывается.
    pub(crate) fn forget_opener(&mut self, closed: OpenOverlay) {
        self.opener.take_if(|(_, opened)| *opened == closed);
    }

    pub(crate) fn opener(&self) -> Option<(Source, OpenOverlay)> {
        self.opener
    }

    #[cfg(test)]
    pub(crate) fn set_opener(&mut self, source: Source, opened: OpenOverlay) {
        self.opener = Some((source, opened));
    }

    /// Экран настроек тянут за шапку.
    pub(crate) fn moving(&self) -> bool {
        self.moving.is_some()
    }

    /// Кнопку мыши отпустили: экран настроек больше не тянут. `true` - тянули.
    pub(crate) fn stop_moving(&mut self) -> bool {
        self.moving.take().is_some()
    }
}

impl crate::app::Component for Chrome {
    const PART: crate::app::Part = crate::app::Part::Chrome;
    type Msg = crate::app::Silent<Self>;
    type Answer = crate::app::ask::Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {
        msg.never()
    }

    fn on_fact(
        &mut self,
        _: &crate::app::Fact,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
    }

    fn layers(&self) -> crate::app::Layers {
        use crate::app::{Layer, Layers};
        let mut layers = Layers::default();
        if self.setup.shown.is_some() {
            layers = layers.with(Layer::Setup);
        }
        if self.keys_shown() {
            let keys = &self.setup.keys;
            let taking = keys.recording() || keys.by_press().is_some() || keys.popup().is_some();
            layers = layers.with(if taking {
                Layer::KeysRecording
            } else {
                Layer::Keys
            });
        }

        layers
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    fn next_deadline(&self) -> Option<(std::time::Instant, &'static str)> {
        None
    }

    fn on_deadline(
        &mut self,
        _: std::time::Instant,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
    }

    /// Экран настроек закрывается.
    fn reset_after_panic(&mut self) {
        (self.opener, self.moving) = (None, None);
        self.setup.shown = None;
        self.setup.keys.leave();
    }
}
