//! Указатель: попадание, нажатие, счёт щелчков, захват и перетаскивание, наведение, подсказка.

mod capture;
mod hover;

use std::time::{Duration, Instant};

use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Action, Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction, PassThrough,
    PointerCapture, keys::parent_area, tooltip::TooltipTimer,
};
use crate::{
    exec::{
        Exec, area_stack,
        component::{ComponentId, Step, UserInputKind},
        published::{ViewId, ViewReader, ViewValue},
        view::{
            Area, AreaKey, AreaKind, AreaView, Point, PointerTarget, PointerTargetView, Stack,
            TooltipView,
        },
    },
    registry::{AreaId, default_handler_at},
};

/// Наибольшее время между нажатиями двойного щелчка.
pub(crate) const DOUBLE_CLICK_TIME: Duration = Duration::from_millis(400);

/// Путь при масштабе 1, после которого нажатое перетаскивают.
pub(crate) const DRAG_THRESHOLD: f64 = 5.0;

/// Шаг автопрокрутки и наибольший промежуток между шагами, который в ней считается.
pub(crate) const AUTOSCROLL_INTERVAL: Duration = Duration::from_millis(16);
pub(crate) const AUTOSCROLL_MAX_STEP: Duration = Duration::from_millis(50);

/// Захват указателя нажатой областью.
struct CapturedPointer {
    area: AreaKey,
    spot: HitSpot,
    capture: PointerCapture,
    press_point: Point,
    moved: bool,
    /// Когда был шаг автопрокрутки; `None` - указатель не за краем.
    last_autoscroll: Option<Instant>,
}

/// Место нажатия: область, место в ней, точка.
type ClickTarget = (AreaKey, (usize, usize));

/// Состояние указателя.
#[derive(Default)]
pub(in crate::exec) struct PointerState {
    /// Где указатель; `None` - вне окна.
    position: Option<Point>,
    /// Кому сказано, что указатель над ним.
    hovered: Option<(AreaKey, HitSpot)>,
    pub(in crate::exec) cursor_icon: CursorIcon,
    last_click: Option<(Instant, ClickTarget)>,
    clicks: usize,
    /// После прошлого нажатия была клавиша.
    key_since_click: bool,
    /// Нажатое левой кнопкой: может захватить указатель.
    pressed: Option<(AreaKey, HitSpot, Point)>,
    captured: Option<CapturedPointer>,
    tooltip_timer: TooltipTimer,
    /// Когда подсказка появится сама.
    tooltip_at: Option<Instant>,
}

impl PointerState {
    /// Которое нажатие подряд в место `spot` с `spot`: клавиша между нажатиями рвёт счёт только
    /// в тексте.
    fn count_click(&mut self, now: Instant, spot: ClickTarget, hit_spot: HitSpot) -> usize {
        let torn = std::mem::take(&mut self.key_since_click) && hit_spot == HitSpot::Text;
        let again = !torn
            && (self.last_click.as_ref())
                .is_some_and(|(at, was)| *was == spot && now - *at < DOUBLE_CLICK_TIME);
        self.clicks = if again { self.clicks + 1 } else { 1 };
        self.last_click = Some((now, spot));

        self.clicks
    }

    pub(super) fn note_key(&mut self) {
        self.key_since_click = true;
    }

    /// Нажатое перетаскивают: Esc это отменяет.
    pub(super) fn is_dragging_item(&self) -> bool {
        (self.captured.as_ref()).is_some_and(|it| it.capture == PointerCapture::DragItem)
    }

    /// Компонент `component` сброшен: его захвата нет.
    pub(in crate::exec) fn release_component(&mut self, component: ComponentId) {
        self.pressed
            .take_if(|(area, ..)| area.component == component);
        self.captured.take_if(|it| it.area.component == component);
    }

    /// Ближайший срок: шаг автопрокрутки, подсказка.
    pub(in crate::exec) fn next_deadline(&self) -> Option<Instant> {
        let pull = self.captured.as_ref().and_then(|it| it.last_autoscroll);

        pull.map(|at| at + AUTOSCROLL_INTERVAL)
            .into_iter()
            .chain(self.tooltip_at)
            .min()
    }
}

/// События указателя от окна.
impl Exec {
    /// Кнопка нажата в точке `at`.
    pub fn press(&mut self, at: Point, button: Button) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.pointer.position = Some(at);
        self.announce_user_input(UserInputKind::Press);
        match button {
            Button::Left | Button::Right => self.press_at(at, button),
            Button::Back | Button::Forward => {
                let act = match button {
                    Button::Back => KeyAction::NavBack,
                    _ => KeyAction::NavForward,
                };
                self.route(Action::Key(act), HitSpot::Unnamed, self.focused_area());
            }
            Button::Middle => {}
        }
        self.finish();
    }

    pub fn release(&mut self, at: Point, button: Button) {
        if !self.takes_input() || button != Button::Left {
            return;
        }
        self.begin();
        self.pointer.position = Some(at);
        self.finish_drag(at);
        self.finish();
    }

    pub fn move_pointer(&mut self, at: Point) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.pointer.position = Some(at);
        self.hover();
        if self.pointer.captured.is_some() {
            self.drag(at);
        } else if let Some((area, _)) = self.pointer.hovered.clone() {
            self.push(Step::Input(area, Input::Moved { at }));
        }
        self.finish();
    }

    /// Указатель ушёл из окна: отпускания может не быть, перетаскивание кончено там, где он был.
    pub fn pointer_left(&mut self) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.handle_pointer_lost();
        self.run();
        self.pointer.position = None;
        self.finish();
    }

    pub fn wheel(&mut self, at: Point, delta: MouseScrollDelta, phase: TouchPhase) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.pointer.position = Some(at);
        self.announce_user_input(UserInputKind::Wheel);
        if let Some(area) = self.wheel_target(at) {
            self.push(Step::Input(area, Input::Wheel { at, delta, phase }));
        }
        self.finish();
    }

    /// Жест масштаба на тачпаде над последней точкой указателя.
    pub fn pinch(&mut self, delta: f64, phase: TouchPhase) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        if let Some(at) = self.pointer.position
            && let Some(area) = self.wheel_target(at)
        {
            self.push(Step::Input(area, Input::Pinch { at, delta, phase }));
        }
        self.finish();
    }

    /// Окно закрывают: это ввод фона окна, модальность его не держит.
    pub fn close_requested(&mut self) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.send_to_default_handler(Action::Quit, HitSpot::CloseButton, self.focused_area());
        self.finish();
    }
}

/// Попадание и нажатие.
impl Exec {
    /// В месте ли области точка в `now`.
    fn area_contains(&self, area: &AreaKey, at: Point) -> bool {
        let views = self.views();
        let place = views.place(area);

        place.is_some_and(|(_, place)| place.at(self.now).contains(at))
    }

    /// Область под точкой и что в ней под точкой; `past` - что из ввода идёт мимо неё.
    fn area_at(
        &mut self,
        at: Point,
        past: impl Fn(PassThrough) -> bool,
    ) -> Option<(AreaKey, HitInfo)> {
        let order = self.read::<Stack>(&())?.order.clone();
        for area in order {
            if !self.area_contains(&area, at) {
                continue;
            }
            // Владелец запаниковал - ввода нет.
            if let Some(under) = self.hit_test(&area, at).ok()?
                && !past(under.passes_through)
            {
                return Some((area, under));
            }
        }

        None
    }

    /// Кому колесо в точке `at`; под окошком, которое не пропускает нажатий, - тексту:
    /// затемнение вокруг окошка само не листается.
    fn wheel_target(&mut self, at: Point) -> Option<AreaKey> {
        let (area, under) = self.area_at(at, |past| past.wheel)?;

        Some(
            match under.passes_through.wheel_to_text || self.is_blocked_by_overlay(&area) {
                true => self.text_area(),
                false => area,
            },
        )
    }

    fn press_at(&mut self, at: Point, button: Button) {
        if button == Button::Left {
            self.finish_drag_in_place();
            self.run();
        }
        let pressed = |past: PassThrough| past.pressed(button);
        let Some((area, under)) = self.area_at(at, pressed) else {
            return;
        };
        let act = under.button_action(button);
        if let Some(act) = act
            && let Some(open) = self.opened_by(act, under.spot)
        {
            return self.push(Step::Input(open, Input::Close));
        }
        let Some(lines) = self.close_on_outside_press((&area, &under), button, act.is_some())
        else {
            return;
        };
        self.press_below_overlays((area, under), (at, button), act);
        // Строки ввода, мимо которых нажали, - после нажатия: оно тому, что было под точкой.
        self.run();
        self.close(lines);
    }

    fn close(&mut self, areas: Vec<AreaKey>) {
        for area in areas {
            self.push(Step::Input(area, Input::Close));
            self.run();
        }
    }

    /// Нажатие, которое прошло мимо открытого: фону окна, области под точкой или её действию.
    fn press_below_overlays(
        &mut self,
        (area, under): (AreaKey, HitInfo),
        (at, button): (Point, Button),
        act: Option<Action>,
    ) {
        let pressed = |past: PassThrough| past.pressed(button);
        if self.is_window_frame(&area) {
            return match act {
                Some(act) => match default_handler_at(act, under.spot, at, self.focused_area()) {
                    Some(msg) => self.push(Step::Msg(msg)),
                    None => self.send_to_default_handler(act, under.spot, self.focused_area()),
                },
                None => self.deliver_press((area, under), at, button),
            };
        }
        // Закрытое могло сдвинуть области: под точкой - нынешняя.
        let Some((area, under)) = self.area_at(at, pressed) else {
            return;
        };
        if let Some(area) = (self.focus_target(&area))
            .filter(|it| !under.keeps_focus && !self.input_keeps_focus(it))
        {
            let (pointer, before) = (button == Button::Left, self.focused_area());
            self.push(Step::Focus { area, pointer });
            self.run();
            // Место, которое молчало до выбора (кнопки другой панели), нажатие только выбирает.
            if under.spot == HitSpot::Unnamed && self.focused_area() != before {
                return;
            }
        }
        // Область с фокусом отвечает о точке иначе, чем без него.
        let Some((area, under)) = self.area_at(at, pressed) else {
            return;
        };
        let act = under.button_action(button);
        match act {
            Some(act) if act != Action::Menu => self.route(act, under.spot, area),
            _ => self.deliver_press((area, under), at, button),
        }
    }

    /// Нажатие - владельцу области под точкой.
    fn deliver_press(&mut self, (area, under): (AreaKey, HitInfo), at: Point, button: Button) {
        let spot = under.spot;
        let clicks = (self.pointer).count_click(self.now, (area.clone(), under.click_group), spot);
        if button == Button::Left {
            self.pointer.pressed = Some((area.clone(), spot, at));
        }
        self.push(Step::Input(
            area,
            Input::Pointer {
                at,
                button,
                spot,
                clicks,
            },
        ));
    }

    /// Открытая область, которую открыло то же действие с того же места.
    fn opened_by(&self, act: Action, spot: HitSpot) -> Option<AreaKey> {
        let views = self.views();
        let mut open = views.read::<Stack>(&())?.order.iter();
        let same = |area: &&AreaKey| {
            let cause = views
                .read::<Area>(area)
                .and_then(|view| view.cause.as_ref());

            cause.is_some_and(|cause| (cause.action, cause.spot) == (act, spot))
        };

        open.find(same).cloned()
    }

    fn is_window_frame(&self, area: &AreaKey) -> bool {
        let view = self.read::<Area>(area);

        view.is_some_and(|view| {
            matches!(
                view.kind,
                AreaKind::WindowBackground | AreaKind::ResizeBorder
            )
        })
    }

    /// Граница окна: модальность её не держит.
    fn is_resize_border(&self, area: &AreaKey) -> bool {
        let view = self.read::<Area>(area);

        view.is_some_and(|view| view.kind == AreaKind::ResizeBorder)
    }

    /// Окошки поверх, мимо которых точка в `area`: закрываются ли нажатием мимо и пропускают ли
    /// его. Граница окна выше окошек поверх, но она мимо них и всё пропускает; вопрос о файле
    /// пропускает к строкам ввода.
    fn overlays_above(&self, area: &AreaKey) -> Vec<(AreaKey, (bool, bool))> {
        let (views, rim) = (self.views(), self.is_resize_border(area));
        let kind = |it: &AreaKey| views.read::<Area>(it).map(|view| view.kind);
        let line = (area_stack::ancestors(&views, area).iter())
            .any(|it| matches!(kind(it), Some(AreaKind::InputLine { .. })));
        let question = |view: &AreaView| {
            view.key_handling
                .is_some_and(|keys| keys.context == Context::Question)
        };
        let order = views.read::<Stack>(&()).into_iter();
        let above = order
            .flat_map(|stack| &stack.order)
            .take_while(|it| rim || *it != area);
        let overlay = |it: &AreaKey| {
            let view = views.read::<Area>(it)?;
            match view.kind {
                AreaKind::Overlay {
                    closes_on_outside_click: dismiss,
                    click_through: passes,
                } => {
                    let passes = passes || rim || line && question(view);

                    Some((it.clone(), (dismiss, passes)))
                }
                _ => None,
            }
        };

        above.filter_map(overlay).collect()
    }

    /// Закрыта ли область `area` от указателя окошком поверх, которое его не пропускает.
    fn is_blocked_by_overlay(&self, area: &AreaKey) -> bool {
        self.overlays_above(area)
            .iter()
            .any(|(_, (_, passes))| !passes)
    }

    /// Строки ввода, мимо которых нажали в `area`. Нажатие в окошко поверх - не мимо: оно открыто
    /// над ними.
    fn inputs_clicked_outside(&self, area: &AreaKey) -> Vec<AreaKey> {
        let views = self.views();
        let path = area_stack::ancestors(&views, area);
        let kind = |area: &AreaKey| views.read::<Area>(area).map(|view| view.kind);
        if matches!(path.last().and_then(kind), Some(AreaKind::Overlay { .. })) {
            return Vec::new();
        }
        let closes = |it: &&AreaKey| {
            matches!(
                kind(it),
                Some(AreaKind::InputLine {
                    closes_on_outside_click: true,
                    ..
                })
            ) && !path.contains(it)
        };
        let order = views.read::<Stack>(&()).into_iter();

        order
            .flat_map(|stack| &stack.order)
            .filter(closes)
            .cloned()
            .collect()
    }

    /// Нажатие кнопки `button` в `area` в точку `under` мимо того, что открыто: кто
    /// закрывается нажатием мимо, закрыт; правая закрывает, только если что-то открывает
    /// (`acts`); мимо меню в глухую к нему область или точку - только закрывает. Строки ввода
    /// закрывает только левая кнопка: прошедшее нажатие - в итоге, их закрыть после него.
    /// `None` - нажатие дальше не идёт.
    fn close_on_outside_press(
        &mut self,
        (area, under): (&AreaKey, &HitInfo),
        button: Button,
        acts: bool,
    ) -> Option<Vec<AreaKey>> {
        let missed = self.overlays_above(area);
        let passes = missed.iter().all(|(_, (_, passes))| *passes);
        let menu = missed.iter().any(|(it, _)| self.is_menu(it));
        let closes_menu_only = under.click_only_closes_menu || self.click_only_closes_menu(area);
        let closes_menu_only = menu && button == Button::Left && closes_menu_only;
        let closes = button == Button::Left || acts;
        let dismissed = missed
            .into_iter()
            .filter(|(_, (dismiss, _))| *dismiss && closes);
        let closing: Vec<_> = dismissed.map(|(area, _)| area).collect();
        let lines = match passes && button == Button::Left {
            true => self.inputs_clicked_outside(area),
            false => Vec::new(),
        };
        self.close(closing);
        if passes && !closes_menu_only {
            return Some(lines);
        }
        self.close(lines);

        None
    }

    fn is_menu(&self, area: &AreaKey) -> bool {
        let view = self.read::<Area>(area);

        view.is_some_and(|view| {
            view.key_handling
                .is_some_and(|keys| keys.context == Context::Menu)
        })
    }

    /// Область или её предок не берёт левых нажатий мимо меню.
    fn click_only_closes_menu(&self, area: &AreaKey) -> bool {
        let views = self.views();
        let closes_menu_only = |it: &AreaKey| {
            views
                .read::<Area>(it)
                .is_some_and(|view| view.click_only_closes_menu)
        };

        area_stack::ancestors(&views, area)
            .iter()
            .any(closes_menu_only)
    }

    /// Фокус у строки ввода, которая нажатием мимо неё в `area` его не отдаёт:
    /// строки ссылки и сообщения - никому, строка поиска в тексте - кроме текста.
    fn input_keeps_focus(&self, area: &AreaKey) -> bool {
        let views = self.views();
        let text = matches!(area.area, AreaId::Text(_));
        let keeps = |it: &AreaKey| match views.read::<Area>(it).map(|view| view.kind) {
            Some(AreaKind::InputLine {
                keeps_focus: true, ..
            }) => true,
            Some(AreaKind::InputLine {
                closes_on_outside_click: false,
                ..
            }) => !text,
            _ => false,
        };
        let inside = area_stack::ancestors(&views, area);

        (area_stack::ancestors(&views, &self.focused_area()).iter())
            .any(|it| keeps(it) && !inside.contains(it))
    }

    /// Область дерева фокуса, которую выбирает нажатие в `area`: она сама или предок.
    fn focus_target(&self, area: &AreaKey) -> Option<AreaKey> {
        let views = self.views();
        let mut next = Some(area);
        while let Some((area, view)) = next.and_then(|it| Some((it, views.read::<Area>(it)?))) {
            if matches!(view.kind, AreaKind::Overlay { .. }) {
                return None;
            }
            if view.key_handling.is_some() {
                return Some(area.clone());
            }
            next = parent_area(&views, area);
        }

        None
    }

    /// Фокус - области `area`: верхний уровень у исполнителя, контейнеры - своими доставками.
    pub(in crate::exec) fn set_focus(&mut self, area: &AreaKey, pointer: bool) {
        let path = area_stack::ancestors(&self.views(), area);
        let Some(top) = path.last().cloned() else {
            return;
        };
        let views = ViewReader {
            published: &self.published,
            fonts: &self.fonts,
        };
        self.area_stack.select_root_child(top, pointer, &views);
        self.republish_stack();
        for pair in path.windows(2).rev() {
            let [child, container] = pair else {
                continue;
            };
            self.push(Step::Input(
                container.clone(),
                Input::FocusChild(child.clone()),
            ));
        }
    }
}
