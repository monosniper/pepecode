//! Указатель: попадание, нажатие, счёт щелчков, захват и протяжка, наведение, подсказка.

mod capture;

use std::time::{Duration, Instant};

use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Action, Button, Context, Cursor, HitInfo, Input, InputSource, KeyAction, PassThrough,
    PointerCapture, keys::parent_area, tooltip::TooltipTimer,
};
use crate::{
    exec::{
        Exec, area_stack,
        component::{ComponentId, Step, UserInputKind},
        published::{ViewId, ViewReader, ViewValue},
        view::{
            Area, AreaKind, AreaRef, AreaView, Point, PointerTarget, PointerTargetView, Stack,
            TooltipView,
        },
    },
    registry::{AreaId, default_handler_at},
};

/// Наибольшее время между нажатиями двойного щелчка.
const DOUBLE_CLICK_TIME: Duration = Duration::from_millis(400);

/// Путь при масштабе 1, после которого нажатое несут.
const DRAG_THRESHOLD: f64 = 5.0;

/// Шаг протяжки за краем и наибольший промежуток между шагами, который в нём считается.
const AUTOSCROLL_INTERVAL: Duration = Duration::from_millis(16);
const AUTOSCROLL_MAX_STEP: Duration = Duration::from_millis(50);

/// Захват указателя нажатой областью.
struct CapturedPointer {
    area: AreaRef,
    source: InputSource,
    capture: PointerCapture,
    press_point: Point,
    moved: bool,
    /// Когда был шаг за краем; `None` - указатель не за краем.
    last_autoscroll: Option<Instant>,
}

/// Место нажатия: область, место в ней, точка.
type ClickSpot = (AreaRef, (usize, usize));

/// Состояние указателя.
#[derive(Default)]
pub(in crate::exec) struct PointerState {
    /// Где указатель; `None` - вне окна.
    position: Option<Point>,
    /// Кому сказано, что указатель над ним.
    hovered: Option<(AreaRef, InputSource)>,
    pub(in crate::exec) cursor: Cursor,
    last_click: Option<(Instant, ClickSpot)>,
    clicks: usize,
    /// После прошлого нажатия была клавиша.
    key_since_click: bool,
    /// Нажатое левой кнопкой: может захватить указатель.
    pressed: Option<(AreaRef, InputSource, Point)>,
    captured: Option<CapturedPointer>,
    tooltip_timer: TooltipTimer,
    /// Когда подсказка появится сама.
    tooltip_at: Option<Instant>,
}

impl PointerState {
    /// Которое нажатие подряд в место `spot` с `source`: клавиша между нажатиями рвёт счёт только
    /// в тексте.
    fn count_click(&mut self, now: Instant, spot: ClickSpot, source: InputSource) -> usize {
        let torn = std::mem::take(&mut self.key_since_click) && source == InputSource::Text;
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

    /// Нажатое несут: Esc это отменяет.
    pub(super) fn is_dragging_item(&self) -> bool {
        (self.captured.as_ref()).is_some_and(|it| it.capture == PointerCapture::DragItem)
    }

    /// Компонент `part` сброшен: его захвата нет.
    pub(in crate::exec) fn release_component(&mut self, part: ComponentId) {
        self.pressed.take_if(|(area, ..)| area.component == part);
        self.captured.take_if(|it| it.area.component == part);
    }

    /// Ближайший срок: шаг протяжки за краем, подсказка.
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
                self.route(Action::Key(act), InputSource::Unnamed, self.focused_area());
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

    /// Указатель ушёл из окна: отпускания может не быть, протяжка кончена там, где он был.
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

    /// Щипок тачпада над последней точкой указателя.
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

    /// Окно закрывают: ввод рамки, модальность его не держит.
    pub fn close_requested(&mut self) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.send_to_default_handler(Action::Quit, InputSource::CloseButton, self.focused_area());
        self.finish();
    }
}

/// Попадание и нажатие.
impl Exec {
    /// В месте ли области точка в `now`.
    fn area_contains(&self, area: &AreaRef, at: Point) -> bool {
        let seen = self.views();
        let place = seen.place(area);

        place.is_some_and(|(_, place)| place.at(self.now).contains(at))
    }

    /// Область под точкой и что в ней под точкой; `past` - что из ввода идёт мимо неё.
    fn area_at(
        &mut self,
        at: Point,
        past: impl Fn(PassThrough) -> bool,
    ) -> Option<(AreaRef, HitInfo)> {
        let order = self.read::<Stack>(&())?.order.clone();
        for area in order {
            if !self.area_contains(&area, at) {
                continue;
            }
            // Владелец упал - ввода нет.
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
    fn wheel_target(&mut self, at: Point) -> Option<AreaRef> {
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
            && let Some(open) = self.opened_by(act, under.source)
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

    fn close(&mut self, areas: Vec<AreaRef>) {
        for area in areas {
            self.push(Step::Input(area, Input::Close));
            self.run();
        }
    }

    /// Нажатие, которое прошло мимо открытого: рамке, области под точкой или её действию.
    fn press_below_overlays(
        &mut self,
        (area, under): (AreaRef, HitInfo),
        (at, button): (Point, Button),
        act: Option<Action>,
    ) {
        let pressed = |past: PassThrough| past.pressed(button);
        if self.is_window_frame(&area) {
            return match act {
                Some(act) => match default_handler_at(act, under.source, at, self.focused_area()) {
                    Some(msg) => self.push(Step::Msg(msg)),
                    None => self.send_to_default_handler(act, under.source, self.focused_area()),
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
            if under.source == InputSource::Unnamed && self.focused_area() != before {
                return;
            }
        }
        // Область с клавишами отвечает о точке иначе, чем без них.
        let Some((area, under)) = self.area_at(at, pressed) else {
            return;
        };
        let act = under.button_action(button);
        match act {
            Some(act) if act != Action::Menu => self.route(act, under.source, area),
            _ => self.deliver_press((area, under), at, button),
        }
    }

    /// Нажатие - владельцу области под точкой.
    fn deliver_press(&mut self, (area, under): (AreaRef, HitInfo), at: Point, button: Button) {
        let source = under.source;
        let clicks =
            (self.pointer).count_click(self.now, (area.clone(), under.click_group), source);
        if button == Button::Left {
            self.pointer.pressed = Some((area.clone(), source, at));
        }
        self.push(Step::Input(
            area,
            Input::Pointer {
                at,
                button,
                source,
                clicks,
            },
        ));
    }

    /// Открытая область, которую открыло то же действие с того же места.
    fn opened_by(&self, act: Action, source: InputSource) -> Option<AreaRef> {
        let seen = self.views();
        let mut open = seen.read::<Stack>(&())?.order.iter();
        let same = |area: &&AreaRef| {
            let origin = seen
                .read::<Area>(area)
                .and_then(|view| view.origin.as_ref());

            origin.is_some_and(|origin| (origin.action, origin.source) == (act, source))
        };

        open.find(same).cloned()
    }

    fn is_window_frame(&self, area: &AreaRef) -> bool {
        let view = self.read::<Area>(area);

        view.is_some_and(|view| matches!(view.kind, AreaKind::Frame | AreaKind::ResizeBorder))
    }

    /// Края окна: модальность их не держит.
    fn is_resize_border(&self, area: &AreaRef) -> bool {
        let view = self.read::<Area>(area);

        view.is_some_and(|view| view.kind == AreaKind::ResizeBorder)
    }

    /// Оверлеи, мимо которых точка в `area`: закрываются ли нажатием мимо и пропускают ли его.
    /// Края окна выше оверлеев, но они мимо них и всё пропускают; вопрос о файле пропускает к
    /// строкам ввода.
    fn overlays_above(&self, area: &AreaRef) -> Vec<(AreaRef, (bool, bool))> {
        let (seen, rim) = (self.views(), self.is_resize_border(area));
        let kind = |it: &AreaRef| seen.read::<Area>(it).map(|view| view.kind);
        let line = (area_stack::ancestors(&seen, area).iter())
            .any(|it| matches!(kind(it), Some(AreaKind::InputLine { .. })));
        let question = |view: &AreaView| {
            view.key_handling
                .is_some_and(|keys| keys.context == Context::Question)
        };
        let order = seen.read::<Stack>(&()).into_iter();
        let above = order
            .flat_map(|stack| &stack.order)
            .take_while(|it| rim || *it != area);
        let overlay = |it: &AreaRef| {
            let view = seen.read::<Area>(it)?;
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

    /// Закрыта ли область `area` от указателя оверлеем, который его не пропускает.
    fn is_blocked_by_overlay(&self, area: &AreaRef) -> bool {
        self.overlays_above(area)
            .iter()
            .any(|(_, (_, passes))| !passes)
    }

    /// Строки ввода, мимо которых нажали в `area`. Нажатие в оверлей - не мимо: он открыт над ними.
    fn inputs_clicked_outside(&self, area: &AreaRef) -> Vec<AreaRef> {
        let seen = self.views();
        let path = area_stack::ancestors(&seen, area);
        let kind = |area: &AreaRef| seen.read::<Area>(area).map(|view| view.kind);
        if matches!(path.last().and_then(kind), Some(AreaKind::Overlay { .. })) {
            return Vec::new();
        }
        let closes = |it: &&AreaRef| {
            matches!(
                kind(it),
                Some(AreaKind::InputLine {
                    closes_on_outside_click: true,
                    ..
                })
            ) && !path.contains(it)
        };
        let order = seen.read::<Stack>(&()).into_iter();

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
        (area, under): (&AreaRef, &HitInfo),
        button: Button,
        acts: bool,
    ) -> Option<Vec<AreaRef>> {
        let missed = self.overlays_above(area);
        let passes = missed.iter().all(|(_, (_, passes))| *passes);
        let menu = missed.iter().any(|(it, _)| self.is_menu(it));
        let deaf = under.click_only_closes_menu || self.click_only_closes_menu(area);
        let deaf = menu && button == Button::Left && deaf;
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
        if passes && !deaf {
            return Some(lines);
        }
        self.close(lines);

        None
    }

    fn is_menu(&self, area: &AreaRef) -> bool {
        let view = self.read::<Area>(area);

        view.is_some_and(|view| {
            view.key_handling
                .is_some_and(|keys| keys.context == Context::Menu)
        })
    }

    /// Область или её предок не берёт левых нажатий мимо меню.
    fn click_only_closes_menu(&self, area: &AreaRef) -> bool {
        let seen = self.views();
        let deaf = |it: &AreaRef| {
            seen.read::<Area>(it)
                .is_some_and(|view| view.click_only_closes_menu)
        };

        area_stack::ancestors(&seen, area).iter().any(deaf)
    }

    /// Клавиши у строки ввода, которая нажатием мимо неё в `area` их не отдаёт:
    /// строки ссылки и сообщения - никому, строка поиска в тексте - кроме текста.
    fn input_keeps_focus(&self, area: &AreaRef) -> bool {
        let seen = self.views();
        let text = matches!(area.area, AreaId::Text(_));
        let keeps = |it: &AreaRef| match seen.read::<Area>(it).map(|view| view.kind) {
            Some(AreaKind::InputLine {
                keeps_focus: true, ..
            }) => true,
            Some(AreaKind::InputLine {
                closes_on_outside_click: false,
                ..
            }) => !text,
            _ => false,
        };
        let inside = area_stack::ancestors(&seen, area);

        (area_stack::ancestors(&seen, &self.focused_area()).iter())
            .any(|it| keeps(it) && !inside.contains(it))
    }

    /// Область дерева фокуса, которую выбирает нажатие в `area`: она сама или предок.
    fn focus_target(&self, area: &AreaRef) -> Option<AreaRef> {
        let seen = self.views();
        let mut next = Some(area);
        while let Some((area, view)) = next.and_then(|it| Some((it, seen.read::<Area>(it)?))) {
            if matches!(view.kind, AreaKind::Overlay { .. }) {
                return None;
            }
            if view.key_handling.is_some() {
                return Some(area.clone());
            }
            next = parent_area(&seen, area);
        }

        None
    }

    /// Клавиши - области `area`: верхний уровень у исполнителя, контейнеры - своими доставками.
    pub(in crate::exec) fn set_focus(&mut self, area: &AreaRef, pointer: bool) {
        let path = area_stack::ancestors(&self.views(), area);
        let Some(top) = path.last().cloned() else {
            return;
        };
        let seen = ViewReader {
            published: &self.published,
            fonts: &self.fonts,
        };
        self.area_stack.select_root_child(top, pointer, &seen);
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

/// Наведение.
impl Exec {
    /// Перепроверка того, что под указателем: подсветка, вид указателя, подсказка. Пока указатель
    /// захвачен, входа и ухода нет, вид прежний.
    pub(in crate::exec) fn hover(&mut self) {
        let gone = |it: &CapturedPointer| !self.is_on_screen(&it.area);
        if self.pointer.captured.as_ref().is_some_and(gone) {
            self.handle_pointer_lost();
            self.run();
        }
        let held = self.pointer.captured.as_ref();
        let held = held.map(|it| (it.area.clone(), it.source));
        // Владелец отвечает, что под точкой, уже зная, держат ли его.
        let told = self
            .read::<PointerTarget>(&())
            .filter(|hot| hot.captured != held);
        if let Some(over) = told.map(|hot| hot.hovered.clone()) {
            let hot = PointerTargetView {
                hovered: over,
                captured: held.clone(),
            };
            self.publish(
                [],
                vec![(ViewId::PointerTarget(()), ViewValue::PointerTarget(hot))],
            );
        }
        let at = self.pointer.position;
        let hit = at.and_then(|at| self.area_at(at, |past| past.hover));
        let hit = hit.filter(|(area, _)| !self.is_blocked_by_overlay(area));
        let (over, under) = match hit {
            Some((area, under)) => (Some((area, under.source)), under),
            None => (None, HitInfo::default()),
        };
        let HitInfo {
            cursor,
            tooltip: tip,
            ..
        } = under;
        let place = over.clone().zip(tip.as_ref().map(|tip| &tip.text));
        let due = self.pointer.tooltip_timer.show_at(place, self.now);
        self.pointer.tooltip_at = due.filter(|at| *at > self.now);
        let grabbed = self.pointer.captured.as_ref();
        let carried = grabbed.is_some_and(|it| match it.capture {
            PointerCapture::Drag | PointerCapture::FieldSelection => false,
            PointerCapture::MoveDialog => true,
            PointerCapture::DragItem => it.moved,
        });
        let field = grabbed.is_some_and(|it| it.capture == PointerCapture::FieldSelection);
        match held {
            _ if carried => self.pointer.cursor = Cursor::Grabbing,
            Some(_) if !field => {}
            _ => self.pointer.cursor = cursor,
        }
        let free = held.is_none();
        let shown: TooltipView = tip.filter(|_| due.is_some() && self.pointer.tooltip_at.is_none());
        let hot = PointerTargetView {
            hovered: over.clone(),
            captured: held,
        };
        let own = vec![
            (ViewId::PointerTarget(()), ViewValue::PointerTarget(hot)),
            (ViewId::Tooltip(()), ViewValue::Tooltip(shown)),
        ];
        self.publish([], own);
        if free && over != self.pointer.hovered {
            let left = std::mem::replace(&mut self.pointer.hovered, over.clone());
            if let Some((area, source)) = over {
                self.push(Step::Input(area, Input::Enter(source)));
            }
            if let Some((area, source)) = left {
                self.push(Step::Input(area, Input::Leave(source)));
            }
        }
        self.run();
    }

    /// Область на экране.
    fn is_on_screen(&self, area: &AreaRef) -> bool {
        self.read::<Stack>(&())
            .is_some_and(|stack| stack.order.contains(area))
    }
}
