//! Состояние мыши: где указатель и над чем, что тянут, прошлые нажатия, клавиши-модификаторы.

use std::time::Instant;

use pepe_core::Cursor;
use pepe_ui::keys::Mods;
use winit::{dpi::PhysicalPosition, window::CursorIcon};

use crate::app::Place;
use crate::chrome::setup::toggle_buttons::{OpenOverlay, Source};
use crate::editor::pointer::Clicks;
use crate::paint::{self, Zone};

/// Протяжка, которую начало нажатие: выделение в тексте, в предпросмотре поиска по проекту, в
/// поле ввода `id` (`setup` - поле поиска вкладки "Клавиши" экрана настроек).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Drag {
    Text,
    Peek,
    Field { id: usize, setup: bool },
}

/// Мышь: где указатель, над чем, что тянут и прошлые нажатия.
#[derive(Debug)]
pub(crate) struct Mouse {
    /// Указатель мыши в пикселях от левого верхнего угла окна.
    pub(super) window: PhysicalPosition<f64>,
    /// Он же от левого верхнего угла редактора.
    pub(super) at: PhysicalPosition<f64>,
    pub(super) zone: Zone,
    /// Вид указателя, выставленный окну.
    pub(super) icon: CursorIcon,
    /// Нажимаемое место под указателем, подсвеченное, и нужна ли над ним рука-указатель.
    pub(super) hot: paint::Target,
    /// Вид указателя над местом под ним по карте кадра и подсказка этого места.
    pub(super) aimed: CursorIcon,
    pub(super) tip: Option<paint::Tip>,
    /// Протяжка, начатая нажатием левой кнопки.
    pub(super) drag: Option<Drag>,
    /// Время прошлого шага автопрокрутки при протяжке; `None`, пока она не идёт.
    pub(super) dragged: Option<Instant>,
    /// Ползунок взят мышью на столько пикселей ниже своего верха.
    pub(super) grabbed: Option<f64>,
    /// Указатель стоит на полосе прокрутки.
    pub(super) hovered: bool,
    /// Границу панели тянут мышью.
    pub(super) resizing: bool,
    /// Тянут границу предпросмотра Markdown.
    pub(super) sizing: bool,
    /// Тянут границу колонки авторов строк.
    pub(super) blame_sizing: bool,
    /// Тянут границу между панелями редактора.
    pub(super) pane_sizing: bool,
    /// Нажатая вкладка, которую можно протянуть: место нажатия и левый верх вкладки в окне.
    pub(super) tab: Option<((f64, f64), (f32, f32))>,
    /// Путь колеса с Ctrl и щипка, ещё не набравший на пункт кегля.
    pub(super) zoom_drag: f64,
    pub(super) pinch: f64,
    /// Картинку тянут мышью: прошлое место указателя.
    pub(super) panning: Option<(f64, f64)>,
    /// Нажатия подряд в одно место текста.
    pub(super) clicks: Clicks<(Place, Cursor)>,
    /// Нажатия в заголовке окна: второе подряд разворачивает окно.
    pub(super) title_clicks: Clicks<()>,
    /// Нажатия на границе панели файлов или панелей редактора: двойное возвращает ширину по
    /// умолчанию.
    pub(super) grip_clicks: Clicks<Zone>,
    /// Зажатые модификаторы (`Fact::Modifiers`).
    pub(super) mods: Mods,
    /// Нажатия подряд в одно место поля ввода: второе выделяет слово, третье - всё.
    pub(super) input_clicks: Clicks<usize>,
    /// Когда нужен кадр с подсказкой под указателем, ждущей своей задержки.
    pub(super) tip_due: Option<Instant>,
    /// Нажимаемое место, открывшее то, что открыто сейчас: повторное нажатие закрывает.
    pub(crate) opener: Option<(Source, OpenOverlay)>,
}

impl Default for Mouse {
    fn default() -> Self {
        Self {
            window: PhysicalPosition::default(),
            at: PhysicalPosition::default(),
            zone: Zone::Pane,
            icon: CursorIcon::Text,
            hot: paint::Target::Nothing,
            aimed: CursorIcon::Default,
            tip: None,
            drag: None,
            dragged: None,
            grabbed: None,
            hovered: false,
            resizing: false,
            sizing: false,
            blame_sizing: false,
            pane_sizing: false,
            tab: None,
            zoom_drag: 0.0,
            pinch: 0.0,
            panning: None,
            clicks: Clicks::default(),
            title_clicks: Clicks::default(),
            grip_clicks: Clicks::default(),
            mods: Mods::NONE,
            input_clicks: Clicks::default(),
            tip_due: None,
            opener: None,
        }
    }
}

impl Mouse {
    /// Нажимаемое место под указателем.
    pub(crate) fn hovered_target(&self) -> paint::Target {
        self.hot
    }

    /// Зажатые модификаторы.
    pub(crate) fn mods(&self) -> Mods {
        self.mods
    }

    /// Указатель в пикселях от левого верхнего угла окна.
    pub(crate) fn window(&self) -> PhysicalPosition<f64> {
        self.window
    }

    /// Указатель в пикселях от левого верхнего угла редактора.
    pub(crate) fn at(&self) -> PhysicalPosition<f64> {
        self.at
    }

    /// Часть окна под указателем.
    pub(crate) fn zone(&self) -> Zone {
        self.zone
    }

    /// Подсказка места под указателем.
    pub(crate) fn tip(&self) -> Option<&paint::Tip> {
        self.tip.as_ref()
    }

    /// Левая кнопка зажата после нажатия в тексте.
    pub(crate) fn dragging(&self) -> bool {
        self.drag == Some(Drag::Text)
    }

    /// Левая кнопка зажата после нажатия в предпросмотре поиска по проекту.
    pub(crate) fn peek_dragged(&self) -> bool {
        self.drag == Some(Drag::Peek)
    }

    /// Указатель стоит на полосе прокрутки.
    pub(crate) fn hovered(&self) -> bool {
        self.hovered
    }

    /// Ползунок взят мышью на столько пикселей ниже своего верха.
    pub(crate) fn thumb_grab_offset(&self) -> Option<f64> {
        self.grabbed
    }

    /// Тянут границу панели файлов.
    pub(crate) fn resizing(&self) -> bool {
        self.resizing
    }

    /// Тянут границу предпросмотра справа.
    pub(crate) fn sizing(&self) -> bool {
        self.sizing
    }

    /// Тянут границу колонки авторов строк.
    pub(crate) fn blame_sizing(&self) -> bool {
        self.blame_sizing
    }

    /// Тянут границу между панелями редактора.
    pub(crate) fn pane_sizing(&self) -> bool {
        self.pane_sizing
    }

    /// Указатель двинулся в точку `window` окна.
    pub(crate) fn moved_to(&mut self, window: PhysicalPosition<f64>) {
        self.window = window;
    }

    /// Под указателем больше ничего нет; `true` - там было нажимаемое место, оно гаснет.
    pub(crate) fn forget_hot(&mut self) -> bool {
        if self.hot == paint::Target::Nothing {
            return false;
        }
        (self.zone, self.hot) = (Zone::Pane, paint::Target::Nothing);

        true
    }

    /// Текст под указателем сменился: протяжка выделения кончается.
    pub(super) fn stop_dragging(&mut self) {
        if matches!(self.drag, Some(Drag::Text | Drag::Peek)) {
            self.drag = None;
        }
    }

    /// Показан другой файл: протяжка выделения и ползунка кончаются, нажатия - с первого,
    /// полоса прокрутки видна, если указатель на ней.
    pub(super) fn shown_changed(&mut self) {
        self.stop_dragging();
        self.grabbed = None;
        self.clicks.reset();
        self.hovered = self.over_bar();
    }

    /// Указатель встал на полосу прокрутки или ушёл с неё; `true` - это перемена.
    pub(crate) fn hover_bar(&mut self, hovered: bool) -> bool {
        std::mem::replace(&mut self.hovered, hovered) != hovered
    }

    /// Картинку взяли мышью в нынешней точке указателя.
    pub(crate) fn start_panning(&mut self) {
        self.panning = Some((self.at.x, self.at.y));
    }

    /// Кадр с подсказкой под указателем нужен к `due`.
    pub(crate) fn tip_due_by(&mut self, due: Option<Instant>) {
        self.tip_due = due;
    }

    #[cfg(test)]
    pub(crate) fn set_hot(&mut self, hot: paint::Target) {
        self.hot = hot;
    }

    #[cfg(test)]
    pub(crate) fn set_zone(&mut self, zone: Zone) {
        self.zone = zone;
    }
    /// Вкладка под указателем в полосе вкладок своей или другой панели: номер в общем ряду и
    /// стоит ли указатель на её знаке закрытия.
    pub(crate) fn tab_hit(&self) -> Option<(usize, bool)> {
        match self.hovered_target() {
            paint::Target::Tab(index, close) => Some((index, close)),
            _ => None,
        }
    }
    /// Стоит ли указатель на полосе прокрутки или отметке на ней.
    pub(crate) fn over_bar(&self) -> bool {
        matches!(self.hot, paint::Target::Scrollbar | paint::Target::Mark(_))
    }
}
