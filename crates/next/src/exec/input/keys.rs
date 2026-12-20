//! Клавиши: цепочка звеньев, что звено читает в нажатии, путь действия до хозяина.

use pepe_lib::keymap::{Bindings, parent, pressed::Pressed};
use pepe_ui::{
    keys::{KeyName, Stroke},
    text::Text,
};

use super::{Act, Context, Input, K, Mods, Source};
use crate::{
    exec::{
        Exec,
        component::{Action, Event, ExecEvent, Step},
        key::{Reader, Seen},
        stack,
        view::{Area, AreaKind, AreaRef, AreaView, EDITOR, Stack},
    },
    list::{Keymap, LATER, home},
};

/// Удержание клавиши этих действий не повторяет.
const ONCE: &[K] = &[
    K::ProjectOpen,
    K::FileSave,
    K::TabsClose,
    K::TabsClosePane,
    K::TabsCloseOthers,
    K::TabsCloseRight,
    K::CodeDefinition,
    K::CodeImplementation,
    K::CodeUsages,
    K::TreeDelete,
    K::ArchiveUnpack,
    K::RecentForget,
];

/// Правка текста: поверх экрана, который держит клавиши, её не делают.
const EDITS: &[K] = &[
    K::EditUndo,
    K::EditRedo,
    K::EditSelectAll,
    K::EditCut,
    K::EditPaste,
    K::EditDuplicate,
];

/// Действие с модификатором, которого в его сочетании нет, - не оно.
fn strays(act: K, mods: Mods) -> bool {
    let (ctrl, shift) = (mods.has(Mods::CTRL), mods.has(Mods::SHIFT));
    match act {
        K::CodeSizeReset | K::PaneLeft | K::PaneRight => shift,
        K::ViewWrap => ctrl || shift,
        K::ViewZoomToggle => shift,
        K::CaretSelectNext | K::CaretDropLast | K::FindCase | K::FindWord | K::FindRegex => ctrl,
        _ => false,
    }
}

/// Место звена в цепочке клавиш сверху вниз.
fn layer(context: Context) -> usize {
    const ORDER: [Context; 16] = [
        Context::Drag,
        Context::Completion,
        Context::Modal,
        Context::Menu,
        Context::Question,
        Context::Peek,
        Context::PromptList,
        Context::Prompt,
        Context::Settings,
        Context::Welcome,
        Context::Opening,
        Context::Tree,
        Context::Viewer,
        Context::Signature,
        Context::Editor,
        Context::Global,
    ];

    ORDER
        .iter()
        .position(|it| *it == context)
        .unwrap_or(ORDER.len())
}

/// Сочетания окна, которые экран настроек берёт молча: вкладку и поиск под ним не трогают.
const SETTINGS_SILENT: &[K] = &[K::TabsClose, K::FindInFile, K::ReplaceInFile];

/// Чем экран с клавишами отказывает правке текста под ним и что он пропускает молча.
fn refusal(context: Context) -> Option<(Text, &'static [K])> {
    match context {
        Context::Settings => Some((
            Text::EditInSettings,
            &[K::CodeDefinition, K::CodeImplementation, K::EditCopy],
        )),
        Context::Opening => Some((
            Text::EditWhileOpening,
            &[K::CodeDefinition, K::CodeImplementation],
        )),
        Context::Tree => Some((Text::EditInFiles, &[])),
        _ => None,
    }
}

/// Нажатие, прочитанное звеном.
#[derive(Debug, PartialEq)]
enum Reading {
    /// Действие звена.
    Own(K),
    /// Сочетание окна: оно мимо звена, если звено не держит его само.
    Window(K),
    /// Действия нет.
    Nothing,
    /// Нажатие не этому звену.
    Past,
}

/// Куда нажатие идёт от звена, которое его не взяло.
#[derive(Debug, PartialEq)]
enum Next {
    /// К звену ниже.
    Down,
    /// Никуда.
    Stop,
    /// К тексту под экраном.
    Text(K),
    Refuse(Text),
}

struct Table<'a> {
    bindings: &'a Bindings,
    stroke: Option<Stroke>,
}

impl Table<'_> {
    /// Действие нажатия в контекстах `chain`.
    fn find(&self, chain: &[Context]) -> Option<K> {
        self.bindings.find(self.stroke?, chain)
    }

    fn held(&self, mods: Mods) -> bool {
        self.stroke.is_some_and(|stroke| stroke.mods.has(mods))
    }

    /// Контекст и его предки для этого нажатия.
    fn lineage(&self, context: Context) -> Vec<Context> {
        let up = |it: &Context| parent(*it, self.stroke?);

        std::iter::successors(Some(context), up).collect()
    }

    fn read(&self, context: Context) -> Reading {
        let ctrl = self.held(Mods::CTRL);
        let global = self.find(&[Context::Global]);
        let own = || self.find(&[context]);
        let reading = |act: Option<K>| act.map_or(Reading::Nothing, Reading::Own);
        match context {
            Context::Prompt | Context::PromptList => {
                let global = global.filter(|act| ctrl || *act == K::PanelFiles);
                // Сочетание, которым строку открыли, - раньше сочетаний её поля.
                let opens = |act: &K| {
                    matches!(
                        act,
                        K::FindInFile | K::ReplaceInFile | K::FindProject | K::ReplaceProject
                    )
                };
                let switch = matches!(own(), Some(K::FindCase | K::FindWord | K::FindRegex));
                match global {
                    Some(act) if opens(&act) || own().is_none() || switch => Reading::Window(act),
                    _ => reading(own()),
                }
            }
            Context::Settings
            | Context::Welcome
            | Context::Opening
            | Context::Tree
            | Context::Viewer => {
                let strokes = |act: &K| self.bindings.strokes(*act);
                let chord = |act: &K| strokes(act).iter().any(|it| it.mods.has(Mods::CTRL));
                let window = |act: &K| ctrl && chord(act) || *act == K::PanelFiles;
                // С Shift файлы дерева не копируются и не вырезаются: это о тексте под ним.
                let shift = context == Context::Tree && self.held(Mods::SHIFT);
                let text = |act: &K| shift && matches!(act, K::EditCopy | K::EditCut);
                // Сочетание с лишним модификатором - не действие звена: оно идёт ниже, к тексту.
                let stray = |act: &K| self.stroke.is_some_and(|it| strays(*act, it.mods));
                match global.filter(window) {
                    Some(act) if context == Context::Settings && SETTINGS_SILENT.contains(&act) => {
                        Reading::Own(act)
                    }
                    Some(act) => Reading::Window(act),
                    None => reading(own().filter(|act| !text(act) && !stray(act))),
                }
            }
            Context::Question if ctrl => Reading::Past,
            // Стрелки подсказки параметров - с любыми модификаторами, кроме курсора выше и ниже.
            Context::Signature => {
                let own = own().filter(|_| {
                    let caret = self.find(&self.lineage(Context::Editor));
                    !matches!(caret, Some(K::CaretAddAbove | K::CaretAddBelow))
                });
                reading(own.or_else(|| self.find(&self.lineage(context))))
            }
            Context::Editor | Context::Peek => reading(self.find(&self.lineage(context))),
            _ => reading(own()),
        }
    }

    /// Путь нажатия от звена `context`, которое прочло `reading` и не взяло его.
    fn next(&self, context: Context, reading: &Reading) -> Next {
        match context {
            Context::Drag
            | Context::Modal
            | Context::Menu
            | Context::Prompt
            | Context::PromptList => Next::Stop,
            Context::Question if *reading != Reading::Past => Next::Stop,
            Context::Welcome => Next::Stop,
            _ => match refusal(context) {
                Some((text, silent)) => self.under(context, reading, (text, silent)),
                None => Next::Down,
            },
        }
    }

    /// Нажатие над текстом под экраном, который держит клавиши.
    fn under(&self, context: Context, reading: &Reading, (text, silent): (Text, &[K])) -> Next {
        let opening = context == Context::Opening;
        // Правка, которой список на месте дерева не берёт, - о тексте под ним.
        let edit = |act: &K| EDITS.contains(act) || *act == K::EditCopy;
        let passed = matches!(reading, Reading::Own(act) if context == Context::Tree && edit(act));
        if *reading != Reading::Nothing && !opening && !passed {
            return Next::Stop;
        }
        let (ctrl, shift) = (self.held(Mods::CTRL), self.held(Mods::SHIFT));
        let letter = (self.stroke).is_some_and(|it| matches!(it.key, KeyName::Letter(_)));
        match self.find(&[Context::Editor]) {
            Some(act) if EDITS.contains(&act) => Next::Refuse(text),
            Some(act @ K::EditCopy) if shift && !silent.contains(&act) => Next::Text(act),
            Some(act) if silent.contains(&act) => Next::Stop,
            Some(act @ K::ViewWrap) if !ctrl && !shift => Next::Text(act),
            Some(
                act @ (K::CodeSignature | K::EditCopy | K::CodeDefinition | K::CodeImplementation),
            ) => Next::Text(act),
            _ if ctrl && letter => Next::Stop,
            _ if opening => Next::Refuse(text),
            _ => Next::Stop,
        }
    }
}

/// Enter строки ввода, которого она не берёт (Alt+Enter, Shift+Enter, с лишними модификаторами),
/// - её ввод, как у main.
fn accepted(reading: Reading, context: Context, view: &AreaView) -> Reading {
    let line = matches!(context, Context::Prompt | Context::PromptList);
    let enter = |act: &K| matches!(act, K::FindSelectFound | K::ListOpenAside);
    match reading {
        Reading::Own(act) if line && enter(&act) && !view.acts.contains(&act) => {
            Reading::Own(K::ListAccept)
        }
        reading => reading,
    }
}

/// Набранное: без Ctrl и Alt, вне меню и без Super, и без управляющих знаков.
fn typed(press: &Pressed, context: Context) -> Option<&str> {
    let held = [Mods::CTRL, Mods::ALT, Mods::SUPER];
    let held = held
        .into_iter()
        .filter(|&it| it != Mods::SUPER || context != Context::Menu);
    let plain = !{ held }.any(|it| press.mods.has(it));
    let text = press.text.as_deref();

    text.filter(|text| plain && !text.chars().any(char::is_control))
}

/// Кто дал области место; у корня и оверлея - никто.
pub(super) fn giver<'a>(seen: &Seen<'a>, area: &AreaRef) -> Option<&'a AreaRef> {
    seen.place(area).map(|(by, _)| by).filter(|by| *by != area)
}

/// Звенья цепочки клавиш сверху вниз: лист фокуса с предками и оверлеи по своим слоям.
fn chain<'a>(seen: &Seen<'a>) -> Vec<(&'a AreaRef, &'a AreaView)> {
    let Some(stack) = seen.see::<Stack>(&()) else {
        return Vec::new();
    };
    let view = |area: &'a AreaRef| seen.see::<Area>(area).map(|view| (area, view));
    let place = |view: &AreaView| view.keys.map_or(0, |keys| layer(keys.context));
    let overlay = |view: &AreaView| matches!(view.kind, AreaKind::Overlay { .. });
    let mut over: Vec<_> = (stack.order.iter().filter_map(view))
        .filter(|(_, view)| overlay(view) && view.keys.is_some())
        .collect();
    over.sort_by_key(|(_, view)| place(view));
    let mut path = Vec::new();
    let mut next = Some(&stack.focus);
    while let Some((area, view)) = next.and_then(view) {
        path.push((area, view));
        next = giver(seen, area);
    }
    let leaf = path.iter().find(|(_, view)| view.keys.is_some());
    let leaf = leaf.map_or(usize::MAX, |(_, view)| place(view));
    let below = over.split_off(over.partition_point(|(_, view)| place(view) < leaf));

    over.into_iter().chain(path).chain(below).collect()
}

/// Звено, которое берёт все нажатия сочетаниями; под окошком вопроса его нет.
fn recorder<'a>(links: &[(&'a AreaRef, &'a AreaView)]) -> Option<&'a AreaRef> {
    let modal = |view: &AreaView| view.keys.is_some_and(|keys| keys.context == Context::Modal);
    if links.iter().any(|(_, view)| modal(view)) {
        return None;
    }

    links
        .iter()
        .find(|(_, view)| view.strokes)
        .map(|(area, _)| *area)
}

/// Есть ли у действия `act` у области `at` хозяин: она сама, предок или дом.
pub fn offers(seen: &mut Reader, act: K, at: &AreaRef) -> bool {
    let mut next = Some(at);
    while let Some(area) = next {
        if seen
            .see::<Area>(area)
            .is_some_and(|view| view.acts.contains(&act))
        {
            return true;
        }
        next = seen.place(area).map(|(by, _)| by).filter(|by| *by != area);
    }

    home(Act::Key(act), Source::Keyboard, at.clone()).is_some()
}

impl Exec {
    /// Нажатие клавиши, в том числе одного модификатора.
    pub fn key(&mut self, press: &Pressed) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.pointing.keyed();
        self.acted(Action::Key);
        self.press_key(press);
        self.finish();
    }

    /// Зажатые модификаторы другие.
    pub fn modifiers(&mut self, mods: Mods) {
        use crate::exec::key::{KeyRef, Value};

        self.begin();
        self.publish([], vec![(KeyRef::Held(()), Value::Held(mods))]);
        self.finish();
    }

    fn press_key(&mut self, press: &Pressed) {
        let usual = Bindings::default();
        let seen = self.seen();
        let table = Table {
            bindings: seen.see::<Keymap>(&()).map_or(&usual, |it| it),
            stroke: press.stroke(),
        };
        let links = chain(&seen);
        if let Some(area) = recorder(&links).cloned() {
            if !press.is_modifier() {
                self.push(Step::Input(area, Input::Stroke(press.stroke())));
            }
            return;
        }
        if self.pointing.carries() && table.find(&[Context::Drag]).is_some() {
            return self.cancel_grab();
        }
        let (source, leaf) = (Source::Keyboard, self.leaf());
        let (mut step, mut passed, mut stopped) = (None, Vec::new(), false);
        let mut once = ONCE;
        for (area, view) in links {
            let Some(keys) = view.keys else {
                continue;
            };
            let reading = accepted(table.read(keys.context), keys.context, view);
            let to = |input| Step::Input(area.clone(), input);
            let text = typed(press, keys.context);
            step = match (&reading, text) {
                (Reading::Own(act) | Reading::Window(act), _) if view.acts.contains(act) => {
                    if view.once.contains(act) {
                        once = view.once;
                    }
                    Some((Some(*act), to(Input::Act(*act, source))))
                }
                (Reading::Window(act), _) => {
                    Some((Some(*act), Step::Act(Act::Key(*act), source, leaf.clone())))
                }
                (Reading::Nothing | Reading::Own(_), Some(text)) if keys.text => {
                    Some((None, to(Input::Text(text.to_owned()))))
                }
                _ => {
                    if keys.passing && !press.is_modifier() {
                        passed.push((area.clone(), text.map(str::to_owned)));
                    }
                    match table.next(keys.context, &reading) {
                        Next::Down => continue,
                        Next::Stop => {
                            stopped = true;

                            None
                        }
                        Next::Text(act) => {
                            let to = self.text_area();

                            Some((Some(act), Step::Act(Act::Key(act), source, to)))
                        }
                        Next::Refuse(text) => {
                            let refused = Event::Exec(ExecEvent::Refused(text));

                            Some((None, Step::Event(refused)))
                        }
                    }
                }
            };
            break;
        }
        let last = || {
            if stopped {
                return None;
            }
            let act = table.find(&table.lineage(Context::Editor))?;

            Some((Some(act), Step::Act(Act::Key(act), source, leaf.clone())))
        };
        let silent = |act| press.repeat && once.contains(&act) || strays(act, press.mods);
        let done = (step.or_else(last)).filter(|(act, _)| !act.is_some_and(silent));
        let act = done.as_ref().and_then(|(act, _)| *act);
        if let Some((_, step)) = done {
            self.push(step);
        }
        // Стек отдаёт последний шаг первым: о нажатии узнают до того, как оно исполнено.
        for (area, text) in passed.into_iter().rev() {
            self.push(Step::Input(area, Input::Passed { act, text }));
        }
    }

    /// Область, куда ведут клавиши редактора, у кого бы они ни были.
    pub(super) fn text_area(&self) -> AreaRef {
        let seen = self.seen();
        let mut leaf = &EDITOR;
        while let Some(child) = seen.see::<Area>(leaf).and_then(|view| view.active.as_ref()) {
            leaf = child;
        }

        leaf.clone()
    }

    pub(super) fn acted(&mut self, action: Action) {
        self.push(Step::Event(Event::Exec(ExecEvent::Acted(action))));
        self.run();
    }

    /// Действие - дому.
    pub(super) fn push_home(&mut self, act: Act, source: Source, at: AreaRef) {
        match home(act, source, at) {
            Some(msg) => self.push(Step::Msg(msg)),
            None => {
                let Act::Key(act) = act else {
                    return;
                };
                let later = LATER.iter().find(|(_, acts)| acts.contains(&act));
                if let Some((task, _)) = later {
                    log!("{} - с задачей П{task}", act.id());
                }
            }
        }
    }

    /// Лист фокуса.
    pub(super) fn leaf(&self) -> AreaRef {
        let stack = self.see::<Stack>(&());

        stack.map_or(crate::exec::view::ROOT, |stack| stack.focus.clone())
    }

    /// Действие мимо цепочки клавиш: области `at` или ближайшему предку, у которого оно есть,
    /// иначе дому. Оверлеи в этом пути не стоят.
    pub(in crate::exec) fn route(&mut self, act: Act, source: Source, at: AreaRef) {
        let seen = self.seen();
        if let Act::Key(act) = act {
            let takes = |area: &AreaRef| {
                let view = seen.see::<Area>(area);

                view.is_some_and(|view| view.acts.contains(&act))
            };
            if let Some(area) = stack::path(&seen, &at).into_iter().find(takes) {
                return self.push(Step::Input(area, Input::Act(act, source)));
            }
        }
        self.push_home(act, source, at);
    }
}
