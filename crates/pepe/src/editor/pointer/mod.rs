//! Мышь: нажатия и отпускания, наведение, полоса прокрутки, края окна; нажатия в тексте -
//! `text_click`, протяжка выделения с автопрокруткой - `drag`, колесо и тачпад - `wheel`.

use std::time::{Duration, Instant};

use pepe_core::Command;
use winit::{
    dpi::PhysicalPosition,
    event_loop::ActiveEventLoop,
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
mod state;
mod text_click;
mod wheel;

pub(crate) use drag::drag_speed;
pub(crate) use state::Mouse;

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
            Zone::Other => self.tabs.panes.shown_other().unwrap_or(self.tabs.active),
            _ => self.tabs.active,
        }
    }

    /// Нажатие левой кнопки: срабатывает элемент под указателем по карте кадра.
    pub(crate) fn left_press(&mut self, event_loop: &ActiveEventLoop) {
        // Поле имени в дереве закрывается нажатием мимо, и оно срабатывает как обычное.
        if self.find.asking(&[
            crate::search::prompt::PromptKind::Create,
            crate::search::prompt::PromptKind::Rename,
        ]) && !matches!(self.mouse.hot, paint::Target::Field(_))
        {
            self.dismiss();
        }
        // Окошки и списки забирают нажатия на себе. Окошко поиска по проекту и всплывающий
        // список закрываются нажатием мимо, и оно срабатывает как обычное.
        if self.input_click()
            || self.branch_click()
            || self.findbar_click()
            || (self.find.grepping() && self.grep_click())
            || self.list_click()
            || self.bar_click()
            || self.archive_click()
            || self.thumb_click()
            || self.picture_press()
            || (self.chrome.menu().is_some() && self.menu_click())
        {
            return;
        }
        if self.mouse.zone == Zone::Aside && self.preview_press() {
            return;
        }
        self.preview_leave();
        match self.mouse.hot {
            paint::Target::Link(index) => return self.open_link(index),
            paint::Target::Modal(spot) => return self.modal_click(spot, event_loop),
            paint::Target::Notice => return self.open_log(),
            paint::Target::Encoding => return self.encoding_menu(),
            paint::Target::Crumb(part) => return self.crumb_clicked(part),
            _ => {}
        }
        match self.mouse.zone {
            Zone::Edge(direction) => return self.resize_window(direction),
            // Таблицу и картинку справа правят в тексте слева.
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
                self.tabs.panes.share = 0.5;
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
            Zone::Pane if self.chrome.setup_shown() => return self.setup_click(),
            Zone::Pane if crate::project::welcome::is_welcome(&self.files, &self.tabs) => {
                return self.project(crate::project::welcome::Project::WelcomeClick(
                    self.mouse.hovered_target(),
                ));
            }
            Zone::Pane if let paint::Target::Empty(item) = self.mouse.hot => {
                return self.empty_click(item);
            }
            Zone::Pane => self.focus(false),
        }
        if self.mark_click() {
            return;
        }
        if self.mouse.over_bar() {
            self.hover(true);
            self.mouse.clicks.reset();
            self.grab_thumb();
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
        if self.mouse.panning.take().is_some() | self.chrome.stop_moving() {
            self.update_cursor_icon();
        }
        self.mouse.input_drag = None;
        self.find.peek_release();
        self.preview_release();
        (self.mouse.sizing, self.mouse.resizing, self.mouse.dragging) = (false, false, false);
        self.mouse.blame_sizing = false;
        self.drop_dragged_tab();
        self.drop_tree();
        if std::mem::take(&mut self.mouse.pane_sizing) {
            self.redraw();
        }
        if self.mouse.grabbed.take().is_some() {
            self.hover(self.mouse.over_bar());
            self.update_cursor_icon();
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
            Some(paint::Button::Branch) => {
                return self.ask(crate::search::prompt::PromptKind::Checkout);
            }
            Some(paint::Button::Minimize) => window.set_minimized(true),
            Some(paint::Button::Maximize) => window.set_maximized(!window.is_maximized()),
            Some(paint::Button::Close) => {
                let next = self.guard.close(self.tabs.any_dirty());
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

    /// Указатель встал на полосу прокрутки или сошёл с неё: она видна, пока он на ней.
    pub(crate) fn hover(&mut self, hovered: bool) {
        if std::mem::replace(&mut self.mouse.hovered, hovered) != hovered
            && let Some(surface) = &self.surface
        {
            self.tabs.scrolled = Some(Instant::now());
            surface.window().request_redraw();
        }
    }

    /// Указатель сдвинулся в точку `position` окна: тянутое идёт за ним, место под ним
    /// ищется заново.
    pub(crate) fn cursor_moved(&mut self, position: PhysicalPosition<f64>) {
        if self.mouse.pane_sizing() {
            self.pull_panes(position.x);
        }
        if self.screen().is_none() {
            return;
        }
        self.pull_borders(position);
        self.head_pull(position);
        self.mouse.moved_to(position);
        self.hide_nav_hint_if_moved();
        self.point();
        self.pull_tab();
        self.pull_tree();
        if let Some(grip) = self.mouse.thumb_grab_offset() {
            self.drag_thumb(grip);
        } else if !self.mouse.dragging() {
            self.hover(self.mouse.over_bar());
            self.update_cursor_icon();
            self.point_link();
            self.point_problem();
            self.pointer_moved();
        }
        self.peek_drag();
        self.preview_drag();
        self.input_pull();
        self.picture_pull();
        self.drag();
        // С этого кадра начинается автопрокрутка, даже если выделение не изменилось.
        if self.drag_speed() != (0.0, 0.0) {
            self.redraw();
        }
    }

    /// Часть окна, элемент под указателем, его вид, подсказка и место указателя относительно
    /// редактора: по карте прошлого кадра, заново после движения мыши и после кадра.
    pub(crate) fn point(&mut self) {
        let Some(window) = self.screen() else {
            return;
        };
        let layout = layout(window, self.split);
        let at = (self.mouse.window.x, self.mouse.window.y);
        let hits = self.painter.hits();
        let zone = hits.zone(at).unwrap_or(Zone::Pane);
        let paint::PointerHit {
            hot,
            lit,
            icon,
            tip,
        } = hits.pointer_hit(at);
        // Подсветка границ панелей следует за указателем.
        let grip = |zone| matches!(zone, Zone::Grip | Zone::PaneGrip);
        let old = std::mem::replace(&mut self.mouse.zone, zone);
        if old != zone && (grip(old) || grip(zone)) {
            self.redraw();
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
    pub(crate) fn update_cursor_icon(&mut self) {
        let grabbing = self.tabs.drag.is_some_and(|drag| drag.moving)
            || self.chrome.moving()
            || self.files.tree_dragging();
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
            paint::Target::Text if self.lang.link().is_some() => CursorIcon::Pointer,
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
    pub(crate) fn grab_thumb(&mut self) {
        let (Some((area, scale)), Some(editor)) = (self.pane_frame(), self.tabs.shown()) else {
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
            self.drag_thumb(grip);
        }
    }

    /// Ведёт за указателем ползунок, взятый на `grip` пикселей ниже своего верха.
    pub(crate) fn drag_thumb(&mut self, grip: f64) {
        let (Some(surface), Some(editor)) =
            (&self.surface, self.tabs.list.get_mut(self.tabs.active))
        else {
            return;
        };
        let window = surface.window();
        // Доезд увёл бы ползунок из-под указателя.
        self.tabs.scroller.stop();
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

impl crate::editor::Tabs {
    /// Доезды прокрутки листают вкладку другой панели `rolled` (`None` - вкладку с клавишами);
    /// доезд, начатый в другой вкладке, прерывается.
    pub(crate) fn set_scroll_target(&mut self, rolled: Option<usize>) {
        if self.scroll_target != rolled {
            self.scroller.stop();
            self.horizontal_scroller.stop();
            self.scroll_target = rolled;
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
