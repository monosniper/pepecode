//! Указатель: попадание, нажатие, счёт щелчков, захват и протяжка, наведение, подсказка.

use std::time::{Duration, Instant};

use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Act, Button, Context, Cursor, Grab, Input, K, Past, Source, Under, keys::giver, tips::TipWait,
};
use crate::{
    exec::{
        Exec,
        component::{Action, Part, Step},
        key::{KeyRef, Seen, Value},
        stack,
        view::{Area, AreaKind, AreaRef, AreaView, Hot, HotView, Point, Stack, TipView},
    },
    list::{AreaId, later_place, pointed},
};

/// Наибольшее время между нажатиями двойного щелчка.
const DOUBLE: Duration = Duration::from_millis(400);

/// Путь при масштабе 1, после которого нажатое несут.
const START: f64 = 5.0;

/// Шаг протяжки за краем и наибольший промежуток между шагами, который в нём считается.
const PULL: Duration = Duration::from_millis(16);
const PULL_MOST: Duration = Duration::from_millis(50);

/// Захват указателя нажатой областью.
struct Grabbed {
    area: AreaRef,
    source: Source,
    grab: Grab,
    from: Point,
    moved: bool,
    /// Когда был шаг за краем; `None` - указатель не за краем.
    beyond: Option<Instant>,
}

/// Место нажатия: область, место в ней, точка.
type Spot = (AreaRef, (usize, usize));

/// Состояние указателя.
#[derive(Default)]
pub(in crate::exec) struct Pointing {
    /// Где указатель; `None` - вне окна.
    at: Option<Point>,
    /// Кому сказано, что указатель над ним.
    over: Option<(AreaRef, Source)>,
    pub(in crate::exec) cursor: Cursor,
    last: Option<(Instant, Spot)>,
    clicks: usize,
    /// После прошлого нажатия была клавиша.
    keyed: bool,
    /// Нажатое левой кнопкой: может захватить указатель.
    pressed: Option<(AreaRef, Source, Point)>,
    grabbed: Option<Grabbed>,
    tips: TipWait,
    /// Когда подсказка появится сама.
    tip_at: Option<Instant>,
}

impl Pointing {
    /// Которое нажатие подряд в место `spot` с `source`: клавиша между нажатиями рвёт счёт только
    /// в тексте, как у main.
    fn clicked(&mut self, now: Instant, spot: Spot, source: Source) -> usize {
        let torn = std::mem::take(&mut self.keyed) && source == Source::Text;
        let again = !torn
            && (self.last.as_ref()).is_some_and(|(at, was)| *was == spot && now - *at < DOUBLE);
        self.clicks = if again { self.clicks + 1 } else { 1 };
        self.last = Some((now, spot));

        self.clicks
    }

    pub(super) fn keyed(&mut self) {
        self.keyed = true;
    }

    /// Нажатое несут: Esc это отменяет.
    pub(super) fn carries(&self) -> bool {
        (self.grabbed.as_ref()).is_some_and(|it| it.grab == Grab::Carry)
    }

    /// Компонент `part` сброшен: его захвата нет.
    pub(in crate::exec) fn forget(&mut self, part: Part) {
        self.pressed.take_if(|(area, ..)| area.part == part);
        self.grabbed.take_if(|it| it.area.part == part);
    }

    /// Ближайший срок: шаг протяжки за краем, подсказка.
    pub(in crate::exec) fn due(&self) -> Option<Instant> {
        let pull = self.grabbed.as_ref().and_then(|it| it.beyond);

        pull.map(|at| at + PULL)
            .into_iter()
            .chain(self.tip_at)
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
        self.pointing.at = Some(at);
        self.acted(Action::Press);
        match button {
            Button::Left | Button::Right => self.press_at(at, button),
            Button::Back | Button::Forward => {
                let act = match button {
                    Button::Back => K::NavBack,
                    _ => K::NavForward,
                };
                self.route(Act::Key(act), Source::Nowhere, self.leaf());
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
        self.pointing.at = Some(at);
        self.let_go(at);
        self.finish();
    }

    pub fn pointer(&mut self, at: Point) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.pointing.at = Some(at);
        self.hover();
        if self.pointing.grabbed.is_some() {
            self.drag(at);
        } else if let Some((area, _)) = self.pointing.over.clone() {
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
        self.lose_grab();
        self.run();
        self.pointing.at = None;
        self.finish();
    }

    pub fn wheel(&mut self, at: Point, delta: MouseScrollDelta, phase: TouchPhase) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.pointing.at = Some(at);
        self.acted(Action::Wheel);
        if let Some(area) = self.rolled(at) {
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
        if let Some(at) = self.pointing.at
            && let Some(area) = self.rolled(at)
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
        self.push_home(Act::Quit, Source::CloseButton, self.leaf());
        self.finish();
    }
}

/// Захват и протяжка.
impl Exec {
    /// Нажатая область компонента `part` захватывает указатель до отпускания.
    pub(in crate::exec) fn grab(&mut self, part: Part, grab: Grab) {
        let pressed = self
            .pointing
            .pressed
            .take_if(|(area, ..)| area.part == part);
        if let Some((area, source, from)) = pressed {
            self.pointing.grabbed = Some(Grabbed {
                area,
                source,
                grab,
                from,
                moved: false,
                beyond: None,
            });
        }
    }

    /// Захваченный указатель ведут в точку `at`.
    fn drag(&mut self, at: Point) {
        let far = START
            * self
                .see::<crate::exec::view::Window>(&())
                .map_or(1.0, |it| it.scale);
        let Some(held) = &mut self.pointing.grabbed else {
            return;
        };
        let path = (at.x - held.from.x).hypot(at.y - held.from.y);
        held.moved |= held.grab != Grab::Carry || path > far;
        if held.moved {
            self.pull(at, None);
        }
    }

    /// Шаг протяжки в точку `at`; `since` - прошлый шаг за краем, если указатель стоит.
    fn pull(&mut self, at: Point, since: Option<Instant>) {
        let Some(area) = self.pointing.grabbed.as_ref().map(|it| it.area.clone()) else {
            return;
        };
        let beyond = matches!(self.under(&area, at), Ok(Some(under)) if under.beyond);
        // Владелец мог упасть: захвата нет.
        let now = self.now;
        let Some(held) = &mut self.pointing.grabbed else {
            return;
        };
        let source = held.source;
        let pull = since.map(|since| (now - since).min(PULL_MOST).as_secs_f64());
        held.beyond = match since {
            Some(_) => beyond.then_some(now),
            None => beyond.then(|| held.beyond.unwrap_or(now)),
        };
        if since.is_none() || beyond {
            self.push(Step::Input(area, Input::Drag { at, source, pull }));
        }
    }

    /// Указатель стоит за краем: протяжка идёт к нему по времени.
    pub(in crate::exec) fn pull_beyond(&mut self) {
        let since = self.pointing.grabbed.as_ref().and_then(|it| it.beyond);
        if let Some((since, at)) = since.zip(self.pointing.at)
            && since + PULL <= self.now
        {
            self.pull(at, Some(since));
            self.run();
        }
    }

    /// Захват кончен в точке `at`: после шагов за краем - ещё шаг туда, где отпустили.
    fn let_go(&mut self, at: Point) {
        self.pointing.pressed = None;
        let Some(held) = self.pointing.grabbed.take() else {
            return;
        };
        let Grabbed {
            area,
            source,
            moved,
            beyond,
            ..
        } = held;
        self.push(Step::Input(area.clone(), Input::Drop { at, source, moved }));
        if beyond.is_some() && self.shows(&area) {
            let pull = None;
            self.push(Step::Input(area, Input::Drag { at, source, pull }));
        }
    }

    /// Отпускания не было и не будет: захват кончен там, где указатель был последним.
    fn lost(&mut self) {
        if let Some(at) = self.pointing.at {
            self.let_go(at);
        }
    }

    /// Указатель отняли: несомое возвращается, прочее кончено там, где указатель был.
    fn lose_grab(&mut self) {
        match self.pointing.carries() {
            true => self.cancel_grab(),
            false => self.lost(),
        }
    }

    pub(super) fn cancel_grab(&mut self) {
        self.pointing.pressed = None;
        if let Some(Grabbed { area, source, .. }) = self.pointing.grabbed.take() {
            self.push(Step::Input(area, Input::Cancel(source)));
        }
    }
}

/// Попадание и нажатие.
impl Exec {
    /// В месте ли области точка в `now`.
    fn covers(&self, area: &AreaRef, at: Point) -> bool {
        let seen = self.seen();
        let place = seen.place(area);

        place.is_some_and(|(_, place)| place.at(self.now).has(at))
    }

    /// Область под точкой и что в ней под точкой; `past` - что из ввода идёт мимо неё.
    fn hit(&mut self, at: Point, past: impl Fn(Past) -> bool) -> Option<(AreaRef, Under)> {
        let order = self.see::<Stack>(&())?.order.clone();
        for area in order {
            if !self.covers(&area, at) {
                continue;
            }
            // Владелец упал - ввода нет.
            if let Some(under) = self.under(&area, at).ok()?
                && !past(under.past)
            {
                return Some((area, under));
            }
        }

        None
    }

    /// Кому колесо в точке `at`; под окошком, которое не пропускает нажатий, - тексту, как у main:
    /// затемнение вокруг окошка само не листается.
    fn rolled(&mut self, at: Point) -> Option<AreaRef> {
        let (area, under) = self.hit(at, |past| past.wheel)?;

        Some(match under.past.text || self.barred(&area) {
            true => self.text_area(),
            false => area,
        })
    }

    fn press_at(&mut self, at: Point, button: Button) {
        if button == Button::Left {
            self.lost();
            self.run();
        }
        let pressed = |past: Past| past.press || button == Button::Right && past.right;
        let Some((area, under)) = self.hit(at, pressed) else {
            return;
        };
        let act = under.act(button);
        if let Some(act) = act
            && let Some(open) = self.opened_by(act, under.source)
        {
            return self.push(Step::Input(open, Input::Close));
        }
        let passes = self.press_past(&area, button, act.is_some());
        if !passes {
            return;
        }
        if self.framed(&area) {
            return match act {
                Some(act) => match pointed(act, under.source, at, self.leaf()) {
                    Some(msg) => self.push(Step::Msg(msg)),
                    None => self.push_home(act, under.source, self.leaf()),
                },
                None => self.deliver_press((area, under), at, button),
            };
        }
        // Закрытое могло сдвинуть области: под точкой - нынешняя.
        let Some((area, under)) = self.hit(at, pressed) else {
            return;
        };
        if let Some(area) = (self.takes_keys(&area)).filter(|it| !under.still && !self.kept(it)) {
            let (pointer, before) = (button == Button::Left, self.leaf());
            self.push(Step::Focus { area, pointer });
            self.run();
            // Место, которое молчало до выбора (кнопки другой панели), нажатие только выбирает.
            if under.source == Source::Nowhere && self.leaf() != before {
                return;
            }
        }
        // Область с клавишами отвечает о точке иначе, чем без них.
        let Some((area, under)) = self.hit(at, pressed) else {
            return;
        };
        let act = under.act(button);
        match act {
            Some(act) if act != Act::Menu => self.route(act, under.source, area),
            _ => self.deliver_press((area, under), at, button),
        }
    }

    /// Нажатие - владельцу области под точкой.
    fn deliver_press(&mut self, (area, under): (AreaRef, Under), at: Point, button: Button) {
        let source = under.source;
        if let Some(task) = later_place(source) {
            log!("нажатие в {source:?} - с задачей П{task}");
        }
        let clicks = (self.pointing).clicked(self.now, (area.clone(), under.spot), source);
        if button == Button::Left {
            self.pointing.pressed = Some((area.clone(), source, at));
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
    fn opened_by(&self, act: Act, source: Source) -> Option<AreaRef> {
        let seen = self.seen();
        let mut open = seen.see::<Stack>(&())?.order.iter();
        let same = |area: &&AreaRef| {
            let origin = seen.see::<Area>(area).and_then(|view| view.origin.as_ref());

            origin.is_some_and(|origin| (origin.act, origin.source) == (act, source))
        };

        open.find(same).cloned()
    }

    fn framed(&self, area: &AreaRef) -> bool {
        let view = self.see::<Area>(area);

        view.is_some_and(|view| matches!(view.kind, AreaKind::Frame | AreaKind::Rim))
    }

    /// Края окна: модальность их не держит.
    fn rim(&self, area: &AreaRef) -> bool {
        let view = self.see::<Area>(area);

        view.is_some_and(|view| view.kind == AreaKind::Rim)
    }

    /// Оверлеи, мимо которых точка в `area`: закрываются ли нажатием мимо и пропускают ли его.
    /// Края окна выше оверлеев, но они мимо них и всё пропускают; вопрос о файле пропускает к
    /// строкам ввода, как у main.
    fn missed(&self, area: &AreaRef) -> Vec<(AreaRef, (bool, bool))> {
        let (seen, rim) = (self.seen(), self.rim(area));
        let kind = |it: &AreaRef| seen.see::<Area>(it).map(|view| view.kind);
        let line = (stack::path(&seen, area).iter())
            .any(|it| matches!(kind(it), Some(AreaKind::Line { .. })));
        let question = |view: &AreaView| {
            view.keys
                .is_some_and(|keys| keys.context == Context::Question)
        };
        let order = seen.see::<Stack>(&()).into_iter();
        let above = order
            .flat_map(|stack| &stack.order)
            .take_while(|it| rim || *it != area);
        let overlay = |it: &AreaRef| {
            let view = seen.see::<Area>(it)?;
            match view.kind {
                AreaKind::Overlay { dismiss, passes } => {
                    let passes = passes || rim || line && question(view);

                    Some((it.clone(), (dismiss, passes)))
                }
                _ => None,
            }
        };

        above.filter_map(overlay).collect()
    }

    /// Закрыта ли область `area` от указателя оверлеем, который его не пропускает.
    fn barred(&self, area: &AreaRef) -> bool {
        self.missed(area).iter().any(|(_, (_, passes))| !passes)
    }

    /// Строки ввода, мимо которых нажали в `area`. Нажатие в оверлей - не мимо: он открыт над ними.
    fn lines_past(&self, area: &AreaRef) -> Vec<AreaRef> {
        let seen = self.seen();
        let path = stack::path(&seen, area);
        let kind = |area: &AreaRef| seen.see::<Area>(area).map(|view| view.kind);
        if matches!(path.last().and_then(kind), Some(AreaKind::Overlay { .. })) {
            return Vec::new();
        }
        let closes = |it: &&AreaRef| {
            matches!(kind(it), Some(AreaKind::Line { dismiss: true, .. })) && !path.contains(it)
        };
        let order = seen.see::<Stack>(&()).into_iter();

        order
            .flat_map(|stack| &stack.order)
            .filter(closes)
            .cloned()
            .collect()
    }

    /// Нажатие кнопки `button` в `area` мимо того, что открыто: кто закрывается нажатием мимо,
    /// закрыт, строки ввода - только левой кнопкой; правая закрывает, только если что-то
    /// открывает (`acts`), как у main; мимо меню в глухую к нему область - только закрывает.
    /// `false` - нажатие дальше не идёт.
    fn press_past(&mut self, area: &AreaRef, button: Button, acts: bool) -> bool {
        let missed = self.missed(area);
        let passes = missed.iter().all(|(_, (_, passes))| *passes);
        let menu = missed.iter().any(|(it, _)| self.menu(it));
        let deaf = menu && button == Button::Left && self.deaf_under_menu(area);
        let closes = button == Button::Left || acts;
        let dismissed = missed
            .into_iter()
            .filter(|(_, (dismiss, _))| *dismiss && closes);
        let mut closing: Vec<_> = dismissed.map(|(area, _)| area).collect();
        if passes && button == Button::Left {
            closing.extend(self.lines_past(area));
        }
        for area in closing {
            self.push(Step::Input(area, Input::Close));
            self.run();
        }

        passes && !deaf
    }

    fn menu(&self, area: &AreaRef) -> bool {
        let view = self.see::<Area>(area);

        view.is_some_and(|view| view.keys.is_some_and(|keys| keys.context == Context::Menu))
    }

    /// Область или её предок не берёт левых нажатий мимо меню.
    fn deaf_under_menu(&self, area: &AreaRef) -> bool {
        let seen = self.seen();
        let deaf = |it: &AreaRef| {
            seen.see::<Area>(it)
                .is_some_and(|view| view.deaf_under_menu)
        };

        stack::path(&seen, area).iter().any(deaf)
    }

    /// Клавиши у строки ввода, которая нажатием мимо неё в `area` их не отдаёт, как у main:
    /// строки ссылки и сообщения - никому, строка поиска в тексте - кроме текста.
    fn kept(&self, area: &AreaRef) -> bool {
        let seen = self.seen();
        let text = matches!(area.area, AreaId::Text(_));
        let keeps = |it: &AreaRef| match seen.see::<Area>(it).map(|view| view.kind) {
            Some(AreaKind::Line { keeps: true, .. }) => true,
            Some(AreaKind::Line { dismiss: false, .. }) => !text,
            _ => false,
        };
        let inside = stack::path(&seen, area);

        (stack::path(&seen, &self.leaf()).iter()).any(|it| keeps(it) && !inside.contains(it))
    }

    /// Область дерева фокуса, которую выбирает нажатие в `area`: она сама или предок.
    fn takes_keys(&self, area: &AreaRef) -> Option<AreaRef> {
        let seen = self.seen();
        let mut next = Some(area);
        while let Some((area, view)) = next.and_then(|it| Some((it, seen.see::<Area>(it)?))) {
            if matches!(view.kind, AreaKind::Overlay { .. }) {
                return None;
            }
            if view.keys.is_some() {
                return Some(area.clone());
            }
            next = giver(&seen, area);
        }

        None
    }

    /// Клавиши - области `area`: верхний уровень у исполнителя, контейнеры - своими доставками.
    pub(in crate::exec) fn choose(&mut self, area: &AreaRef, pointer: bool) {
        let path = stack::path(&self.seen(), area);
        let Some(top) = path.last().cloned() else {
            return;
        };
        let seen = Seen {
            published: &self.published,
            fonts: &self.fonts,
        };
        self.stack_state.choose(top, pointer, &seen);
        self.republish_stack();
        for pair in path.windows(2).rev() {
            let [child, container] = pair else {
                continue;
            };
            self.push(Step::Input(
                container.clone(),
                Input::Activate(child.clone()),
            ));
        }
    }
}

/// Наведение.
impl Exec {
    /// Перепроверка того, что под указателем: подсветка, вид указателя, подсказка. Пока указатель
    /// захвачен, входа и ухода нет, вид прежний.
    pub(in crate::exec) fn hover(&mut self) {
        let gone = |it: &Grabbed| !self.shows(&it.area);
        if self.pointing.grabbed.as_ref().is_some_and(gone) {
            self.lose_grab();
            self.run();
        }
        let held = self.pointing.grabbed.as_ref();
        let held = held.map(|it| (it.area.clone(), it.source));
        // Владелец отвечает, что под точкой, уже зная, держат ли его.
        let told = self.see::<Hot>(&()).filter(|hot| hot.held != held);
        if let Some(over) = told.map(|hot| hot.over.clone()) {
            let hot = HotView {
                over,
                held: held.clone(),
            };
            self.publish([], vec![(KeyRef::Hot(()), Value::Hot(hot))]);
        }
        let at = self.pointing.at;
        let hit = at.and_then(|at| self.hit(at, |past| past.hover));
        let hit = hit.filter(|(area, _)| !self.barred(area));
        let (over, under) = match hit {
            Some((area, under)) => (Some((area, under.source)), under),
            None => (None, Under::default()),
        };
        let Under { cursor, tip, .. } = under;
        let place = over.clone().zip(tip.as_ref().map(|tip| &tip.text));
        let due = self.pointing.tips.due(place, self.now);
        self.pointing.tip_at = due.filter(|at| *at > self.now);
        let grabbed = self.pointing.grabbed.as_ref();
        let carried = grabbed.is_some_and(|it| match it.grab {
            Grab::Hold | Grab::Field => false,
            Grab::Shove => true,
            Grab::Carry => it.moved,
        });
        let field = grabbed.is_some_and(|it| it.grab == Grab::Field);
        match held {
            _ if carried => self.pointing.cursor = Cursor::Grabbing,
            Some(_) if !field => {}
            _ => self.pointing.cursor = cursor,
        }
        let free = held.is_none();
        let shown: TipView = tip.filter(|_| due.is_some() && self.pointing.tip_at.is_none());
        let hot = HotView {
            over: over.clone(),
            held,
        };
        let own = vec![
            (KeyRef::Hot(()), Value::Hot(hot)),
            (KeyRef::Tip(()), Value::Tip(shown)),
        ];
        self.publish([], own);
        if free && over != self.pointing.over {
            let left = std::mem::replace(&mut self.pointing.over, over.clone());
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
    fn shows(&self, area: &AreaRef) -> bool {
        self.see::<Stack>(&())
            .is_some_and(|stack| stack.order.contains(area))
    }
}
