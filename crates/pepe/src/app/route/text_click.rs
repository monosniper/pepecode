//! Маршрутизация мыши в тексте: щелчки, выделение, Ctrl+щелчок.

use std::{path::Path, time::Instant};

use pepe_core::{Command, Cursor};
use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    app::App,
    app::screen,
    config::msg::ConfigMsg,
    editor::{
        panes::msg::PanesMsg,
        pointer::{
            text_click,
            wheel::{PINCH_STEP, WheelTarget, ZOOM_LINES},
        },
        scroll::{TOUCHPAD_SPEED, WheelInput, wheel_of},
        texts::msg::{Aim, How, ScrollAfter, TextsMsg},
    },
    frame::derive,
    lang::diag::msg::DiagMsg,
    lang::nav::msg::NavMsg,
    lsp::language_servers::Places,
    paint,
    paint::Zone,
    search::msg::SearchMsg,
    viewers::{
        msg::{Pane, ViewersMsg},
        view::markdown_shown,
    },
};

impl App {
    /// Место в тексте под указателем мыши, стоящим на высоте `y`.
    pub(crate) fn pointed(&self, y: f64) -> Option<Cursor> {
        let (area, scale) = derive::sheet(
            &self.parts,
            screen(&self.surface),
            self.parts.panes.active(),
        )?;
        let at = (self.parts.mouse.at().x, y);

        (self.painter).locate(at.0, at.1, area.height, scale, self.parts.texts.shown()?)
    }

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
        let pointed = self.pointed(at.1);
        self.send(DiagMsg::Pointer {
            pointed,
            over_text,
            marked,
            at,
        });
    }

    /// Нажатие кнопки мыши: курсор под указатель, с Shift - с выделением; второе нажатие
    /// в то же место выделяет слово. Клавиши переходят к тексту. Возвращает, начинается ли протяжка.
    pub(crate) fn click(&mut self) -> bool {
        if self.sign_click() {
            self.parts.mouse.reset_clicks();

            return false;
        }
        let Some(cursor) = self.pointed(self.parts.mouse.at().y) else {
            self.parts.mouse.reset_clicks();

            return false;
        };
        // Щелчок в текст забирает клавиши у строки поиска в файле, она остаётся открытой.
        self.send(crate::search::prompt::msg::PromptMsg::KeysTo { field: false });
        // Нажатия подряд в одно место: второе выделяет слово, третье - строку.
        let clicks = self.parts.mouse.text_press(cursor, Instant::now());

        self.click_text(cursor, self.under_pointer(), clicks)
    }

    /// Нажатие `clicks`-е подряд в текст показанной вкладки - в редакторе и в предпросмотре
    /// поиска: в место `cursor` над буквой `letter`, с Shift - с выделением, второе выделяет
    /// слово, третье - строку; Ctrl+щелчок ведёт по ссылке или к определению, Alt+щелчок
    /// добавляет или убирает курсор. Возвращает, начинается ли протяжка.
    pub(crate) fn click_text(
        &mut self,
        cursor: Cursor,
        letter: Option<Cursor>,
        clicks: usize,
    ) -> bool {
        let double = clicks > 1;
        // Alt+щелчок добавляет курсор или убирает его; протяжки он не начинает.
        if self.parts.mouse.modifiers().alt_key() && !double {
            self.edit_shown(Command::ToggleCaret(cursor), ScrollAfter::Stay);

            return false;
        }
        let select = self.parts.mouse.modifiers().shift_key();
        match (double, letter) {
            (true, _) if clicks >= 3 => self.select_line(cursor.line),
            (true, Some(letter)) => {
                self.edit_shown(Command::SelectWord(letter), ScrollAfter::Reveal)
            }
            // Место клика уже на экране: подтягивание сдвинуло бы текст под указателем, и протяжка
            // тут же выделила бы соседний символ.
            _ => self.edit_shown(Command::Place { cursor, select }, ScrollAfter::Stay),
        }
        // Ctrl+щелчок: переход по тому, по чему щёлкнули; протяжки он не начинает.
        if self.parts.mouse.modifiers().control_key() && !double && !self.parts.busy.opening() {
            // Из предпросмотра поиска файл открывается насовсем, окошко закрывается.
            if self.parts.prompt.grepping()
                && let Some(path) = self.parts.panes.shown().map(Path::to_owned)
            {
                self.end_peek(true);
                self.send(crate::search::prompt::msg::PromptMsg::Dismiss);
                let at = Some(Aim::center(cursor, false));
                let how = How::jump(true, false);
                self.send(TextsMsg::Open { path, at, how });
            }
            self.send(NavMsg::FollowLink);

            return false;
        }

        !double
    }

    /// Нажатие на знак у номера строки или на плашку свёрнутого: знак у метода с родителем или
    /// наследниками ведёт к их методам; знак у интерфейса или его метода показывает
    /// реализации; знак свёртки и плашка сворачивают и разворачивают код. `true` - нажатие им.
    pub(crate) fn sign_click(&mut self) -> bool {
        let Some(editor) = self.parts.texts.shown() else {
            return false;
        };
        let decor = self.signs(editor);
        match self.parts.mouse.hovered_target() {
            paint::Target::Sign(line) if decor.method_sign(line).is_some() => {
                self.method_sign_click(line);
            }
            paint::Target::Sign(line) => return self.contract_click(&decor, line),
            paint::Target::Fold(line) => {
                return self.fold_click(text_click::fold_span(editor, &decor, line));
            }
            paint::Target::Doc(line) => {
                self.send(crate::lang::hints::msg::HintsMsg::ToggleDoc(line))
            }
            paint::Target::Plate(line) => return self.fold_click(text_click::folded(editor, line)),
            _ => return false,
        }

        true
    }

    /// Знак у метода строки `line`: список методов родителя или наследников.
    fn method_sign_click(&mut self, line: usize) {
        let at = Some(self.below_pointer());
        self.send(NavMsg::MarkClick { line, at });
    }

    /// Знак у интерфейса или его метода на строке `line`: реализации; `false` - знака нет.
    fn contract_click(&mut self, decor: &paint::TextDecorations, line: usize) -> bool {
        let at = decor.contracts.partition_point(|mark| mark.line < line);
        let Some(mark) = decor.contracts.get(at).filter(|mark| mark.line == line) else {
            return false;
        };
        let cursor = Cursor {
            line: mark.line,
            column: mark.column,
        };
        self.edit_shown(
            Command::Place {
                cursor,
                select: false,
            },
            ScrollAfter::Stay,
        );
        let (method, at) = (Places::Implementation, Some(self.below_pointer()));
        self.send(NavMsg::Define {
            method,
            at,
            from: Some(cursor),
        });

        true
    }

    /// Свёртка или развёртка строк `span`; `false` - сворачивать нечего.
    fn fold_click(&mut self, span: Option<(usize, usize)>) -> bool {
        let Some((head, last)) = span else {
            return false;
        };
        self.edit_shown(Command::Fold(head, last), ScrollAfter::Stay);

        true
    }

    /// Точка списка мест, открытого знаком у номера строки: под указателем на полстроки ниже.
    pub(crate) fn below_pointer(&self) -> (f64, f64) {
        let scale = derive::sheet(
            &self.parts,
            screen(&self.surface),
            self.parts.panes.active(),
        )
        .map_or(1.0, |(_, scale)| scale);

        (
            self.parts.mouse.at().x,
            self.parts.mouse.at().y + paint::line_height(scale) as f64 / 2.0,
        )
    }

    /// Выделяет строку `line` целиком; курсор встаёт в её конец.
    pub(crate) fn select_line(&mut self, line: usize) {
        let Some(editor) = self.parts.texts.shown() else {
            return;
        };
        let end = Cursor {
            line,
            column: editor.buffer().line_len(line),
        };
        let start = Cursor { line, column: 0 };
        self.edit_shown(
            Command::Place {
                cursor: start,
                select: false,
            },
            ScrollAfter::Stay,
        );
        self.edit_shown(
            Command::Place {
                cursor: end,
                select: true,
            },
            ScrollAfter::Stay,
        );
    }

    /// Символ под указателем мыши.
    pub(crate) fn under_pointer(&self) -> Option<Cursor> {
        let ((area, scale), at) = (
            derive::sheet(
                &self.parts,
                screen(&self.surface),
                self.parts.panes.active(),
            )?,
            self.parts.mouse.at(),
        );

        (self.painter).cell(at.x, at.y, area.height, scale, self.parts.texts.shown()?)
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
            _ if self.parts.setup.setup_shown() => WheelTarget::Setup,
            _ if self.parts.prompt.grepping() && pane && !self.over_peek() => WheelTarget::Grep,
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
            _ if crate::project::welcome::is_welcome(&self.parts.files, &self.parts.panes) => {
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
    pub(crate) fn wheel_event(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        let target = self.wheel_target();
        // Ctrl+колесо над текстом - размер кода, как в IDEA; над картинкой и PDF - их масштаб.
        if self.parts.mouse.modifiers().control_key() && target == WheelTarget::Text {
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
                let page = self.hits_page();
                if self.parts.prompt.wheel_hits(wheel, Instant::now(), page) {
                    self.redraw();
                }
            }
            WheelTarget::Panel => self.scroll_tree(delta, phase),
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
                self.setup_wheel(wheel);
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
        let sideways = self.parts.mouse.modifiers().shift_key();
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
