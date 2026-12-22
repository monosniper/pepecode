//! Клавиши: цепочка обработчиков нажатия, что обработчик читает в нажатии, путь действия до
//! владельца.

use pepe_lib::keymap::{Bindings, key_press::KeyPress, parent};
use pepe_ui::{
    keys::{KeyName, Shortcut},
    text::UiText,
};

use super::{Action, Context, HitSpot, Input, KeyAction, Mods};
use crate::{
    exec::{
        Exec, area_stack,
        component::{Event, ExecEvent, Step, UserInputKind},
        published::{TrackingReader, ViewReader},
        view::{Area, AreaKey, AreaKind, AreaView, EDITOR, Stack},
    },
    registry::{Keymap, default_handler},
};

/// Удержание клавиши этих действий не повторяет.
const NO_REPEAT: &[KeyAction] = &[
    KeyAction::ProjectOpen,
    KeyAction::FileSave,
    KeyAction::TabsClose,
    KeyAction::TabsClosePane,
    KeyAction::TabsCloseOthers,
    KeyAction::TabsCloseRight,
    KeyAction::CodeDefinition,
    KeyAction::CodeImplementation,
    KeyAction::CodeUsages,
    KeyAction::TreeDelete,
    KeyAction::ArchiveUnpack,
    KeyAction::RecentForget,
];

/// Правка текста: поверх экрана с фокусом её не делают.
const EDIT_ACTIONS: &[KeyAction] = &[
    KeyAction::EditUndo,
    KeyAction::EditRedo,
    KeyAction::EditSelectAll,
    KeyAction::EditCut,
    KeyAction::EditPaste,
    KeyAction::EditDuplicate,
];

/// Действие с модификатором, которого в его сочетании нет, - не оно.
fn has_extra_modifier(act: KeyAction, mods: Mods) -> bool {
    let (ctrl, shift) = (mods.has(Mods::CTRL), mods.has(Mods::SHIFT));
    match act {
        KeyAction::CodeSizeReset | KeyAction::PaneLeft | KeyAction::PaneRight => shift,
        KeyAction::ViewWrap => ctrl || shift,
        KeyAction::ViewZoomToggle => shift,
        KeyAction::CaretSelectNext
        | KeyAction::CaretDropLast
        | KeyAction::FindCase
        | KeyAction::FindWord
        | KeyAction::FindRegex => ctrl,
        _ => false,
    }
}

/// Место обработчика нажатия в цепочке клавиш сверху вниз.
fn context_priority(context: Context) -> usize {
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
const SETTINGS_IGNORED: &[KeyAction] = &[
    KeyAction::TabsClose,
    KeyAction::FindInFile,
    KeyAction::ReplaceInFile,
];

/// Чем экран с фокусом отказывает правке текста под ним и что он пропускает молча.
fn refusal(context: Context) -> Option<(UiText, &'static [KeyAction])> {
    match context {
        Context::Settings => Some((
            UiText::EditInSettings,
            &[
                KeyAction::CodeDefinition,
                KeyAction::CodeImplementation,
                KeyAction::EditCopy,
            ],
        )),
        Context::Opening => Some((
            UiText::EditWhileOpening,
            &[KeyAction::CodeDefinition, KeyAction::CodeImplementation],
        )),
        Context::Tree => Some((UiText::EditInFiles, &[])),
        _ => None,
    }
}

/// Нажатие, прочитанное обработчиком.
#[derive(Debug, PartialEq)]
enum KeyMeaning {
    /// Действие обработчика.
    ContextAction(KeyAction),
    /// Сочетание окна: оно мимо обработчика, если обработчик не держит его сам.
    GlobalAction(KeyAction),
    /// Действия нет.
    Nothing,
    /// Нажатие не этому обработчику.
    NotForContext,
}

/// Куда нажатие идёт от обработчика, который его не взял.
#[derive(Debug, PartialEq)]
enum Unhandled {
    /// К обработчику ниже.
    Down,
    /// Никуда.
    Stop,
    /// К тексту под экраном.
    Text(KeyAction),
    Refuse(UiText),
}

struct KeyLookup<'a> {
    bindings: &'a Bindings,
    shortcut: Option<Shortcut>,
}

impl KeyLookup<'_> {
    /// Действие нажатия в контекстах `chain`.
    fn find(&self, chain: &[Context]) -> Option<KeyAction> {
        self.bindings.find(self.shortcut?, chain)
    }

    fn are_modifiers_held(&self, mods: Mods) -> bool {
        self.shortcut
            .is_some_and(|shortcut| shortcut.mods.has(mods))
    }

    /// Контекст и его предки для этого нажатия.
    fn context_chain(&self, context: Context) -> Vec<Context> {
        let up = |it: &Context| parent(*it, self.shortcut?);

        std::iter::successors(Some(context), up).collect()
    }

    fn interpret(&self, context: Context) -> KeyMeaning {
        let ctrl = self.are_modifiers_held(Mods::CTRL);
        let global = self.find(&[Context::Global]);
        let own = || self.find(&[context]);
        let reading =
            |act: Option<KeyAction>| act.map_or(KeyMeaning::Nothing, KeyMeaning::ContextAction);
        match context {
            Context::Prompt | Context::PromptList => {
                let global = global.filter(|act| ctrl || *act == KeyAction::PanelFiles);
                // Сочетание, которым строку открыли, - раньше сочетаний её поля.
                let opens = |act: &KeyAction| {
                    matches!(
                        act,
                        KeyAction::FindInFile
                            | KeyAction::ReplaceInFile
                            | KeyAction::FindProject
                            | KeyAction::ReplaceProject
                    )
                };
                let switch = matches!(
                    own(),
                    Some(KeyAction::FindCase | KeyAction::FindWord | KeyAction::FindRegex)
                );
                match global {
                    Some(act) if opens(&act) || own().is_none() || switch => {
                        KeyMeaning::GlobalAction(act)
                    }
                    _ => reading(own()),
                }
            }
            Context::Settings
            | Context::Welcome
            | Context::Opening
            | Context::Tree
            | Context::Viewer => {
                let shortcuts = |act: &KeyAction| self.bindings.shortcuts(*act);
                let chord =
                    |act: &KeyAction| shortcuts(act).iter().any(|it| it.mods.has(Mods::CTRL));
                let window = |act: &KeyAction| ctrl && chord(act) || *act == KeyAction::PanelFiles;
                // С Shift файлы дерева не копируются и не вырезаются: это о тексте под ним.
                let shift = context == Context::Tree && self.are_modifiers_held(Mods::SHIFT);
                let text = |act: &KeyAction| {
                    shift && matches!(act, KeyAction::EditCopy | KeyAction::EditCut)
                };
                // Сочетание с лишним модификатором - не действие обработчика: оно идёт ниже,
                // к тексту.
                let stray = |act: &KeyAction| {
                    self.shortcut
                        .is_some_and(|it| has_extra_modifier(*act, it.mods))
                };
                match global.filter(window) {
                    Some(act)
                        if context == Context::Settings && SETTINGS_IGNORED.contains(&act) =>
                    {
                        KeyMeaning::ContextAction(act)
                    }
                    Some(act) => KeyMeaning::GlobalAction(act),
                    None => reading(own().filter(|act| !text(act) && !stray(act))),
                }
            }
            Context::Question if ctrl => KeyMeaning::NotForContext,
            // Стрелки подсказки параметров - с любыми модификаторами, кроме курсора выше и ниже.
            Context::Signature => {
                let own = own().filter(|_| {
                    let caret = self.find(&self.context_chain(Context::Editor));
                    !matches!(
                        caret,
                        Some(KeyAction::CaretAddAbove | KeyAction::CaretAddBelow)
                    )
                });
                reading(own.or_else(|| self.find(&self.context_chain(context))))
            }
            Context::Editor | Context::Peek => reading(self.find(&self.context_chain(context))),
            _ => reading(own()),
        }
    }

    /// Путь нажатия от обработчика `context`, который прочёл `reading` и не взял его.
    fn route_unhandled(&self, context: Context, reading: &KeyMeaning) -> Unhandled {
        match context {
            Context::Drag
            | Context::Modal
            | Context::Menu
            | Context::Prompt
            | Context::PromptList => Unhandled::Stop,
            Context::Question if *reading != KeyMeaning::NotForContext => Unhandled::Stop,
            Context::Welcome => Unhandled::Stop,
            _ => match refusal(context) {
                Some((text, silent)) => self.pass_to_text_below(context, reading, (text, silent)),
                None => Unhandled::Down,
            },
        }
    }

    /// Нажатие над текстом под экраном с фокусом.
    fn pass_to_text_below(
        &self,
        context: Context,
        reading: &KeyMeaning,
        (text, silent): (UiText, &[KeyAction]),
    ) -> Unhandled {
        let opening = context == Context::Opening;
        // Правка, которой список на месте дерева не берёт, - о тексте под ним.
        let edit = |act: &KeyAction| EDIT_ACTIONS.contains(act) || *act == KeyAction::EditCopy;
        let passed = matches!(reading, KeyMeaning::ContextAction(act) if context == Context::Tree && edit(act));
        if *reading != KeyMeaning::Nothing && !opening && !passed {
            return Unhandled::Stop;
        }
        let (ctrl, shift) = (
            self.are_modifiers_held(Mods::CTRL),
            self.are_modifiers_held(Mods::SHIFT),
        );
        let letter = (self.shortcut).is_some_and(|it| matches!(it.key, KeyName::Letter(_)));
        match self.find(&[Context::Editor]) {
            Some(act) if EDIT_ACTIONS.contains(&act) => Unhandled::Refuse(text),
            Some(act @ KeyAction::EditCopy) if shift => Unhandled::Text(act),
            Some(act) if silent.contains(&act) => Unhandled::Stop,
            Some(act @ KeyAction::ViewWrap) if !ctrl && !shift => Unhandled::Text(act),
            Some(
                act @ (KeyAction::CodeSignature
                | KeyAction::EditCopy
                | KeyAction::CodeDefinition
                | KeyAction::CodeImplementation),
            ) => Unhandled::Text(act),
            _ if ctrl && letter => Unhandled::Stop,
            _ if opening => Unhandled::Refuse(text),
            _ => Unhandled::Stop,
        }
    }
}

/// Enter строки ввода, которого она не берёт (Alt+Enter, Shift+Enter, с лишними модификаторами),
/// - её ввод.
fn normalize_enter(reading: KeyMeaning, context: Context, view: &AreaView) -> KeyMeaning {
    let line = matches!(context, Context::Prompt | Context::PromptList);
    let enter =
        |act: &KeyAction| matches!(act, KeyAction::FindSelectFound | KeyAction::ListOpenAside);
    match reading {
        KeyMeaning::ContextAction(act) if line && enter(&act) && !view.actions.contains(&act) => {
            KeyMeaning::ContextAction(KeyAction::ListAccept)
        }
        reading => reading,
    }
}

/// Набранное: без Ctrl и Alt, вне меню и без Super, и без управляющих символов.
fn typed(press: &KeyPress, context: Context) -> Option<&str> {
    let held = [Mods::CTRL, Mods::ALT, Mods::SUPER];
    let held = held
        .into_iter()
        .filter(|&it| it != Mods::SUPER || context != Context::Menu);
    let plain = !{ held }.any(|it| press.mods.has(it));
    let text = press.text.as_deref();

    text.filter(|text| plain && !text.chars().any(char::is_control))
}

/// Кто дал области место; у корня и окошка поверх - никто.
pub(super) fn parent_area<'a>(views: &ViewReader<'a>, area: &AreaKey) -> Option<&'a AreaKey> {
    views.place(area).map(|(by, _)| by).filter(|by| *by != area)
}

/// Обработчики нажатия сверху вниз: область с фокусом с предками и окошки поверх по своим слоям.
fn key_handlers<'a>(views: &ViewReader<'a>) -> Vec<(&'a AreaKey, &'a AreaView)> {
    let Some(stack) = views.read::<Stack>(&()) else {
        return Vec::new();
    };
    let view = |area: &'a AreaKey| views.read::<Area>(area).map(|view| (area, view));
    let place = |view: &AreaView| {
        view.key_handling
            .map_or(0, |keys| context_priority(keys.context))
    };
    let overlay = |view: &AreaView| matches!(view.kind, AreaKind::Overlay { .. });
    let mut over: Vec<_> = (stack.order.iter().filter_map(view))
        .filter(|(_, view)| overlay(view) && view.key_handling.is_some())
        .collect();
    over.sort_by_key(|(_, view)| place(view));
    let mut path = Vec::new();
    let mut next = Some(&stack.focused_area);
    while let Some((area, view)) = next.and_then(view) {
        path.push((area, view));
        next = parent_area(views, area);
    }
    let leaf = path.iter().find(|(_, view)| view.key_handling.is_some());
    let leaf = leaf.map_or(usize::MAX, |(_, view)| place(view));
    let below = over.split_off(over.partition_point(|(_, view)| place(view) < leaf));

    over.into_iter().chain(path).chain(below).collect()
}

/// Обработчик, который берёт все нажатия сочетаниями; под окошком вопроса его нет.
fn shortcut_capturer<'a>(links: &[(&'a AreaKey, &'a AreaView)]) -> Option<&'a AreaKey> {
    let modal = |view: &AreaView| {
        view.key_handling
            .is_some_and(|keys| keys.context == Context::Modal)
    };
    if links.iter().any(|(_, view)| modal(view)) {
        return None;
    }

    links
        .iter()
        .find(|(_, view)| view.captures_shortcuts)
        .map(|(area, _)| *area)
}

/// Есть ли у действия `act` у области `at` владелец: она сама, предок или обработчик по
/// умолчанию.
pub fn has_handler(views: &mut TrackingReader, act: KeyAction, at: &AreaKey) -> bool {
    let mut next = Some(at);
    while let Some(area) = next {
        if views
            .read::<Area>(area)
            .is_some_and(|view| view.actions.contains(&act))
        {
            return true;
        }
        next = views.place(area).map(|(by, _)| by).filter(|by| *by != area);
    }

    default_handler(Action::Key(act), HitSpot::Keyboard, at.clone()).is_some()
}

impl Exec {
    /// Нажатие клавиши, в том числе одного модификатора.
    pub fn key(&mut self, press: &KeyPress) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.pointer.note_key();
        self.announce_user_input(UserInputKind::Key);
        self.press_key(press);
        self.finish();
    }

    /// Зажатые модификаторы другие.
    pub fn modifiers(&mut self, mods: Mods) {
        use crate::exec::published::{ViewId, ViewValue};

        self.begin();
        self.publish(
            [],
            vec![(ViewId::HeldModifiers(()), ViewValue::HeldModifiers(mods))],
        );
        self.finish();
    }

    fn press_key(&mut self, press: &KeyPress) {
        let usual = Bindings::default();
        let views = self.views();
        let table = KeyLookup {
            bindings: views.read::<Keymap>(&()).map_or(&usual, |it| it),
            shortcut: press.shortcut(),
        };
        let links = key_handlers(&views);
        if let Some(area) = shortcut_capturer(&links).cloned() {
            if !press.is_modifier() {
                self.push(Step::Input(area, Input::Shortcut(press.shortcut())));
            }
            return;
        }
        if self.pointer.is_dragging_item() && table.find(&[Context::Drag]).is_some() {
            return self.cancel_drag();
        }
        let (spot, leaf) = (HitSpot::Keyboard, self.focused_area());
        let (mut step, mut passed, mut stopped) = (None, Vec::new(), false);
        let mut once = NO_REPEAT;
        for (area, view) in links {
            let Some(keys) = view.key_handling else {
                continue;
            };
            let reading = normalize_enter(table.interpret(keys.context), keys.context, view);
            let to = |input| Step::Input(area.clone(), input);
            let text = typed(press, keys.context);
            step = match (&reading, text) {
                (KeyMeaning::ContextAction(act) | KeyMeaning::GlobalAction(act), _)
                    if view.actions.contains(act) =>
                {
                    if view.no_repeat.contains(act) {
                        once = view.no_repeat;
                    }
                    Some((Some(*act), to(Input::Action(*act, spot))))
                }
                (KeyMeaning::GlobalAction(act), _) => Some((
                    Some(*act),
                    Step::Action(Action::Key(*act), spot, leaf.clone()),
                )),
                (KeyMeaning::Nothing | KeyMeaning::ContextAction(_), Some(text))
                    if keys.accepts_text =>
                {
                    Some((None, to(Input::Text(text.to_owned()))))
                }
                _ => {
                    if keys.sees_unhandled && !press.is_modifier() {
                        passed.push((area.clone(), text.map(str::to_owned)));
                    }
                    match table.route_unhandled(keys.context, &reading) {
                        Unhandled::Down => continue,
                        Unhandled::Stop => {
                            stopped = true;

                            None
                        }
                        Unhandled::Text(act) => {
                            let to = self.text_area();

                            Some((Some(act), Step::Action(Action::Key(act), spot, to)))
                        }
                        Unhandled::Refuse(text) => {
                            let refused = Event::Exec(ExecEvent::ActionRefused(text));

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
            let act = table.find(&table.context_chain(Context::Editor))?;

            Some((
                Some(act),
                Step::Action(Action::Key(act), spot, leaf.clone()),
            ))
        };
        let silent =
            |act| press.repeat && once.contains(&act) || has_extra_modifier(act, press.mods);
        let done = (step.or_else(last)).filter(|(act, _)| !act.is_some_and(silent));
        let act = done.as_ref().and_then(|(act, _)| *act);
        if let Some((_, step)) = done {
            self.push(step);
        }
        // Стек отдаёт последний шаг первым: о нажатии узнают до того, как оно исполнено.
        for (area, text) in passed.into_iter().rev() {
            self.push(Step::Input(area, Input::UnhandledKey { action: act, text }));
        }
    }

    /// Область, куда идут клавиши редактора, у кого бы ни был фокус.
    pub(super) fn text_area(&self) -> AreaKey {
        let views = self.views();
        let mut leaf = &EDITOR;
        while let Some(child) = views
            .read::<Area>(leaf)
            .and_then(|view| view.focused_child.as_ref())
        {
            leaf = child;
        }

        leaf.clone()
    }

    pub(super) fn announce_user_input(&mut self, action: UserInputKind) {
        self.push(Step::Event(Event::Exec(ExecEvent::UserInput(action))));
        self.run();
    }

    pub(super) fn send_to_default_handler(&mut self, act: Action, spot: HitSpot, at: AreaKey) {
        if let Some(msg) = default_handler(act, spot, at) {
            self.push(Step::Msg(msg));
        }
    }

    pub(super) fn focused_area(&self) -> AreaKey {
        let stack = self.read::<Stack>(&());

        stack.map_or(crate::exec::view::ROOT, |stack| stack.focused_area.clone())
    }

    /// Действие мимо цепочки клавиш: области `at` или ближайшему предку, у которого оно есть,
    /// иначе обработчику по умолчанию. Окошек поверх в этом пути нет.
    pub(in crate::exec) fn route(&mut self, act: Action, spot: HitSpot, at: AreaKey) {
        let views = self.views();
        if let Action::Key(act) = act {
            let takes = |area: &AreaKey| {
                let view = views.read::<Area>(area);

                view.is_some_and(|view| view.actions.contains(&act))
            };
            if let Some(area) = area_stack::ancestors(&views, &at).into_iter().find(takes) {
                return self.push(Step::Input(area, Input::Action(act, spot)));
            }
        }
        self.send_to_default_handler(act, spot, at);
    }
}
