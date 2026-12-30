//! Раскладка: сочетания каждого действия по умолчанию и переопределения пользователя, поиск
//! действия по сочетанию, столкновения и перекрытия, чтение и запись значений `key.*`. Id действий
//! (`KeyAction::id`) менять нельзя: по ним файл настроек находит действие.

use pepe_ui::{
    keys::{
        Context::{self, *},
        KeyAction::{self, *},
        KeyName::{self, *},
        Mods, Shortcut, ShortcutLabels,
    },
    text::{Phrase, shown},
};

/// Сочетания действия в контекстах. Неизменяемые (`fixed`) нельзя перенастроить, и во вкладке
/// "Клавиши" их нет.
#[derive(Debug)]
pub struct Binding {
    pub act: KeyAction,
    pub contexts: &'static [Context],
    pub shortcuts: &'static [Shortcut],
    pub fixed: bool,
}

const fn binding(
    action: KeyAction,
    contexts: &'static [Context],
    shortcuts: &'static [Shortcut],
) -> Binding {
    Binding {
        act: action,
        contexts,
        shortcuts,
        fixed: false,
    }
}

const fn fixed(
    action: KeyAction,
    contexts: &'static [Context],
    shortcuts: &'static [Shortcut],
) -> Binding {
    Binding {
        act: action,
        contexts,
        shortcuts,
        fixed: true,
    }
}

const fn plain(key: KeyName) -> Shortcut {
    Shortcut::new(Mods::NONE, key)
}
const fn ctrl(key: KeyName) -> Shortcut {
    Shortcut::new(Mods::CTRL, key)
}
const fn alt(key: KeyName) -> Shortcut {
    Shortcut::new(Mods::ALT, key)
}
const fn shift(key: KeyName) -> Shortcut {
    Shortcut::new(Mods::SHIFT, key)
}
const fn ctrl_shift(key: KeyName) -> Shortcut {
    Shortcut::new(Mods::CTRL.with(Mods::SHIFT), key)
}
const fn ctrl_alt(key: KeyName) -> Shortcut {
    Shortcut::new(Mods::CTRL.with(Mods::ALT), key)
}
const fn alt_shift(key: KeyName) -> Shortcut {
    Shortcut::new(Mods::ALT.with(Mods::SHIFT), key)
}
const fn ctrl_alt_shift(key: KeyName) -> Shortcut {
    Shortcut::new(Mods::CTRL.with(Mods::ALT).with(Mods::SHIFT), key)
}
const fn letter(letter: u8) -> KeyName {
    Letter(letter)
}

const GLOBAL: &[Context] = &[Global];
const EDITOR: &[Context] = &[Editor];
const EDITOR_AND_TREE: &[Context] = &[Editor, Tree];
/// Контексты, где отменяют правки.
const UNDOABLE: &[Context] = &[Editor, Tree, Comparison];
/// Контексты, в которых работает Esc.
const EVERYWHERE: &[Context] = &[
    Drag, Completion, Modal, Menu, Question, Peek, Prompt, Message, PromptList, Global, Settings,
    Welcome, Opening, Tree, Changes, Comparison, History, Viewer, Editor, Signature,
];
/// Списки, по строкам которых ходят стрелки.
const LISTS: &[Context] = &[
    Completion, Modal, Menu, Prompt, Message, PromptList, Settings, Welcome, Tree, Changes,
    Comparison, History, Viewer,
];
/// Списки, в которых Home и End ведут к первой и последней строке.
const PICKS: &[Context] = &[
    Modal, Menu, Settings, Welcome, Tree, Changes, Comparison, Viewer,
];
/// Контексты, где F7 ведёт к следующему изменению; в предпросмотре переименования - к следующему
/// месту.
const CHANGED_TEXTS: &[Context] = &[Editor, Comparison, History, Modal];
const BUTTONS: &[Context] = &[Modal, Question];
/// Контексты, части которых обходят Tab и Shift+Tab.
const FOCUS: &[Context] = &[Modal, Question, Settings, Prompt, Message, Changes];
const PROMPT: &[Context] = &[Prompt];
/// Поля ввода: в одну строку и в несколько.
const FIELDS: &[Context] = &[Prompt, Message, History];

pub const DEFAULTS: &[Binding] = &[
    binding(SettingsOpen, GLOBAL, &[ctrl(Comma)]),
    binding(SettingsConnections, GLOBAL, &[ctrl_shift(Comma)]),
    binding(ErrorDetails, GLOBAL, &[ctrl_alt(letter(b'E'))]),
    binding(ProjectOpen, GLOBAL, &[ctrl(letter(b'O'))]),
    binding(FileNew, GLOBAL, &[ctrl(letter(b'N'))]),
    binding(FileSave, GLOBAL, &[ctrl(letter(b'S'))]),
    binding(FileSaveAs, GLOBAL, &[ctrl_shift(letter(b'S'))]),
    binding(FindFile, GLOBAL, &[ctrl_shift(letter(b'N'))]),
    binding(FindSymbol, GLOBAL, &[ctrl(letter(b'T'))]),
    binding(FindSymbolInFile, GLOBAL, &[ctrl_shift(letter(b'O'))]),
    binding(FindProject, GLOBAL, &[ctrl_shift(letter(b'F'))]),
    binding(ReplaceProject, GLOBAL, &[ctrl_shift(letter(b'R'))]),
    binding(ViewPreview, GLOBAL, &[ctrl_shift(letter(b'V'))]),
    binding(CodeSizeReset, GLOBAL, &[ctrl(Digit(0))]),
    binding(PanelFiles, GLOBAL, &[alt(Digit(1))]),
    binding(PaneLeft, GLOBAL, &[ctrl_alt_shift(Left), ctrl(Digit(1))]),
    binding(PaneRight, GLOBAL, &[ctrl_alt_shift(Right), ctrl(Digit(2))]),
    binding(PaneUp, GLOBAL, &[ctrl_alt_shift(Up)]),
    binding(PaneDown, GLOBAL, &[ctrl_alt_shift(Down)]),
    binding(PaneClose, GLOBAL, &[ctrl_alt(letter(b'W'))]),
    binding(TabsNext, GLOBAL, &[ctrl(Tab)]),
    binding(TabsPrev, GLOBAL, &[ctrl_shift(Tab)]),
    binding(TabsClose, GLOBAL, &[ctrl(letter(b'W'))]),
    binding(TabsClosePane, GLOBAL, &[ctrl_shift(letter(b'W'))]),
    binding(TabsCloseOthers, GLOBAL, &[]),
    binding(TabsCloseRight, GLOBAL, &[]),
    binding(TabsCloseAllPanes, GLOBAL, &[ctrl_alt_shift(letter(b'W'))]),
    binding(TabsToLeftPane, GLOBAL, &[alt_shift(Left)]),
    binding(TabsToRightPane, GLOBAL, &[alt_shift(Right)]),
    binding(TabsToUpperPane, GLOBAL, &[alt_shift(Up)]),
    binding(TabsToLowerPane, GLOBAL, &[alt_shift(Down)]),
    binding(TabsSplitRight, GLOBAL, &[ctrl(Backslash)]),
    binding(TabsSplitDown, GLOBAL, &[ctrl_shift(Backslash)]),
    binding(PaneMerge, GLOBAL, &[ctrl_alt(Backslash)]),
    binding(PathCopy, GLOBAL, &[]),
    binding(PathCopyFromRoot, GLOBAL, &[]),
    binding(PathCopyName, GLOBAL, &[]),
    binding(
        GitBranches,
        GLOBAL,
        &[ctrl_shift(letter(b'B')), ctrl_shift(letter(b'G'))],
    ),
    binding(GitReview, GLOBAL, &[ctrl_shift(letter(b'M'))]),
    binding(GitCloseRequest, GLOBAL, &[]),
    binding(GitRefreshRequest, GLOBAL, &[]),
    binding(GitRequestCommits, GLOBAL, &[]),
    binding(GitBlame, GLOBAL, &[ctrl_alt(letter(b'A'))]),
    binding(GitPush, GLOBAL, &[ctrl_shift(letter(b'K'))]),
    binding(GitUpdate, GLOBAL, &[ctrl_alt(letter(b'U'))]),
    binding(GitChanges, GLOBAL, &[ctrl(letter(b'K'))]),
    binding(GitCommit, &[Message, Changes], &[ctrl(Enter)]),
    binding(GitStage, &[Changes], &[plain(Space)]),
    binding(GitRevertFile, &[Changes], &[]),
    binding(GitOpenFile, &[Changes, Comparison, History], &[plain(F(4))]),
    binding(GitFileHistory, GLOBAL, &[]),
    binding(GitLinesHistory, GLOBAL, &[]),
    binding(GitCommitAndPush, GLOBAL, &[]),
    binding(GitAmend, GLOBAL, &[]),
    binding(GitUndoCommit, GLOBAL, &[]),
    binding(GitMessagePrev, &[Message], &[alt(Up)]),
    binding(GitMessageNext, &[Message], &[alt(Down)]),
    binding(EditCopy, &[Editor, Tree, Viewer], &[ctrl(letter(b'C'))]),
    binding(EditCut, EDITOR_AND_TREE, &[ctrl(letter(b'X'))]),
    binding(EditPaste, EDITOR_AND_TREE, &[ctrl(letter(b'V'))]),
    binding(EditUndo, UNDOABLE, &[ctrl(letter(b'Z'))]),
    binding(
        EditRedo,
        UNDOABLE,
        &[ctrl_shift(letter(b'Z')), ctrl(letter(b'Y'))],
    ),
    binding(EditSelectAll, EDITOR_AND_TREE, &[ctrl(letter(b'A'))]),
    binding(EditDuplicate, EDITOR, &[ctrl(letter(b'D'))]),
    binding(EditComment, EDITOR, &[ctrl(Slash)]),
    binding(EditNewline, EDITOR, &[plain(Enter)]),
    binding(EditIndent, EDITOR, &[plain(Tab)]),
    binding(EditUnindent, EDITOR, &[shift(Tab)]),
    binding(EditBackspace, EDITOR, &[plain(Backspace)]),
    binding(EditDelete, EDITOR, &[plain(Delete)]),
    binding(EditDeleteWordLeft, EDITOR, &[ctrl(Backspace)]),
    binding(EditDeleteWordRight, EDITOR, &[ctrl(Delete)]),
    // Ctrl+Alt+стрелка ходит по истории переходов, а не по словам.
    binding(NavBack, EDITOR, &[alt(Left)]),
    binding(NavForward, EDITOR, &[alt(Right)]),
    binding(CaretLeft, EDITOR, &[plain(Left)]),
    binding(CaretRight, EDITOR, &[plain(Right)]),
    binding(CaretUp, EDITOR, &[plain(Up)]),
    binding(CaretDown, EDITOR, &[plain(Down)]),
    binding(CaretWordLeft, EDITOR, &[ctrl(Left)]),
    binding(CaretWordRight, EDITOR, &[ctrl(Right)]),
    binding(CaretLineStart, EDITOR, &[plain(Home)]),
    binding(CaretLineEnd, EDITOR, &[plain(End)]),
    binding(CaretFileStart, EDITOR, &[ctrl(Home)]),
    binding(CaretFileEnd, EDITOR, &[ctrl(End)]),
    binding(CaretPageUp, EDITOR, &[plain(PageUp)]),
    binding(CaretPageDown, EDITOR, &[plain(PageDown)]),
    binding(CaretLeftSelect, EDITOR, &[shift(Left)]),
    binding(CaretRightSelect, EDITOR, &[shift(Right)]),
    binding(CaretUpSelect, EDITOR, &[shift(Up)]),
    binding(CaretDownSelect, EDITOR, &[shift(Down)]),
    binding(CaretWordLeftSelect, EDITOR, &[ctrl_shift(Left)]),
    binding(CaretWordRightSelect, EDITOR, &[ctrl_shift(Right)]),
    binding(CaretLineStartSelect, EDITOR, &[shift(Home)]),
    binding(CaretLineEndSelect, EDITOR, &[shift(End)]),
    binding(CaretFileStartSelect, EDITOR, &[ctrl_shift(Home)]),
    binding(CaretFileEndSelect, EDITOR, &[ctrl_shift(End)]),
    binding(CaretPageUpSelect, EDITOR, &[shift(PageUp)]),
    binding(CaretPageDownSelect, EDITOR, &[shift(PageDown)]),
    binding(EditMoveLineUp, EDITOR, &[alt(Up)]),
    binding(EditMoveLineDown, EDITOR, &[alt(Down)]),
    binding(CaretSelectNext, EDITOR, &[alt(letter(b'J'))]),
    binding(CaretDropLast, EDITOR, &[alt_shift(letter(b'J'))]),
    binding(CaretSelectEvery, EDITOR, &[ctrl_alt_shift(letter(b'J'))]),
    binding(CaretAddAbove, EDITOR, &[ctrl_alt(Up)]),
    binding(CaretAddBelow, EDITOR, &[ctrl_alt(Down)]),
    binding(CaretSingle, EDITOR, &[]),
    binding(CodeDefinition, EDITOR, &[ctrl(letter(b'B'))]),
    binding(CodeImplementation, EDITOR, &[ctrl_alt(letter(b'B'))]),
    binding(CodeUsages, EDITOR, &[alt(F(7)), shift(F(12))]),
    binding(CodeRename, EDITOR, &[shift(F(6))]),
    binding(CodeFormat, EDITOR, &[ctrl_alt(letter(b'L'))]),
    binding(CodeSignature, EDITOR, &[ctrl(letter(b'P'))]),
    binding(CodeFixes, EDITOR, &[alt(Enter)]),
    binding(CodeNextChange, CHANGED_TEXTS, &[plain(F(7))]),
    binding(CodePrevChange, CHANGED_TEXTS, &[shift(F(7))]),
    binding(DocsRaw, EDITOR, &[]),
    binding(DocsRendered, EDITOR, &[]),
    binding(ViewWrap, EDITOR, &[alt(letter(b'Z'))]),
    binding(SignaturePrev, &[Signature], &[plain(Up)]),
    binding(SignatureNext, &[Signature], &[plain(Down)]),
    // Правка поля строки ввода стоит раньше её переключателей, поэтому Ctrl+Alt+C копирует.
    fixed(CaretLeft, FIELDS, &[plain(Left)]),
    fixed(CaretRight, FIELDS, &[plain(Right)]),
    fixed(CaretWordLeft, FIELDS, &[ctrl(Left)]),
    fixed(CaretWordRight, FIELDS, &[ctrl(Right)]),
    fixed(CaretLineStart, FIELDS, &[plain(Home)]),
    fixed(CaretLineEnd, FIELDS, &[plain(End)]),
    fixed(CaretLeftSelect, FIELDS, &[shift(Left)]),
    fixed(CaretRightSelect, FIELDS, &[shift(Right)]),
    fixed(CaretWordLeftSelect, FIELDS, &[ctrl_shift(Left)]),
    fixed(CaretWordRightSelect, FIELDS, &[ctrl_shift(Right)]),
    fixed(CaretLineStartSelect, FIELDS, &[shift(Home)]),
    fixed(CaretLineEndSelect, FIELDS, &[shift(End)]),
    fixed(
        EditBackspace,
        &[Prompt, Message, History, Completion, Menu],
        &[plain(Backspace)],
    ),
    fixed(EditDelete, FIELDS, &[plain(Delete)]),
    fixed(EditDeleteWordLeft, FIELDS, &[ctrl(Backspace)]),
    fixed(EditDeleteWordRight, FIELDS, &[ctrl(Delete)]),
    fixed(EditCopy, FIELDS, &[ctrl(letter(b'C'))]),
    fixed(EditCut, FIELDS, &[ctrl(letter(b'X'))]),
    fixed(EditPaste, FIELDS, &[ctrl(letter(b'V'))]),
    fixed(EditUndo, FIELDS, &[ctrl(letter(b'Z'))]),
    fixed(
        EditRedo,
        FIELDS,
        &[ctrl_shift(letter(b'Z')), ctrl(letter(b'Y'))],
    ),
    fixed(EditSelectAll, FIELDS, &[ctrl(letter(b'A'))]),
    binding(FindInFile, GLOBAL, &[ctrl(letter(b'F'))]),
    binding(ReplaceInFile, GLOBAL, &[ctrl(letter(b'R'))]),
    binding(FindNext, &[Editor, Prompt], &[plain(F(3))]),
    binding(FindPrev, &[Editor, Prompt], &[shift(F(3))]),
    binding(FindCase, PROMPT, &[alt(letter(b'C'))]),
    binding(FindWord, PROMPT, &[alt(letter(b'W'))]),
    binding(FindRegex, PROMPT, &[alt(letter(b'R'))]),
    binding(FindDirectory, PROMPT, &[alt(letter(b'D'))]),
    binding(FindMask, PROMPT, &[alt(letter(b'K'))]),
    binding(FindNextFile, PROMPT, &[alt(Down)]),
    binding(FindPrevFile, PROMPT, &[alt(Up)]),
    binding(FindOpen, &[Prompt, Peek], &[plain(F(4))]),
    binding(FindSelectFound, PROMPT, &[alt(Enter)]),
    binding(
        ListOpenAside,
        &[Prompt, PromptList, Tree, Changes, Menu],
        &[shift(Enter)],
    ),
    binding(TreeNewFile, &[Tree], &[plain(Insert)]),
    binding(TreeNewFolder, &[Tree], &[]),
    binding(TreeRename, &[Tree], &[shift(F(6)), plain(F(2))]),
    binding(TreeDelete, &[Tree], &[plain(Delete)]),
    binding(ViewZoomIn, &[Viewer], &[plain(Equal), plain(NumAdd)]),
    binding(ViewZoomOut, &[Viewer], &[plain(Minus), plain(NumSubtract)]),
    binding(ViewZoomToggle, &[Viewer], &[plain(Digit(0))]),
    binding(ArchiveUnpack, &[Viewer], &[plain(Enter)]),
    binding(RecentForget, &[Menu, Welcome], &[plain(Delete)]),
    fixed(CommonCancel, EVERYWHERE, &[plain(Esc)]),
    fixed(ListUp, LISTS, &[plain(Up)]),
    fixed(ListDown, LISTS, &[plain(Down)]),
    fixed(ListPageUp, LISTS, &[plain(PageUp)]),
    fixed(ListPageDown, LISTS, &[plain(PageDown)]),
    fixed(ListFirst, PICKS, &[plain(Home)]),
    fixed(ListLast, PICKS, &[plain(End)]),
    fixed(
        ListAccept,
        &[
            Menu, Modal, Question, Prompt, Message, PromptList, Welcome, Tree, Changes, History,
        ],
        &[plain(Enter)],
    ),
    fixed(CompletionInsert, &[Completion], &[plain(Tab)]),
    fixed(ListExtendUp, &[Tree], &[shift(Up)]),
    fixed(ListExtendDown, &[Tree], &[shift(Down)]),
    fixed(TreeCollapse, &[Tree], &[plain(Left)]),
    fixed(TreeExpand, &[Tree], &[plain(Right)]),
    fixed(ButtonPress, BUTTONS, &[plain(Space)]),
    fixed(ButtonPress, &[Settings], &[plain(Enter), plain(Space)]),
    fixed(FocusNext, FOCUS, &[plain(Tab)]),
    fixed(FocusPrev, FOCUS, &[shift(Tab)]),
    fixed(ChoicePrev, &[Settings, Modal, Question], &[plain(Left)]),
    fixed(ChoiceNext, &[Settings], &[plain(Right)]),
    fixed(ChoiceNext, BUTTONS, &[plain(Right)]),
    fixed(
        UsagesFilter,
        &[Menu],
        &[
            plain(Digit(1)),
            plain(Digit(2)),
            plain(Digit(3)),
            plain(Digit(4)),
            plain(Digit(5)),
            plain(Digit(6)),
            plain(Digit(7)),
        ],
    ),
];

/// Значение `key.*` без сочетаний.
const NONE: &str = "none";

/// Раскладка: сочетания по умолчанию и переопределения пользователя в порядке файла настроек.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bindings {
    overrides: Vec<(KeyAction, Vec<Shortcut>)>,
}

/// Почему сочетание не назначено.
#[derive(Clone, Debug, PartialEq)]
pub enum BindError {
    /// У действия нет перенастраиваемых сочетаний.
    NotChangeable(KeyAction),
    /// В этом контексте сочетание занято неизменяемым действием.
    TakenByFixed(Shortcut, Context),
    /// Клавиша без Ctrl, Alt и Super набирает в этом контексте текст.
    TypesText(Shortcut, Context),
    /// Сочетание уже назначено пользователем другому действию в этом контексте.
    Collision {
        shortcut: Shortcut,
        context: Context,
        first: KeyAction,
    },
}

impl BindError {
    /// Почему действию `action` не досталось сочетание, словами.
    pub fn phrase(self, action: KeyAction) -> Phrase {
        match self {
            BindError::NotChangeable(action) => Phrase::FixedAct(action),
            BindError::TakenByFixed(shortcut, context) => Phrase::LockedShortcut {
                shortcut: shown(shortcut),
                context,
            },
            BindError::TypesText(shortcut, context) => Phrase::TypingShortcut {
                shortcut: shown(shortcut),
                context,
            },
            BindError::Collision {
                shortcut,
                context,
                first,
            } => Phrase::ShortcutCollision {
                shortcut: shown(shortcut),
                context,
                first,
                second: action,
            },
        }
    }
}

/// Сочетание действия в контексте.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActiveBinding {
    pub act: KeyAction,
    pub context: Context,
    pub shortcut: Shortcut,
    pub fixed: bool,
}

/// Объемлющий контекст: его сочетания работают и в `context`, если там нет такого же своего. Из
/// вопроса о файле доступны только сочетания с Ctrl.
pub fn parent(context: Context, shortcut: Shortcut) -> Option<Context> {
    match context {
        Context::Completion | Context::Signature => Some(Context::Editor),
        Context::Question if shortcut.mods.has(Mods::CTRL) => Some(Context::Editor),
        Context::PromptList | Context::Peek => Some(Context::Prompt),
        Context::Prompt
        | Context::Message
        | Context::Changes
        | Context::Comparison
        | Context::History
        | Context::Settings
        | Context::Welcome
        | Context::Opening
        | Context::Tree
        | Context::Viewer
        | Context::Editor => Some(Context::Global),
        Context::Drag | Context::Modal | Context::Menu | Context::Question | Context::Global => {
            None
        }
    }
}

/// Набирают ли текст в этом контексте или во вложенном в него.
fn types_in(context: Context) -> bool {
    matches!(
        context,
        Context::Global
            | Context::Editor
            | Context::Signature
            | Context::Completion
            | Context::Prompt
            | Context::Message
            | Context::History
            | Context::PromptList
            | Context::Menu
    )
}

/// Перенастраиваемые сочетания действия по умолчанию; `None` - их у него нет.
pub(super) fn changeable(action: KeyAction) -> Option<&'static Binding> {
    DEFAULTS.iter().find(|row| row.act == action && !row.fixed)
}

/// Действие, которому в таблице `table` назначено ровно это сочетание в контексте `context`.
pub fn exact_in(
    table: &[ActiveBinding],
    shortcut: Shortcut,
    context: Context,
) -> Option<KeyAction> {
    let binding =
        (table.iter()).find(|binding| binding.context == context && binding.shortcut == shortcut);

    binding.map(|binding| binding.act)
}

/// Действие для сочетания `shortcut` в таблице `table` и цепочке контекстов `contexts`, от ближнего к
/// общему. Сначала ищется точное совпадение. Без него годится сочетание с той же клавишей, все
/// модификаторы которого зажаты, а из нескольких таких - с наибольшим их числом, из равных -
/// в ближнем контексте.
pub fn find_in(
    table: &[ActiveBinding],
    shortcut: Shortcut,
    contexts: &[Context],
) -> Option<KeyAction> {
    let exact_match = (contexts.iter()).find_map(|&it| exact_in(table, shortcut, it));
    let find_loose_match = || {
        let mut best: Option<(u32, KeyAction)> = None;
        for &context in contexts {
            for binding in table.iter().filter(|binding| {
                binding.context == context
                    && binding.shortcut.key == shortcut.key
                    && shortcut.mods.has(binding.shortcut.mods)
            }) {
                let count = binding.shortcut.mods.count();
                if best.is_none_or(|(best_count, _)| count > best_count) {
                    best = Some((count, binding.act));
                }
            }
        }
        best.map(|(_, action)| action)
    };

    exact_match.or_else(find_loose_match)
}

impl Bindings {
    fn override_for(&self, action: KeyAction) -> Option<&[Shortcut]> {
        let shortcuts_override = self.overrides.iter().find(|(other, _)| *other == action);

        shortcuts_override.map(|(_, shortcuts)| shortcuts.as_slice())
    }

    /// Действие, которому пользователь назначил это сочетание в контексте.
    fn owner(&self, context: Context, shortcut: Shortcut) -> Option<KeyAction> {
        self.overrides
            .iter()
            .filter(|(action, shortcuts)| {
                shortcuts.contains(&shortcut)
                    && changeable(*action).is_some_and(|row| row.contexts.contains(&context))
            })
            .map(|(action, _)| *action)
            .next()
    }

    /// Все действующие сочетания по контекстам. Если пользователь отдал сочетание по умолчанию
    /// другому действию в том же контексте, прежнее действие его теряет.
    pub fn table(&self) -> Vec<ActiveBinding> {
        let mut table = Vec::new();
        for row in DEFAULTS {
            let shortcuts_override = (!row.fixed).then(|| self.override_for(row.act)).flatten();
            for &context in row.contexts {
                for &shortcut in shortcuts_override.unwrap_or(row.shortcuts) {
                    let is_taken = !row.fixed
                        && shortcuts_override.is_none()
                        && self.owner(context, shortcut).is_some();
                    if !is_taken {
                        table.push(ActiveBinding {
                            act: row.act,
                            context,
                            shortcut,
                            fixed: row.fixed,
                        });
                    }
                }
            }
        }

        table
    }

    /// Сочетания действия; в подписях показывается первое.
    pub fn shortcuts(&self, action: KeyAction) -> Vec<Shortcut> {
        shortcuts_in(&self.table(), action)
    }

    /// Назначил ли пользователь действию сочетания сам, хотя бы и те же, что по умолчанию: другому
    /// действию они уже не достанутся.
    pub fn is_assigned(&self, action: KeyAction) -> bool {
        self.override_for(action).is_some()
    }

    /// Отличаются ли сочетания действия, назначенные пользователем, от умолчания.
    pub fn is_changed(&self, action: KeyAction) -> bool {
        (self.override_for(action).zip(changeable(action)))
            .is_some_and(|(shortcuts, row)| shortcuts != row.shortcuts)
    }

    /// Назначает действию сочетания `shortcuts` вместо прежних. Из нескольких причин отказа
    /// называется та, которую замена у другого действия не уберёт.
    pub fn set(&mut self, action: KeyAction, shortcuts: Vec<Shortcut>) -> Result<(), BindError> {
        let row = changeable(action).ok_or(BindError::NotChangeable(action))?;
        let table = self.table();
        let mut collision = None;
        for &shortcut in &shortcuts {
            for &context in row.contexts {
                let has_no_modifiers = !shortcut.mods.has(Mods::CTRL)
                    && !shortcut.mods.has(Mods::ALT)
                    && !shortcut.mods.has(Mods::SUPER);
                if has_no_modifiers && shortcut.key.types_text() && types_in(context) {
                    return Err(BindError::TypesText(shortcut, context));
                }
                let conflicting_bindings = table.iter().filter(|binding| {
                    binding.context == context
                        && binding.shortcut == shortcut
                        && binding.act != action
                });
                for binding in conflicting_bindings {
                    if binding.fixed {
                        return Err(BindError::TakenByFixed(shortcut, context));
                    }
                    if self.is_assigned(binding.act) {
                        collision.get_or_insert(BindError::Collision {
                            shortcut,
                            context,
                            first: binding.act,
                        });
                    }
                }
            }
        }
        if let Some(collision) = collision {
            return Err(collision);
        }
        self.overrides.retain(|(other, _)| *other != action);
        self.overrides.push((action, shortcuts));

        Ok(())
    }

    /// Действие для сочетания `shortcut` в цепочке контекстов `contexts`, см. `find_in`.
    pub fn find(&self, shortcut: Shortcut, contexts: &[Context]) -> Option<KeyAction> {
        find_in(&self.table(), shortcut, contexts)
    }

    /// Действия с этим сочетанием во всех контекстах.
    pub fn actions_for(&self, shortcut: Shortcut) -> Vec<(KeyAction, Context)> {
        let table = self.table();

        table
            .iter()
            .filter(|binding| binding.shortcut == shortcut)
            .map(|binding| (binding.act, binding.context))
            .collect()
    }

    /// Сочетания, которые есть и в контексте, и в объемлющем: контекст, сочетание, действие в нём
    /// (оно и работает) и действие объемлющего.
    pub fn overlaps(&self) -> Vec<(Context, Shortcut, KeyAction, KeyAction)> {
        let table = self.table();
        let mut overlaps = Vec::new();
        for binding in &table {
            let mut context = parent(binding.context, binding.shortcut);
            while let Some(ancestor) = context {
                let ancestor_bindings = table.iter().filter(|ancestor_binding| {
                    ancestor_binding.context == ancestor
                        && ancestor_binding.shortcut == binding.shortcut
                        && ancestor_binding.act != binding.act
                });
                overlaps.extend(ancestor_bindings.map(|ancestor_binding| {
                    (
                        binding.context,
                        binding.shortcut,
                        binding.act,
                        ancestor_binding.act,
                    )
                }));
                context = parent(ancestor, binding.shortcut);
            }
        }

        overlaps
    }

    /// Подписи первых сочетаний действий.
    pub fn labels(&self) -> ShortcutLabels {
        let table = self.table();

        ShortcutLabels::new(KeyAction::ALL.iter().filter_map(|&action| {
            let first_shortcut = match changeable(action) {
                Some(_) => shortcuts_in(&table, action).first().copied(),
                None => DEFAULTS
                    .iter()
                    .find(|row| row.act == action)
                    .and_then(|row| row.shortcuts.first().copied()),
            };
            first_shortcut.map(|shortcut| (action, shortcut))
        }))
    }
}

/// Сочетания действия по таблице `Bindings::table` в первом контексте, где его можно перенастроить.
pub fn shortcuts_in(table: &[ActiveBinding], action: KeyAction) -> Vec<Shortcut> {
    let first_binding = table
        .iter()
        .find(|binding| binding.act == action && !binding.fixed);
    let context = first_binding.map(|binding| binding.context);

    table
        .iter()
        .filter(|binding| binding.act == action && Some(binding.context) == context)
        .map(|binding| binding.shortcut)
        .collect()
}

/// Действие по id файла настроек.
pub fn act(id: &str) -> Option<KeyAction> {
    KeyAction::ALL
        .iter()
        .copied()
        .find(|action| action.id() == id)
}

/// Записывает сочетания значением `key.*` через ", ". Без сочетаний - `none`.
pub fn write(shortcuts: &[Shortcut]) -> String {
    if shortcuts.is_empty() {
        return NONE.to_owned();
    }
    let names: Vec<String> = shortcuts
        .iter()
        .map(|shortcut| shortcut.file_name())
        .collect();

    names.join(", ")
}

/// Разбирает значение `key.*`. Регистр и порядок модификаторов не важны, клавиша названа именем или
/// подписью из интерфейса; `,` - клавиша только после модификаторов, без них она `Comma`. Лишние
/// запятые пропускаются. Ошибка - часть, которую не удалось понять.
pub fn parse(value: &str) -> Result<Vec<Shortcut>, String> {
    if value.trim().eq_ignore_ascii_case(NONE) {
        return Ok(Vec::new());
    }
    let mut shortcuts = Vec::new();
    for piece in pieces(value) {
        let shortcut = parse_shortcut(piece).ok_or_else(|| piece.to_owned())?;
        if !shortcuts.contains(&shortcut) {
            shortcuts.push(shortcut);
        }
    }
    if shortcuts.is_empty() {
        return Err(value.trim().to_owned());
    }

    Ok(shortcuts)
}

/// Непустые части значения `key.*` между запятыми. Запятая сразу после модификаторов (`Ctrl+,`) -
/// сама клавиша.
fn pieces(value: &str) -> Vec<&str> {
    let (mut pieces, mut start) = (Vec::new(), 0);
    for (index, _) in value.match_indices(',') {
        let head = value[start..index].trim();
        let is_key = head.ends_with('+') && split_mods(head).1.is_empty();
        let end = index + usize::from(is_key);
        pieces.push(value[start..end].trim());
        start = index + 1;
    }
    pieces.push(value[start..].trim());
    pieces.retain(|piece| !piece.is_empty());

    pieces
}

/// Модификаторы в начале сочетания `piece` и остаток за ними - имя клавиши.
fn split_mods(piece: &str) -> (Mods, &str) {
    let (mut mods, mut rest) = (Mods::NONE, piece.trim());
    while let Some((name, tail)) = rest.split_once('+') {
        let name = name.trim();
        let modifier = (Mods::NAMES.iter()).find(|(_, known)| known.eq_ignore_ascii_case(name));
        let Some((modifier, _)) = modifier else {
            break;
        };
        (mods, rest) = (mods.with(*modifier), tail.trim_start());
    }

    (mods, rest)
}

/// Одно сочетание вида `Ctrl+Shift+D`.
fn parse_shortcut(piece: &str) -> Option<Shortcut> {
    let (mods, key) = split_mods(piece);

    Some(Shortcut::new(mods, KeyName::from_file_name(key)?))
}
