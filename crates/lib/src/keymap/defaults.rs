//! Раскладка: умолчания (сочетания каждого действия по контекстам) и переопределения
//! пользователя, поиск действия по сочетанию, столкновения и перекрытия, запись `key.*`.
//! Id действий (`KeyAction::id`) не меняются: по ним файл настроек находит действие.

use pepe_ui::keys::{
    Context::{self, *},
    KeyAction::{self, *},
    KeyName::{self, *},
    Mods, Shortcut, ShortcutLabels,
};

/// Сочетания действия в контекстах; неизменяемые не перенастраиваются и во вкладке "Клавиши"
/// не показываются.
#[derive(Debug)]
pub struct Binding {
    pub act: KeyAction,
    pub contexts: &'static [Context],
    pub shortcuts: &'static [Shortcut],
    pub fixed: bool,
}

const fn binding(
    act: KeyAction,
    contexts: &'static [Context],
    shortcuts: &'static [Shortcut],
) -> Binding {
    Binding {
        act,
        contexts,
        shortcuts,
        fixed: false,
    }
}

const fn fixed(
    act: KeyAction,
    contexts: &'static [Context],
    shortcuts: &'static [Shortcut],
) -> Binding {
    Binding {
        act,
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
/// Всё, где есть Esc.
const EVERYWHERE: &[Context] = &[
    Drag, Completion, Modal, Menu, Question, Peek, Prompt, PromptList, Global, Settings, Welcome,
    Opening, Tree, Viewer, Editor, Signature,
];
/// Списки: шаг по строкам.
const LISTS: &[Context] = &[
    Completion, Modal, Menu, Prompt, PromptList, Settings, Welcome, Tree, Viewer,
];
/// Списки с первой и последней строкой и выбором.
const PICKS: &[Context] = &[Modal, Menu, Settings, Welcome, Tree, Viewer];
const BUTTONS: &[Context] = &[Modal, Question];
/// Tab и Shift+Tab ходят по частям.
const FOCUS: &[Context] = &[Modal, Question, Settings, Prompt];
const PROMPT: &[Context] = &[Prompt];

pub const DEFAULTS: &[Binding] = &[
    binding(SettingsOpen, GLOBAL, &[ctrl(Comma)]),
    binding(SettingsConnections, GLOBAL, &[ctrl_shift(Comma)]),
    binding(ProjectOpen, GLOBAL, &[ctrl(letter(b'O'))]),
    binding(FileSave, GLOBAL, &[ctrl(letter(b'S'))]),
    binding(FindFile, GLOBAL, &[ctrl_shift(letter(b'N'))]),
    binding(FindProject, GLOBAL, &[ctrl_shift(letter(b'F'))]),
    binding(ReplaceProject, GLOBAL, &[ctrl_shift(letter(b'R'))]),
    binding(ViewPreview, GLOBAL, &[ctrl_shift(letter(b'V'))]),
    binding(CodeSizeReset, GLOBAL, &[ctrl(Digit(0))]),
    binding(PanelFiles, GLOBAL, &[alt(Digit(1))]),
    binding(PaneLeft, GLOBAL, &[ctrl(Digit(1))]),
    binding(PaneRight, GLOBAL, &[ctrl(Digit(2))]),
    binding(TabsNext, GLOBAL, &[ctrl(Tab)]),
    binding(TabsPrev, GLOBAL, &[ctrl_shift(Tab)]),
    binding(TabsClose, GLOBAL, &[ctrl(letter(b'W'))]),
    binding(TabsClosePane, GLOBAL, &[ctrl_shift(letter(b'W'))]),
    binding(TabsCloseOthers, GLOBAL, &[]),
    binding(TabsCloseRight, GLOBAL, &[]),
    binding(TabsToLeftPane, GLOBAL, &[alt_shift(Left)]),
    binding(TabsToRightPane, GLOBAL, &[alt_shift(Right)]),
    binding(PathCopy, GLOBAL, &[]),
    binding(PathCopyFromRoot, GLOBAL, &[]),
    binding(PathCopyName, GLOBAL, &[]),
    binding(GitBranches, GLOBAL, &[ctrl_shift(letter(b'B'))]),
    binding(GitCheckout, GLOBAL, &[ctrl_shift(letter(b'G'))]),
    binding(GitReview, GLOBAL, &[ctrl_shift(letter(b'M'))]),
    binding(GitBlame, GLOBAL, &[ctrl_alt(letter(b'A'))]),
    binding(EditCopy, &[Editor, Tree, Viewer], &[ctrl(letter(b'C'))]),
    binding(EditCut, EDITOR_AND_TREE, &[ctrl(letter(b'X'))]),
    binding(EditPaste, EDITOR_AND_TREE, &[ctrl(letter(b'V'))]),
    binding(EditUndo, EDITOR_AND_TREE, &[ctrl(letter(b'Z'))]),
    binding(
        EditRedo,
        EDITOR_AND_TREE,
        &[ctrl_shift(letter(b'Z')), ctrl(letter(b'Y'))],
    ),
    binding(EditSelectAll, EDITOR_AND_TREE, &[ctrl(letter(b'A'))]),
    binding(EditDuplicate, EDITOR, &[ctrl(letter(b'D'))]),
    binding(EditNewline, EDITOR, &[plain(Enter)]),
    binding(EditIndent, EDITOR, &[plain(Tab)]),
    binding(EditUnindent, EDITOR, &[shift(Tab)]),
    binding(EditBackspace, EDITOR, &[plain(Backspace)]),
    binding(EditDelete, EDITOR, &[plain(Delete)]),
    binding(EditDeleteWordLeft, EDITOR, &[ctrl(Backspace)]),
    binding(EditDeleteWordRight, EDITOR, &[ctrl(Delete)]),
    // Ctrl+Alt+стрелка - история, а не слово.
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
    binding(CaretSelectNext, EDITOR, &[alt(letter(b'J'))]),
    binding(CaretDropLast, EDITOR, &[alt_shift(letter(b'J'))]),
    binding(CaretSelectEvery, EDITOR, &[ctrl_alt_shift(letter(b'J'))]),
    binding(CaretAddAbove, EDITOR, &[ctrl_alt(Up)]),
    binding(CaretAddBelow, EDITOR, &[ctrl_alt(Down)]),
    binding(CaretSingle, EDITOR, &[]),
    binding(CodeDefinition, EDITOR, &[ctrl(letter(b'B'))]),
    binding(CodeImplementation, EDITOR, &[ctrl_alt(letter(b'B'))]),
    binding(CodeUsages, EDITOR, &[alt(F(7)), shift(F(12))]),
    binding(CodeSignature, EDITOR, &[ctrl(letter(b'P'))]),
    binding(CodeFixes, EDITOR, &[alt(Enter)]),
    binding(CodeNextChange, EDITOR, &[plain(F(7))]),
    binding(CodePrevChange, EDITOR, &[shift(F(7))]),
    binding(DocsRaw, EDITOR, &[]),
    binding(DocsRendered, EDITOR, &[]),
    binding(ViewWrap, EDITOR, &[alt(letter(b'Z'))]),
    binding(SignaturePrev, &[Signature], &[plain(Up)]),
    binding(SignatureNext, &[Signature], &[plain(Down)]),
    // Правка поля строки ввода - раньше её переключателей: Ctrl+Alt+C копирует.
    fixed(CaretLeft, PROMPT, &[plain(Left)]),
    fixed(CaretRight, PROMPT, &[plain(Right)]),
    fixed(CaretWordLeft, PROMPT, &[ctrl(Left)]),
    fixed(CaretWordRight, PROMPT, &[ctrl(Right)]),
    fixed(CaretLineStart, PROMPT, &[plain(Home)]),
    fixed(CaretLineEnd, PROMPT, &[plain(End)]),
    fixed(CaretLeftSelect, PROMPT, &[shift(Left)]),
    fixed(CaretRightSelect, PROMPT, &[shift(Right)]),
    fixed(CaretWordLeftSelect, PROMPT, &[ctrl_shift(Left)]),
    fixed(CaretWordRightSelect, PROMPT, &[ctrl_shift(Right)]),
    fixed(CaretLineStartSelect, PROMPT, &[shift(Home)]),
    fixed(CaretLineEndSelect, PROMPT, &[shift(End)]),
    fixed(
        EditBackspace,
        &[Prompt, Completion, Menu],
        &[plain(Backspace)],
    ),
    fixed(EditDelete, PROMPT, &[plain(Delete)]),
    fixed(EditDeleteWordLeft, PROMPT, &[ctrl(Backspace)]),
    fixed(EditDeleteWordRight, PROMPT, &[ctrl(Delete)]),
    fixed(EditCopy, PROMPT, &[ctrl(letter(b'C'))]),
    fixed(EditCut, PROMPT, &[ctrl(letter(b'X'))]),
    fixed(EditPaste, PROMPT, &[ctrl(letter(b'V'))]),
    fixed(EditUndo, PROMPT, &[ctrl(letter(b'Z'))]),
    fixed(
        EditRedo,
        PROMPT,
        &[ctrl_shift(letter(b'Z')), ctrl(letter(b'Y'))],
    ),
    fixed(EditSelectAll, PROMPT, &[ctrl(letter(b'A'))]),
    binding(FindInFile, GLOBAL, &[ctrl(letter(b'F'))]),
    binding(ReplaceInFile, GLOBAL, &[ctrl(letter(b'R'))]),
    binding(FindNext, &[Editor, Prompt], &[plain(F(3))]),
    binding(FindPrev, &[Editor, Prompt], &[shift(F(3))]),
    binding(FindCase, PROMPT, &[alt(letter(b'C'))]),
    binding(FindWord, PROMPT, &[alt(letter(b'W'))]),
    binding(FindRegex, PROMPT, &[alt(letter(b'R'))]),
    binding(FindSelectFound, PROMPT, &[alt(Enter)]),
    binding(
        ListOpenAside,
        &[Prompt, PromptList, Tree, Menu],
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
        &[Menu, Modal, Question, Prompt, PromptList, Welcome, Tree],
        &[plain(Enter)],
    ),
    fixed(CompletionInsert, &[Completion], &[plain(Tab)]),
    fixed(ListExtendUp, &[Tree], &[shift(Up)]),
    fixed(ListExtendDown, &[Tree], &[shift(Down)]),
    fixed(TreeCollapse, &[Tree], &[plain(Left)]),
    fixed(TreeExpand, &[Tree], &[plain(Right)]),
    fixed(ButtonPress, BUTTONS, &[plain(Space)]),
    fixed(FocusNext, FOCUS, &[plain(Tab)]),
    fixed(FocusPrev, FOCUS, &[shift(Tab)]),
    fixed(ChoicePrev, &[Settings, Modal, Question], &[plain(Left)]),
    fixed(
        ChoiceNext,
        &[Settings],
        &[plain(Right), plain(Enter), plain(Space)],
    ),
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

/// Раскладка: умолчания и переопределения пользователя по порядку файла настроек.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bindings {
    overrides: Vec<(KeyAction, Vec<Shortcut>)>,
}

/// Почему сочетание не назначено.
#[derive(Clone, Debug, PartialEq)]
pub enum BindError {
    /// У действия нет перенастраиваемых сочетаний.
    NotChangeable(KeyAction),
    /// В этом контексте сочетание у неизменяемого действия.
    TakenByFixed(Shortcut, Context),
    /// Клавиша без Ctrl, Alt и Super набирает текст в этом контексте.
    TypesText(Shortcut, Context),
    /// Сочетание уже назначено пользователем другому действию в этом контексте.
    Collision {
        shortcut: Shortcut,
        context: Context,
        first: KeyAction,
    },
}

/// Сочетание действия в контексте.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActiveBinding {
    pub act: KeyAction,
    pub context: Context,
    pub shortcut: Shortcut,
    pub fixed: bool,
}

/// Контекст, сочетания которого работают и в `context`, если у него своего такого нет.
/// В вопросе о файле - только сочетания с Ctrl.
pub fn parent(context: Context, shortcut: Shortcut) -> Option<Context> {
    match context {
        Context::Completion | Context::Signature => Some(Context::Editor),
        Context::Question if shortcut.mods.has(Mods::CTRL) => Some(Context::Editor),
        Context::PromptList | Context::Peek => Some(Context::Prompt),
        Context::Prompt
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

/// Принимает ли контекст набор текста (сам или в потомке).
fn types_in(context: Context) -> bool {
    matches!(
        context,
        Context::Global
            | Context::Editor
            | Context::Signature
            | Context::Completion
            | Context::Prompt
            | Context::PromptList
            | Context::Menu
    )
}

/// Перенастраиваемые сочетания действия по умолчанию.
pub(super) fn changeable(act: KeyAction) -> Option<&'static Binding> {
    DEFAULTS.iter().find(|row| row.act == act && !row.fixed)
}

impl Bindings {
    fn override_for(&self, act: KeyAction) -> Option<&[Shortcut]> {
        let own = self.overrides.iter().find(|(owned, _)| *owned == act);

        own.map(|(_, shortcuts)| shortcuts.as_slice())
    }

    /// Пользовательское действие с этим сочетанием в контексте.
    fn owner(&self, context: Context, shortcut: Shortcut) -> Option<KeyAction> {
        self.overrides
            .iter()
            .filter(|(act, shortcuts)| {
                shortcuts.contains(&shortcut)
                    && changeable(*act).is_some_and(|row| row.contexts.contains(&context))
            })
            .map(|(act, _)| *act)
            .next()
    }

    /// Все сочетания по контекстам. Умолчание, которое пользователь отдал другому действию в
    /// том же контексте, с действия снимается.
    pub fn table(&self) -> Vec<ActiveBinding> {
        let mut table = Vec::new();
        for row in DEFAULTS {
            let own = (!row.fixed).then(|| self.override_for(row.act)).flatten();
            for &context in row.contexts {
                for &shortcut in own.unwrap_or(row.shortcuts) {
                    let taken =
                        !row.fixed && own.is_none() && self.owner(context, shortcut).is_some();
                    if !taken {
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

    /// Сочетания действия: первые - в подписях.
    pub fn shortcuts(&self, act: KeyAction) -> Vec<Shortcut> {
        shortcuts_in(&self.table(), act)
    }

    /// Изменено ли действие пользователем.
    pub fn is_changed(&self, act: KeyAction) -> bool {
        self.override_for(act).is_some()
    }

    /// Назначает действию сочетания `shortcuts` целиком; список, равный умолчанию, снимает
    /// переопределение.
    pub fn set(&mut self, act: KeyAction, shortcuts: Vec<Shortcut>) -> Result<(), BindError> {
        let row = changeable(act).ok_or(BindError::NotChangeable(act))?;
        let table = self.table();
        for &shortcut in &shortcuts {
            for &context in row.contexts {
                let bare = !shortcut.mods.has(Mods::CTRL)
                    && !shortcut.mods.has(Mods::ALT)
                    && !shortcut.mods.has(Mods::SUPER);
                if bare && shortcut.key.types_text() && types_in(context) {
                    return Err(BindError::TypesText(shortcut, context));
                }
                let same = table.iter().filter(|bound| {
                    bound.context == context && bound.shortcut == shortcut && bound.act != act
                });
                for bound in same {
                    if bound.fixed {
                        return Err(BindError::TakenByFixed(shortcut, context));
                    }
                    if self.is_changed(bound.act) {
                        return Err(BindError::Collision {
                            shortcut,
                            context,
                            first: bound.act,
                        });
                    }
                }
            }
        }
        self.overrides.retain(|(owned, _)| *owned != act);
        if shortcuts != row.shortcuts {
            self.overrides.push((act, shortcuts));
        }

        Ok(())
    }

    /// Действие на сочетание `shortcut` в цепочке контекстов `chain` (ближний к месту первым).
    /// Сначала точное совпадение; без него - сочетание с той же клавишей, модификаторы которого
    /// все зажаты, а из таких - с наибольшим их числом.
    pub fn find(&self, shortcut: Shortcut, chain: &[Context]) -> Option<KeyAction> {
        let table = self.table();
        let exact = chain.iter().find_map(|&context| {
            let bound = table
                .iter()
                .find(|bound| bound.context == context && bound.shortcut == shortcut);
            bound.map(|bound| bound.act)
        });
        // Из равных - первое по таблице умолчаний во всей цепочке.
        let loose = || {
            let mut best: Option<(u32, KeyAction)> = None;
            for bound in table.iter().filter(|bound| {
                chain.contains(&bound.context)
                    && bound.shortcut.key == shortcut.key
                    && shortcut.mods.has(bound.shortcut.mods)
            }) {
                let count = bound.shortcut.mods.count();
                if best.is_none_or(|(most, _)| count > most) {
                    best = Some((count, bound.act));
                }
            }
            best.map(|(_, act)| act)
        };

        exact.or_else(loose)
    }

    /// Действия с этим сочетанием во всех контекстах.
    pub fn actions_for(&self, shortcut: Shortcut) -> Vec<(KeyAction, Context)> {
        let table = self.table();

        table
            .iter()
            .filter(|bound| bound.shortcut == shortcut)
            .map(|bound| (bound.act, bound.context))
            .collect()
    }

    /// Одно сочетание в контексте и в его предке: (контекст, сочетание, действие в нём,
    /// действие предка). Работает действие контекста.
    pub fn overlaps(&self) -> Vec<(Context, Shortcut, KeyAction, KeyAction)> {
        let table = self.table();
        let mut found = Vec::new();
        for near in &table {
            let mut context = parent(near.context, near.shortcut);
            while let Some(above) = context {
                let far = table.iter().filter(|far| {
                    far.context == above && far.shortcut == near.shortcut && far.act != near.act
                });
                found.extend(far.map(|far| (near.context, near.shortcut, near.act, far.act)));
                context = parent(above, near.shortcut);
            }
        }

        found
    }

    /// Подписи первых сочетаний действий.
    pub fn labels(&self) -> ShortcutLabels {
        ShortcutLabels::new(KeyAction::ALL.iter().filter_map(|&act| {
            let first = match changeable(act) {
                Some(_) => self.shortcuts(act).first().copied(),
                None => DEFAULTS
                    .iter()
                    .find(|row| row.act == act)
                    .and_then(|row| row.shortcuts.first().copied()),
            };
            first.map(|shortcut| (act, shortcut))
        }))
    }
}

/// Сочетания действия по таблице раскладки (`Bindings::table`): в первом его перенастраиваемом
/// контексте.
pub fn shortcuts_in(table: &[ActiveBinding], act: KeyAction) -> Vec<Shortcut> {
    let first = table.iter().find(|bound| bound.act == act && !bound.fixed);
    let context = first.map(|bound| bound.context);

    table
        .iter()
        .filter(|bound| bound.act == act && Some(bound.context) == context)
        .map(|bound| bound.shortcut)
        .collect()
}

/// Действие по id файла настроек.
pub fn act(id: &str) -> Option<KeyAction> {
    KeyAction::ALL.iter().copied().find(|act| act.id() == id)
}

/// Значение `key.*`: сочетания через ", " в каноническом виде; `none` - без сочетаний.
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

/// Разбирает значение `key.*`; ошибка - часть, которую не удалось понять. Регистр и порядок
/// модификаторов не важны.
pub fn parse(value: &str) -> Result<Vec<Shortcut>, String> {
    if value.trim().eq_ignore_ascii_case(NONE) {
        return Ok(Vec::new());
    }
    let mut shortcuts = Vec::new();
    for piece in value.split(',').map(str::trim) {
        let shortcut = parse_shortcut(piece).ok_or_else(|| piece.to_owned())?;
        if !shortcuts.contains(&shortcut) {
            shortcuts.push(shortcut);
        }
    }

    Ok(shortcuts)
}

/// Одно сочетание вида `Ctrl+Shift+D`.
fn parse_shortcut(piece: &str) -> Option<Shortcut> {
    let mut parts: Vec<&str> = piece.split('+').map(str::trim).collect();
    let key = KeyName::from_file_name(parts.pop()?)?;
    let mut mods = Mods::NONE;
    for part in parts {
        let (named, _) = Mods::NAMES
            .iter()
            .find(|(_, name)| name.eq_ignore_ascii_case(part))?;
        mods = mods.with(*named);
    }

    Some(Shortcut::new(mods, key))
}
