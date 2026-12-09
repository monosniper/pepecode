//! Мышь: клик, протяжка выделения с автопрокруткой, колесо и тачпад, полоса прокрутки, края
//! окна.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use pepe_core::{Command, Cursor};
use winit::{
    dpi::PhysicalPosition,
    event::{MouseScrollDelta, TouchPhase},
    event_loop::ActiveEventLoop,
    keyboard::ModifiersState,
    window::{CursorIcon, ResizeDirection},
};

use crate::editor::scroll::wheel_of;
use crate::{
    app::App,
    editor::{
        commands::Follow,
        layout::layout,
        layout::{pane, scale, text_height},
    },
    lsp::language_servers::Places,
};
use crate::{
    editor::scroll::{TOUCHPAD_SPEED, WHEEL_LINES, Wheel},
    paint::{self, Zone},
};

/// Наибольший учитываемый интервал между кадрами автопрокрутки, в секундах.
const DRAG_STEP: f64 = 0.05;
/// Наибольшее время между нажатиями двойного клика.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// Нажатия подряд в одно место `T`: второе - двойное, третье - тройное.
pub(crate) struct Clicks<T> {
    last: Option<(Instant, T)>,
    count: usize,
}

impl<T> Default for Clicks<T> {
    fn default() -> Self {
        Self {
            last: None,
            count: 0,
        }
    }
}

impl<T: PartialEq> Clicks<T> {
    /// Нажатие в место `place` в момент `now`: которое оно подряд в это место.
    pub(crate) fn press(&mut self, now: Instant, place: T) -> usize {
        let again =
            (self.last.as_ref()).is_some_and(|(at, was)| *was == place && now - *at < DOUBLE_CLICK);
        self.count = if again { self.count + 1 } else { 1 };
        self.last = Some((now, place));

        self.count
    }

    /// Следующее нажатие считается первым.
    pub(crate) fn reset(&mut self) {
        self.last = None;
    }
}

/// Путь колеса или пальцев в строках на один пункт кегля.
const ZOOM_LINES: f64 = 3.0;
/// Доля щипка на один пункт кегля.
const PINCH_STEP: f64 = 0.08;

/// Кому достаётся колесо.
#[derive(Clone, Copy, Debug, PartialEq)]
enum WheelTarget {
    /// Список окошка поиска по проекту.
    Grep,
    /// Длинный всплывающий список.
    Menu,
    /// Список найденного в окошке: поиск файла, ветки.
    Hits,
    Panel,
    Tabs,
    /// Масштаб картинки вокруг указателя.
    Picture,
    /// Список файлов архива.
    Archive,
    /// Страницы PDF.
    Pdf,
    /// Колонка раздела настроек.
    Setup,
    Text,
    Nothing,
}

impl App {
    /// Показанная вкладка панели под указателем: над другой панелью - её, иначе - вкладка с
    /// клавишами. Колесо листает её, клавиши и курсор остаются в своей панели.
    pub(crate) fn pane_under(&self) -> usize {
        match self.mouse.zone {
            Zone::Other => self.panes.shown_other().unwrap_or(self.active),
            _ => self.active,
        }
    }

    /// Доезды прокрутки листают вкладку другой панели `rolled` (`None` - вкладку с клавишами);
    /// доезд, начатый в другой вкладке, прерывается.
    pub(crate) fn aim_glides(&mut self, rolled: Option<usize>) {
        if self.rolled != rolled {
            self.scroller.stop();
            self.sideways.stop();
            self.rolled = rolled;
        }
    }

    /// Кому достаётся колесо. Над предпросмотром окошка поиска по проекту оно листает
    /// редактор, как обычно: показанная вкладка - это и есть предпросмотр.
    fn wheel_target(&mut self) -> WheelTarget {
        // Окошки посреди редактора листаются и над своей поверхностью, и над редактором вокруг.
        let pane = matches!(self.mouse.zone, Zone::Pane | Zone::Float);
        let long_menu =
            (self.menu.as_ref()).is_some_and(|menu| menu.count() > crate::chrome::menu::FEW);
        let zone = self.mouse.zone;
        let view = (self.tabs.get(self.pane_under()))
            .and_then(|editor| self.views.get(editor.buffer().path()));
        let picture = view.is_some_and(|view| view.as_picture().is_some());
        let archive = view.is_some_and(|view| view.as_archive().is_some());
        let pdf = view.is_some_and(|view| view.as_pdf().is_some());
        // Ряды вкладок другой панели держат её показанную вкладку на виду и не листаются.
        let other_tabs = zone == Zone::Other && self.over_other_tabs();
        match zone {
            // Модалка настроек листается и над затемнением.
            _ if self.setup.shown.is_some() => WheelTarget::Setup,
            _ if self.grepping() && pane && !self.over_peek() => WheelTarget::Grep,
            _ if long_menu && self.over_menu() => WheelTarget::Menu,
            _ if self.listing_modal() && pane => WheelTarget::Hits,
            Zone::Panel => WheelTarget::Panel,
            Zone::Tabs => WheelTarget::Tabs,
            Zone::Other if other_tabs => WheelTarget::Nothing,
            Zone::Bar | Zone::Rail => WheelTarget::Nothing,
            Zone::Float if self.branch_popup() => WheelTarget::Hits,
            _ if self.is_welcome() => WheelTarget::Nothing,
            Zone::Pane if picture => WheelTarget::Picture,
            // Над SVG в предпросмотре колесо - его масштаб.
            Zone::Aside if self.picture_zoom().is_some() => WheelTarget::Picture,
            // Масштаб картинки - у панели с клавишами.
            Zone::Other if picture => WheelTarget::Nothing,
            Zone::Pane | Zone::Other if archive => WheelTarget::Archive,
            Zone::Pane | Zone::Other if pdf => WheelTarget::Pdf,
            _ => WheelTarget::Text,
        }
    }

    /// Указатель над рядами вкладок другой панели.
    fn over_other_tabs(&self) -> bool {
        let Some(tabs) = (self.surface.as_ref())
            .and_then(|surface| crate::editor::layout::other_layout(surface.window(), self.split))
            .map(|parts| parts.tabs)
        else {
            return false;
        };
        let (x, y) = (self.mouse.window.x, self.mouse.window.y);

        (tabs.left as f64..(tabs.left + tabs.width) as f64).contains(&x)
            && (tabs.top as f64..(tabs.top + tabs.height) as f64).contains(&y)
    }

    /// Колесо мыши или жест тачпада.
    pub(crate) fn wheel_event(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        let target = self.wheel_target();
        // Ctrl+колесо над текстом - размер кода, как в IDEA; над картинкой и PDF - их масштаб.
        if self.mouse.modifiers.control_key() && target == WheelTarget::Text {
            let lines = match self.wheel(delta, phase) {
                Wheel::Push(lines) => lines.signum() * ZOOM_LINES,
                Wheel::Drag(lines) => lines,
                Wheel::Release => {
                    self.mouse.zoom_drag = 0.0;
                    return;
                }
            };
            self.mouse.zoom_drag += lines;
            let steps = (self.mouse.zoom_drag / ZOOM_LINES).trunc();
            self.mouse.zoom_drag -= steps * ZOOM_LINES;
            if steps != 0.0 {
                // Колесо от себя (вверх) - крупнее.
                self.zoom_code(Some(-steps as i32));
            }
            return;
        }
        match target {
            WheelTarget::Grep => {
                let wheel = self.wheel(delta, phase);
                let (count, page) = (self.find.grep.entries().len(), self.finder_page());
                if self
                    .find
                    .grep
                    .scroll
                    .wheel(wheel, Instant::now(), count, page)
                {
                    self.redraw();
                }
            }
            WheelTarget::Menu => {
                let wheel = self.wheel(delta, phase);
                if let Some(menu) = &mut self.menu
                    && menu.scroll.wheel(
                        wheel,
                        Instant::now(),
                        menu.count(),
                        crate::chrome::menu::FEW,
                    )
                {
                    self.redraw();
                }
            }
            WheelTarget::Hits => {
                let wheel = self.wheel(delta, phase);
                let (count, page) = (self.find.hits.len(), self.hits_page());
                if self
                    .find
                    .hits_scroll
                    .wheel(wheel, Instant::now(), count, page)
                {
                    self.redraw();
                }
            }
            WheelTarget::Panel => self.roll(delta, phase),
            WheelTarget::Tabs => self.roll_tabs(delta, phase),
            WheelTarget::Picture => {
                if let Wheel::Push(lines) | Wheel::Drag(lines) = self.wheel(delta, phase) {
                    self.zoom_wheel(lines);
                }
            }
            WheelTarget::Archive => {
                let wheel = self.wheel(delta, phase);
                if self.archive_wheel(self.pane_under(), wheel) {
                    self.redraw();
                }
            }
            WheelTarget::Pdf => {
                let tab = self.pane_under();
                let (wheel, part) = (self.wheel(delta, phase), self.pdf_part_under(tab));
                if self.pdf_scroll(tab, part, wheel) {
                    self.redraw();
                }
            }
            WheelTarget::Text => self.wheel_text(delta, phase),
            WheelTarget::Setup => {
                let wheel = self.wheel(delta, phase).times(self.line_px());
                self.setup_wheel(wheel);
            }
            WheelTarget::Nothing => {}
        }
    }

    /// Колесо над текстом панели под указателем: прокрутка по вертикали и по горизонтали.
    fn wheel_text(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        // Текст сдвинется под указателем: подсказка о слове уже не о том.
        self.hide_info();
        let tab = self.pane_under();
        if tab >= self.tabs.len() {
            return;
        }
        self.aim_glides(Some(tab).filter(|&tab| tab != self.active));
        let now = Instant::now();
        let sideways = self.mouse.modifiers.shift_key();
        match delta {
            // Колесо вбок двигает по горизонтали; с Shift туда же идёт и обычное колесо.
            MouseScrollDelta::LineDelta(across, along) => {
                let (across, along) = if sideways {
                    (across + along, 0.0)
                } else {
                    (across, along)
                };
                if along != 0.0 {
                    self.scroller.push(-f64::from(along) * WHEEL_LINES, now);
                    self.redraw();
                }
                if across != 0.0 {
                    self.sideways.push(-f64::from(across) * WHEEL_LINES, now);
                    self.redraw();
                }
            }
            // Жест идёт по той оси, по которой пальцы сдвинулись дальше.
            MouseScrollDelta::PixelDelta(pixels)
                if phase != TouchPhase::Ended && pixels.x.abs() > pixels.y.abs() =>
            {
                let Some((_, scale)) = self.sheet(tab) else {
                    return;
                };
                let cell = f64::from(self.painter.cell_width(scale));
                self.sideways.stop();
                if self.slide(tab, -pixels.x * TOUCHPAD_SPEED / cell) {
                    self.redraw();
                }
            }
            MouseScrollDelta::PixelDelta(_) => {
                let Some((_, scale)) = self.sheet(tab) else {
                    return;
                };
                let wheel = wheel_of(delta, phase, paint::line_height(scale) as f64);
                let editor = &mut self.tabs[tab];
                let scroll = |lines| editor.apply(Command::Scroll(lines));
                if self.scroller.feed(wheel, now, scroll) {
                    self.redraw();
                }
            }
        }
    }

    /// Щипок тачпада над текстом меняет кегль, как Ctrl+колесо.
    pub(crate) fn pinch(&mut self, delta: f64, phase: TouchPhase) {
        if phase != TouchPhase::Moved {
            self.mouse.pinch = 0.0;
            return;
        }
        if self.wheel_target() != WheelTarget::Text {
            return;
        }
        self.mouse.pinch += delta;
        let steps = (self.mouse.pinch / PINCH_STEP).trunc();
        self.mouse.pinch -= steps * PINCH_STEP;
        if steps != 0.0 {
            self.zoom_code(Some(steps as i32));
        }
    }

    /// Нажатие левой кнопки: срабатывает элемент под указателем по карте кадра.
    pub(crate) fn left_press(&mut self, event_loop: &ActiveEventLoop) {
        // Поле имени в дереве закрывается нажатием мимо, и оно срабатывает как обычное.
        if self.find.asking(&[
            crate::search::prompt::Ask::Create,
            crate::search::prompt::Ask::Rename,
        ]) && !matches!(self.mouse.hot, paint::Target::Field(_))
        {
            self.dismiss();
        }
        // Окошки и списки забирают нажатия на себе. Окошко поиска по проекту и всплывающий
        // список закрываются нажатием мимо, и оно срабатывает как обычное.
        if self.input_click()
            || self.branch_click()
            || (self.grepping() && self.grep_click())
            || self.findbar_click()
            || self.list_click()
            || self.bar_click()
            || self.archive_click()
            || self.thumb_click()
            || self.picture_press()
            || (self.menu.is_some() && self.menu_click())
        {
            return;
        }
        match self.mouse.hot {
            paint::Target::Link(index) => return self.open_link(index),
            paint::Target::Modal(spot) => return self.modal_click(spot, event_loop),
            paint::Target::Notice => return self.open_log(),
            _ => {}
        }
        match self.mouse.zone {
            Zone::Edge(direction) => return self.resize_window(direction),
            // Предпросмотр нажатий не принимает: его правят в тексте слева.
            Zone::Aside | Zone::Bar | Zone::Status | Zone::Float => return,
            Zone::AsideGrip => return self.mouse.sizing = true,
            Zone::BlameGrip => return self.mouse.blame_sizing = true,
            Zone::Title => {
                let button = match self.mouse.hot {
                    paint::Target::Title(button) => Some(button),
                    _ => None,
                };
                return self.title_press(button, event_loop);
            }
            // Двойное нажатие на границе возвращает панели ширину по умолчанию.
            Zone::Grip if self.mouse.grip_clicks.press(Instant::now(), Zone::Grip) > 1 => {
                self.split.panel = crate::app::PANEL_WIDTH;
                return self.redraw();
            }
            Zone::Grip => return self.mouse.resizing = true,
            // Двойное нажатие на границе между панелями делит место поровну.
            Zone::PaneGrip if self.mouse.grip_clicks.press(Instant::now(), Zone::PaneGrip) > 1 => {
                self.panes.share = 0.5;
                return self.redraw();
            }
            Zone::PaneGrip => {
                self.mouse.pane_sizing = true;
                return self.redraw();
            }
            // Нажатие в другой панели отдаёт ей клавиши и срабатывает уже в ней.
            Zone::Other => {
                self.refocus(event_loop);
                if self.mouse.zone == Zone::Other {
                    return;
                }
                return self.left_press(event_loop);
            }
            Zone::Panel | Zone::Rail => return self.pick(),
            Zone::Tabs => return self.tab(),
            Zone::Pane if self.setup.shown.is_some() => return self.setup_click(),
            Zone::Pane if self.is_welcome() => return self.greet_click(),
            Zone::Pane if let paint::Target::Empty(item) = self.mouse.hot => {
                return self.empty_click(item);
            }
            Zone::Pane => self.focus(false),
        }
        if self.mark_click() {
            return;
        }
        if self.over_bar() {
            self.hover(true);
            self.mouse.clicks.reset();
            self.grab();
        } else {
            self.mouse.dragging = self.click();
        }
    }

    /// Клавиши переходят к другой панели; кадр рисуется сразу, чтобы карта попаданий и место
    /// под указателем были уже о ней.
    pub(crate) fn refocus(&mut self, event_loop: &ActiveEventLoop) {
        self.focus_pane(None);
        let result = self.draw();
        self.fail_on(result, event_loop);
        self.point();
    }

    /// Отпускание левой кнопки: кончаются все жесты. Отпускание над предпросмотром тоже
    /// заканчивает протяжку выделения и ползунка.
    pub(crate) fn left_release(&mut self) {
        if self.mouse.panning.take().is_some() | self.mouse.moving.take().is_some() {
            self.aim();
        }
        self.mouse.input_drag = None;
        self.peek_release();
        (self.mouse.sizing, self.mouse.resizing, self.mouse.dragging) = (false, false, false);
        self.mouse.blame_sizing = false;
        self.drop_dragged_tab();
        self.drop_tree();
        if std::mem::take(&mut self.mouse.pane_sizing) {
            self.redraw();
        }
        if self.mouse.grabbed.take().is_some() {
            self.hover(self.over_bar());
            self.aim();
        }
    }

    /// Нажатие у края окна: композитор меняет размер окна, пока кнопка зажата.
    pub(crate) fn resize_window(&mut self, direction: ResizeDirection) {
        if let Some(surface) = &self.surface
            && let Err(error) = surface.window().drag_resize_window(direction)
        {
            log!("размер окна не меняется: {error}");
        }
    }

    /// Нажатие в заголовке: кнопка окна срабатывает; двойное нажатие разворачивает окно или
    /// возвращает прежний размер, одиночное начинает перенос окна.
    pub(crate) fn title_press(
        &mut self,
        button: Option<paint::Button>,
        event_loop: &ActiveEventLoop,
    ) {
        let Some(surface) = &self.surface else {
            return;
        };
        let window = surface.window();
        let now = Instant::now();
        let double = self.mouse.title_clicks.press(now, ()) > 1;
        match button {
            Some(paint::Button::Project) => return self.project_menu(),
            Some(paint::Button::Branch) => return self.ask(crate::search::prompt::Ask::Checkout),
            Some(paint::Button::Minimize) => window.set_minimized(true),
            Some(paint::Button::Maximize) => window.set_maximized(!window.is_maximized()),
            Some(paint::Button::Close) => {
                let next = self.guard.close(self.is_dirty());
                self.follow(next, event_loop);
            }
            None if double => {
                self.mouse.title_clicks.reset();
                window.set_maximized(!window.is_maximized());
            }
            None => {
                if let Err(error) = window.drag_window() {
                    log!("окно не переносится: {error}");
                }
            }
        }
        self.redraw();
    }

    /// Стоит ли указатель на полосе прокрутки или отметке на ней.
    pub(crate) fn over_bar(&self) -> bool {
        matches!(
            self.mouse.hot,
            paint::Target::Scrollbar | paint::Target::Mark(_)
        )
    }

    /// Указатель встал на полосу прокрутки или сошёл с неё: она видна, пока он на ней.
    pub(crate) fn hover(&mut self, hovered: bool) {
        if std::mem::replace(&mut self.mouse.hovered, hovered) != hovered
            && let Some(surface) = &self.surface
        {
            self.scrolled = Some(Instant::now());
            surface.window().request_redraw();
        }
    }

    /// Часть окна, элемент под указателем, его вид, подсказка и место указателя относительно
    /// редактора: по карте прошлого кадра, заново после движения мыши и после кадра.
    pub(crate) fn point(&mut self) {
        let Some(surface) = &self.surface else {
            return;
        };
        let window = surface.window();
        let layout = layout(window, self.split);
        let at = (self.mouse.window.x, self.mouse.window.y);
        let hits = self.painter.hits();
        let zone = hits.zone(at).unwrap_or(Zone::Pane);
        let paint::Aim {
            hot,
            lit,
            icon,
            tip,
        } = hits.aim(at);
        // Подсветка границ панелей следует за указателем.
        let grip = |zone| matches!(zone, Zone::Grip | Zone::PaneGrip);
        let old = std::mem::replace(&mut self.mouse.zone, zone);
        if old != zone && (grip(old) || grip(zone)) {
            window.request_redraw();
        }
        self.mouse.at = PhysicalPosition::new(
            at.0 - layout.pane.left as f64,
            at.1 - layout.pane.top as f64,
        );
        (self.mouse.aimed, self.mouse.tip) = (icon, tip);
        if std::mem::replace(&mut self.mouse.hot, hot) != hot {
            self.painter
                .hover(if lit { hot } else { paint::Target::Nothing });
            self.redraw();
        }
    }

    /// Вид указателя - вид места под ним по карте кадра; посреди жеста он не меняется.
    pub(crate) fn aim(&mut self) {
        let grabbing = self.mouse.tab_drag.is_some_and(|drag| drag.moving)
            || self.mouse.moving.is_some()
            || self.tree_dragging();
        if grabbing
            && std::mem::replace(&mut self.mouse.icon, CursorIcon::Grabbing) != CursorIcon::Grabbing
            && let Some(surface) = &self.surface
        {
            surface.window().set_cursor(CursorIcon::Grabbing);
        }
        if grabbing
            || self.mouse.dragging
            || self.mouse.grabbed.is_some()
            || self.mouse.resizing
            || self.mouse.sizing
            || self.mouse.blame_sizing
            || self.mouse.pane_sizing
        {
            return;
        }
        let icon = match self.mouse.hot {
            // Картинку тянут ладонью: сжатой, пока кнопка зажата.
            _ if self.mouse.panning.is_some() => CursorIcon::Grabbing,
            // Над словом-ссылкой указатель - рука.
            paint::Target::Text if self.defs.link.is_some() => CursorIcon::Pointer,
            _ => self.mouse.aimed,
        };
        if std::mem::replace(&mut self.mouse.icon, icon) != icon
            && let Some(surface) = &self.surface
        {
            surface.window().set_cursor(icon);
        }
    }

    /// Нажатие на полосе прокрутки: ползунок берётся в месте нажатия, а нажатие мимо него
    /// ставит ползунок серединой под указатель.
    pub(crate) fn grab(&mut self) {
        let (Some((area, scale)), Some(editor)) = (self.pane_frame(), self.shown_tab()) else {
            return;
        };
        if let Some((top, length)) = paint::thumb(area.height, scale, editor) {
            let grip = self.mouse.at.y - top;
            let grip = if (0.0..length).contains(&grip) {
                grip
            } else {
                length / 2.0
            };
            self.mouse.grabbed = Some(grip);
            self.pull(grip);
        }
    }

    /// Ведёт за указателем ползунок, взятый на `grip` пикселей ниже своего верха.
    pub(crate) fn pull(&mut self, grip: f64) {
        let (Some(surface), Some(editor)) = (&self.surface, self.tabs.get_mut(self.active)) else {
            return;
        };
        let window = surface.window();
        // Доезд увёл бы ползунок из-под указателя.
        self.scroller.stop();
        let lines = paint::thumb_scroll(
            self.mouse.at.y - grip,
            pane(window, self.split).height,
            scale(window, self.split),
            editor,
        );
        if editor.apply(Command::Scroll(lines)) {
            window.request_redraw();
        }
    }

    /// Место в тексте под указателем мыши, стоящим на высоте `y`.
    pub(crate) fn pointed(&self, y: f64) -> Option<Cursor> {
        let (area, scale) = self.pane_frame()?;
        let at = (self.mouse.at.x, y);

        (self.painter).locate(at.0, at.1, area.height, scale, self.shown_tab()?)
    }

    /// Нажатие кнопки мыши: курсор под указатель, с Shift - с выделением; второе нажатие
    /// в то же место выделяет слово. Возвращает, начинается ли протяжка.
    pub(crate) fn click(&mut self) -> bool {
        if self.sign_click() {
            self.mouse.clicks.reset();

            return false;
        }
        let Some(cursor) = self.pointed(self.mouse.at.y) else {
            self.mouse.clicks.reset();

            return false;
        };
        // Нажатия подряд в одно место: второе выделяет слово, третье - строку.
        let clicks = self.mouse.clicks.press(Instant::now(), cursor);

        self.click_text(cursor, self.under_pointer(), clicks)
    }

    /// Нажатие `clicks`-е подряд в текст показанной вкладки - в редакторе и в предпросмотре
    /// поиска: в место `cursor` над буквой `letter`, с Shift - с выделением, второе выделяет
    /// слово, третье - строку; Ctrl+щелчок ведёт по ссылке или к определению. Возвращает,
    /// начинается ли протяжка.
    pub(crate) fn click_text(
        &mut self,
        cursor: Cursor,
        letter: Option<Cursor>,
        clicks: usize,
    ) -> bool {
        let double = clicks > 1;
        let select = self.mouse.modifiers.shift_key();
        match (double, letter) {
            (true, _) if clicks >= 3 => self.select_line(cursor.line),
            (true, Some(letter)) => {
                self.apply_silently(Command::SelectWord(letter), Follow::Reveal)
            }
            // Место клика уже на экране: подтягивание сдвинуло бы текст под указателем, и протяжка
            // тут же выделила бы соседний символ.
            _ => self.apply_silently(Command::Place { cursor, select }, Follow::Stay),
        }
        // Ctrl+щелчок: переход по тому, по чему щёлкнули; протяжки он не начинает.
        if self.mouse.modifiers.control_key() && !double && !self.opening() {
            // Из предпросмотра поиска файл открывается насовсем, окошко закрывается.
            if self.grepping()
                && let Some(path) = self.shown_path().map(Path::to_owned)
            {
                self.leave_grep(path, cursor, false);
            }
            self.follow_link();

            return false;
        }

        !double
    }

    /// Нажатие на знак у номера строки или на плашку свёрнутого: знак у метода, реализующего
    /// метод интерфейса, ведёт к этому методу; знак у интерфейса или его метода показывает
    /// реализации; знак свёртки и плашка сворачивают и разворачивают код. `true` - нажатие им.
    fn sign_click(&mut self) -> bool {
        let Some(editor) = self.shown_tab() else {
            return false;
        };
        let decor = self.signs(editor);
        let folded = |line| {
            let folds = editor.folds();
            let at = folds.binary_search_by_key(&line, |fold| fold.head).ok()?;

            Some((folds[at].head, folds[at].last))
        };
        let foldable = |line| {
            let at = (decor.foldable)
                .binary_search_by_key(&line, |fold| fold.0)
                .ok()?;

            decor.foldable.get(at).copied()
        };
        match self.mouse.hot {
            paint::Target::Sign(line) if decor.ups.binary_search(&line).is_ok() => {
                let parsed = self.known.get(editor.buffer().path());
                let target =
                    parsed.and_then(|parsed| parsed.ups.iter().find(|up| up.line == line).cloned());
                if let Some(up) = target {
                    self.go(up.file, Some(up.at));
                }
            }
            paint::Target::Sign(line) => {
                let at = decor.contracts.partition_point(|mark| mark.line < line);
                let Some(mark) = decor.contracts.get(at).filter(|mark| mark.line == line) else {
                    return false;
                };
                let cursor = Cursor {
                    line: mark.line,
                    column: mark.column,
                };
                self.apply_silently(
                    Command::Place {
                        cursor,
                        select: false,
                    },
                    Follow::Stay,
                );
                let scale = self.pane_frame().map_or(1.0, |(_, scale)| scale);
                let at = (self.mouse.at.x, self.mouse.at.y);
                let spot = (at.0, at.1 + paint::line_height(scale) as f64 / 2.0);
                self.define(Places::Implementation, Some(spot));
            }
            paint::Target::Fold(line) => {
                let Some((head, last)) = folded(line).or_else(|| foldable(line)) else {
                    return false;
                };
                self.apply_silently(Command::Fold(head, last), Follow::Stay);
            }
            paint::Target::Doc(line) => self.toggle_doc(line),
            paint::Target::Plate(line) => {
                let Some((head, last)) = folded(line) else {
                    return false;
                };
                self.apply_silently(Command::Fold(head, last), Follow::Stay);
            }
            _ => return false,
        }

        true
    }

    /// Выделяет строку `line` целиком; курсор встаёт в её конец.
    pub(crate) fn select_line(&mut self, line: usize) {
        let Some(editor) = self.shown_tab() else {
            return;
        };
        let end = Cursor {
            line,
            column: editor.buffer().line_len(line),
        };
        let start = Cursor { line, column: 0 };
        self.apply_silently(
            Command::Place {
                cursor: start,
                select: false,
            },
            Follow::Stay,
        );
        self.apply_silently(
            Command::Place {
                cursor: end,
                select: true,
            },
            Follow::Stay,
        );
    }

    /// Символ под указателем мыши.
    fn under_pointer(&self) -> Option<Cursor> {
        let ((area, scale), at) = (self.pane_frame()?, self.mouse.at);

        (self.painter).cell(at.x, at.y, area.height, scale, self.shown_tab()?)
    }

    /// Протяжка: выделение тянется до указателя; указатель за краем текста считается стоящим
    /// на крайней целой строке. Область просмотра не двигается, это дело `drag_scroll`.
    pub(crate) fn drag(&mut self) {
        let (Some(surface), true) = (&self.surface, self.mouse.dragging) else {
            return;
        };
        let y = self
            .mouse
            .at
            .y
            .clamp(0.0, text_height(surface.window(), self.split) - 1.0);
        if let (Some(cursor), Some(editor)) = (self.pointed(y), self.tabs.get_mut(self.active)) {
            let select = true;
            if editor.apply(Command::Place { cursor, select }) {
                self.blinked = Instant::now();
                surface.window().request_redraw();
            }
        }
    }

    /// Скорость автопрокрутки вниз, в строках в секунду, и вправо, в символах в секунду: не ноль,
    /// пока при протяжке указатель стоит за краем текста. Правым краем служит полоса прокрутки:
    /// в окне во весь экран указателю некуда уйти правее.
    pub(crate) fn drag_speed(&mut self) -> (f64, f64) {
        let (Some(surface), Some(editor), true) = (
            &self.surface,
            self.tabs.get(self.active),
            self.mouse.dragging,
        ) else {
            return (0.0, 0.0);
        };
        let window = surface.window();
        let scale = scale(window, self.split);
        let (width, at) = (pane(window, self.split).width, self.mouse.at);
        let cell = f64::from(self.painter.cell_width(scale));
        let numbers = width as f64 - self.painter.text_columns(width, scale, editor) * cell;
        let line_height = paint::line_height(scale) as f64;

        (
            drag_speed(at.y, 0.0, text_height(window, self.split), line_height),
            drag_speed(at.x, numbers, paint::bar_left(width, scale) as f64, cell),
        )
    }

    /// Шаг автопрокрутки: область просмотра едет в сторону указателя.
    /// Возвращает, нужен ли следующий кадр.
    pub(crate) fn drag_scroll(&mut self, now: Instant) -> bool {
        let (down, right) = self.drag_speed();
        let (Some(editor), true) = (self.tabs.get_mut(self.active), (down, right) != (0.0, 0.0))
        else {
            self.mouse.dragged = None;

            return false;
        };
        // Первый шаг только запоминает время: путь считается от него.
        let Some(before) = self.mouse.dragged.replace(now) else {
            return true;
        };
        let elapsed = (now - before).as_secs_f64().min(DRAG_STEP);
        let scrolled = editor.apply(Command::Scroll(down * elapsed));

        self.slide(self.active, right * elapsed) | scrolled
    }
}

/// Скорость автопрокрутки в строках или символах в секунду для указателя в точке `at` оси, вдоль
/// которой текст занимает отрезок от `from` до `to`, при строке или символе размером `unit`:
/// ноль внутри текста, за краем растёт с расстоянием до него.
pub(crate) fn drag_speed(at: f64, from: f64, to: f64, unit: f64) -> f64 {
    let over = if at < from {
        at - from
    } else {
        (at - to).max(0.0)
    };
    if over == 0.0 {
        return 0.0;
    }

    (10.0 + over.abs() / unit * 15.0).min(300.0).copysign(over)
}

/// Мышь: где указатель, над чем, что тянут и прошлые нажатия.
pub(crate) struct Mouse {
    /// Указатель мыши в пикселях от левого верхнего угла окна.
    pub(crate) window: PhysicalPosition<f64>,
    /// Он же от левого верхнего угла редактора.
    pub(crate) at: PhysicalPosition<f64>,
    pub(crate) zone: Zone,
    /// Вид указателя, выставленный окну.
    pub(crate) icon: CursorIcon,
    /// Нажимаемое место под указателем, подсвеченное, и нужна ли над ним рука-указатель.
    pub(crate) hot: paint::Target,
    /// Вид указателя над местом под ним по карте кадра и подсказка этого места.
    pub(crate) aimed: CursorIcon,
    pub(crate) tip: Option<paint::Tip>,
    /// Левая кнопка мыши зажата после нажатия в тексте.
    pub(crate) dragging: bool,
    /// Время прошлого шага автопрокрутки при протяжке; `None`, пока она не идёт.
    pub(crate) dragged: Option<Instant>,
    /// Ползунок взят мышью на столько пикселей ниже своего верха.
    pub(crate) grabbed: Option<f64>,
    /// Указатель стоит на полосе прокрутки.
    pub(crate) hovered: bool,
    /// Границу панели тянут мышью.
    pub(crate) resizing: bool,
    /// Тянут границу предпросмотра Markdown.
    pub(crate) sizing: bool,
    /// Тянут границу колонки авторов строк.
    pub(crate) blame_sizing: bool,
    /// Тянут границу между панелями редактора.
    pub(crate) pane_sizing: bool,
    /// Путь колеса с Ctrl и щипка, ещё не набравший на пункт кегля.
    pub(crate) zoom_drag: f64,
    pub(crate) pinch: f64,
    /// Картинку тянут мышью: прошлое место указателя.
    pub(crate) panning: Option<(f64, f64)>,
    /// Нажатия подряд в одно место текста.
    pub(crate) clicks: Clicks<Cursor>,
    /// Нажатия в заголовке окна: второе подряд разворачивает окно.
    pub(crate) title_clicks: Clicks<()>,
    /// Нажатия на границе панели файлов или панелей редактора: двойное возвращает ширину по
    /// умолчанию.
    pub(crate) grip_clicks: Clicks<Zone>,
    pub(crate) modifiers: ModifiersState,
    /// Поле ввода, в котором тянут выделение, и нажатия в нём: второе подряд в то же место
    /// выделяет слово.
    pub(crate) input_drag: Option<usize>,
    pub(crate) input_clicks: Clicks<usize>,
    /// Нажатая вкладка, которую можно протянуть в другое место.
    pub(crate) tab_drag: Option<crate::editor::panes::TabDrag>,
    /// Нажатые строки дерева, которые можно протянуть в папку.
    pub(crate) tree_drag: Option<crate::files::file_moves::TreeDrag>,
    /// Модалку тянут за шапку: какую и прошлое место указателя.
    pub(crate) moving: Option<(crate::chrome::modal::Moving, PhysicalPosition<f64>)>,
    /// Нажатия в шапке модалки: двойное возвращает её на место.
    pub(crate) head_clicks: Clicks<crate::chrome::modal::Moving>,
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
            zoom_drag: 0.0,
            pinch: 0.0,
            panning: None,
            clicks: Clicks::default(),
            title_clicks: Clicks::default(),
            grip_clicks: Clicks::default(),
            modifiers: ModifiersState::empty(),
            input_drag: None,
            input_clicks: Clicks::default(),
            tab_drag: None,
            tree_drag: None,
            moving: None,
            head_clicks: Clicks::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_over_the_other_pane_scrolls_it_and_keeps_keys_in_place() {
        let (mut app, _events) = crate::app::tests::headless();
        let text = (0..200).map(|line| line.to_string()).collect::<Vec<_>>();
        for name in ["a", "b"] {
            let dir = crate::infra::util::TempDir::new("wheel");
            let path = dir.join(name);
            std::fs::write(&path, text.join("\n")).unwrap();
            let buffer = pepe_core::Buffer::open(&path).unwrap();
            app.tabs.push(pepe_core::Editor::new(buffer));
        }
        app.carry(1, Some(true));
        let (active, other) = (app.active, app.panes.other);
        assert_ne!(active, other);
        let cursor = app.tabs[active].cursor();
        app.mouse.zone = Zone::Other;
        app.wheel_event(MouseScrollDelta::LineDelta(0.0, -3.0), TouchPhase::Moved);
        app.tick(Instant::now() + Duration::from_secs(2));
        assert!(app.tabs[other].top() > 0.0);
        assert_eq!(app.tabs[active].top(), 0.0);
        assert_eq!(app.tabs[active].cursor(), cursor);
        assert_eq!((app.active, app.panes.other), (active, other));
        // Колесо над панелью с клавишами останавливает доезд другой и листает свою.
        let top = app.tabs[other].top();
        app.wheel_event(MouseScrollDelta::LineDelta(0.0, -3.0), TouchPhase::Moved);
        app.mouse.zone = Zone::Pane;
        app.wheel_event(MouseScrollDelta::LineDelta(0.0, -3.0), TouchPhase::Moved);
        app.tick(Instant::now() + Duration::from_secs(4));
        assert_eq!(app.tabs[other].top(), top);
        assert!(app.tabs[active].top() > 0.0);
    }

    #[test]
    fn drag_speed_grows_with_the_distance_beyond_the_text() {
        let speed = |y| drag_speed(y, 0.0, 660.0, 22.0);

        assert_eq!(speed(0.0), 0.0);
        assert_eq!(speed(659.0), 0.0);
        assert_eq!(speed(660.0), 0.0);
        assert_eq!(speed(682.0), 25.0);
        assert_eq!(speed(-22.0), -25.0);
        assert_eq!(speed(-44.0), -40.0);
        assert_eq!(speed(1e6), 300.0);
        // Вбок: текст от номеров строк (60) до полосы прокрутки (700), символ 8 пикселей.
        assert_eq!(drag_speed(52.0, 60.0, 700.0, 8.0), -25.0);
        assert_eq!(drag_speed(60.0, 60.0, 700.0, 8.0), 0.0);
        assert_eq!(drag_speed(708.0, 60.0, 700.0, 8.0), 25.0);
    }

    #[test]
    fn clicks_count_presses_in_one_place_within_the_pause() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let mut clicks = Clicks::default();
        assert_eq!(clicks.press(at(0), 5), 1);
        assert_eq!(clicks.press(at(100), 5), 2);
        assert_eq!(clicks.press(at(200), 5), 3);
        assert_eq!(clicks.press(at(300), 6), 1);
        assert_eq!(clicks.press(at(300) + DOUBLE_CLICK, 6), 1);
        clicks.reset();
        assert_eq!(clicks.press(at(5000), 6), 1);
    }
}
