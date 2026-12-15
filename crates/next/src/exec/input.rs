//! Стадия ввода: таблицы клавиш и контекстов, попадание, путь от сырого события до доставки.

use super::{
    Exec, Msg,
    component::{Event, ExecEvent, Step},
    key::Seen,
    stack,
    view::{Area, AreaKind, AreaRef, AreaView, Point, Stack, StandingId},
};

/// Действие.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Cancel,
    Enter,
    Left,
    Right,
    Up,
    Down,
    PageDown,
    Backspace,
    Undo,
    Redo,
    Save,
    /// Курсор на следующее вхождение выделенного.
    SelectNext,
    /// Меню исправлений у курсора.
    Fixes,
    /// Меню текста.
    TextMenu,
    Find,
    FindNext,
    FindPrev,
    OpenFile,
    PanelLeft,
    PanelRight,
    NextTab,
    CloseTab,
    MainMenu,
    Quit,
}

/// Откуда нажатие; гранулярность задаёт владелец области.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Клавиша.
    Keyboard,
    /// Место без своего источника.
    Nowhere,
    /// Текст: место в нём не важно.
    Text,
    MenuButton,
    CloseButton,
    /// Вариант окошка.
    Choice(usize),
    /// Строка меню.
    Row(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Arrow,
    Text,
    Hand,
}

/// Что под точкой области; отвечает её владелец.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Under {
    /// Действие левой кнопки; `None` - нажатие уходит владельцу как есть.
    pub act: Option<Act>,
    /// Действие правой кнопки.
    pub menu: Option<Act>,
    pub source: Source,
    pub cursor: Cursor,
}

impl Default for Under {
    fn default() -> Self {
        Under {
            act: None,
            menu: None,
            source: Source::Nowhere,
            cursor: Cursor::Arrow,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
}

/// Ввод в область.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Act(Act, Source),
    Text(String),
    Pointer {
        at: Point,
        button: Button,
        clicks: usize,
    },
    Moved {
        at: Point,
    },
    Wheel {
        lines: f64,
    },
    Enter,
    Leave,
    /// Область закрывается.
    Close,
    /// Клавиши - ребёнку контейнера.
    Activate(AreaRef),
    /// Выбор в окошке стоящего вопроса владельца.
    Chosen {
        key: StandingId,
        choice: usize,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyName {
    Letter(char),
    Digit(u8),
    #[default]
    Enter,
    Tab,
    Esc,
    Backspace,
    Left,
    Right,
    Up,
    Down,
    PageDown,
    F(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stroke {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: KeyName,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Context {
    Modal,
    Menu,
    Question,
    Prompt,
    Tree,
    Editor,
    Global,
}

impl Context {
    /// Контекст, которому это нажатие идёт дальше (`keymap/defaults.rs` `parent`).
    fn parent(self, stroke: Stroke) -> Option<Context> {
        match self {
            Context::Question if stroke.ctrl => Some(Context::Editor),
            Context::Prompt | Context::Tree | Context::Editor => Some(Context::Global),
            Context::Modal | Context::Menu | Context::Question | Context::Global => None,
        }
    }

    /// Место оверлея в цепочке клавиш (`keymap/mod.rs` `LAYERS`).
    fn layer(self) -> usize {
        match self {
            Context::Modal => 0,
            Context::Menu => 1,
            Context::Question => 2,
            Context::Prompt | Context::Tree | Context::Editor | Context::Global => 3,
        }
    }

    fn bound(self, stroke: Stroke) -> Option<Act> {
        let Stroke {
            ctrl,
            alt,
            shift,
            key,
        } = stroke;
        if alt {
            return match (self, key) {
                (Context::Editor, KeyName::Letter('j')) => Some(Act::SelectNext),
                (Context::Editor, KeyName::Enter) => Some(Act::Fixes),
                _ => None,
            };
        }
        Some(match (self, ctrl, shift, key) {
            (Context::Modal | Context::Menu | Context::Question, false, _, key) => match key {
                KeyName::Esc => Act::Cancel,
                KeyName::Enter => Act::Enter,
                KeyName::Left | KeyName::Up => Act::Left,
                KeyName::Right | KeyName::Down | KeyName::Tab => Act::Right,
                _ => return None,
            },
            (Context::Prompt, false, _, KeyName::Esc) => Act::Cancel,
            (Context::Prompt, false, _, KeyName::Enter) => Act::Enter,
            (Context::Prompt, false, _, KeyName::Backspace) => Act::Backspace,
            (Context::Prompt | Context::Editor, false, false, KeyName::F(3)) => Act::FindNext,
            (Context::Prompt | Context::Editor, false, true, KeyName::F(3)) => Act::FindPrev,
            (Context::Prompt, true, false, KeyName::Letter('f')) => Act::Find,
            (Context::Editor, false, _, key) => match key {
                KeyName::Esc => Act::Cancel,
                KeyName::Enter => Act::Enter,
                KeyName::Backspace => Act::Backspace,
                KeyName::Left => Act::Left,
                KeyName::Right => Act::Right,
                KeyName::Up => Act::Up,
                KeyName::Down => Act::Down,
                KeyName::PageDown => Act::PageDown,
                _ => return None,
            },
            (Context::Editor, true, false, KeyName::Letter('z')) => Act::Undo,
            (Context::Editor, true, true, KeyName::Letter('z')) => Act::Redo,
            (Context::Editor, true, false, KeyName::Letter('s')) => Act::Save,
            (Context::Global, true, false, key) => match key {
                KeyName::Letter('f') => Act::Find,
                KeyName::Letter('o') => Act::OpenFile,
                KeyName::Letter('q') => Act::Quit,
                KeyName::Letter('w') => Act::CloseTab,
                KeyName::Digit(1) => Act::PanelLeft,
                KeyName::Digit(2) => Act::PanelRight,
                KeyName::Tab => Act::NextTab,
                _ => return None,
            },
            _ => return None,
        })
    }
}

/// Дом действия: сообщение его владельцу; `at` - область, от которой действие пришло.
fn home(act: Act, source: Source, at: AreaRef) -> Option<Msg> {
    use crate::{
        guard::msg::GuardMsg, panes::msg::PanesMsg, popup::msg::PopupMsg, search::msg::SearchMsg,
    };
    let origin = super::view::Origin { act, source };

    Some(match act {
        Act::Quit => GuardMsg::Quit.into(),
        Act::CloseTab => PanesMsg::CloseShown.into(),
        Act::Cancel => SearchMsg::Cancel.into(),
        Act::FindNext => SearchMsg::Step { back: false }.into(),
        Act::FindPrev => SearchMsg::Step { back: true }.into(),
        Act::Find => SearchMsg::Find(origin).into(),
        Act::OpenFile => SearchMsg::File(origin).into(),
        Act::PanelLeft => PanesMsg::Side { right: false }.into(),
        Act::PanelRight => PanesMsg::Side { right: true }.into(),
        Act::NextTab => PanesMsg::Next.into(),
        Act::MainMenu | Act::TextMenu => PopupMsg::Menu {
            origin,
            at,
            anchor: None,
        }
        .into(),
        _ => return None,
    })
}

/// Состояние ввода.
#[derive(Default)]
pub(super) struct Pointing {
    /// Последняя точка указателя.
    at: Option<Point>,
    over: Option<(AreaRef, Source)>,
    pub(super) cursor: Cursor,
    last: Option<(std::time::Instant, Point)>,
    clicks: usize,
}

impl Pointing {
    /// Которое нажатие подряд в точке `at`.
    fn clicked(&mut self, now: std::time::Instant, at: Point) -> usize {
        const SPAN: std::time::Duration = std::time::Duration::from_millis(400);
        let again = self
            .last
            .is_some_and(|(then, was)| was == at && now - then < SPAN);
        self.clicks = if again { self.clicks + 1 } else { 1 };
        self.last = Some((now, at));

        self.clicks
    }
}

/// Кто дал области место; у корня и оверлея - никто.
fn parent<'a>(seen: &Seen<'a>, area: &AreaRef) -> Option<&'a AreaRef> {
    seen.place(area).map(|(by, _)| by).filter(|by| *by != area)
}

/// Звенья цепочки клавиш сверху вниз: оверлеи, лист фокуса, его предки.
fn chain<'a>(seen: &Seen<'a>) -> Vec<(&'a AreaRef, &'a AreaView)> {
    let Some(stack) = seen.see::<Stack>(&()) else {
        return Vec::new();
    };
    let view = |area: &'a AreaRef| seen.see::<Area>(area).map(|view| (area, view));
    let mut links: Vec<_> = (stack.order.iter().filter_map(view))
        .filter(|(_, view)| matches!(view.kind, AreaKind::Overlay { .. }) && view.keys.is_some())
        .collect();
    links.sort_by_key(|(_, view)| view.keys.map(|keys| keys.context.layer()));
    let mut next = Some(&stack.focus);
    while let Some((area, view)) = next.and_then(view) {
        links.push((area, view));
        next = parent(seen, area);
    }

    links
}

/// Сырой ввод окна.
impl Exec {
    /// Нажатие клавиши; `text` - что она набирает.
    pub fn key(&mut self, stroke: Stroke, text: Option<&str>) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.acted();
        self.press_key(stroke, text);
        self.finish();
    }

    /// Кнопка мыши в точке `at`.
    pub fn press(&mut self, at: Point, button: Button) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.pointing.at = Some(at);
        self.acted();
        self.press_at(at, button);
        self.finish();
    }

    pub fn pointer(&mut self, at: Point) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.pointing.at = Some(at);
        self.hover();
        if let Some((area, _)) = self.pointing.over.clone() {
            self.push(Step::Input(area, Input::Moved { at }));
        }
        self.finish();
    }

    pub fn wheel(&mut self, at: Point, lines: f64) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.pointing.at = Some(at);
        self.acted();
        if let Some((area, _)) = self.hit(at) {
            self.push(Step::Input(area, Input::Wheel { lines }));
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

    fn acted(&mut self) {
        self.push(Step::Event(Event::Exec(ExecEvent::Acted)));
        self.run();
    }

    fn push_home(&mut self, act: Act, source: Source, at: AreaRef) {
        if let Some(msg) = home(act, source, at) {
            self.push(Step::Msg(msg));
        }
    }

    /// Лист фокуса.
    fn leaf(&self) -> AreaRef {
        let stack = self.see::<Stack>(&());

        stack.map_or(super::view::ROOT, |stack| stack.focus.clone())
    }

    fn press_key(&mut self, stroke: Stroke, text: Option<&str>) {
        let mut passed = Vec::new();
        for (area, view) in chain(&self.seen()) {
            let Some(keys) = view.keys else {
                continue;
            };
            passed.push(keys.context);
            if let Some(act) = keys
                .context
                .bound(stroke)
                .filter(|act| view.acts.contains(act))
            {
                let step = Step::Input(area.clone(), Input::Act(act, Source::Keyboard));
                return self.push(step);
            }
            if let Some(text) = text.filter(|_| keys.text && !stroke.ctrl) {
                let step = Step::Input(area.clone(), Input::Text(text.to_owned()));
                return self.push(step);
            }
            if keys.context.parent(stroke).is_none() {
                return;
            }
        }
        passed.push(Context::Global);
        let lineage = |it: Context| std::iter::successors(Some(it), |it| it.parent(stroke));
        let mut contexts = passed.into_iter().flat_map(lineage);
        let at = self.leaf();
        let msg = contexts.find_map(|it| home(it.bound(stroke)?, Source::Keyboard, at.clone()));
        if let Some(msg) = msg {
            self.push(Step::Msg(msg));
        }
    }

    /// Действие не от клавиши: области `at` или ближайшему предку, у которого оно есть, иначе
    /// дому. Оверлеи в этом пути не стоят.
    pub(super) fn route(&mut self, act: Act, source: Source, at: AreaRef) {
        let seen = self.seen();
        let takes = |area: &AreaRef| {
            let view = seen.see::<Area>(area);

            view.is_some_and(|view| view.acts.contains(&act))
        };
        match stack::path(&seen, &at).into_iter().find(takes) {
            Some(area) => self.push(Step::Input(area, Input::Act(act, source))),
            None => self.push_home(act, source, at),
        }
    }

    /// Под точкой ли область в `now`.
    fn covers(&self, area: &AreaRef, at: Point) -> bool {
        let place = self.seen().place(area);

        place.is_some_and(|(_, place)| place.at(self.now).has(at))
    }

    /// Область под точкой и что в ней под точкой.
    fn hit(&mut self, at: Point) -> Option<(AreaRef, Under)> {
        let seen = self.seen();
        let order = &seen.see::<Stack>(&())?.order;
        let area = order.iter().find(|area| self.covers(area, at))?.clone();
        let under = self.under(&area, at)?;

        Some((area, under))
    }

    fn press_at(&mut self, at: Point, button: Button) {
        let Some((area, under)) = self.hit(at) else {
            return;
        };
        let act = match button {
            Button::Left => under.act,
            Button::Right => under.menu,
        };
        if let Some(act) = act
            && let Some(open) = self.opened_by(act, under.source)
        {
            return self.push(Step::Input(open, Input::Close));
        }
        let frame = |view: &AreaView| view.kind == AreaKind::Frame;
        let framed = self.seen().see::<Area>(&area).is_some_and(frame);
        let passes = self.press_past(&area);
        if framed {
            if let Some(act) = act {
                self.push_home(act, under.source, self.leaf());
            }
            return;
        }
        if !passes || !self.covers(&area, at) {
            return;
        }
        if let Some(area) = self.takes_keys(&area) {
            let pointer = button == Button::Left;
            self.push(Step::Focus { area, pointer });
            self.run();
        }
        match act {
            Some(act) => self.route(act, under.source, area),
            None => {
                let clicks = self.pointing.clicked(self.now, at);
                self.push(Step::Input(area, Input::Pointer { at, button, clicks }));
            }
        }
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

    /// Нажатие в `area` мимо оверлеев над ней: кто закрывается нажатием мимо, закрыт; `false` -
    /// нажатие дальше не идёт.
    fn press_past(&mut self, area: &AreaRef) -> bool {
        let seen = self.seen();
        let Some(stack) = seen.see::<Stack>(&()) else {
            return false;
        };
        let above = stack.order.iter().take_while(|it| *it != area);
        let framed = seen
            .see::<Area>(area)
            .is_some_and(|view| view.kind == AreaKind::Frame);
        // Рамка выше оверлеев, но нажатие в ней - мимо них.
        let missed: Vec<&AreaRef> = if framed {
            stack.order.iter().collect()
        } else {
            above.collect()
        };
        let (mut passes, mut closing) = (true, Vec::new());
        for it in missed {
            if let Some(AreaKind::Overlay {
                dismiss,
                passes: lets,
            }) = seen.see::<Area>(it).map(|view| view.kind)
            {
                passes &= lets;
                closing.extend(dismiss.then(|| it.clone()));
            }
        }
        for area in closing {
            self.push(Step::Input(area, Input::Close));
            self.run();
        }

        passes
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
            next = parent(&seen, area);
        }

        None
    }

    /// Клавиши - области `area`: верхний уровень у исполнителя, контейнеры - своими доставками.
    pub(super) fn choose(&mut self, area: &AreaRef, pointer: bool) {
        let path = stack::path(&self.seen(), area);
        let Some(top) = path.last().cloned() else {
            return;
        };
        let seen = Seen {
            published: &self.published,
            fonts: self.world.fonts(),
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

    /// Перепроверка попадания в последней точке указателя.
    pub(super) fn hover(&mut self) {
        let Some(at) = self.pointing.at else {
            return;
        };
        let hit = self.hit(at);
        self.pointing.cursor = hit
            .as_ref()
            .map_or(Cursor::Arrow, |(_, under)| under.cursor);
        let over = hit.map(|(area, under)| (area, under.source));
        if over == self.pointing.over {
            return;
        }
        let left = std::mem::replace(&mut self.pointing.over, over.clone());
        if let Some((area, _)) = over {
            self.push(Step::Input(area, Input::Enter));
        }
        if let Some((area, _)) = left {
            self.push(Step::Input(area, Input::Leave));
        }
        self.run();
    }
}
