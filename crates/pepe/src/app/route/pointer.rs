//! Маршрутизация мыши: нажатие, отпускание и движение мимо строк `Mouse`, что под указателем.

use winit::{
    dpi::PhysicalPosition,
    window::{CursorIcon, ResizeDirection},
};

use crate::{
    app::{App, WindowOp, clock, effect::Effect, screen},
    chrome::popup::msg::PopupMsg,
    chrome::setup::msg::{HeadDrag, SetupMsg},
    editor::panes::msg::{Keys, PanesMsg, Pick},
    editor::pointer::commands::Sizing,
    editor::pointer::msg::{Button, MouseMsg},
    editor::texts::msg::TextsMsg,
    frame::derive::{self, layout},
    layout::msg::{LayoutMsg, Sizing as Border},
    paint,
    paint::Zone,
    search::{msg::SearchMsg, prompt::msg::PromptMsg},
    viewers::msg::{ViewTarget, ViewersMsg},
};
use pepe_lib::keymap::Gesture;

impl App {
    /// Показанная вкладка панели под указателем: над другой панелью - её, иначе - вкладка с
    /// клавишами. Колесо листает её, клавиши и курсор остаются в своей панели.
    pub(crate) fn pane_under(&self) -> usize {
        match self.parts.mouse.zone() {
            Zone::Other => self
                .parts
                .panes
                .sides()
                .shown_other()
                .unwrap_or(self.parts.panes.active()),
            _ => self.parts.panes.active(),
        }
    }

    /// Нажатие левой кнопки мимо строк таблицы `Mouse`: срабатывает элемент под указателем по
    /// карте кадра. `false` - нажатие в тексте.
    fn pressed(&mut self) -> bool {
        // Мимо строки ввода и её списков: что закрыть - решает `Prompt`; нажатие идёт дальше.
        let mouse = &self.parts.mouse;
        if !mouse.hovered_target().of_prompt() && mouse.zone() != Zone::Float {
            self.send(PromptMsg::Outside);
        }

        self.overlay_press() || self.target_press() || self.zone_press()
    }

    pub(crate) fn left_press(&mut self) {
        self.pressed();
    }

    /// Нажатие на цель вида показанной вкладки; проигрыватель под меню и вопросом о файле не
    /// запускается - нажатие достаётся им. `true` - нажатие взято.
    pub(crate) fn view_press(&mut self) -> bool {
        let covered = self.parts.popup.menu().is_some() || self.parts.disk.question().is_some();
        let target = match self.parts.mouse.hovered_target() {
            paint::Target::Unpack => ViewTarget::Unpack,
            paint::Target::Thumb(page) => ViewTarget::Thumb(page),
            paint::Target::Bar(paint::BarButton::Player) if !covered => ViewTarget::Player,
            paint::Target::Play if !covered => ViewTarget::Play,
            paint::Target::Zoom(button) => ViewTarget::Zoom(button),
            paint::Target::Picture => {
                self.parts.mouse.start_panning();
                self.update_cursor_icon();
                ViewTarget::Picture
            }
            _ => return false,
        };
        let at = (self.parts.mouse.window().x, self.parts.mouse.window().y);
        self.send(ViewersMsg::Press { target, at });

        true
    }

    /// Окошки и списки забирают нажатия на себе. Окошко поиска по проекту и всплывающий
    /// список закрываются нажатием мимо, и оно срабатывает как обычное. `true` - нажатие взято.
    fn overlay_press(&mut self) -> bool {
        if self.find_press() || self.view_press() {
            return true;
        }
        // Открытый список: строка или шапка под указателем - ему, нажатие мимо закрывает его и
        // достаётся тому, что под указателем.
        if self.parts.popup.menu().is_some() && screen(&self.surface).is_some() {
            match self.parts.mouse.hovered_target() {
                paint::Target::Popup(spot) => {
                    let aside = Gesture::Aside.held(self.parts.mouse.mods());
                    self.send(PopupMsg::Press { spot, aside });
                    return true;
                }
                _ if self.parts.mouse.zone() == Zone::Float => return true,
                _ => self.send(PopupMsg::Close),
            }
        }
        self.aside_press()
    }

    /// Нажатие на окошко поиска: кнопки, переключатели, флажки; остальное при окошке поиска по
    /// проекту - `grep_press`. `true` - нажатие взято.
    fn find_press(&mut self) -> bool {
        use paint::{FindButton, Target};
        let grepping = self.parts.prompt.grepping();
        match self.parts.mouse.hovered_target() {
            Target::Find(FindButton::Previous) => self.send(SearchMsg::Jump(-1)),
            Target::Find(FindButton::Next) => self.send(SearchMsg::Jump(1)),
            Target::Find(FindButton::Close) => self.send(PromptMsg::Dismiss),
            Target::Find(FindButton::Expand) => self.send(PromptMsg::ToggleReplace),
            Target::Find(FindButton::Replace) => self.send(SearchMsg::ReplaceOne),
            Target::Find(FindButton::ReplaceAll) => self.send(SearchMsg::ReplaceAll),
            Target::Switch(switch) => self.send(SearchMsg::Switch(switch)),
            Target::Check(row) => self.send(SearchMsg::Check(row)),
            _ if grepping => return self.grep_press(),
            _ => return false,
        }

        true
    }

    /// Нажатие на элемент окна вне зон: ссылка, окошко, сообщение, кодировка, крошка.
    fn target_press(&mut self) -> bool {
        match self.parts.mouse.hovered_target() {
            paint::Target::Link(index) => self.link_press(index),
            paint::Target::Modal(spot) if self.parts.popup.modal().is_some() => {
                self.send(PopupMsg::ModalPress(spot));
            }
            // Окошка нет: кнопка вопроса о файле.
            paint::Target::Modal(paint::ModalSpot::Button(button)) => {
                self.send(crate::files::disk::msg::DiskMsg::Answer(button));
            }
            paint::Target::Modal(_) => {}
            // Сообщение о внутренней ошибке: журнал открывается вкладкой.
            paint::Target::Notice => {
                if let Some(state) = crate::platform::state() {
                    let path = state.join("pepe.log");
                    let how = crate::editor::texts::msg::How::default();
                    self.send(TextsMsg::Open {
                        path,
                        at: None,
                        how,
                    });
                }
            }
            paint::Target::Encoding => self.send(crate::files::disk::msg::DiskMsg::EncodingMenu),
            paint::Target::Crumb(part) => self.send(crate::lang::hints::msg::HintsMsg::Crumb(part)),
            _ => return false,
        }

        true
    }

    /// Нажатие по зоне окна; `false` - нажатие в тексте редактора.
    fn zone_press(&mut self) -> bool {
        let now = clock();
        match self.parts.mouse.zone() {
            Zone::Edge(direction) => self.resize_window(direction),
            // Всплывающая поверхность вкладки "Клавиши" - часть экрана настроек.
            Zone::Float if derive::setup_shown(&self.parts) => self.setup_press(),
            // Таблицу и картинку справа правят в тексте слева.
            Zone::Aside | Zone::Bar | Zone::Status | Zone::Float => {}
            Zone::AsideGrip => self.parts.mouse.start_sizing(Sizing::Aside),
            Zone::BlameGrip => self.parts.mouse.start_sizing(Sizing::Blame),
            Zone::Title => {
                let button = match self.parts.mouse.hovered_target() {
                    paint::Target::Title(button) => Some(button),
                    _ => None,
                };
                self.title_press(button);
            }
            // Двойное нажатие на границе возвращает панели ширину по умолчанию.
            Zone::Grip if self.parts.mouse.grip_press(Zone::Grip, now) => {
                self.send(LayoutMsg::ResetSize(Border::Panel));
            }
            Zone::Grip => self.parts.mouse.start_sizing(Sizing::Panel),
            // Двойное нажатие на границе между панелями делит место поровну.
            Zone::PaneGrip if self.parts.mouse.grip_press(Zone::PaneGrip, now) => {
                let Some(window) = screen(&self.surface) else {
                    return true;
                };
                let layout = layout(&self.parts, window);
                let (own, other) = (layout.own, layout.other);
                let gap = paint::pane_gap(&layout).map_or(0, |(_, gap)| gap);
                let room = (own.width + other.width) as f64;
                let x = own.left.min(other.left) as f64 + (gap as f64 + room) / 2.0;
                self.send(PanesMsg::PullPanes { x });
            }
            Zone::PaneGrip => {
                self.parts.mouse.start_sizing(Sizing::Panes);
                self.redraw();
            }
            // Нажатие в другой панели отдаёт ей клавиши и срабатывает уже в ней; в тексте - по
            // таблице `Mouse`.
            Zone::Other => {
                self.refocus();
                if self.parts.mouse.zone() != Zone::Other && !self.pressed() {
                    let (at, layers) = (self.parts.mouse.window(), self.layers());
                    let (button, at) = (Button::Left, (at.x, at.y));
                    self.send(MouseMsg::Press { button, at, layers });
                }
            }
            // Подвал панели - экран настроек (C29 шаг 7); остальное в панели - таблица `Mouse`.
            Zone::Panel if self.parts.mouse.hovered_target() == paint::Target::Footer => {
                self.send(SetupMsg::Open(0));
            }
            Zone::Panel | Zone::Rail => {}
            Zone::Tabs => self.tab(),
            Zone::Pane => return self.pane_press(),
        }

        true
    }

    /// Нажатие в области редактора: экран настроек, стартовый экран, пустой редактор;
    /// `false` - нажатие в тексте.
    fn pane_press(&mut self) -> bool {
        let target = self.parts.mouse.hovered_target();
        match target {
            _ if derive::setup_shown(&self.parts) => self.setup_press(),
            _ if crate::session::welcome::is_welcome(
                crate::app::component::Has::<crate::files::Files>::part(&self.parts),
                &self.parts.panes,
            ) =>
            {
                self.project(crate::session::msg::SessionMsg::WelcomeClick(target));
            }
            paint::Target::Empty(item) => self.empty_click(item),
            _ => {
                self.send(PanesMsg::Focus(Keys::Editor));
                return false;
            }
        }

        true
    }

    /// Клавиши переходят к другой панели; кадр рисуется сразу, чтобы карта попаданий и место
    /// под указателем были уже о ней.
    pub(crate) fn refocus(&mut self) {
        self.pick_tab(Pick::Pane(None));
        if let Err(error) = self.draw() {
            self.fuse.fail(error);
        }
        self.point();
    }

    /// Отпускание левой кнопки мимо протяжек `Mouse`: шапка экрана настроек; полоса прокрутки
    /// видна, если указатель на ней.
    pub(crate) fn left_release(&mut self) {
        if self.setup_moving() {
            self.send(SetupMsg::Head(HeadDrag::Release));
        }
        self.hover(self.parts.mouse.over_bar());
        self.update_cursor_icon();
    }

    /// Нажатие у края окна: композитор меняет размер окна, пока кнопка зажата.
    pub(crate) fn resize_window(&mut self, direction: ResizeDirection) {
        self.execute(Effect::Window(WindowOp::DragResize(direction)));
    }

    /// Нажатие в заголовке: кнопка окна срабатывает; двойное нажатие разворачивает окно или
    /// возвращает прежний размер, одиночное начинает перенос окна.
    pub(crate) fn title_press(&mut self, button: Option<paint::Button>) {
        if screen(&self.surface).is_none() {
            return;
        }
        let double = self.parts.mouse.title_press(clock());
        let op = match button {
            Some(paint::Button::Project) => {
                let at = (self.parts.mouse.window().x, self.parts.mouse.window().y);
                return self.send(crate::session::msg::SessionMsg::ProjectMenu { at });
            }
            Some(paint::Button::Branch) => {
                let checkout = crate::search::prompt::msg::PromptKind::Checkout;
                return self.send(crate::vcs::msg::VcsMsg::Prompt(checkout));
            }
            Some(paint::Button::Minimize) => WindowOp::Minimize,
            Some(paint::Button::Close) => {
                self.close_window();
                return self.redraw();
            }
            Some(paint::Button::Maximize) => WindowOp::ToggleMaximize,
            None if double => WindowOp::ToggleMaximize,
            None => WindowOp::DragMove,
        };
        self.execute(Effect::Window(op));
        self.redraw();
    }

    /// Указатель встал на полосу прокрутки или сошёл с неё: она видна, пока он на ней.
    pub(crate) fn hover(&mut self, hovered: bool) {
        if self.parts.mouse.hover_bar(hovered) && screen(&self.surface).is_some() {
            self.parts.texts.bar_touched(clock());
            self.redraw();
        }
    }

    /// Указатель сдвинулся мимо протяжек `Mouse`: шапка экрана настроек идёт за ним, место под ним
    /// ищется заново; без протяжки выделения и ползунка - наведение.
    pub(crate) fn pointer_moved(&mut self) {
        if self.setup_moving() {
            let at = (self.parts.mouse.window().x, self.parts.mouse.window().y);
            self.send(SetupMsg::Head(HeadDrag::Pull { at }));
        }
        self.point();
        if !self.parts.mouse.dragging() && !self.parts.mouse.thumb_held() {
            self.hover(self.parts.mouse.over_bar());
            self.update_cursor_icon();
            self.tell_problem();
            self.tell_pointer(true);
        }
    }

    /// Часть окна, элемент под указателем, его вид, подсказка и место указателя относительно
    /// редактора: по карте прошлого кадра, заново после движения мыши и после кадра.
    pub(crate) fn point(&mut self) {
        let Some(window) = screen(&self.surface) else {
            return;
        };
        let layout = layout(&self.parts, window);
        let at = (self.parts.mouse.window().x, self.parts.mouse.window().y);
        let hits = self.painter.hits();
        let zone = hits.zone(at).unwrap_or(Zone::Pane);
        let paint::PointerHit {
            hot,
            lit,
            icon,
            tip,
        } = hits.pointer_hit(at);
        let at = PhysicalPosition::new(
            at.0 - layout.pane.left as f64,
            at.1 - layout.pane.top as f64,
        );
        let (old, changed) = self.parts.mouse.place((zone, at), (icon, tip, hot));
        // Подсветка границ панелей следует за указателем.
        let grip = |zone| matches!(zone, Zone::Grip | Zone::PaneGrip);
        if old != zone && (grip(old) || grip(zone)) {
            self.redraw();
        }
        if changed {
            self.painter
                .hover(if lit { hot } else { paint::Target::Nothing });
            self.redraw();
        }
    }

    /// Вид указателя - вид места под ним по карте кадра; посреди жеста он не меняется.
    pub(crate) fn update_cursor_icon(&mut self) {
        let grabbing = self.parts.panes.tab_drag().is_some_and(|drag| drag.moving)
            || self.setup_moving()
            || self.parts.popup.moving()
            || (crate::app::component::Has::<crate::files::Files>::part(&self.parts))
                .tree_dragging();
        if grabbing
            && self.parts.mouse.set_icon(CursorIcon::Grabbing)
            && let Some(surface) = &self.surface
        {
            surface.window().set_cursor(CursorIcon::Grabbing);
        }
        if grabbing
            || self.parts.mouse.dragging()
            || self.parts.mouse.thumb_held()
            || self.parts.mouse.resizing()
            || self.parts.mouse.sizing()
            || self.parts.mouse.blame_sizing()
            || self.parts.mouse.pane_sizing()
        {
            return;
        }
        let nav: &crate::lang::nav::Nav = crate::app::component::Has::part(&self.parts);
        let icon = match self.parts.mouse.hovered_target() {
            // Картинку тянут ладонью: сжатой, пока кнопка зажата.
            _ if self.parts.mouse.panning() => CursorIcon::Grabbing,
            // Над словом-ссылкой указатель - рука.
            paint::Target::Text if nav.link().is_some() => CursorIcon::Pointer,
            _ => self.parts.mouse.aimed(),
        };
        if self.parts.mouse.set_icon(icon)
            && let Some(surface) = &self.surface
        {
            surface.window().set_cursor(icon);
        }
    }
}
