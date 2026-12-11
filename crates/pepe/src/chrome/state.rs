//! Состояние обвязки окна: экран настроек, всплывающий список, модальное
//! окошко и его сдвиг, место, открывшее открытое, скрытые виды мест.

use winit::dpi::PhysicalPosition;

use crate::chrome::{
    menu::Menu,
    modal::{Kind, Modal, ModalDrag},
    popup::msg::{ChromeMsg, PopupAnswer, Question},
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
    /// Всплывающий список в редакторе: меню по правой кнопке или выбор из нескольких мест.
    pub(super) menu: Option<Menu>,
    /// Модальное окошко окна: несохранённые правки, удаление в корзину.
    pub(super) modal: Option<Modal>,
    /// Сдвиг окошка (модального или вопроса о файле) от места посреди, пока оно открыто.
    pub(super) dialog_shift: (f32, f32),
    /// Нажимаемое место, открывшее то, что открыто сейчас: повторное нажатие закрывает.
    pub(super) opener: Option<(Source, OpenOverlay)>,
    /// Скрытые виды мест списка использований: помнятся до закрытия редактора.
    pub(super) usages_hidden: u8,
    /// Окошко, которое тянут за шапку, и прошлая точка указателя.
    pub(super) moving: Option<(ModalDrag, PhysicalPosition<f64>)>,
    /// Нажатия по шапке окошка: двойное возвращает его на место.
    pub(super) head_clicks: Clicks<ModalDrag>,
}

impl Chrome {
    pub(crate) fn new() -> Self {
        Self {
            setup: Setup::default(),
            need: Default::default(),
            menu: None,
            modal: None,
            dialog_shift: (0.0, 0.0),
            opener: None,
            usages_hidden: 0,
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

    pub(crate) fn menu(&self) -> Option<&Menu> {
        self.menu.as_ref()
    }

    pub(crate) fn modal_shown(&self) -> bool {
        self.modal.is_some()
    }

    /// Окошко тянут за шапку.
    pub(crate) fn moving(&self) -> bool {
        self.moving.is_some()
    }

    /// Кнопку мыши отпустили: окошко больше не тянут. `true` - тянули.
    pub(crate) fn stop_moving(&mut self) -> bool {
        self.moving.take().is_some()
    }

    /// Сдвиг окошка от места посреди.
    pub(crate) fn dialog_shift(&self) -> (f32, f32) {
        self.dialog_shift
    }

    /// Окошко нарисовано со сдвигом `shift`, подправленным под окно; окошка нет - сдвиг пропадает.
    pub(crate) fn dialog_drawn(&mut self, shift: (f32, f32)) {
        self.dialog_shift = shift;
    }
}

impl crate::app::Component for Chrome {
    const PART: crate::app::Part = crate::app::Part::Chrome;
    type Msg = ChromeMsg;
    type Answer = PopupAnswer;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        match msg {
            ChromeMsg::Ask {
                question: Question::Unsaved(paths),
                focus,
                asker,
            } => {
                if self.menu.is_some() {
                    // мост: Т19а
                    fx.legacy("меню", |app| app.close_menu());
                }
                if let Some(Modal {
                    kind:
                        Kind::Unsaved {
                            asker: Some(asked), ..
                        },
                    ..
                }) = self.modal.take()
                {
                    fx.answer(asked, PopupAnswer::Dismissed);
                }
                let files = paths.into_iter().map(|path| (path, true)).collect();
                let asker = Some(asker);
                let kind = Kind::Unsaved {
                    exit: false,
                    files,
                    asker,
                };
                self.modal = Some(Modal { kind, focus });
                fx.redraw();
            }
        }
    }

    /// Окошко сброшенного спросившего снимается без ответа.
    fn on_fact(
        &mut self,
        fact: &crate::app::Fact,
        _: &mut crate::app::Cx,
        fx: &mut crate::app::Fx<Self>,
    ) {
        let crate::app::Fact::Reset(part) = fact else {
            return;
        };
        if let Some(Modal {
            kind: Kind::Unsaved {
                asker: Some(asker), ..
            },
            ..
        }) = &self.modal
            && asker.is_from(*part)
        {
            self.modal = None;
            fx.redraw();
        }
    }

    fn layers(&self) -> crate::app::Layers {
        use crate::app::{Layer, Layers};
        let mut layers = Layers::default();
        let on = |layers: Layers, on: bool, layer| if on { layers.with(layer) } else { layers };
        if let Some(menu) = &self.menu {
            layers = on(layers, menu.completing(), Layer::Completion);
            layers = on(layers, !menu.completing(), Layer::Menu);
        }
        layers = on(layers, self.modal.is_some(), Layer::Modal);
        layers = on(layers, self.setup.shown.is_some(), Layer::Setup);
        if self.keys_shown() && self.modal.is_none() {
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

    /// Окошки, меню и экран настроек закрываются.
    fn reset_after_panic(&mut self) {
        (self.menu, self.modal, self.opener, self.moving) = (None, None, None, None);
        self.dialog_shift = (0.0, 0.0);
        self.setup.shown = None;
        self.setup.keys.leave();
    }
}
