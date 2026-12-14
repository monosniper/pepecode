//! Маршрутизация мыши: место текста под указателем - замечаниям, нажатие над предпросмотром
//! Markdown, колесо и щипок.

use std::time::Instant;

use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    app::App,
    app::screen,
    config::msg::ConfigMsg,
    editor::{
        panes::msg::PanesMsg,
        pointer::{
            msg::Scroll,
            wheel::{PINCH_STEP, WheelTarget, ZOOM_LINES},
        },
        scroll::{TOUCHPAD_SPEED, WheelInput, wheel_of},
        texts::msg::TextsMsg,
    },
    frame::derive,
    keymap::msg::Gesture,
    lang::diag::msg::DiagMsg,
    paint,
    paint::Zone,
    search::msg::SearchMsg,
    viewers::{
        msg::{Pane, ViewersMsg},
        view::markdown_shown,
    },
};

impl App {
    /// Указатель двинулся: место текста под ним, свободна ли зона текста и подсказка отметки
    /// строки под ним - замечаниям.
    pub(crate) fn tell_problem(&mut self) {
        let mouse = &self.parts.mouse;
        let over_text = self.pane_free() && mouse.hovered_target() == paint::Target::Text;
        let marked = match mouse.tip() {
            Some(paint::Tip::Problem { text, error }) => Some((text.to_string(), *error)),
            _ => None,
        };
        let at = (mouse.at().x, mouse.at().y);
        let window = (mouse.window().x, mouse.window().y);
        let pointed = (self.painter.locate_at(window))
            .and_then(|(sheet, cursor)| (sheet == paint::Sheet::Own).then_some(cursor));
        self.send(DiagMsg::Pointer {
            pointed,
            over_text,
            marked,
            at,
        });
    }
}

impl App {
    /// Нажатие над предпросмотром Markdown - ему (`true`); нажатие мимо снимает его выделение.
    pub(crate) fn aside_press(&mut self) -> bool {
        let viewers = &self.parts.viewers;
        let markdown = (self.parts.panes.shown()).is_some_and(|path| markdown_shown(viewers, path));
        if self.parts.mouse.zone() == Zone::Aside && markdown {
            let link = match self.parts.mouse.hovered_target() {
                paint::Target::Link(index) => Some(index),
                _ => None,
            };
            let at = (self.parts.mouse.window().x, self.parts.mouse.window().y);
            self.send(ViewersMsg::PreviewPress { at, link });
            self.parts.mouse.press_preview();
            return true;
        }
        if self.parts.viewers.preview_selected() {
            self.send(ViewersMsg::PreviewLeave);
        }

        false
    }

    /// Кому достаётся колесо. Над предпросмотром окошка поиска по проекту оно листает
    /// редактор, как обычно: показанная вкладка - это и есть предпросмотр.
    pub(crate) fn wheel_target(&mut self) -> WheelTarget {
        // Окошки посреди редактора листаются и над своей поверхностью, и над редактором вокруг.
        let pane = matches!(self.parts.mouse.zone(), Zone::Pane | Zone::Float);
        let long_menu = (self.parts.popup.menu())
            .is_some_and(|menu| menu.count() > crate::chrome::popup::menu::FEW);
        let zone = self.parts.mouse.zone();
        let view = (self.parts.texts.at(self.parts.panes.get(self.pane_under())))
            .and_then(|editor| self.parts.viewers.view(editor.buffer().path()));
        let picture = view.is_some_and(|view| view.as_picture().is_some());
        let archive = view.is_some_and(|view| view.as_archive().is_some());
        let pdf = view.is_some_and(|view| view.as_pdf().is_some());
        // Ряды вкладок другой панели держат её показанную вкладку на виду и не листаются.
        let other_tabs = zone == Zone::Other && self.over_other_tabs();
        let zoomed = screen(&self.surface)
            .and_then(|window| derive::zoom_spot(&self.parts, window))
            .is_some();
        match zone {
            // Модалка настроек листается и над затемнением.
            _ if derive::setup_shown(&self.parts) => WheelTarget::Setup,
            _ if self.parts.prompt.grepping()
                && pane
                && self.parts.mouse.hovered_target() != paint::Target::Peek =>
            {
                WheelTarget::Grep
            }
            _ if long_menu
                && (matches!(self.parts.mouse.hovered_target(), paint::Target::Popup(_))
                    || zone == Zone::Float) =>
            {
                WheelTarget::Menu
            }
            _ if self.parts.prompt.listing_modal() && pane => WheelTarget::Hits,
            Zone::Panel => WheelTarget::Panel,
            Zone::Tabs => WheelTarget::Tabs,
            Zone::Other if other_tabs => WheelTarget::Nothing,
            Zone::Bar | Zone::Rail => WheelTarget::Nothing,
            Zone::Float if self.parts.prompt.branch_popup() => WheelTarget::Hits,
            _ if crate::session::welcome::is_welcome(
                crate::app::component::Has::<crate::files::Files>::part(&self.parts),
                &self.parts.panes,
            ) =>
            {
                WheelTarget::Nothing
            }
            Zone::Pane if picture => WheelTarget::Picture,
            // Над SVG в предпросмотре колесо - его масштаб.
            Zone::Aside if zoomed => WheelTarget::Picture,
            // Масштаб картинки - у панели с клавишами.
            Zone::Other if picture => WheelTarget::Nothing,
            Zone::Pane | Zone::Other if archive => WheelTarget::Archive,
            Zone::Pane | Zone::Other if pdf => WheelTarget::Pdf,
            _ => WheelTarget::Text,
        }
    }

    /// Указатель над рядами вкладок другой панели.
    pub(crate) fn over_other_tabs(&self) -> bool {
        let Some(tabs) = (self.surface.as_ref())
            .and_then(|surface| derive::other_layout(&self.parts, surface.window()))
            .map(|parts| parts.tabs)
        else {
            return false;
        };
        let (x, y) = (self.parts.mouse.window().x, self.parts.mouse.window().y);

        (tabs.left as f64..(tabs.left + tabs.width) as f64).contains(&x)
            && (tabs.top as f64..(tabs.top + tabs.height) as f64).contains(&y)
    }

    /// Колесо мыши или жест тачпада.
    pub(crate) fn wheel_event(&mut self, scroll: Scroll) {
        let phase = match scroll.ended {
            true => TouchPhase::Ended,
            false => TouchPhase::Moved,
        };
        let delta = match scroll.pixels {
            true => MouseScrollDelta::PixelDelta((scroll.across, scroll.along).into()),
            false => MouseScrollDelta::LineDelta(scroll.across as f32, scroll.along as f32),
        };
        let target = self.wheel_target();
        // Ctrl+колесо над текстом - размер кода, как в IDEA; над картинкой и PDF - их масштаб.
        if Gesture::CodeSize.held(self.parts.mouse.mods()) && target == WheelTarget::Text {
            return self.wheel_zoom(delta, phase);
        }
        match target {
            WheelTarget::Grep => {
                let wheel = self.wheel(delta, phase);
                self.send(SearchMsg::WheelGrep(wheel));
            }
            WheelTarget::Menu => {
                let wheel = self.wheel(delta, phase);
                if self.parts.popup.wheel_menu(wheel) {
                    self.redraw();
                }
            }
            WheelTarget::Hits => {
                let wheel = self.wheel(delta, phase);
                self.send(crate::search::prompt::msg::PromptMsg::WheelHits(wheel));
            }
            // Путь пальцев над деревом - в его строках, а не в строках кода.
            WheelTarget::Panel => {
                let scale = screen(&self.surface).map_or(1.0, |at| derive::scale(&self.parts, at));
                let unit = paint::row_height(scale) as f64;
                let wheel = crate::editor::scroll::wheel_of(delta, phase, unit);
                match self.parts.prompt.listing() {
                    true => self.send(crate::search::prompt::msg::PromptMsg::WheelHits(wheel)),
                    false => self.send(crate::files::msg::FilesMsg::Wheel(wheel)),
                }
            }
            WheelTarget::Tabs => {
                let wheel = self.wheel(delta, phase);
                self.send(PanesMsg::ScrollTabs(wheel));
            }
            WheelTarget::Picture => self.wheel_viewer(Pane::Own, delta, phase),
            WheelTarget::Archive | WheelTarget::Pdf => {
                let pane = match self.pane_under() == self.parts.panes.active() {
                    true => Pane::Own,
                    false => Pane::Other,
                };
                self.wheel_viewer(pane, delta, phase);
            }
            WheelTarget::Text => self.wheel_text(delta, phase),
            WheelTarget::Setup => {
                let wheel = self
                    .wheel(delta, phase)
                    .times(derive::line_px(&self.parts, screen(&self.surface)));
                self.send(crate::chrome::setup::msg::SetupMsg::Wheel(wheel));
            }
            WheelTarget::Nothing => {}
        }
    }

    /// Колесо над видом панели `pane`: картинка, SVG предпросмотра, архив, PDF.
    fn wheel_viewer(&mut self, pane: Pane, delta: MouseScrollDelta, phase: TouchPhase) {
        let (at, wheel) = (self.parts.mouse.window(), self.wheel(delta, phase));
        let at = (at.x, at.y);
        self.send(ViewersMsg::Wheel { pane, at, wheel });
    }

    /// Ctrl+колесо над текстом: размер кода, как в IDEA.
    fn wheel_zoom(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        let lines = match self.wheel(delta, phase) {
            WheelInput::Push(lines) => lines.signum() * ZOOM_LINES,
            WheelInput::Drag(lines) => lines,
            WheelInput::Release => return self.parts.mouse.zoom_swipe_end(),
        };
        let steps = self.parts.mouse.zoom_swipe(lines, ZOOM_LINES);
        if steps != 0.0 {
            // Колесо от себя (вверх) - крупнее.
            self.send(ConfigMsg::CodeSize {
                step: Some(-steps as i32),
            });
        }
    }

    /// Колесо над текстом панели под указателем: прокрутка по вертикали и по горизонтали.
    pub(crate) fn wheel_text(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        let (tab, active) = (self.pane_under(), self.parts.panes.active());
        if tab >= self.parts.panes.len() {
            return;
        }
        let rolled = (tab != active).then(|| &self.parts.panes[tab]);
        self.parts.texts.set_scroll_target(rolled);
        let now = Instant::now();
        let sideways = Gesture::Sideways.held(self.parts.mouse.mods());
        match delta {
            // Колесо вбок двигает по горизонтали; с Shift туда же идёт и обычное колесо.
            MouseScrollDelta::LineDelta(across, along) => {
                if self.parts.texts.wheel_lines(across, along, sideways, now) {
                    self.redraw();
                }
            }
            // Жест идёт по той оси, по которой пальцы сдвинулись дальше.
            MouseScrollDelta::PixelDelta(pixels)
                if phase != TouchPhase::Ended && pixels.x.abs() > pixels.y.abs() =>
            {
                let Some((_, scale)) = derive::sheet(&self.parts, screen(&self.surface), tab)
                else {
                    return;
                };
                let cell = f64::from(self.painter.cell_width(scale));
                self.parts.texts.stop_glide_across();
                let path = self.parts.panes[tab].to_owned();
                let columns = -pixels.x * TOUCHPAD_SPEED / cell;
                self.send(TextsMsg::Slide { path, columns });
            }
            MouseScrollDelta::PixelDelta(_) => {
                let Some((_, scale)) = derive::sheet(&self.parts, screen(&self.surface), tab)
                else {
                    return;
                };
                let wheel = wheel_of(delta, phase, paint::line_height(scale) as f64);
                if self
                    .parts
                    .texts
                    .wheel_text(&self.parts.panes[tab], wheel, now)
                {
                    self.redraw();
                }
            }
        }
    }

    /// Щипок тачпада над текстом меняет кегль, как Ctrl+колесо.
    pub(crate) fn pinch(&mut self, delta: f64, phase: TouchPhase) {
        if phase != TouchPhase::Moved {
            self.parts.mouse.pinch_end();
            return;
        }
        if self.wheel_target() != WheelTarget::Text {
            return;
        }
        let steps = self.parts.mouse.pinch_by(delta, PINCH_STEP);
        if steps != 0.0 {
            self.send(ConfigMsg::CodeSize {
                step: Some(steps as i32),
            });
        }
    }
}
