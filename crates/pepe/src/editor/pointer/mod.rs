//! Мышь: нажатия и отпускания, наведение, полоса прокрутки, края окна; нажатия в тексте -
//! `text_click`, протяжка выделения с автопрокруткой - `drag`, колесо и тачпад - `wheel`.

use std::time::{Duration, Instant};

use pepe_core::{Command, Cursor};
use winit::{
    dpi::PhysicalPosition,
    event_loop::ActiveEventLoop,
    keyboard::ModifiersState,
    window::{CursorIcon, ResizeDirection},
};

use crate::paint::{self, Zone};
use crate::{
    app::App,
    editor::{
        layout::layout,
        layout::{pane, scale},
    },
};

mod drag;
mod text_click;
mod wheel;

pub(crate) use drag::drag_speed;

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
