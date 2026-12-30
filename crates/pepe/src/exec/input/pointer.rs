//! Указатель: какая область под ним, нажатия и счёт щелчков, захват и перетаскивание, наведение и
//! подсказка.

mod capture;
mod hover;

use std::time::{Duration, Instant};

use pepe_ui::draw::CutLabel;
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

/// Насколько надо сдвинуть указатель при масштабе 1, чтобы началось перетаскивание.
pub(crate) const DRAG_THRESHOLD: f64 = 5.0;

/// Как часто идут шаги автопрокрутки и самый длинный промежуток, который засчитывается одному шагу.
pub(crate) const AUTOSCROLL_INTERVAL: Duration = Duration::from_millis(16);
pub(crate) const AUTOSCROLL_MAX_STEP: Duration = Duration::from_millis(50);

struct CapturedPointer {
    area: AreaKey,
    spot: HitSpot,
    capture: PointerCapture,
    press_point: Point,
    is_dragged: bool,
    /// Когда был прошлый шаг автопрокрутки; `None` - указатель не за краем.
    last_autoscroll: Option<Instant>,
}

/// Место нажатия, по которому считают щелчки: область, `HitInfo::click_group` и кнопка.
type ClickTarget = (AreaKey, (usize, usize), Button);

/// Окошко, мимо которого приходится нажатие.
struct OverlayAbove {
    area: AreaKey,
    closes_on_outside_click: bool,
    /// Нажатие достаётся и тому, что под окошком.
    is_click_through: bool,
}

#[derive(Default)]
pub(in crate::exec) struct PointerState {
    /// Точка указателя; `None` - он вне окна.
    position: Option<Point>,
    /// Место, которому сообщили `Input::Enter`.
    hovered: Option<(AreaKey, HitSpot)>,
    pub(in crate::exec) cursor_icon: CursorIcon,
    last_click: Option<(Instant, ClickTarget)>,
    click_count: usize,
    /// После прошлого щелчка нажимали клавишу.
    key_since_click: bool,
    /// Место, на котором нажата левая кнопка: его область может захватить указатель.
    pressed: Option<(AreaKey, HitSpot, Point)>,
    captured: Option<CapturedPointer>,
    tooltip_timer: TooltipTimer,
    tooltip_at: Option<Instant>,
    /// Область под указателем и надпись в ней, показанная не целиком.
    cut_label: Option<(AreaKey, Option<CutLabel>)>,
}

impl PointerState {
    /// Которое это нажатие подряд в место `target`. Клавиша между нажатиями начинает счёт заново,
    /// но только в тексте.
    fn count_click(&mut self, now: Instant, target: ClickTarget, spot: HitSpot) -> usize {
        let has_key_between = std::mem::take(&mut self.key_since_click) && spot.is_text();
        let is_repeated = !has_key_between
            && (self.last_click.as_ref()).is_some_and(|(at, last_target)| {
                *last_target == target && now - *at < DOUBLE_CLICK_TIME
            });
        self.click_count = if is_repeated { self.click_count + 1 } else { 1 };
        self.last_click = Some((now, target));

        self.click_count
    }

    pub(super) fn note_key(&mut self) {
        self.key_since_click = true;
    }

    /// Перетаскивают ли предмет: такое перетаскивание Esc отменяет.
    pub(super) fn is_dragging_item(&self) -> bool {
        (self.captured.as_ref())
            .is_some_and(|captured| captured.capture == PointerCapture::DragItem)
    }

    /// Отпускает указатель, если его захватил компонент `component`.
    pub(in crate::exec) fn release_component(&mut self, component: ComponentId) {
        self.pressed
            .take_if(|(area, ..)| area.component == component);
        self.captured
            .take_if(|captured| captured.area.component == component);
    }

    /// Ближайший срок указателя: шаг автопрокрутки или появление подсказки.
    pub(in crate::exec) fn next_deadline(&self) -> Option<Instant> {
        let last_autoscroll = self
            .captured
            .as_ref()
            .and_then(|captured| captured.last_autoscroll);

        last_autoscroll
            .map(|at| at + AUTOSCROLL_INTERVAL)
            .into_iter()
            .chain(self.tooltip_at)
            .min()
    }
}

impl Exec {
    pub fn press(&mut self, at: Point, button: Button) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.pointer.position = Some(at);
        self.drop_composition();
        self.announce_user_input(
            UserInputKind::Press,
            area_stack::seen_area(&self.views(), at),
        );
        match button {
            Button::Left | Button::Right => self.press_at(at, button),
            Button::Back | Button::Forward => {
                let action = match button {
                    Button::Back => KeyAction::NavBack,
                    _ => KeyAction::NavForward,
                };
                self.route(Action::Key(action), HitSpot::Unnamed, self.focused_area());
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

    /// Указатель ушёл из окна. Отпускания кнопки может уже не быть, поэтому перетаскивание
    /// кончается в последней точке, где он был.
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
        self.announce_user_input(
            UserInputKind::Wheel,
            area_stack::seen_area(&self.views(), at),
        );
        if let Some(area) = self.wheel_target(at) {
            self.push(Step::Input(area, Input::Wheel { at, delta, phase }));
        }
        self.finish();
    }

    /// Жест масштаба на тачпаде; относится к последней точке указателя.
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

    /// Окно просят закрыть. Просьба идёт от фона окна, поэтому работает и при модальном окошке.
    pub fn close_requested(&mut self) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.send_to_default_handler(Action::Quit, HitSpot::CloseButton, self.focused_area());
        self.finish();
    }
}

impl Exec {
    /// Попадает ли точка в место области в текущий момент.
    fn area_contains(&self, area: &AreaKey, at: Point) -> bool {
        let views = self.views();
        let place = views.place(area);

        place.is_some_and(|(_, place)| place.at(self.now).contains(at))
    }

    /// Верхняя область под точкой, которая берёт ввод, и что в ней под точкой. `is_ignored`
    /// говорит, что область этого ввода не берёт.
    fn area_at(
        &mut self,
        at: Point,
        is_ignored: impl Fn(PassThrough) -> bool,
    ) -> Option<(AreaKey, HitInfo)> {
        let order = self.read::<Stack>(&())?.order.clone();
        for area in order {
            if !self.area_contains(&area, at) {
                continue;
            }
            // Если владелец области запаниковал, ввод отменяется.
            if let Some(hit) = self.hit_test(&area, at).ok()?
                && !is_ignored(hit.passes_through)
            {
                return Some((area, hit));
            }
        }

        None
    }

    /// Какой области достаётся колесо в точке `at`. Если её закрывает окошко, которое не пропускает
    /// нажатий, - тексту: само затемнение вокруг окошка не прокручивается.
    fn wheel_target(&mut self, at: Point) -> Option<AreaKey> {
        let (area, hit) = self.area_at(at, |passes_through| passes_through.wheel)?;

        Some(
            match hit.passes_through.wheel_to_text || self.is_blocked_by_overlay(&area) {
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
        let is_ignored = |passes_through: PassThrough| passes_through.pressed(button);
        let Some((area, hit)) = self.area_at(at, is_ignored) else {
            return;
        };
        let action = hit.button_action(button);
        if let Some(action) = action
            && let Some(opened_area) = self.opened_by(action, hit.spot)
        {
            return self.push(Step::Input(opened_area, Input::Close));
        }
        let Some(input_lines) =
            self.close_on_outside_press((&area, &hit), button, action.is_some())
        else {
            return;
        };
        self.press_below_overlays((area, hit), (at, button), action);
        // Строки ввода, мимо которых нажали, закрываются после нажатия: до этого оно должно дойти
        // до того, что было под точкой.
        self.run();
        self.close(input_lines);
    }

    fn close(&mut self, areas: Vec<AreaKey>) {
        for area in areas {
            self.push(Step::Input(area, Input::Close));
            self.run();
        }
    }

    /// Доставляет нажатие, которое не досталось окошкам: фону окна, области под точкой или её
    /// действию.
    fn press_below_overlays(
        &mut self,
        (area, hit): (AreaKey, HitInfo),
        (at, button): (Point, Button),
        action: Option<Action>,
    ) {
        let is_ignored = |passes_through: PassThrough| passes_through.pressed(button);
        if self.is_window_frame(&area) {
            return match action {
                Some(action) => match default_handler_at(action, hit.spot, at, self.focused_area())
                {
                    Some(msg) => self.push(Step::Msg(msg)),
                    None => self.send_to_default_handler(action, hit.spot, self.focused_area()),
                },
                None => self.deliver_press((area, hit), at, button),
            };
        }
        // Закрывшиеся области могли сдвинуть остальные: что под точкой, надо узнать заново.
        let Some((area, hit)) = self.area_at(at, is_ignored) else {
            return;
        };
        if let Some(area) = (self.focus_target(&area))
            .filter(|target| !hit.keeps_focus && !self.input_keeps_focus(target))
        {
            let (from_pointer, previous_focus) = (button == Button::Left, self.focused_area());
            self.push(Step::Focus { area, from_pointer });
            self.run();
            // Если место не отвечало, пока у области не было фокуса (кнопки другой панели), нажатие
            // только переводит фокус.
            if hit.spot == HitSpot::Unnamed && self.focused_area() != previous_focus {
                return;
            }
        }
        // С фокусом область может ответить о той же точке иначе.
        let Some((area, hit)) = self.area_at(at, is_ignored) else {
            return;
        };
        let action = hit.button_action(button);
        match action {
            Some(action) if action != Action::Menu => self.route(action, hit.spot, area),
            _ => self.deliver_press((area, hit), at, button),
        }
    }

    /// Отправляет нажатие владельцу области под точкой.
    fn deliver_press(&mut self, (area, hit): (AreaKey, HitInfo), at: Point, button: Button) {
        let spot = hit.spot;
        let target = (area.clone(), hit.click_group, button);
        let clicks = (self.pointer).count_click(self.now, target, spot);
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

    fn opened_by(&self, action: Action, spot: HitSpot) -> Option<AreaKey> {
        let views = self.views();
        let mut open_areas = views.read::<Stack>(&())?.order.iter();
        let has_same_cause = |area: &&AreaKey| {
            let cause = views
                .read::<Area>(area)
                .and_then(|view| view.cause.as_ref());

            cause.is_some_and(|cause| (cause.action, cause.spot) == (action, spot))
        };

        open_areas.find(has_same_cause).cloned()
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

    fn is_resize_border(&self, area: &AreaKey) -> bool {
        let view = self.read::<Area>(area);

        view.is_some_and(|view| view.kind == AreaKind::ResizeBorder)
    }

    /// Окошки, которые лежат выше `area`, то есть нажатие в неё приходится мимо них. Граница окна
    /// сама выше окошек, но для неё они считаются все и все пропускают нажатие. Вопрос о файле
    /// пропускает нажатия к строкам ввода.
    fn overlays_above(&self, area: &AreaKey) -> Vec<OverlayAbove> {
        let (views, is_resize_border) = (self.views(), self.is_resize_border(area));
        let area_kind = |other: &AreaKey| views.read::<Area>(other).map(|view| view.kind);
        let is_in_input_line = (area_stack::ancestors(&views, area).iter())
            .any(|other| matches!(area_kind(other), Some(AreaKind::InputLine { .. })));
        let is_question = |view: &AreaView| {
            view.key_handling
                .is_some_and(|key_handling| key_handling.context == Context::Question)
        };
        let order = views.read::<Stack>(&()).into_iter();
        let areas_above = order
            .flat_map(|stack| &stack.order)
            .take_while(|other| is_resize_border || *other != area);
        let as_overlay_above = |other: &AreaKey| {
            let view = views.read::<Area>(other)?;
            match view.kind {
                AreaKind::Overlay {
                    closes_on_outside_click,
                    click_through,
                } => {
                    let is_click_through =
                        click_through || is_resize_border || is_in_input_line && is_question(view);

                    Some(OverlayAbove {
                        area: other.clone(),
                        closes_on_outside_click,
                        is_click_through,
                    })
                }
                _ => None,
            }
        };

        areas_above.filter_map(as_overlay_above).collect()
    }

    /// Не даёт ли указателю добраться до `area` окошко, которое не пропускает нажатий.
    fn is_blocked_by_overlay(&self, area: &AreaKey) -> bool {
        self.overlays_above(area)
            .iter()
            .any(|overlay| !overlay.is_click_through)
    }

    /// Строки ввода, которые закрывает нажатие в `area`. Окошко открыто над ними, поэтому нажатие в
    /// него их не закрывает.
    fn inputs_clicked_outside(&self, area: &AreaKey) -> Vec<AreaKey> {
        let views = self.views();
        let path = area_stack::ancestors(&views, area);
        let area_kind = |area: &AreaKey| views.read::<Area>(area).map(|view| view.kind);
        if matches!(
            path.last().and_then(area_kind),
            Some(AreaKind::Overlay { .. })
        ) {
            return Vec::new();
        }
        let is_closed_by_click = |input: &&AreaKey| {
            matches!(
                area_kind(input),
                Some(AreaKind::InputLine {
                    closes_on_outside_click: true,
                    ..
                })
            ) && !path.contains(input)
        };
        let order = views.read::<Stack>(&()).into_iter();

        order
            .flat_map(|stack| &stack.order)
            .filter(is_closed_by_click)
            .cloned()
            .collect()
    }

    /// Закрывает то, мимо чего пришлось нажатие кнопки `button` в область `area`. Правая кнопка
    /// закрывает, только если сама что-то открывает (`has_action`). Нажатие мимо меню может только
    /// закрыть его и дальше не идти: так решает область или место `hit`. Строки ввода закрывает
    /// только левая кнопка; если нажатие идёт дальше, они возвращаются, чтобы закрыть их после
    /// него, а если нет - закрываются здесь же. `None` - нажатие дальше не идёт.
    fn close_on_outside_press(
        &mut self,
        (area, hit): (&AreaKey, &HitInfo),
        button: Button,
        has_action: bool,
    ) -> Option<Vec<AreaKey>> {
        let overlays = self.overlays_above(area);
        let is_passed_through = overlays.iter().all(|overlay| overlay.is_click_through);
        let has_menu = overlays.iter().any(|overlay| self.is_menu(&overlay.area));
        let closes_menu_only = hit.click_only_closes_menu || self.click_only_closes_menu(area);
        let closes_menu_only = has_menu && button == Button::Left && closes_menu_only;
        let closes_overlays = button == Button::Left || has_action;
        let closed_overlays = overlays
            .into_iter()
            .filter(|overlay| overlay.closes_on_outside_click && closes_overlays);
        let closed_areas: Vec<_> = closed_overlays.map(|overlay| overlay.area).collect();
        let input_lines = match is_passed_through && button == Button::Left {
            true => self.inputs_clicked_outside(area),
            false => Vec::new(),
        };
        self.close(closed_areas);
        if is_passed_through && !closes_menu_only {
            return Some(input_lines);
        }
        self.close(input_lines);

        None
    }

    fn is_menu(&self, area: &AreaKey) -> bool {
        let view = self.read::<Area>(area);

        view.is_some_and(|view| {
            view.key_handling
                .is_some_and(|key_handling| key_handling.context == Context::Menu)
        })
    }

    /// Закрывает ли левое нажатие в область при открытом меню только меню: так решает она или её
    /// предок.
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

    /// Остаётся ли фокус у строки ввода, если нажать мимо неё в `area`. Строка поиска в тексте
    /// отдаёт его только тексту.
    fn input_keeps_focus(&self, area: &AreaKey) -> bool {
        let views = self.views();
        let is_text = matches!(area.area, AreaId::Text(_));
        let keeps_focus = |it: &AreaKey| match views.read::<Area>(it).map(|view| view.kind) {
            Some(AreaKind::InputLine {
                closes_on_outside_click: false,
                ..
            }) => !is_text,
            _ => false,
        };
        let clicked_path = area_stack::ancestors(&views, area);

        (area_stack::ancestors(&views, &self.focused_area()).iter())
            .any(|it| keeps_focus(it) && !clicked_path.contains(it))
    }

    /// Область, которая получает фокус при нажатии в `area`: она сама или предок. `None` - фокус не
    /// меняется.
    fn focus_target(&self, area: &AreaKey) -> Option<AreaKey> {
        let views = self.views();
        let mut next_area = Some(area);
        while let Some((area, view)) = next_area.and_then(|it| Some((it, views.read::<Area>(it)?)))
        {
            if matches!(view.kind, AreaKind::Overlay { .. }) {
                return None;
            }
            if view.key_handling.is_some() {
                return Some(area.clone());
            }
            next_area = parent_area(&views, area);
        }

        None
    }

    /// Переводит фокус в область `area`: выбирает её ребёнка корня, а каждый контейнер на пути
    /// просит выбрать своего ребёнка.
    pub(in crate::exec) fn set_focus(&mut self, area: &AreaKey, from_pointer: bool) {
        let path = area_stack::ancestors(&self.views(), area);
        let Some(root_child) = path.last().cloned() else {
            return;
        };
        let views = ViewReader {
            published: &self.published,
            fonts: &self.fonts,
        };
        self.area_stack
            .select_root_child(root_child, from_pointer, &views);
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

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "часы тестов")]
mod tests {
    use super::*;
    use crate::exec::view::EDITOR;

    /// Правый и сразу за ним левый щелчок в одно место - два разных, а не двойной.
    #[test]
    fn clicks_of_different_buttons_are_not_one_double_click() {
        let mut pointer = PointerState::default();
        let now = Instant::now();
        let mut click = |button| {
            let target = (EDITOR, (0, 0), button);

            pointer.count_click(now, target, HitSpot::Unnamed)
        };
        assert_eq!(click(Button::Right), 1);
        assert_eq!([click(Button::Left), click(Button::Left)], [1, 2]);
    }
}
