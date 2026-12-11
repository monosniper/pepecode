//! Маршрутизация мыши: нажатие, отпускание, движение, что под указателем, протяжка границ.

use std::{path::Path, time::Instant};

use pepe_core::{Command, Editor};
use winit::{
    dpi::PhysicalPosition,
    event_loop::ActiveEventLoop,
    window::{CursorIcon, ResizeDirection},
};

use crate::{
    app::{App, screen},
    chrome::popup::msg::PopupMsg,
    editor::panes::msg::{PanesMsg, Pick, TabDragStep},
    editor::pointer::{
        commands::Sizing,
        drag::{DRAG_STEP, drag_speed},
    },
    editor::texts::msg::{On, ScrollAfter, TextsMsg},
    frame::derive::{self, layout, pane, scale, text_height},
    layout::msg::{LayoutMsg, Sizing as Border},
    paint,
    paint::Zone,
    search::{msg::SearchMsg, prompt::msg::PromptMsg},
    viewers::msg::{ViewTarget, ViewersMsg},
};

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

    /// Нажатие левой кнопки: срабатывает элемент под указателем по карте кадра.
    pub(crate) fn left_press(&mut self, event_loop: &ActiveEventLoop) {
        // Поле имени в дереве закрывается нажатием мимо, и оно срабатывает как обычное.
        if self.parts.prompt.asking(&[
            crate::search::prompt::msg::PromptKind::Create,
            crate::search::prompt::msg::PromptKind::Rename,
        ]) && !matches!(self.parts.mouse.hovered_target(), paint::Target::Field(_))
        {
            self.send(PromptMsg::Dismiss);
        }
        if self.overlay_press() || self.target_press() || self.zone_press(event_loop) {
            return;
        }
        if let paint::Target::Mark(line) = self.parts.mouse.hovered_target() {
            return self.send(crate::lang::diag::msg::DiagMsg::MarkClick(line));
        }
        if self.parts.mouse.over_bar() {
            self.hover(true);
            self.parts.mouse.reset_clicks();
            self.grab_thumb();
        } else {
            let dragging = self.click();
            self.parts.mouse.set_dragging(dragging);
        }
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
        if self.input_click() || self.find_press() || self.line_press() || self.view_press() {
            return true;
        }
        // Открытый список: строка или шапка под указателем - ему, нажатие мимо закрывает его и
        // достаётся тому, что под указателем.
        if self.parts.popup.menu().is_some() && self.surface.is_some() {
            match self.parts.mouse.hovered_target() {
                paint::Target::Popup(spot) => {
                    let aside = self.parts.mouse.modifiers().shift_key();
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
            paint::Target::Modal(paint::ModalSpot::Head) => {
                let at = self.parts.mouse.window();
                self.send(PopupMsg::HeadPress { at: (at.x, at.y) });
                self.update_cursor_icon();
            }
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
    fn zone_press(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let now = Instant::now();
        match self.parts.mouse.zone() {
            Zone::Edge(direction) => self.resize_window(direction),
            // Всплывающая поверхность вкладки "Клавиши" - часть экрана настроек.
            Zone::Float if self.parts.setup.setup_shown() => self.setup_click(),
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
            // Нажатие в другой панели отдаёт ей клавиши и срабатывает уже в ней.
            Zone::Other => {
                self.refocus(event_loop);
                if self.parts.mouse.zone() != Zone::Other {
                    self.left_press(event_loop);
                }
            }
            Zone::Panel | Zone::Rail => self.pick(),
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
            _ if self.parts.setup.setup_shown() => self.setup_click(),
            _ if crate::session::welcome::is_welcome(&self.parts.files, &self.parts.panes) => {
                self.project(crate::session::msg::SessionMsg::WelcomeClick(target));
            }
            paint::Target::Empty(item) => self.empty_click(item),
            _ => {
                self.focus(false);
                return false;
            }
        }

        true
    }

    /// Клавиши переходят к другой панели; кадр рисуется сразу, чтобы карта попаданий и место
    /// под указателем были уже о ней.
    pub(crate) fn refocus(&mut self, event_loop: &ActiveEventLoop) {
        self.pick_tab(Pick::Pane(None));
        let result = self.draw();
        self.fail_on(result, event_loop);
        self.point();
    }

    /// Отпускание левой кнопки: кончаются все жесты. Отпускание над предпросмотром тоже
    /// заканчивает протяжку выделения и ползунка.
    pub(crate) fn left_release(&mut self) {
        let (panned, pane_sized) = self.parts.mouse.release();
        let dragged = self.parts.popup.moving();
        if dragged {
            self.send(PopupMsg::Release);
        }
        if panned | dragged | self.parts.setup.stop_moving() {
            self.update_cursor_icon();
        }
        self.parts.search.peek_release();
        if self.parts.viewers.preview_dragging() {
            self.send(ViewersMsg::Release);
        }
        if self.parts.mouse.take_tab_press() {
            self.send(PanesMsg::DragTab(TabDragStep::Drop));
        }
        let copy = self.parts.mouse.modifiers().control_key();
        self.send(crate::files::msg::FilesMsg::Release { copy });
        if pane_sized {
            self.redraw();
        }
        if self.parts.mouse.drop_thumb() {
            self.hover(self.parts.mouse.over_bar());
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
    pub(crate) fn title_press(&mut self, button: Option<paint::Button>) {
        let Some(surface) = &self.surface else {
            return;
        };
        let window = surface.window();
        let now = Instant::now();
        let double = self.parts.mouse.title_press(now);
        match button {
            Some(paint::Button::Project) => {
                let at = (self.parts.mouse.window().x, self.parts.mouse.window().y);
                return self.send(crate::session::msg::SessionMsg::ProjectMenu { at });
            }
            Some(paint::Button::Branch) => {
                let checkout = crate::search::prompt::msg::PromptKind::Checkout;
                return self.send(crate::vcs::msg::VcsMsg::Prompt(checkout));
            }
            Some(paint::Button::Minimize) => window.set_minimized(true),
            Some(paint::Button::Maximize) => window.set_maximized(!window.is_maximized()),
            Some(paint::Button::Close) => self.close_window(),
            None if double => {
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
        if self.parts.mouse.hover_bar(hovered)
            && let Some(surface) = &self.surface
        {
            self.parts.texts.bar_touched(Instant::now());
            surface.window().request_redraw();
        }
    }

    /// Указатель сдвинулся в точку `position` окна: тянутое идёт за ним, место под ним
    /// ищется заново.
    pub(crate) fn cursor_moved(&mut self, position: PhysicalPosition<f64>) {
        if self.parts.mouse.pane_sizing() {
            self.send(PanesMsg::PullPanes { x: position.x });
        }
        let Some(window) = screen(&self.surface) else {
            return;
        };
        if let Some(sizing) = self.parts.mouse.border() {
            // Колонка авторов тянется от своего левого края.
            let left = match sizing {
                Border::Blame => layout(&self.parts, window).blame.left as f64,
                _ => 0.0,
            };
            let at = position.x - left;
            self.send(LayoutMsg::Pull { sizing, at });
        }
        if self.parts.popup.moving() {
            let at = (position.x, position.y);
            self.send(PopupMsg::HeadPull { at });
        }
        if self.parts.setup.head_pull(position) {
            self.redraw();
        }
        self.parts.mouse.moved_to(position);
        self.point();
        if let Some((from, spot)) = self.parts.mouse.tab_press() {
            let at = (position.x, position.y);
            self.send(PanesMsg::DragTab(TabDragStep::Pull { at, from, spot }));
        }
        self.pull_tree();
        if let Some(grip) = self.parts.mouse.thumb_grab_offset() {
            self.drag_thumb(grip);
        } else if !self.parts.mouse.dragging() {
            self.hover(self.parts.mouse.over_bar());
            self.update_cursor_icon();
            self.tell_problem();
            self.tell_pointer(true);
        }
        self.pull_peek();
        if self.parts.viewers.preview_dragging() {
            let at = (position.x, position.y);
            self.send(ViewersMsg::PreviewDrag { at });
        }
        self.input_pull();
        if self.parts.mouse.panning() {
            let at = (position.x, position.y);
            self.send(ViewersMsg::Pan { at });
        }
        self.drag();
        // С этого кадра начинается автопрокрутка, даже если выделение не изменилось.
        if self.drag_speed() != (0.0, 0.0) {
            self.redraw();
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
            || self.parts.setup.moving()
            || self.parts.popup.moving()
            || self.parts.files.tree_dragging();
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

    /// Нажатие на полосе прокрутки: ползунок берётся в месте нажатия, а нажатие мимо него
    /// ставит ползунок серединой под указатель.
    pub(crate) fn grab_thumb(&mut self) {
        let (Some((area, scale)), Some(editor)) = (
            derive::sheet(
                &self.parts,
                screen(&self.surface),
                self.parts.panes.active(),
            ),
            self.parts.texts.shown(),
        ) else {
            return;
        };
        if let Some((top, length)) = paint::thumb(area.height, scale, editor) {
            let grip = self.parts.mouse.at().y - top;
            let grip = if (0.0..length).contains(&grip) {
                grip
            } else {
                length / 2.0
            };
            self.parts.mouse.grab_thumb(grip);
            self.drag_thumb(grip);
        }
    }

    /// Ведёт за указателем ползунок, взятый на `grip` пикселей ниже своего верха.
    pub(crate) fn drag_thumb(&mut self, grip: f64) {
        let active = self.parts.panes.active();
        // Доезд увёл бы ползунок из-под указателя.
        if self.surface.is_some() && active < self.parts.panes.len() {
            self.parts.texts.stop_glide();
        }
        let (Some(surface), Some(editor)) = (
            &self.surface,
            self.parts.texts.at(self.parts.panes.get(active)),
        ) else {
            return;
        };
        let window = surface.window();
        let lines = paint::thumb_scroll(
            self.parts.mouse.at().y - grip,
            pane(&self.parts, window).height,
            scale(&self.parts, window),
            editor,
        );
        if self
            .parts
            .texts
            .apply(self.parts.panes.get(active), Command::Scroll(lines))
        {
            window.request_redraw();
        }
    }
}

impl App {
    /// Протяжка: выделение тянется до указателя; указатель за краем текста считается стоящим
    /// на крайней целой строке. Область просмотра не двигается, это дело `drag_scroll`.
    pub(crate) fn drag(&mut self) {
        let (Some(surface), true) = (&self.surface, self.parts.mouse.dragging()) else {
            return;
        };
        let y = self
            .parts
            .mouse
            .at()
            .y
            .clamp(0.0, text_height(&self.parts, surface.window()) - 1.0);
        if let Some(cursor) = self.pointed(y) {
            let select = true;
            self.send(TextsMsg::Apply {
                on: On::Shown,
                command: Command::Place { cursor, select },
                scroll: ScrollAfter::Stay,
            });
        }
    }

    /// Скорость автопрокрутки вниз, в строках в секунду, и вправо, в символах в секунду: не ноль,
    /// пока при протяжке указатель стоит за краем текста. Правым краем служит полоса прокрутки:
    /// в окне во весь экран указателю некуда уйти правее.
    pub(crate) fn drag_speed(&mut self) -> (f64, f64) {
        let (Some(surface), Some(editor), true) = (
            &self.surface,
            self.parts.texts.shown(),
            self.parts.mouse.dragging(),
        ) else {
            return (0.0, 0.0);
        };
        let window = surface.window();
        let scale = scale(&self.parts, window);
        let (width, at) = (pane(&self.parts, window).width, self.parts.mouse.at());
        let cell = f64::from(self.painter.cell_width(scale));
        let numbers = width as f64 - self.painter.text_columns(width, scale, editor) * cell;
        let line_height = paint::line_height(scale) as f64;

        (
            drag_speed(at.y, 0.0, text_height(&self.parts, window), line_height),
            drag_speed(at.x, numbers, paint::bar_left(width, scale) as f64, cell),
        )
    }

    /// Шаг автопрокрутки: область просмотра едет в сторону указателя.
    /// Возвращает, нужен ли следующий кадр.
    pub(crate) fn drag_scroll(&mut self, now: Instant) -> bool {
        let active = self.parts.panes.active();
        let (down, right) = self.drag_speed();
        let (true, true) = (active < self.parts.panes.len(), (down, right) != (0.0, 0.0)) else {
            self.parts.mouse.drag_rest();

            return false;
        };
        // Первый шаг только запоминает время: путь считается от него.
        let Some(before) = self.parts.mouse.drag_tick(now) else {
            return true;
        };
        let elapsed = (now - before).as_secs_f64().min(DRAG_STEP);
        let scrolled = self.parts.texts.apply(
            self.parts.panes.get(active),
            Command::Scroll(down * elapsed),
        );
        let Some(path) = self.parts.panes.get(active).map(Path::to_owned) else {
            return scrolled;
        };
        let left = |app: &App| app.parts.texts.at(Some(&path)).map(Editor::left);
        let before = left(self);
        let columns = right * elapsed;
        self.send(TextsMsg::Slide {
            path: path.clone(),
            columns,
        });

        left(self) != before || scrolled
    }
}
