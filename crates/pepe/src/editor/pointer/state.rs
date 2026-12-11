//! Состояние мыши: где указатель и над чем, что тянут, прошлые нажатия, клавиши-модификаторы.

use crate::app::ask::Never;
use std::time::Instant;

use pepe_core::Cursor;
use winit::{dpi::PhysicalPosition, keyboard::ModifiersState, window::CursorIcon};

use crate::editor::pointer::Clicks;
use crate::paint::{self, Zone};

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
    /// Левая кнопка мыши зажата после нажатия в тексте.
    pub(super) dragging: bool,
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
    pub(super) clicks: Clicks<Cursor>,
    /// Нажатия в заголовке окна: второе подряд разворачивает окно.
    pub(super) title_clicks: Clicks<()>,
    /// Нажатия на границе панели файлов или панелей редактора: двойное возвращает ширину по
    /// умолчанию.
    pub(super) grip_clicks: Clicks<Zone>,
    pub(super) modifiers: ModifiersState,
    /// Поле ввода, в котором тянут выделение, и нажатия в нём: второе подряд в то же место
    /// выделяет слово.
    pub(super) input_drag: Option<usize>,
    pub(super) input_clicks: Clicks<usize>,
    /// Когда нужен кадр с подсказкой под указателем, ждущей своей задержки.
    pub(super) tip_due: Option<Instant>,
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
            dragging: false,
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
            modifiers: ModifiersState::empty(),
            input_drag: None,
            input_clicks: Clicks::default(),
            tip_due: None,
        }
    }
}

impl Mouse {
    /// Нажимаемое место под указателем.
    pub(crate) fn hovered_target(&self) -> paint::Target {
        self.hot
    }

    pub(crate) fn modifiers(&self) -> ModifiersState {
        self.modifiers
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
        self.dragging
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

    /// Клавиши-модификаторы сменились.
    pub(crate) fn modifiers_changed(&mut self, modifiers: ModifiersState) {
        self.modifiers = modifiers;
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
    fn stop_dragging(&mut self) {
        self.dragging = false;
    }

    /// Показан другой файл: протяжка выделения и ползунка кончаются, нажатия - с первого.
    pub(crate) fn reset_for_shown_file(&mut self) {
        (self.dragging, self.grabbed) = (false, None);
        self.clicks.reset();
    }

    /// Следующее нажатие в тексте считается первым.
    pub(crate) fn forget_clicks(&mut self) {
        self.clicks.reset();
    }

    /// Указатель встал на полосу прокрутки или ушёл с неё; `true` - это перемена.
    pub(crate) fn hover_bar(&mut self, hovered: bool) -> bool {
        std::mem::replace(&mut self.hovered, hovered) != hovered
    }

    /// Нажатие в поле ввода `id` в точку `at`: которое оно подряд; одиночное начинает протяжку
    /// выделения в поле.
    pub(crate) fn input_press(&mut self, id: usize, at: usize) -> usize {
        let count = self.input_clicks.press(Instant::now(), at);
        self.input_drag = (count == 1).then_some(id);

        count
    }

    /// Поле ввода, в котором тянут выделение.
    pub(crate) fn input_drag(&self) -> Option<usize> {
        self.input_drag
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
    /// Вкладка под указателем.
    pub(crate) fn tab_under(&self) -> Option<usize> {
        self.tab_hit().map(|(index, _)| index)
    }
    /// Стоит ли указатель на полосе прокрутки или отметке на ней.
    pub(crate) fn over_bar(&self) -> bool {
        matches!(self.hot, paint::Target::Scrollbar | paint::Target::Mark(_))
    }
}

/// Имя срока в трассе.
const TIP_DEADLINE: &str = "подсказка под указателем";

impl crate::app::Component for Mouse {
    const PART: crate::app::Part = crate::app::Part::Mouse;
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {
        msg.never()
    }

    /// Курсор показанного текста сменили набор или команда: начатая протяжка текста прервана -
    /// продолженная, она выделила бы не то, что тянули.
    fn on_fact(
        &mut self,
        fact: &crate::app::Fact,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
        use crate::editor::texts::msg::CaretCause;
        // Клавиша между нажатиями мыши рвёт счёт нажатий подряд.
        if let crate::app::Fact::Acted {
            input: crate::app::InputKind::Key,
        } = fact
        {
            self.forget_clicks();
        }
        if let crate::app::Fact::Caret(caret) = fact
            && matches!(caret.cause, CaretCause::Typed(_) | CaretCause::Command)
        {
            self.stop_dragging();
        }
    }

    /// Нажатую вкладку тянут: Esc отменяет протяжку.
    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default().when(self.tab.is_some(), crate::app::Layer::Drag)
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    /// Кадр с подсказкой под указателем, ждущей своей задержки.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.tip_due.map(|at| (at, TIP_DEADLINE))
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        self.tip_due = None;
        fx.redraw();
    }

    /// Протяжки и нажатия подряд забываются: указатель ничего не тянет.
    fn reset_after_panic(&mut self) {
        *self = Mouse {
            window: self.window,
            at: self.at,
            zone: self.zone,
            icon: self.icon,
            modifiers: self.modifiers,
            ..Mouse::default()
        };
    }
}
