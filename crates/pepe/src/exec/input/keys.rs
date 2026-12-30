//! Клавиши: какие области и в каком порядке получают нажатие, что оно значит для каждой и как
//! действие доходит до владельца.

use pepe_lib::keymap::{
    ActiveBinding, Bindings, exact_in, find_in, key_press::KeyPress, parent, shortcuts_in,
};
use pepe_ui::{
    keys::{KeyName, Shortcut},
    text::UiText,
};

use super::{Action, Context, HitSpot, Input, KeyAction, Mods, TextInput};
use crate::{
    exec::{
        Exec, area_stack,
        component::{Event, ExecEvent, Step, UserInput, UserInputKind},
        published::{TrackingReader, ViewReader},
        view::{Area, AreaKey, AreaKind, AreaView, EDITOR, Stack},
    },
    registry::{Keymap, default_handler},
};

/// Действия, которые не повторяются, пока клавишу держат.
const NO_REPEAT: &[KeyAction] = &[
    KeyAction::ProjectOpen,
    KeyAction::FileSave,
    KeyAction::EditComment,
    KeyAction::TabsClose,
    KeyAction::TabsClosePane,
    KeyAction::TabsCloseOthers,
    KeyAction::TabsCloseRight,
    KeyAction::TabsCloseAllPanes,
    KeyAction::PaneClose,
    KeyAction::PaneMerge,
    KeyAction::CodeDefinition,
    KeyAction::CodeImplementation,
    KeyAction::CodeUsages,
    KeyAction::TreeDelete,
    KeyAction::ArchiveUnpack,
    KeyAction::RecentForget,
];

/// Действия правки текста: пока фокус у экрана над текстом, они невозможны.
const EDIT_ACTIONS: &[KeyAction] = &[
    KeyAction::EditUndo,
    KeyAction::EditRedo,
    KeyAction::EditSelectAll,
    KeyAction::EditCut,
    KeyAction::EditPaste,
    KeyAction::EditDuplicate,
    KeyAction::EditComment,
    KeyAction::EditMoveLineUp,
    KeyAction::EditMoveLineDown,
];

/// Есть ли среди зажатых модификаторов такой, которого нет в сочетании действия: тогда нажатие его
/// не вызывает.
fn has_extra_modifier(action: KeyAction, mods: Mods) -> bool {
    let (ctrl, shift) = (mods.has(Mods::CTRL), mods.has(Mods::SHIFT));
    match action {
        KeyAction::CodeSizeReset | KeyAction::PaneLeft | KeyAction::PaneRight => shift,
        KeyAction::ViewWrap => ctrl || shift,
        KeyAction::ViewZoomToggle => shift,
        KeyAction::CaretSelectNext
        | KeyAction::CaretDropLast
        | KeyAction::FindCase
        | KeyAction::FindWord
        | KeyAction::FindRegex
        | KeyAction::FindDirectory
        | KeyAction::FindMask => ctrl,
        _ => false,
    }
}

/// Очередь обработчика при нажатии: меньше - раньше.
fn context_priority(context: Context) -> usize {
    const ORDER: [Context; 18] = [
        Context::Drag,
        Context::Completion,
        Context::Modal,
        Context::Menu,
        Context::Question,
        Context::Peek,
        Context::PromptList,
        Context::Prompt,
        Context::Message,
        Context::Settings,
        Context::Welcome,
        Context::Opening,
        Context::Tree,
        Context::Changes,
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

/// Действия, которые открывают строки ввода.
const OPENING_INPUT: &[KeyAction] = &[
    KeyAction::FindInFile,
    KeyAction::ReplaceInFile,
    KeyAction::FindProject,
    KeyAction::ReplaceProject,
];

/// Сочетания окна, которые экран настроек берёт и не исполняет: вкладка и поиск под ним не
/// меняются.
const SETTINGS_IGNORED: &[KeyAction] = &[
    KeyAction::TabsClose,
    KeyAction::FindInFile,
    KeyAction::ReplaceInFile,
];

/// Что экран с фокусом отвечает на правку текста под ним и какие действия он не пропускает молча.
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
        Context::Tree | Context::Changes => Some((UiText::EditInFiles, &[])),
        _ => None,
    }
}

/// Что нажатие значит для обработчика.
#[derive(Debug, PartialEq)]
pub(super) enum KeyMeaning {
    ContextAction(KeyAction),
    /// Сочетание окна. Действует, если обработчик не берёт его сам.
    GlobalAction(KeyAction),
    /// Нажатие обработчика ничего не значит.
    Nothing,
    /// Обработчик пропускает это нажатие.
    NotForContext,
}

/// Что делать с нажатием, которого обработчик не взял.
#[derive(Debug, PartialEq)]
pub(super) enum Unhandled {
    /// Отдать обработчику ниже.
    Down,
    /// Никому не отдавать.
    Stop,
    /// Отдать действие тексту под экраном.
    Text(KeyAction),
    Refuse(UiText),
}

#[derive(Default)]
pub(super) struct KeyLookup {
    /// Действующие сочетания: таблица одна на все поиски одного нажатия.
    pub(super) table: Vec<ActiveBinding>,
    pub(super) shortcut: Option<Shortcut>,
}

impl KeyLookup {
    /// Действие нажатия в первом из контекстов `chain`, где оно есть.
    fn find(&self, chain: &[Context]) -> Option<KeyAction> {
        find_in(&self.table, self.shortcut?, chain)
    }

    fn are_modifiers_held(&self, mods: Mods) -> bool {
        self.shortcut
            .is_some_and(|shortcut| shortcut.mods.has(mods))
    }

    /// Зажат ли лишний модификатор. У сочетания, назначенного действию, лишних нет.
    fn has_extra_modifier(&self, action: KeyAction, mods: Mods) -> bool {
        let is_own = |shortcut| shortcuts_in(&self.table, action).contains(&shortcut);

        has_extra_modifier(action, mods) && !self.shortcut.is_some_and(is_own)
    }

    /// Контекст и его предки, в которых ищется это нажатие.
    fn context_chain(&self, context: Context) -> Vec<Context> {
        let parent_context = |it: &Context| parent(*it, self.shortcut?);

        std::iter::successors(Some(context), parent_context).collect()
    }

    /// Действие области, которому назначено ровно это сочетание. Оно важнее сочетания окна, и только
    /// в строке ввода раньше него действует то, которое такие строки открывает.
    fn own_action(&self, context: Context, actions: &[KeyAction]) -> Option<KeyAction> {
        let find_exact = |context| exact_in(&self.table, self.shortcut?, context);
        let is_input_line = matches!(
            context,
            Context::Prompt | Context::Message | Context::PromptList
        );
        let opens_line =
            || find_exact(Context::Global).is_some_and(|action| OPENING_INPUT.contains(&action));

        find_exact(context)
            .filter(|action| actions.contains(action) && !(is_input_line && opens_line()))
    }

    /// Что нажатие значит для области с контекстом `context` и действиями `actions`.
    fn interpret(&self, context: Context, actions: &[KeyAction]) -> KeyMeaning {
        if let Some(action) = self.own_action(context, actions) {
            return KeyMeaning::ContextAction(action);
        }
        let ctrl = self.are_modifiers_held(Mods::CTRL);
        let global = self.find(&[Context::Global]);
        let context_action = || self.find(&[context]);
        let to_meaning = |action: Option<KeyAction>| {
            action.map_or(KeyMeaning::Nothing, KeyMeaning::ContextAction)
        };
        match context {
            Context::Prompt | Context::Message | Context::PromptList => {
                let global = global.filter(|action| ctrl || *action == KeyAction::PanelFiles);
                // Сочетания, которыми открывают строки ввода, действуют раньше, чем сочетания поля.
                let is_search_option = matches!(
                    context_action(),
                    Some(
                        KeyAction::FindCase
                            | KeyAction::FindWord
                            | KeyAction::FindRegex
                            | KeyAction::FindDirectory
                            | KeyAction::FindMask
                    )
                );
                match global {
                    Some(action)
                        if OPENING_INPUT.contains(&action)
                            || context_action().is_none()
                            || is_search_option =>
                    {
                        KeyMeaning::GlobalAction(action)
                    }
                    _ => to_meaning(context_action()),
                }
            }
            Context::Settings
            | Context::Welcome
            | Context::Opening
            | Context::Tree
            | Context::Changes
            | Context::Viewer => {
                let shortcuts_of = |action: &KeyAction| shortcuts_in(&self.table, *action);
                let has_ctrl_shortcut = |action: &KeyAction| {
                    shortcuts_of(action)
                        .iter()
                        .any(|shortcut| shortcut.mods.has(Mods::CTRL))
                };
                let is_global = |action: &KeyAction| {
                    ctrl && has_ctrl_shortcut(action) || *action == KeyAction::PanelFiles
                };
                // Копирование и вырезание с Shift относятся не к файлам дерева, а к тексту под ним.
                let is_shifted = context == Context::Tree && self.are_modifiers_held(Mods::SHIFT);
                let is_text_action = |action: &KeyAction| {
                    is_shifted && matches!(action, KeyAction::EditCopy | KeyAction::EditCut)
                };
                // Сочетание с лишним модификатором обработчик не берёт: оно идёт ниже, к тексту.
                let has_extra = |action: &KeyAction| {
                    self.shortcut
                        .is_some_and(|shortcut| self.has_extra_modifier(*action, shortcut.mods))
                };
                match global.filter(is_global) {
                    Some(action)
                        if context == Context::Settings && SETTINGS_IGNORED.contains(&action) =>
                    {
                        KeyMeaning::ContextAction(action)
                    }
                    Some(action) => KeyMeaning::GlobalAction(action),
                    None => to_meaning(
                        context_action()
                            .filter(|action| !is_text_action(action) && !has_extra(action)),
                    ),
                }
            }
            Context::Question if ctrl => KeyMeaning::NotForContext,
            // Подсказка параметров берёт стрелки с любыми модификаторами, кроме сочетаний, которые
            // добавляют курсоры, переносят строки и ходят по панелям.
            Context::Signature => {
                let signature_action = context_action().filter(|_| {
                    let caret = self.find(&self.context_chain(Context::Editor));
                    !matches!(
                        caret,
                        Some(
                            KeyAction::CaretAddAbove
                                | KeyAction::CaretAddBelow
                                | KeyAction::EditMoveLineUp
                                | KeyAction::EditMoveLineDown
                                | KeyAction::PaneUp
                                | KeyAction::PaneDown
                                | KeyAction::TabsToUpperPane
                                | KeyAction::TabsToLowerPane
                        )
                    )
                });
                to_meaning(signature_action.or_else(|| self.find(&self.context_chain(context))))
            }
            Context::Editor | Context::Peek => to_meaning(self.find(&self.context_chain(context))),
            _ => to_meaning(context_action()),
        }
    }

    /// Что делать с нажатием, которое для обработчика `context` значит `meaning`, но им не взято.
    pub(super) fn route_unhandled(&self, context: Context, meaning: &KeyMeaning) -> Unhandled {
        match context {
            Context::Drag
            | Context::Modal
            | Context::Menu
            | Context::Prompt
            | Context::Message
            | Context::PromptList => Unhandled::Stop,
            Context::Question if *meaning != KeyMeaning::NotForContext => Unhandled::Stop,
            Context::Welcome => Unhandled::Stop,
            _ => match refusal(context) {
                Some((refusal_text, ignored_actions)) => {
                    self.pass_to_text_below(context, meaning, (refusal_text, ignored_actions))
                }
                None => Unhandled::Down,
            },
        }
    }

    /// Что экран с фокусом делает с нажатием, которое относится к тексту под ним.
    fn pass_to_text_below(
        &self,
        context: Context,
        meaning: &KeyMeaning,
        (refusal_text, ignored_actions): (UiText, &[KeyAction]),
    ) -> Unhandled {
        let is_opening = context == Context::Opening;
        // Правка, которую не берёт список на месте дерева, относится к тексту под ним.
        let is_edit =
            |action: &KeyAction| EDIT_ACTIONS.contains(action) || *action == KeyAction::EditCopy;
        let is_text_edit = matches!(meaning, KeyMeaning::ContextAction(action) if context == Context::Tree && is_edit(action));
        if *meaning != KeyMeaning::Nothing && !is_opening && !is_text_edit {
            return Unhandled::Stop;
        }
        let (ctrl, shift) = (
            self.are_modifiers_held(Mods::CTRL),
            self.are_modifiers_held(Mods::SHIFT),
        );
        let is_letter =
            (self.shortcut).is_some_and(|shortcut| matches!(shortcut.key, KeyName::Letter(_)));
        match self.find(&[Context::Editor]) {
            Some(action) if EDIT_ACTIONS.contains(&action) => Unhandled::Refuse(refusal_text),
            Some(action @ KeyAction::EditCopy) if shift => Unhandled::Text(action),
            Some(action) if ignored_actions.contains(&action) => Unhandled::Stop,
            Some(action @ KeyAction::ViewWrap) if !ctrl && !shift => Unhandled::Text(action),
            Some(
                action @ (KeyAction::CodeSignature
                | KeyAction::EditCopy
                | KeyAction::CodeDefinition
                | KeyAction::CodeImplementation),
            ) => Unhandled::Text(action),
            _ if ctrl && is_letter => Unhandled::Stop,
            _ if is_opening => Unhandled::Refuse(refusal_text),
            _ => Unhandled::Stop,
        }
    }
}

/// Enter с модификаторами, для которого у строки ввода нет действия (Alt+Enter, Shift+Enter),
/// считается обычным Enter.
fn normalize_enter(meaning: KeyMeaning, context: Context, view: &AreaView) -> KeyMeaning {
    let is_input_line = matches!(context, Context::Prompt | Context::PromptList);
    let is_enter = |action: &KeyAction| {
        matches!(
            action,
            KeyAction::FindSelectFound | KeyAction::ListOpenAside
        )
    };
    match meaning {
        KeyMeaning::ContextAction(action)
            if is_input_line && is_enter(&action) && !view.actions.contains(&action) =>
        {
            KeyMeaning::ContextAction(KeyAction::ListAccept)
        }
        meaning => meaning,
    }
}

/// Текст, который набрало нажатие. Его нет с Ctrl, Alt и Super (в меню Super не мешает) и у
/// управляющих символов.
fn typed_text(press: &KeyPress, context: Context) -> Option<&str> {
    let blocking_modifiers = [Mods::CTRL, Mods::ALT, Mods::SUPER];
    let blocking_modifiers = blocking_modifiers
        .into_iter()
        .filter(|&it| it != Mods::SUPER || context != Context::Menu);
    let is_plain = !{ blocking_modifiers }.any(|it| press.mods.has(it));
    let text = press.text.as_deref();

    text.filter(|text| is_plain && !text.chars().any(char::is_control))
}

/// Область, которая дала место этой; `None` - она поставила себя сама: корень или окошко поверх.
pub(super) fn parent_area<'a>(views: &ViewReader<'a>, area: &AreaKey) -> Option<&'a AreaKey> {
    views
        .place(area)
        .map(|(parent, _)| parent)
        .filter(|parent| *parent != area)
}

/// Обработчики нажатия в порядке очереди: область с фокусом с предками, а до и после неё окошки
/// поверх, смотря по их месту в `context_priority`.
pub(super) fn key_handlers<'a>(views: &ViewReader<'a>) -> Vec<(&'a AreaKey, &'a AreaView)> {
    let Some(stack) = views.read::<Stack>(&()) else {
        return Vec::new();
    };
    let with_view = |area: &'a AreaKey| views.read::<Area>(area).map(|view| (area, view));
    let priority = |view: &AreaView| {
        view.key_handling
            .map_or(0, |key_handling| context_priority(key_handling.context))
    };
    let is_overlay = |view: &AreaView| matches!(view.kind, AreaKind::Overlay { .. });
    let mut overlays: Vec<_> = (stack.order.iter().filter_map(with_view))
        .filter(|(_, view)| is_overlay(view) && view.key_handling.is_some())
        .collect();
    overlays.sort_by_key(|(_, view)| priority(view));
    let mut path = Vec::new();
    let mut next_area = Some(&stack.focused_area);
    while let Some((area, view)) = next_area.and_then(with_view) {
        path.push((area, view));
        next_area = parent_area(views, area);
    }
    let focused_handler = path.iter().find(|(_, view)| view.key_handling.is_some());
    let focused_priority = focused_handler.map_or(usize::MAX, |(_, view)| priority(view));
    let lower_overlays =
        overlays.split_off(overlays.partition_point(|(_, view)| priority(view) < focused_priority));

    overlays
        .into_iter()
        .chain(path)
        .chain(lower_overlays)
        .collect()
}

/// Область, которая получает все нажатия сочетаниями. Под модальным окошком её нет.
pub(super) fn shortcut_capturer<'a>(
    handlers: &[(&'a AreaKey, &'a AreaView)],
) -> Option<&'a AreaKey> {
    let is_modal = |view: &AreaView| {
        view.key_handling
            .is_some_and(|key_handling| key_handling.context == Context::Modal)
    };
    if handlers.iter().any(|(_, view)| is_modal(view)) {
        return None;
    }

    handlers
        .iter()
        .find(|(_, view)| view.captures_shortcuts)
        .map(|(area, _)| *area)
}

/// Возьмёт ли кто-нибудь действие, вызванное в области `area`: она сама, предок или обработчик по
/// умолчанию.
pub fn has_handler(views: &mut TrackingReader, action: KeyAction, area: &AreaKey) -> bool {
    let mut next_area = Some(area);
    while let Some(area) = next_area {
        if views
            .read::<Area>(area)
            .is_some_and(|view| view.actions.contains(&action))
        {
            return true;
        }
        next_area = views
            .place(area)
            .map(|(parent, _)| parent)
            .filter(|parent| *parent != area);
    }

    default_handler(Action::Key(action), HitSpot::Keyboard, area.clone()).is_some()
}

/// Область `area` или её ближайший предок, у которого есть действие `action`.
fn action_owner(views: &ViewReader, action: KeyAction, area: &AreaKey) -> Option<AreaKey> {
    let has_action = |area: &AreaKey| {
        let view = views.read::<Area>(area);

        view.is_some_and(|view| view.actions.contains(&action))
    };

    area_stack::ancestors(views, area)
        .into_iter()
        .find(has_action)
}

/// Не повторяет ли действие `action` при удержании клавиши та область, которой его отдаст `step`.
fn is_once(views: &ViewReader, action: KeyAction, step: &Step) -> bool {
    let owner = match step {
        Step::Input(area, _) => Some(area.clone()),
        Step::Action(_, _, area) => action_owner(views, action, area),
        _ => None,
    };
    let view = owner.and_then(|owner| views.read::<Area>(&owner));

    view.is_some_and(|view| view.no_repeat.contains(&action))
}

impl Exec {
    /// Нажата клавиша, в том числе один модификатор.
    pub fn key(&mut self, press: &KeyPress) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        // Щелчки в тексте до и после клавиши, даже одного модификатора, - не двойной щелчок.
        self.pointer.note_key();
        let kind = match press.is_modifier() {
            true => UserInputKind::Modifier,
            false => UserInputKind::Key,
        };
        self.announce_user_input(kind, Some(self.key_target()));
        self.press_key(press);
        self.finish();
    }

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
        let views = self.views();
        let key_lookup = KeyLookup {
            table: (views.read::<Keymap>(&()))
                .map_or_else(|| Bindings::default().table(), |it| it.table()),
            shortcut: press.shortcut(),
        };
        let handlers = key_handlers(&views);
        if let Some(area) = shortcut_capturer(&handlers).cloned() {
            if !press.is_modifier() {
                self.push(Step::Input(area, Input::Shortcut(press.shortcut())));
            }
            return;
        }
        if self.pointer.is_dragging_item() && key_lookup.find(&[Context::Drag]).is_some() {
            return self.cancel_drag();
        }
        let (spot, focused_area) = (HitSpot::Keyboard, self.focused_area());
        let (mut handled, mut observers, mut is_stopped) = (None, Vec::new(), false);
        for (area, view) in handlers {
            let Some(key_handling) = view.key_handling else {
                continue;
            };
            let meaning = normalize_enter(
                key_lookup.interpret(key_handling.context, view.actions),
                key_handling.context,
                view,
            );
            let to_area = |input| Step::Input(area.clone(), input);
            let text = typed_text(press, key_handling.context);
            handled = match (&meaning, text) {
                (KeyMeaning::ContextAction(action) | KeyMeaning::GlobalAction(action), _)
                    if view.actions.contains(action) =>
                {
                    Some((Some(*action), to_area(Input::Action(*action, spot))))
                }
                (KeyMeaning::GlobalAction(action), _) => Some((
                    Some(*action),
                    Step::Action(Action::Key(*action), spot, focused_area.clone()),
                )),
                (KeyMeaning::Nothing | KeyMeaning::ContextAction(_), Some(text))
                    if key_handling.accepts_text =>
                {
                    Some((
                        None,
                        to_area(Input::Text(TextInput::Typed(text.to_owned()))),
                    ))
                }
                _ => {
                    if key_handling.sees_unhandled && !press.is_modifier() {
                        observers.push((area.clone(), text.map(str::to_owned)));
                    }
                    match key_lookup.route_unhandled(key_handling.context, &meaning) {
                        Unhandled::Down => continue,
                        Unhandled::Stop => {
                            is_stopped = true;

                            None
                        }
                        Unhandled::Text(action) => {
                            let text_area = self.text_area();

                            Some((
                                Some(action),
                                Step::Action(Action::Key(action), spot, text_area),
                            ))
                        }
                        Unhandled::Refuse(text) => {
                            let refusal = Event::Exec(ExecEvent::ActionRefused(text));

                            Some((None, Step::Event(refusal)))
                        }
                    }
                }
            };
            break;
        }
        let editor_step = || {
            if is_stopped {
                return None;
            }
            let action = key_lookup.find(&key_lookup.context_chain(Context::Editor))?;

            Some((
                Some(action),
                Step::Action(Action::Key(action), spot, focused_area.clone()),
            ))
        };
        let is_ignored = |action, step: &Step| {
            press.repeat && (NO_REPEAT.contains(&action) || is_once(&views, action, step))
                || key_lookup.has_extra_modifier(action, press.mods)
        };
        let outcome = (handled.or_else(editor_step))
            .filter(|(action, step)| !action.is_some_and(|action| is_ignored(action, step)));
        let action = outcome.as_ref().and_then(|(action, _)| *action);
        if let Some((_, step)) = outcome {
            self.push(step);
        }
        // Стек исполняет последний шаг первым: `UnhandledKey` приходит до того, как нажатие
        // сработает.
        for (area, text) in observers.into_iter().rev() {
            self.push(Step::Input(area, Input::UnhandledKey { action, text }));
        }
    }

    /// Область, с которой пользователь работает клавишами: окошко поверх, а без него - с фокусом.
    /// Списки, которые помогают набирать, работу не перенимают.
    fn key_target(&self) -> AreaKey {
        let views = self.views();
        let is_helper = |view: &AreaView| {
            view.key_handling.is_some_and(|key_handling| {
                matches!(
                    key_handling.context,
                    Context::Completion | Context::Signature
                )
            })
        };
        let mut handlers = key_handlers(&views).into_iter();

        (handlers.find(|(_, view)| !is_helper(view)))
            .map_or_else(|| self.focused_area(), |(area, _)| area.clone())
    }

    /// Область, куда идут клавиши редактора, у кого бы ни был фокус.
    pub(super) fn text_area(&self) -> AreaKey {
        let views = self.views();
        let mut focused_area = &EDITOR;
        while let Some(child) = views
            .read::<Area>(focused_area)
            .and_then(|view| view.focused_child.as_ref())
        {
            focused_area = child;
        }

        focused_area.clone()
    }

    /// Сообщает всем о вводе, который достанется области `area`.
    pub(super) fn announce_user_input(&mut self, kind: UserInputKind, area: Option<AreaKey>) {
        let uncovered_area = area.filter(|area| area_stack::is_uncovered(&self.views(), area));
        let input = UserInput {
            kind,
            uncovered_area,
        };
        self.push(Step::Event(Event::Exec(ExecEvent::UserInput(input))));
        self.run();
    }

    pub(super) fn send_to_default_handler(&mut self, action: Action, spot: HitSpot, area: AreaKey) {
        if let Some(msg) = default_handler(action, spot, area) {
            self.push(Step::Msg(msg));
        }
    }

    pub(super) fn focused_area(&self) -> AreaKey {
        let stack = self.read::<Stack>(&());

        stack.map_or(crate::exec::view::ROOT, |stack| stack.focused_area.clone())
    }

    /// Отдаёт действие, которое вызвано не клавишей, области `area` или ближайшему предку, у
    /// которого оно есть, а если такого нет - обработчику по умолчанию. Окошки поверх его не
    /// получают.
    pub(in crate::exec) fn route(&mut self, action: Action, spot: HitSpot, area: AreaKey) {
        let views = self.views();
        if let Action::Key(key_action) = action
            && let Some(area) = action_owner(&views, key_action, &area)
        {
            return self.push(Step::Input(area, Input::Action(key_action, spot)));
        }
        self.send_to_default_handler(action, spot, area);
    }
}
