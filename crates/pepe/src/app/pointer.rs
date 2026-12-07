//! Мышь: клик, протяжка выделения с автопрокруткой, колесо и тачпад, полоса прокрутки, края
//! окна.

use std::time::{Duration, Instant};

use pepe_core::{Command, Cursor};
use winit::{
    dpi::PhysicalPosition,
    event::{MouseScrollDelta, TouchPhase},
    event_loop::ActiveEventLoop,
    keyboard::ModifiersState,
    window::{CursorIcon, ResizeDirection},
};

use super::{App, Follow, Zone, layout, pane, scale, servers::Places, text_height};
use crate::{
    paint,
    scroll::{TOUCHPAD_SPEED, WHEEL_LINES, Wheel},
};

/// Наибольший учитываемый интервал между кадрами автопрокрутки, в секундах.
const DRAG_STEP: f64 = 0.05;
/// Наибольшее время между нажатиями двойного клика.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// Нажатия подряд в одно место `T`: второе - двойное, третье - тройное.
pub(super) struct Clicks<T> {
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
    pub(super) fn press(&mut self, now: Instant, place: T) -> usize {
        let again =
            (self.last.as_ref()).is_some_and(|(at, was)| *was == place && now - *at < DOUBLE_CLICK);
        self.count = if again { self.count + 1 } else { 1 };
        self.last = Some((now, place));

        self.count
    }

    /// Следующее нажатие считается первым.
    pub(super) fn reset(&mut self) {
        self.last = None;
    }
}

/// Путь колеса или пальцев в строках на один пункт кегля.
const ZOOM_LINES: f64 = 3.0;
/// Доля щипка на один пункт кегля.
const PINCH_STEP: f64 = 0.08;

/// Ширина полосы у края окна, за которую меняют его размер.
const EDGE: f32 = 5.0;

/// Кому достаётся колесо.
#[derive(Clone, Copy, Debug, PartialEq)]
enum WheelTarget {
    /// Список окошка поиска по проекту.
    Grep,
    /// Длинный всплывающий список.
    Menu,
    /// Список окошка поиска файла.
    Finder,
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
        let pane = self.mouse.zone == Zone::Pane;
        let long_menu = (self.menu.as_ref()).is_some_and(|menu| menu.count() > super::menu::FEW);
        let zone = self.mouse.zone;
        match zone {
            _ if self.grepping() && pane && !self.over_peek() => WheelTarget::Grep,
            _ if long_menu && self.over_menu() => WheelTarget::Menu,
            _ if self.listing_modal() && pane => WheelTarget::Finder,
            Zone::Panel => WheelTarget::Panel,
            Zone::Tabs => WheelTarget::Tabs,
            Zone::Bar => WheelTarget::Nothing,
            Zone::Pane if self.setup.shown.is_some() => WheelTarget::Setup,
            _ if self.setup.shown.is_some() || self.is_welcome() => WheelTarget::Nothing,
            Zone::Pane if self.shown_picture().is_some() => WheelTarget::Picture,
            Zone::Pane if self.shown_archive().is_some() => WheelTarget::Archive,
            Zone::Pane if self.shown_pdf().is_some() => WheelTarget::Pdf,
            _ => WheelTarget::Text,
        }
    }

    /// Колесо мыши или жест тачпада.
    pub(super) fn wheel_event(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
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
                    && menu
                        .scroll
                        .wheel(wheel, Instant::now(), menu.count(), super::menu::FEW)
                {
                    self.redraw();
                }
            }
            WheelTarget::Finder => {
                let wheel = self.wheel(delta, phase);
                let (count, page) = (self.find.hits.len(), self.finder_page());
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
                if self.archive_wheel(wheel) {
                    self.redraw();
                }
            }
            WheelTarget::Pdf => {
                let wheel = self.wheel(delta, phase);
                if self.pdf_wheel(wheel) {
                    self.redraw();
                }
            }
            WheelTarget::Text => self.wheel_text(delta, phase),
            // Колесо и пальцы сдвигают колонку сразу, без доезда и инерции.
            WheelTarget::Setup => match self.wheel(delta, phase) {
                Wheel::Push(lines) | Wheel::Drag(lines) => {
                    let line = self.surface.as_ref().map_or(20.0, |surface| {
                        paint::line_height(scale(surface.window(), self.split)) as f64
                    });
                    self.roll_setup((lines * line) as f32);
                }
                Wheel::Release => {}
            },
            WheelTarget::Nothing => {}
        }
    }

    /// Колесо над текстом: прокрутка по вертикали и по горизонтали.
    fn wheel_text(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        // Текст сдвинется под указателем: подсказка о слове уже не о том.
        self.hide_info();
        let (Some(surface), Some(editor)) = (&self.surface, self.tabs.get_mut(self.active)) else {
            return;
        };
        let (window, now) = (surface.window(), Instant::now());
        let scale = scale(window, self.split);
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
                    window.request_redraw();
                }
                if across != 0.0 {
                    self.sideways.push(-f64::from(across) * WHEEL_LINES, now);
                    window.request_redraw();
                }
            }
            // Жест идёт по той оси, по которой пальцы сдвинулись дальше.
            MouseScrollDelta::PixelDelta(pixels)
                if phase != TouchPhase::Ended && pixels.x.abs() > pixels.y.abs() =>
            {
                let cell = f64::from(self.painter.cell_width(scale));
                self.sideways.stop();
                if self.slide(-pixels.x * TOUCHPAD_SPEED / cell) {
                    self.redraw();
                }
            }
            MouseScrollDelta::PixelDelta(_) => {
                let wheel = super::wheel_of(delta, phase, paint::line_height(scale) as f64);
                let scroll = |lines| editor.apply(Command::Scroll(lines));
                if self.scroller.feed(wheel, now, scroll) {
                    window.request_redraw();
                }
            }
        }
    }

    /// Щипок тачпада над текстом меняет кегль, как Ctrl+колесо.
    pub(super) fn pinch(&mut self, delta: f64, phase: TouchPhase) {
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

    /// Нажатие левой кнопки.
    pub(super) fn left_press(&mut self, event_loop: &ActiveEventLoop) {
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
        // Щелчок по ссылке в подсказке о слове открывает её браузером.
        let window = (self.mouse.window.x, self.mouse.window.y);
        if self.mouse.zone == Zone::Pane
            && let Some((_, url)) = self.painter.info_link_at(window)
        {
            let url = url.to_owned();
            return self.open_url(&url);
        }
        let question = self.question().is_some();
        match self.mouse.zone {
            Zone::Edge(direction) => return self.resize_window(direction),
            // Предпросмотр нажатий не принимает: его правят в тексте слева.
            Zone::Aside => return,
            Zone::AsideGrip => return self.mouse.sizing = true,
            Zone::BlameGrip => return self.mouse.blame_sizing = true,
            Zone::Title(button) => return self.title_press(button, event_loop),
            // Двойное нажатие на границе возвращает панели ширину по умолчанию.
            Zone::Grip if self.mouse.grip_clicks.press(Instant::now(), Zone::Grip) > 1 => {
                self.split.panel = super::PANEL_WIDTH;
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
                self.focus_pane(None);
                if self.mouse.zone == Zone::Other {
                    return;
                }
                return self.left_press(event_loop);
            }
            Zone::Panel => return self.pick(),
            Zone::Tabs => return self.tab(),
            Zone::Bar => return,
            Zone::Status => return,
            Zone::Pane if self.setup.shown.is_some() => return self.setup_click(),
            Zone::Pane if self.is_welcome() => return self.greet_click(),
            // Пока на экране вопрос о файле, текст под ним не нажимается.
            Zone::Pane if question => {
                if let paint::Hover::Question(button) = self.mouse.hot {
                    self.answer(button, event_loop);
                }
                return;
            }
            Zone::Pane => self.focus(false),
        }
        if self.mark_click() {
            return;
        }
        // Полоса могла появиться или пропасть под неподвижным указателем.
        self.hover(self.over_bar());
        if self.mouse.hovered {
            self.mouse.clicks.reset();
            self.grab();
        } else {
            self.mouse.dragging = self.click();
        }
    }

    /// Отпускание левой кнопки: кончаются все жесты. Отпускание над предпросмотром тоже
    /// заканчивает протяжку выделения и ползунка.
    pub(super) fn left_release(&mut self) {
        if self.mouse.panning.take().is_some() {
            self.aim();
        }
        self.mouse.input_drag = false;
        self.peek_release();
        (self.mouse.sizing, self.mouse.resizing, self.mouse.dragging) = (false, false, false);
        self.mouse.blame_sizing = false;
        self.drop_dragged_tab();
        if std::mem::take(&mut self.mouse.pane_sizing) {
            self.redraw();
        }
        if self.mouse.grabbed.take().is_some() {
            self.hover(self.over_bar());
            self.aim();
        }
    }

    /// Нажатие у края окна: композитор меняет размер окна, пока кнопка зажата.
    pub(super) fn resize_window(&mut self, direction: ResizeDirection) {
        if let Some(surface) = &self.surface
            && let Err(error) = surface.window().drag_resize_window(direction)
        {
            log!("размер окна не меняется: {error}");
        }
    }

    /// Нажатие в заголовке: кнопка окна срабатывает; двойное нажатие разворачивает окно или
    /// возвращает прежний размер, одиночное начинает перенос окна.
    pub(super) fn title_press(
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
            Some(paint::Button::Branch) => return self.ask(super::Ask::Checkout),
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

    /// Стоит ли указатель на полосе прокрутки.
    pub(super) fn over_bar(&self) -> bool {
        let (Some(surface), Some(editor)) = (&self.surface, self.tabs.get(self.active)) else {
            return false;
        };
        let window = surface.window();
        let (size, scale) = (pane(window, self.split), scale(window, self.split));

        self.mouse.at.x >= paint::bar_left(size.width, scale) as f64
            && (0.0..text_height(window, self.split)).contains(&self.mouse.at.y)
            && paint::thumb(size.height, scale, editor).is_some()
    }

    /// Указатель встал на полосу прокрутки или сошёл с неё: она видна, пока он на ней.
    pub(super) fn hover(&mut self, hovered: bool) {
        if std::mem::replace(&mut self.mouse.hovered, hovered) != hovered
            && let Some(surface) = &self.surface
        {
            self.scrolled = Some(Instant::now());
            surface.window().request_redraw();
        }
    }

    /// Часть окна под указателем и его место относительно редактора: считаются заново после
    /// движения мыши и смены раскладки окна.
    pub(super) fn point(&mut self) {
        let Some(surface) = &self.surface else {
            return;
        };
        let window = surface.window();
        let (layout, at) = (layout(window, self.split), self.mouse.window);
        let scale = scale(window, self.split);
        let size = window.inner_size();
        let zone =
            if let Some(direction) =
                edge(at, (size.width, size.height), scale).filter(|_| !window.is_maximized())
            {
                Zone::Edge(direction)
            } else if at.y < layout.title.height as f64 {
                let (project, branch) = self.heading();
                let heading = paint::Heading {
                    project: &project,
                    branch: &branch,
                };
                let button = (self.painter).title_button(at.x, layout.title.width, scale, heading);
                // В окне просмотра ветку не переключают.
                Zone::Title(button.filter(|button| {
                    *button != paint::Button::Branch || self.review.base.is_none()
                }))
            } else if at.y >= layout.status.top as f64 {
                Zone::Status
            } else if paint::on_grip(at.x, layout.panel, scale) {
                Zone::Grip
            } else if at.x < (layout.panel.left + layout.panel.width) as f64 {
                Zone::Panel
            } else if paint::pane_gap(&layout)
                .is_some_and(|(from, gap)| (from as f64..(from + gap) as f64).contains(&at.x))
            {
                Zone::PaneGrip
            } else if layout.other.width > 0
                && (layout.other.left as f64..(layout.other.left + layout.other.width) as f64)
                    .contains(&at.x)
            {
                Zone::Other
            } else if layout.island && at.x >= (layout.sheet.left + layout.sheet.width) as f64 {
                // Зазор между островами - граница предпросмотра.
                match at.x < layout.preview.left as f64 {
                    true => Zone::AsideGrip,
                    false => Zone::Aside,
                }
            } else if at.y < (layout.tabs.top + layout.tabs.height) as f64 {
                Zone::Tabs
            } else if at.y < layout.pane.top as f64 && layout.bar.height > 0 {
                Zone::Bar
            } else if layout.blame.width > 0
                && paint::on_edge(at.x - layout.blame.left as f64, layout.blame.width, scale)
            {
                Zone::BlameGrip
            } else if paint::on_edge(at.x - layout.pane.left as f64, layout.pane.width, scale)
                && layout.preview.width > 0
            {
                Zone::AsideGrip
            } else if layout.preview.width > 0 && at.x >= layout.preview.left as f64 {
                Zone::Aside
            } else {
                Zone::Pane
            };
        // Подсветка кнопки окна и границы панелей следует за указателем.
        let lit = |zone| matches!(zone, Zone::Title(_) | Zone::Grip | Zone::PaneGrip);
        let old = std::mem::replace(&mut self.mouse.zone, zone);
        if old != zone && (lit(old) || lit(zone)) {
            window.request_redraw();
        }
        self.mouse.at = PhysicalPosition::new(
            at.x - layout.pane.left as f64,
            at.y - layout.pane.top as f64,
        );
        let (hot, pointing) = self.under(&layout, scale);
        self.mouse.pointing = pointing;
        if std::mem::replace(&mut self.mouse.hot, hot) != hot {
            self.painter.hover(hot);
            self.redraw();
        }
    }

    /// Нажимаемое место под указателем: что подсветить и нужна ли руке-указателю рука.
    fn under(&mut self, layout: &paint::Layout, scale: f32) -> (paint::Hover, bool) {
        use paint::Hover;
        let at = self.mouse.window;
        // Поле ввода: рамка подсвечена, указатель текстовый.
        if let Some((id, ..)) = self.field_under() {
            return (Hover::Field(id), false);
        }
        // Окошко веток поверх окна: строка под указателем подсвечена.
        if let Some(row) = self.branch_under() {
            return (Hover::Line(row), true);
        }
        // Меню поверх окна забирает указатель над своими строками где угодно.
        if self.menu.as_ref().is_some_and(|menu| menu.window) && self.menu_row().is_some() {
            return (Hover::Nothing, true);
        }
        match self.mouse.zone {
            Zone::Title(button) => (Hover::Nothing, button.is_some()),
            Zone::Bar => match self.bar_action_under() {
                Some(button) => (Hover::Bar(button), true),
                None => (Hover::Nothing, false),
            },
            Zone::Panel => {
                let panel = layout.panel;
                let (x, y) = (at.x - panel.left as f64, at.y - panel.top as f64);
                if self.painter.on_footer(x, y, panel.height, scale) {
                    return (Hover::Footer, true);
                }
                let line = paint::row_height(scale) as f64;
                let head = self.head_height(scale) as f64;
                if y < head {
                    let spot =
                        (self.painter).head_at((x, y), panel.width, scale, self.head().view());
                    return (spot.map_or(Hover::Nothing, Hover::Head), spot.is_some());
                }
                let row = match self.find.listing {
                    true => self.find.hits_scroll.row_at(y - head, line),
                    false => paint::tree_row(y - head, scale, &self.tree),
                };
                let rows = match self.find.listing {
                    true => self.find.hits.len(),
                    false => self.tree.nodes().len(),
                };

                (Hover::Row(row), row < rows)
            }
            Zone::Tabs | Zone::Other => match self.tab_hit() {
                Some((index, close)) => (Hover::Tab(index, close), true),
                None => (Hover::Nothing, false),
            },
            Zone::Pane => {
                let (pane, point) = (layout.pane, (self.mouse.at.x, self.mouse.at.y));
                // Ссылка в описании подсказки о слове: подсветка и рука.
                if let Some((link, _)) = self.painter.info_link_at((at.x, at.y)) {
                    return (Hover::InfoLink(link), true);
                }
                if self.find.asking(&[super::Ask::Find])
                    && let Some(button) = self.painter.findbar_at(point, scale, pane)
                {
                    return (button.map_or(Hover::Nothing, Hover::Find), button.is_some());
                }
                // Кнопка проигрывания видео: подсветка и рука.
                if self.play_under() {
                    return (Hover::Play, true);
                }
                // Кнопка масштаба картинки: подсветка и рука.
                if let Some(button) = self.zoom_button_under() {
                    return (Hover::Zoom(button), true);
                }
                // Миниатюра страницы PDF: подсветка и рука.
                if let Some(page) = self.thumb_under() {
                    return (Hover::Thumb(page), true);
                }
                // Кнопка распаковки во вкладке архива: подсветка и рука.
                if let Some(hover) = self.archive_hover() {
                    return (hover, true);
                }
                if self.listing_modal() {
                    let top = self.find.hits_scroll.top();
                    let count = self.find.hits.len();
                    let row = (self.painter)
                        .finder_at(point, scale, (pane, true, count), top)
                        .flatten();
                    let hover = row.map_or(Hover::Nothing, Hover::Line);

                    return (hover, row.is_some());
                }
                if self.grepping() {
                    let top = self.find.grep.scroll.top();
                    let count = self.find.grep.entries().len();
                    let row = (self.painter)
                        .finder_at(point, scale, (pane, false, count), top)
                        .flatten()
                        // В пустом списке на месте первой строки - подсказка о близком имени.
                        .filter(|&row| {
                            row < count.max(usize::from(self.find.grep.guess.is_some()))
                        });
                    let hover = row.map_or(Hover::Nothing, Hover::Line);

                    return (hover, row.is_some());
                }
                if let Some(question) = self.question() {
                    let parts = (
                        question.title,
                        question.name.as_str(),
                        question.text,
                        question.buttons,
                    );
                    let button = self.painter.question_button(point, scale, parts, pane);

                    return (
                        button.map_or(Hover::Nothing, Hover::Question),
                        button.is_some(),
                    );
                }
                if self.menu.is_some() {
                    return match self.menu_spot() {
                        Some(spot @ paint::PopupSpot::Filter(_)) => (Hover::Popup(spot), true),
                        spot => (
                            Hover::Nothing,
                            matches!(spot, Some(paint::PopupSpot::Row(_))),
                        ),
                    };
                }
                if self.setup.shown.is_some() {
                    let spot = self.setup_spot();

                    return (spot.map_or(Hover::Nothing, Hover::Form), spot.is_some());
                }
                if self.is_welcome() {
                    let row = paint::welcome_row(&mut self.painter, point, pane, scale)
                        .filter(|&row| row <= self.session.recent.len());

                    return (row.map_or(Hover::Nothing, Hover::Welcome), row.is_some());
                }

                // Знак свёртки и реализаций подсвечен, если над ним не стоит окошко.
                if let Some(line) = self.sign_under().filter(|_| self.pane_free()) {
                    return (Hover::Sign(line), true);
                }
                // Плашка свёрнутого: щелчок по ней разворачивает свёртку.
                if let Some((line, _)) = self.plate_under().filter(|_| self.pane_free()) {
                    return (Hover::Plate(line), true);
                }

                (Hover::Nothing, self.mark_under().is_some())
            }
            _ => (Hover::Nothing, false),
        }
    }

    /// Свёртка, плашка которой стоит под указателем.
    fn plate_under(&self) -> Option<(usize, usize)> {
        let (surface, editor) = (self.surface.as_ref()?, self.tabs.get(self.active)?);
        let window = surface.window();
        let (height, scale) = (pane(window, self.split).height, scale(window, self.split));
        let at = (self.mouse.at.x, self.mouse.at.y);

        (editor.buffer().is_supported())
            .then(|| self.painter.plate_at(at, height, scale, editor))
            .flatten()
    }

    /// Строка, знак свёртки или реализаций которой стоит под указателем.
    fn sign_under(&self) -> Option<usize> {
        let (surface, editor) = (self.surface.as_ref()?, self.tabs.get(self.active)?);
        let window = surface.window();
        let (height, scale) = (pane(window, self.split).height, scale(window, self.split));
        let at = (self.mouse.at.x, self.mouse.at.y);
        let decor = self.signs(editor);
        let painter = &self.painter;

        (painter
            .fold_at(at, height, scale, editor, &decor)
            .map(|(line, _)| line))
        .or_else(|| (painter.contract_at(at, height, scale, editor, &decor)).map(|(line, _)| line))
        .or_else(|| painter.up_at(at, height, scale, editor, &decor))
    }

    /// Вид указателя: текстовый над текстом и полями ввода, стрелка над полосой прокрутки, вкладками и панелью,
    /// двойная стрелка на границе панели.
    pub(super) fn aim(&mut self) {
        let grabbing = self.mouse.tab_drag.is_some_and(|drag| drag.moving);
        if grabbing
            && std::mem::replace(&mut self.mouse.icon, CursorIcon::Grabbing) != CursorIcon::Grabbing
            && let Some(surface) = &self.surface
        {
            surface.window().set_cursor(CursorIcon::Grabbing);
        }
        // Посреди жеста вид указателя не меняется.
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
        // Над знаками свёртки и реализаций в колонке номеров строк указатель - рука.
        let folding = self.sign_under().is_some() || self.plate_under().is_some();
        // Под окошком поиска по проекту основной редактор не нарисован: над предпросмотром
        // указатель текстовый, над остальным - стрелка.
        let (grepping, peek) = (self.grepping(), self.over_peek());
        let folding = folding && !grepping;
        let picture = self.over_picture();
        let icon = match self.mouse.zone {
            Zone::Edge(direction) => CursorIcon::from(direction),
            Zone::Grip | Zone::PaneGrip | Zone::AsideGrip | Zone::BlameGrip => CursorIcon::EwResize,
            _ if matches!(self.mouse.hot, paint::Hover::Field(_)) => CursorIcon::Text,
            _ if self.mouse.pointing => CursorIcon::Pointer,
            // Картинку тянут ладонью: сжатой, пока кнопка зажата.
            Zone::Pane if self.mouse.panning.is_some() => CursorIcon::Grabbing,
            Zone::Pane if picture => CursorIcon::Grab,
            Zone::Pane if peek => CursorIcon::Text,
            Zone::Pane if folding && self.setup.shown.is_none() => CursorIcon::Pointer,
            // Над словом-ссылкой указатель - рука.
            Zone::Pane if self.defs.link.is_some() && !self.mouse.hovered => CursorIcon::Pointer,
            // Над картинкой и файлом без текста выделять нечего.
            Zone::Pane
                if !self.mouse.hovered
                    && self.setup.shown.is_none()
                    && !self.grepping()
                    && self.tabs.get(self.active).is_some_and(|editor| {
                        editor.buffer().is_supported()
                            && super::view::ViewKind::of(editor.buffer().path()).edits_text()
                    }) =>
            {
                CursorIcon::Text
            }
            _ => CursorIcon::Default,
        };
        if std::mem::replace(&mut self.mouse.icon, icon) != icon
            && let Some(surface) = &self.surface
        {
            surface.window().set_cursor(icon);
        }
    }

    /// Нажатие на полосе прокрутки: ползунок берётся в месте нажатия, а нажатие мимо него
    /// ставит ползунок серединой под указатель.
    pub(super) fn grab(&mut self) {
        let (Some(surface), Some(editor)) = (&self.surface, self.tabs.get(self.active)) else {
            return;
        };
        let window = surface.window();
        let (height, scale) = (pane(window, self.split).height, scale(window, self.split));
        if let Some((top, length)) = paint::thumb(height, scale, editor) {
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
    pub(super) fn pull(&mut self, grip: f64) {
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
    pub(super) fn pointed(&self, y: f64) -> Option<Cursor> {
        let window = self.surface.as_ref()?.window();

        self.painter.locate(
            self.mouse.at.x,
            y,
            pane(window, self.split).height,
            scale(window, self.split),
            self.tabs.get(self.active)?,
        )
    }

    /// Нажатие кнопки мыши: курсор под указатель, с Shift - с выделением; второе нажатие
    /// в то же место выделяет слово. Возвращает, начинается ли протяжка.
    pub(super) fn click(&mut self) -> bool {
        self.file_ops.doomed = None;
        // Щелчок по знаку в колонке номеров строк сворачивает или разворачивает код.
        if let Some(surface) = &self.surface
            && let Some(editor) = self.tabs.get(self.active)
        {
            let window = surface.window();
            let (height, scale) = (pane(window, self.split).height, scale(window, self.split));
            let at = (self.mouse.at.x, self.mouse.at.y);
            let decor = self.signs(editor);
            // Щелчок по знаку у метода, реализующего метод интерфейса, ведёт к этому методу.
            if let Some(line) = self.painter.up_at(at, height, scale, editor, &decor) {
                let parsed = self.known.get(editor.buffer().path());
                let target =
                    parsed.and_then(|parsed| parsed.ups.iter().find(|up| up.line == line).cloned());
                self.mouse.clicks.reset();
                if let Some(up) = target {
                    self.go(up.file, Some(up.at));
                }

                return false;
            }
            // Щелчок по знаку у интерфейса или его метода показывает реализации.
            if let Some((line, column)) =
                self.painter.contract_at(at, height, scale, editor, &decor)
            {
                self.mouse.clicks.reset();
                let cursor = Cursor { line, column };
                self.apply_silently(
                    Command::Place {
                        cursor,
                        select: false,
                    },
                    Follow::Stay,
                );
                let spot = (at.0, at.1 + paint::line_height(scale) as f64 / 2.0);
                self.define(Places::Implementation, Some(spot));

                return false;
            }
            let fold = (self.painter.fold_at(at, height, scale, editor, &decor))
                .or_else(|| self.painter.plate_at(at, height, scale, editor));
            if let Some((head, last)) = fold {
                self.mouse.clicks.reset();
                self.apply_silently(Command::Fold(head, last), Follow::Stay);

                return false;
            }
        }
        let Some(cursor) = self.pointed(self.mouse.at.y) else {
            self.mouse.clicks.reset();

            return false;
        };
        // Нажатия подряд в одно место: второе выделяет слово, третье - строку.
        let clicks = self.mouse.clicks.press(Instant::now(), cursor);
        let double = clicks > 1;
        let select = self.mouse.modifiers.shift_key();
        match (double, self.under_pointer()) {
            (true, _) if clicks >= 3 => self.select_line(cursor.line),
            (true, Some(letter)) => {
                self.apply_silently(Command::SelectWord(letter), Follow::Reveal)
            }
            // Место клика уже на экране: подтягивание сдвинуло бы текст под указателем, и протяжка
            // тут же выделила бы соседний символ.
            _ => self.apply_silently(Command::Place { cursor, select }, Follow::Stay),
        }
        // Ctrl+щелчок: переход к определению того, по чему щёлкнули; протяжки он не начинает.
        if self.mouse.modifiers.control_key() && !double && !self.opening() {
            match self.defs.url.clone() {
                Some(url) => self.open_url(&url),
                None => self.define(Places::Definition, None),
            }

            return false;
        }

        !double
    }

    /// Выделяет строку `line` целиком; курсор встаёт в её конец.
    pub(super) fn select_line(&mut self, line: usize) {
        let Some(editor) = self.tabs.get(self.active) else {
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
        let window = self.surface.as_ref()?.window();

        self.painter.cell(
            self.mouse.at.x,
            self.mouse.at.y,
            pane(window, self.split).height,
            scale(window, self.split),
            self.tabs.get(self.active)?,
        )
    }

    /// Протяжка: выделение тянется до указателя; указатель за краем текста считается стоящим
    /// на крайней целой строке. Область просмотра не двигается, это дело `drag_scroll`.
    pub(super) fn drag(&mut self) {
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
    pub(super) fn drag_speed(&mut self) -> (f64, f64) {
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
    pub(super) fn drag_scroll(&mut self, now: Instant) -> bool {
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

        self.slide(right * elapsed) | scrolled
    }
}

/// Скорость автопрокрутки в строках или символах в секунду для указателя в точке `at` оси, вдоль
/// которой текст занимает отрезок от `from` до `to`, при строке или символе размером `unit`:
/// ноль внутри текста, за краем растёт с расстоянием до него.
fn drag_speed(at: f64, from: f64, to: f64, unit: f64) -> f64 {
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

/// Край окна размером `size` под точкой `at`, за который меняют размер окна.
fn edge(at: PhysicalPosition<f64>, size: (u32, u32), scale: f32) -> Option<ResizeDirection> {
    let band = f64::from(EDGE * scale);
    let (west, east) = (at.x < band, at.x >= f64::from(size.0) - band);
    let (north, south) = (at.y < band, at.y >= f64::from(size.1) - band);

    match (north, south, west, east) {
        (true, _, true, _) => Some(ResizeDirection::NorthWest),
        (true, _, _, true) => Some(ResizeDirection::NorthEast),
        (_, true, true, _) => Some(ResizeDirection::SouthWest),
        (_, true, _, true) => Some(ResizeDirection::SouthEast),
        (true, ..) => Some(ResizeDirection::North),
        (_, true, ..) => Some(ResizeDirection::South),
        (_, _, true, _) => Some(ResizeDirection::West),
        (_, _, _, true) => Some(ResizeDirection::East),
        _ => None,
    }
}

/// Мышь: где указатель, над чем, что тянут и прошлые нажатия.
pub(super) struct Mouse {
    /// Указатель мыши в пикселях от левого верхнего угла окна.
    pub(super) window: PhysicalPosition<f64>,
    /// Он же от левого верхнего угла редактора.
    pub(super) at: PhysicalPosition<f64>,
    pub(super) zone: Zone,
    /// Вид указателя, выставленный окну.
    pub(super) icon: CursorIcon,
    /// Нажимаемое место под указателем, подсвеченное, и нужна ли над ним рука-указатель.
    pub(super) hot: paint::Hover,
    pub(super) pointing: bool,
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
    /// Протяжка выделения в поле ввода окошка и нажатия в нём: второе подряд в то же место
    /// выделяет слово.
    pub(super) input_drag: bool,
    pub(super) input_clicks: Clicks<usize>,
    /// Нажатая вкладка, которую можно протянуть в другое место.
    pub(super) tab_drag: Option<super::panes::TabDrag>,
}

impl Default for Mouse {
    fn default() -> Self {
        Self {
            window: PhysicalPosition::default(),
            at: PhysicalPosition::default(),
            zone: Zone::Pane,
            icon: CursorIcon::Text,
            hot: paint::Hover::Nothing,
            pointing: false,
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
            input_drag: false,
            input_clicks: Clicks::default(),
            tab_drag: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn window_edges_resize_and_corners_go_both_ways() {
        let at = |x, y| PhysicalPosition::new(x, y);
        let size = (1000, 500);
        assert_eq!(
            edge(at(2.0, 2.0), size, 1.0),
            Some(ResizeDirection::NorthWest)
        );
        assert_eq!(
            edge(at(998.0, 250.0), size, 1.0),
            Some(ResizeDirection::East)
        );
        assert_eq!(
            edge(at(500.0, 497.0), size, 1.0),
            Some(ResizeDirection::South)
        );
        assert_eq!(edge(at(500.0, 250.0), size, 1.0), None);
    }
}
