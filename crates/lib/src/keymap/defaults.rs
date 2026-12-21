//! Раскладка: умолчания (сочетания каждого действия по контекстам) и переопределения
//! пользователя, поиск действия по сочетанию, столкновения и перекрытия, запись `key.*`.
//! Id действий (`Act::id`) не меняются: по ним файл настроек находит действие.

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
    pub strokes: &'static [Shortcut],
    pub fixed: bool,
}

const fn row(
    act: KeyAction,
    contexts: &'static [Context],
    strokes: &'static [Shortcut],
) -> Binding {
    Binding {
        act,
        contexts,
        strokes,
        fixed: false,
    }
}

const fn fixed(
    act: KeyAction,
    contexts: &'static [Context],
    strokes: &'static [Shortcut],
) -> Binding {
    Binding {
        act,
        contexts,
        strokes,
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
    row(SettingsOpen, GLOBAL, &[ctrl(Comma)]),
    row(SettingsConnections, GLOBAL, &[ctrl_shift(Comma)]),
    row(ProjectOpen, GLOBAL, &[ctrl(letter(b'O'))]),
    row(FileSave, GLOBAL, &[ctrl(letter(b'S'))]),
    row(FindFile, GLOBAL, &[ctrl_shift(letter(b'N'))]),
    row(FindProject, GLOBAL, &[ctrl_shift(letter(b'F'))]),
    row(ReplaceProject, GLOBAL, &[ctrl_shift(letter(b'R'))]),
    row(ViewPreview, GLOBAL, &[ctrl_shift(letter(b'V'))]),
    row(CodeSizeReset, GLOBAL, &[ctrl(Digit(0))]),
    row(PanelFiles, GLOBAL, &[alt(Digit(1))]),
    row(PaneLeft, GLOBAL, &[ctrl(Digit(1))]),
    row(PaneRight, GLOBAL, &[ctrl(Digit(2))]),
    row(TabsNext, GLOBAL, &[ctrl(Tab)]),
    row(TabsPrev, GLOBAL, &[ctrl_shift(Tab)]),
    row(TabsClose, GLOBAL, &[ctrl(letter(b'W'))]),
    row(TabsClosePane, GLOBAL, &[ctrl_shift(letter(b'W'))]),
    row(TabsCloseOthers, GLOBAL, &[]),
    row(TabsCloseRight, GLOBAL, &[]),
    row(TabsToLeftPane, GLOBAL, &[alt_shift(Left)]),
    row(TabsToRightPane, GLOBAL, &[alt_shift(Right)]),
    row(PathCopy, GLOBAL, &[]),
    row(PathCopyFromRoot, GLOBAL, &[]),
    row(PathCopyName, GLOBAL, &[]),
    row(GitBranches, GLOBAL, &[ctrl_shift(letter(b'B'))]),
    row(GitCheckout, GLOBAL, &[ctrl_shift(letter(b'G'))]),
    row(GitReview, GLOBAL, &[ctrl_shift(letter(b'M'))]),
    row(GitBlame, GLOBAL, &[ctrl_alt(letter(b'A'))]),
    row(EditCopy, &[Editor, Tree, Viewer], &[ctrl(letter(b'C'))]),
    row(EditCut, EDITOR_AND_TREE, &[ctrl(letter(b'X'))]),
    row(EditPaste, EDITOR_AND_TREE, &[ctrl(letter(b'V'))]),
    row(EditUndo, EDITOR_AND_TREE, &[ctrl(letter(b'Z'))]),
    row(
        EditRedo,
        EDITOR_AND_TREE,
        &[ctrl_shift(letter(b'Z')), ctrl(letter(b'Y'))],
    ),
    row(EditSelectAll, EDITOR_AND_TREE, &[ctrl(letter(b'A'))]),
    row(EditDuplicate, EDITOR, &[ctrl(letter(b'D'))]),
    row(EditNewline, EDITOR, &[plain(Enter)]),
    row(EditIndent, EDITOR, &[plain(Tab)]),
    row(EditUnindent, EDITOR, &[shift(Tab)]),
    row(EditBackspace, EDITOR, &[plain(Backspace)]),
    row(EditDelete, EDITOR, &[plain(Delete)]),
    row(EditDeleteWordLeft, EDITOR, &[ctrl(Backspace)]),
    row(EditDeleteWordRight, EDITOR, &[ctrl(Delete)]),
    // Ctrl+Alt+стрелка - история, а не слово.
    row(NavBack, EDITOR, &[alt(Left)]),
    row(NavForward, EDITOR, &[alt(Right)]),
    row(CaretLeft, EDITOR, &[plain(Left)]),
    row(CaretRight, EDITOR, &[plain(Right)]),
    row(CaretUp, EDITOR, &[plain(Up)]),
    row(CaretDown, EDITOR, &[plain(Down)]),
    row(CaretWordLeft, EDITOR, &[ctrl(Left)]),
    row(CaretWordRight, EDITOR, &[ctrl(Right)]),
    row(CaretLineStart, EDITOR, &[plain(Home)]),
    row(CaretLineEnd, EDITOR, &[plain(End)]),
    row(CaretFileStart, EDITOR, &[ctrl(Home)]),
    row(CaretFileEnd, EDITOR, &[ctrl(End)]),
    row(CaretPageUp, EDITOR, &[plain(PageUp)]),
    row(CaretPageDown, EDITOR, &[plain(PageDown)]),
    row(CaretLeftSelect, EDITOR, &[shift(Left)]),
    row(CaretRightSelect, EDITOR, &[shift(Right)]),
    row(CaretUpSelect, EDITOR, &[shift(Up)]),
    row(CaretDownSelect, EDITOR, &[shift(Down)]),
    row(CaretWordLeftSelect, EDITOR, &[ctrl_shift(Left)]),
    row(CaretWordRightSelect, EDITOR, &[ctrl_shift(Right)]),
    row(CaretLineStartSelect, EDITOR, &[shift(Home)]),
    row(CaretLineEndSelect, EDITOR, &[shift(End)]),
    row(CaretFileStartSelect, EDITOR, &[ctrl_shift(Home)]),
    row(CaretFileEndSelect, EDITOR, &[ctrl_shift(End)]),
    row(CaretPageUpSelect, EDITOR, &[shift(PageUp)]),
    row(CaretPageDownSelect, EDITOR, &[shift(PageDown)]),
    row(CaretSelectNext, EDITOR, &[alt(letter(b'J'))]),
    row(CaretDropLast, EDITOR, &[alt_shift(letter(b'J'))]),
    row(CaretSelectEvery, EDITOR, &[ctrl_alt_shift(letter(b'J'))]),
    row(CaretAddAbove, EDITOR, &[ctrl_alt(Up)]),
    row(CaretAddBelow, EDITOR, &[ctrl_alt(Down)]),
    row(CaretSingle, EDITOR, &[]),
    row(CodeDefinition, EDITOR, &[ctrl(letter(b'B'))]),
    row(CodeImplementation, EDITOR, &[ctrl_alt(letter(b'B'))]),
    row(CodeUsages, EDITOR, &[alt(F(7)), shift(F(12))]),
    row(CodeSignature, EDITOR, &[ctrl(letter(b'P'))]),
    row(CodeFixes, EDITOR, &[alt(Enter)]),
    row(CodeNextChange, EDITOR, &[plain(F(7))]),
    row(CodePrevChange, EDITOR, &[shift(F(7))]),
    row(DocsRaw, EDITOR, &[]),
    row(DocsRendered, EDITOR, &[]),
    row(ViewWrap, EDITOR, &[alt(letter(b'Z'))]),
    row(SignaturePrev, &[Signature], &[plain(Up)]),
    row(SignatureNext, &[Signature], &[plain(Down)]),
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
    row(FindInFile, GLOBAL, &[ctrl(letter(b'F'))]),
    row(ReplaceInFile, GLOBAL, &[ctrl(letter(b'R'))]),
    row(FindNext, &[Editor, Prompt], &[plain(F(3))]),
    row(FindPrev, &[Editor, Prompt], &[shift(F(3))]),
    row(FindCase, PROMPT, &[alt(letter(b'C'))]),
    row(FindWord, PROMPT, &[alt(letter(b'W'))]),
    row(FindRegex, PROMPT, &[alt(letter(b'R'))]),
    row(FindSelectFound, PROMPT, &[alt(Enter)]),
    row(
        ListOpenAside,
        &[Prompt, PromptList, Tree, Menu],
        &[shift(Enter)],
    ),
    row(TreeNewFile, &[Tree], &[plain(Insert)]),
    row(TreeNewFolder, &[Tree], &[]),
    row(TreeRename, &[Tree], &[shift(F(6)), plain(F(2))]),
    row(TreeDelete, &[Tree], &[plain(Delete)]),
    row(ViewZoomIn, &[Viewer], &[plain(Equal), plain(NumAdd)]),
    row(ViewZoomOut, &[Viewer], &[plain(Minus), plain(NumSubtract)]),
    row(ViewZoomToggle, &[Viewer], &[plain(Digit(0))]),
    row(ArchiveUnpack, &[Viewer], &[plain(Enter)]),
    row(RecentForget, &[Menu, Welcome], &[plain(Delete)]),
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
    Fixed(KeyAction),
    /// В этом контексте сочетание у неизменяемого действия.
    Locked(Shortcut, Context),
    /// Клавиша без Ctrl, Alt и Super набирает текст в этом контексте.
    Types(Shortcut, Context),
    /// Сочетание уже назначено пользователем другому действию в этом контексте.
    Collision {
        stroke: Shortcut,
        context: Context,
        first: KeyAction,
    },
}

/// Сочетание действия в контексте.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActiveBinding {
    pub act: KeyAction,
    pub context: Context,
    pub stroke: Shortcut,
    pub fixed: bool,
}

/// Контекст, сочетания которого работают и в `context`, если у него своего такого нет.
/// В вопросе о файле - только сочетания с Ctrl.
pub fn parent(context: Context, stroke: Shortcut) -> Option<Context> {
    match context {
        Context::Completion | Context::Signature => Some(Context::Editor),
        Context::Question if stroke.mods.has(Mods::CTRL) => Some(Context::Editor),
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

        own.map(|(_, strokes)| strokes.as_slice())
    }

    /// Пользовательское действие с этим сочетанием в контексте.
    fn owner(&self, context: Context, stroke: Shortcut) -> Option<KeyAction> {
        self.overrides
            .iter()
            .filter(|(act, strokes)| {
                strokes.contains(&stroke)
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
                for &stroke in own.unwrap_or(row.strokes) {
                    let taken =
                        !row.fixed && own.is_none() && self.owner(context, stroke).is_some();
                    if !taken {
                        table.push(ActiveBinding {
                            act: row.act,
                            context,
                            stroke,
                            fixed: row.fixed,
                        });
                    }
                }
            }
        }

        table
    }

    /// Сочетания действия: первые - в подписях.
    pub fn strokes(&self, act: KeyAction) -> Vec<Shortcut> {
        strokes_in(&self.table(), act)
    }

    /// Изменено ли действие пользователем.
    pub fn changed(&self, act: KeyAction) -> bool {
        self.override_for(act).is_some()
    }

    /// Назначает действию сочетания `strokes` целиком; список, равный умолчанию, снимает
    /// переопределение.
    pub fn set(&mut self, act: KeyAction, strokes: Vec<Shortcut>) -> Result<(), BindError> {
        let row = changeable(act).ok_or(BindError::Fixed(act))?;
        let table = self.table();
        for &stroke in &strokes {
            for &context in row.contexts {
                let bare = !stroke.mods.has(Mods::CTRL)
                    && !stroke.mods.has(Mods::ALT)
                    && !stroke.mods.has(Mods::SUPER);
                if bare && stroke.key.types_text() && types_in(context) {
                    return Err(BindError::Types(stroke, context));
                }
                let same = table.iter().filter(|bound| {
                    bound.context == context && bound.stroke == stroke && bound.act != act
                });
                for bound in same {
                    if bound.fixed {
                        return Err(BindError::Locked(stroke, context));
                    }
                    if self.changed(bound.act) {
                        return Err(BindError::Collision {
                            stroke,
                            context,
                            first: bound.act,
                        });
                    }
                }
            }
        }
        self.overrides.retain(|(owned, _)| *owned != act);
        if strokes != row.strokes {
            self.overrides.push((act, strokes));
        }

        Ok(())
    }

    /// Действие на сочетание `stroke` в цепочке контекстов `chain` (ближний к месту первым).
    /// Сначала точное совпадение; без него - сочетание с той же клавишей, модификаторы которого
    /// все зажаты, а из таких - с наибольшим их числом.
    pub fn find(&self, stroke: Shortcut, chain: &[Context]) -> Option<KeyAction> {
        let table = self.table();
        let exact = chain.iter().find_map(|&context| {
            let bound = table
                .iter()
                .find(|bound| bound.context == context && bound.stroke == stroke);
            bound.map(|bound| bound.act)
        });
        // Из равных - первое по таблице умолчаний во всей цепочке.
        let loose = || {
            let mut best: Option<(u32, KeyAction)> = None;
            for bound in table.iter().filter(|bound| {
                chain.contains(&bound.context)
                    && bound.stroke.key == stroke.key
                    && stroke.mods.has(bound.stroke.mods)
            }) {
                let count = bound.stroke.mods.count();
                if best.is_none_or(|(most, _)| count > most) {
                    best = Some((count, bound.act));
                }
            }
            best.map(|(_, act)| act)
        };

        exact.or_else(loose)
    }

    /// Действия с этим сочетанием во всех контекстах.
    pub fn actions_for(&self, stroke: Shortcut) -> Vec<(KeyAction, Context)> {
        let table = self.table();

        table
            .iter()
            .filter(|bound| bound.stroke == stroke)
            .map(|bound| (bound.act, bound.context))
            .collect()
    }

    /// Одно сочетание в контексте и в его предке: (контекст, сочетание, действие в нём,
    /// действие предка). Работает действие контекста.
    pub fn overlaps(&self) -> Vec<(Context, Shortcut, KeyAction, KeyAction)> {
        let table = self.table();
        let mut found = Vec::new();
        for near in &table {
            let mut context = parent(near.context, near.stroke);
            while let Some(above) = context {
                let far = table.iter().filter(|far| {
                    far.context == above && far.stroke == near.stroke && far.act != near.act
                });
                found.extend(far.map(|far| (near.context, near.stroke, near.act, far.act)));
                context = parent(above, near.stroke);
            }
        }

        found
    }

    /// Подписи первых сочетаний действий.
    pub fn labels(&self) -> ShortcutLabels {
        ShortcutLabels::new(KeyAction::ALL.iter().filter_map(|&act| {
            let first = match changeable(act) {
                Some(_) => self.strokes(act).first().copied(),
                None => DEFAULTS
                    .iter()
                    .find(|row| row.act == act)
                    .and_then(|row| row.strokes.first().copied()),
            };
            first.map(|stroke| (act, stroke))
        }))
    }
}

/// Сочетания действия по таблице раскладки (`Bindings::table`): в первом его перенастраиваемом
/// контексте.
pub fn strokes_in(table: &[ActiveBinding], act: KeyAction) -> Vec<Shortcut> {
    let first = table.iter().find(|bound| bound.act == act && !bound.fixed);
    let context = first.map(|bound| bound.context);

    table
        .iter()
        .filter(|bound| bound.act == act && Some(bound.context) == context)
        .map(|bound| bound.stroke)
        .collect()
}

/// Действие по id файла настроек.
pub fn act(id: &str) -> Option<KeyAction> {
    KeyAction::ALL.iter().copied().find(|act| act.id() == id)
}

/// Значение `key.*`: сочетания через ", " в каноническом виде; `none` - без сочетаний.
pub fn write(strokes: &[Shortcut]) -> String {
    if strokes.is_empty() {
        return NONE.to_owned();
    }
    let names: Vec<String> = strokes.iter().map(|stroke| stroke.file_name()).collect();

    names.join(", ")
}

/// Разбирает значение `key.*`; ошибка - часть, которую не удалось понять. Регистр и порядок
/// модификаторов не важны.
pub fn parse(value: &str) -> Result<Vec<Shortcut>, String> {
    if value.trim().eq_ignore_ascii_case(NONE) {
        return Ok(Vec::new());
    }
    let mut strokes = Vec::new();
    for piece in value.split(',').map(str::trim) {
        let stroke = stroke(piece).ok_or_else(|| piece.to_owned())?;
        if !strokes.contains(&stroke) {
            strokes.push(stroke);
        }
    }

    Ok(strokes)
}

/// Одно сочетание вида `Ctrl+Shift+D`.
fn stroke(piece: &str) -> Option<Shortcut> {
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
