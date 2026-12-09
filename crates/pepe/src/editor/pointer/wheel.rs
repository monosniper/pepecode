//! Колесо и тачпад: кому достаётся прокрутка, масштаб кода с Ctrl и щипком.

use std::time::Instant;

use pepe_core::Command;
use winit::event::{MouseScrollDelta, TouchPhase};

use crate::app::App;
use crate::editor::scroll::wheel_of;
use crate::{
    editor::scroll::{TOUCHPAD_SPEED, WHEEL_LINES, Wheel},
    paint::{self, Zone},
};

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
    /// Кому достаётся колесо. Над предпросмотром окошка поиска по проекту оно листает
    /// редактор, как обычно: показанная вкладка - это и есть предпросмотр.
    fn wheel_target(&mut self) -> WheelTarget {
        // Окошки посреди редактора листаются и над своей поверхностью, и над редактором вокруг.
        let pane = matches!(self.mouse.zone, Zone::Pane | Zone::Float);
        let long_menu =
            (self.chrome.menu()).is_some_and(|menu| menu.count() > crate::chrome::menu::FEW);
        let zone = self.mouse.zone;
        let view = (self.tabs.list.get(self.pane_under()))
            .and_then(|editor| self.viewers.view(editor.buffer().path()));
        let picture = view.is_some_and(|view| view.as_picture().is_some());
        let archive = view.is_some_and(|view| view.as_archive().is_some());
        let pdf = view.is_some_and(|view| view.as_pdf().is_some());
        // Ряды вкладок другой панели держат её показанную вкладку на виду и не листаются.
        let other_tabs = zone == Zone::Other && self.over_other_tabs();
        match zone {
            // Модалка настроек листается и над затемнением.
            _ if self.chrome.setup_shown() => WheelTarget::Setup,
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
                if let Some(menu) = self.chrome.menu_mut()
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
        if tab >= self.tabs.list.len() {
            return;
        }
        self.aim_glides(Some(tab).filter(|&tab| tab != self.tabs.active));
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
                    self.tabs
                        .scroller
                        .push(-f64::from(along) * WHEEL_LINES, now);
                    self.redraw();
                }
                if across != 0.0 {
                    self.tabs
                        .sideways
                        .push(-f64::from(across) * WHEEL_LINES, now);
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
                self.tabs.sideways.stop();
                if self.slide(tab, -pixels.x * TOUCHPAD_SPEED / cell) {
                    self.redraw();
                }
            }
            MouseScrollDelta::PixelDelta(_) => {
                let Some((_, scale)) = self.sheet(tab) else {
                    return;
                };
                let wheel = wheel_of(delta, phase, paint::line_height(scale) as f64);
                let editor = &mut self.tabs.list[tab];
                let scroll = |lines| editor.apply(Command::Scroll(lines));
                if self.tabs.scroller.feed(wheel, now, scroll) {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn wheel_over_the_other_pane_scrolls_it_and_keeps_keys_in_place() {
        let (mut app, _events) = crate::app::tests::headless();
        let text = (0..200).map(|line| line.to_string()).collect::<Vec<_>>();
        for name in ["a", "b"] {
            let dir = crate::infra::util::TempDir::new("wheel");
            let path = dir.join(name);
            std::fs::write(&path, text.join("\n")).unwrap();
            let buffer = pepe_core::Buffer::open(&path).unwrap();
            app.tabs.list.push(pepe_core::Editor::new(buffer));
        }
        app.carry(1, Some(true));
        let (active, other) = (app.tabs.active, app.tabs.panes.other);
        assert_ne!(active, other);
        let cursor = app.tabs.list[active].cursor();
        app.mouse.zone = Zone::Other;
        app.wheel_event(MouseScrollDelta::LineDelta(0.0, -3.0), TouchPhase::Moved);
        app.tick(Instant::now() + Duration::from_secs(2));
        assert!(app.tabs.list[other].top() > 0.0);
        assert_eq!(app.tabs.list[active].top(), 0.0);
        assert_eq!(app.tabs.list[active].cursor(), cursor);
        assert_eq!((app.tabs.active, app.tabs.panes.other), (active, other));
        // Колесо над панелью с клавишами останавливает доезд другой и листает свою.
        let top = app.tabs.list[other].top();
        app.wheel_event(MouseScrollDelta::LineDelta(0.0, -3.0), TouchPhase::Moved);
        app.mouse.zone = Zone::Pane;
        app.wheel_event(MouseScrollDelta::LineDelta(0.0, -3.0), TouchPhase::Moved);
        app.tick(Instant::now() + Duration::from_secs(4));
        assert_eq!(app.tabs.list[other].top(), top);
        assert!(app.tabs.list[active].top() > 0.0);
    }
}
