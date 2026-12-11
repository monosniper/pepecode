//! Раскладка: умолчания (сочетания каждого действия по контекстам) и переопределения
//! пользователя, поиск действия по сочетанию, столкновения и перекрытия, запись `key.*`.
//! Id действий (`Act::id`) не меняются: по ним файл настроек находит действие.

use pepe_ui::keys::{
    Act::{self, *},
    Context::{self, *},
    KeyName::{self, *},
    Labels, Mods, Stroke,
};

/// Сочетания действия в контекстах; неизменяемые не перенастраиваются и во вкладке "Клавиши"
/// не показываются.
#[derive(Debug)]
pub(crate) struct Binding {
    pub(crate) act: Act,
    pub(crate) contexts: &'static [Context],
    pub(crate) strokes: &'static [Stroke],
    pub(crate) fixed: bool,
}

const fn row(act: Act, contexts: &'static [Context], strokes: &'static [Stroke]) -> Binding {
    Binding {
        act,
        contexts,
        strokes,
        fixed: false,
    }
}

const fn fixed(act: Act, contexts: &'static [Context], strokes: &'static [Stroke]) -> Binding {
    Binding {
        act,
        contexts,
        strokes,
        fixed: true,
    }
}

const fn k(key: KeyName) -> Stroke {
    Stroke::new(Mods::NONE, key)
}
const fn c(key: KeyName) -> Stroke {
    Stroke::new(Mods::CTRL, key)
}
const fn a(key: KeyName) -> Stroke {
    Stroke::new(Mods::ALT, key)
}
const fn s(key: KeyName) -> Stroke {
    Stroke::new(Mods::SHIFT, key)
}
const fn cs(key: KeyName) -> Stroke {
    Stroke::new(Mods::CTRL.with(Mods::SHIFT), key)
}
const fn ca(key: KeyName) -> Stroke {
    Stroke::new(Mods::CTRL.with(Mods::ALT), key)
}
const fn sa(key: KeyName) -> Stroke {
    Stroke::new(Mods::ALT.with(Mods::SHIFT), key)
}
const fn cas(key: KeyName) -> Stroke {
    Stroke::new(Mods::CTRL.with(Mods::ALT).with(Mods::SHIFT), key)
}
const fn l(letter: u8) -> KeyName {
    Letter(letter)
}

const G: &[Context] = &[Global];
const E: &[Context] = &[Editor];
const EDIT: &[Context] = &[Editor, Tree];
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
const P: &[Context] = &[Prompt];

pub(crate) const DEFAULTS: &[Binding] = &[
    row(SettingsOpen, G, &[c(Comma)]),
    row(SettingsConnections, G, &[cs(Comma)]),
    row(ProjectOpen, G, &[c(l(b'O'))]),
    row(FileSave, G, &[c(l(b'S'))]),
    row(FindFile, G, &[cs(l(b'N'))]),
    row(FindProject, G, &[cs(l(b'F'))]),
    row(ReplaceProject, G, &[cs(l(b'R'))]),
    row(ViewPreview, G, &[cs(l(b'V'))]),
    row(CodeSizeReset, G, &[c(Digit(0))]),
    row(PanelFiles, G, &[a(Digit(1))]),
    row(PaneLeft, G, &[c(Digit(1))]),
    row(PaneRight, G, &[c(Digit(2))]),
    row(TabsNext, G, &[c(Tab)]),
    row(TabsPrev, G, &[cs(Tab)]),
    row(TabsClose, G, &[c(l(b'W'))]),
    row(TabsClosePane, G, &[cs(l(b'W'))]),
    row(TabsCloseOthers, G, &[]),
    row(TabsCloseRight, G, &[]),
    row(TabsToLeftPane, G, &[sa(Left)]),
    row(TabsToRightPane, G, &[sa(Right)]),
    row(PathCopy, G, &[]),
    row(PathCopyFromRoot, G, &[]),
    row(PathCopyName, G, &[]),
    row(GitBranches, G, &[cs(l(b'B'))]),
    row(GitCheckout, G, &[cs(l(b'G'))]),
    row(GitReview, G, &[cs(l(b'M'))]),
    row(GitBlame, G, &[ca(l(b'A'))]),
    row(EditCopy, &[Editor, Tree, Viewer], &[c(l(b'C'))]),
    row(EditCut, EDIT, &[c(l(b'X'))]),
    row(EditPaste, EDIT, &[c(l(b'V'))]),
    row(EditUndo, EDIT, &[c(l(b'Z'))]),
    row(EditRedo, EDIT, &[cs(l(b'Z')), c(l(b'Y'))]),
    row(EditSelectAll, EDIT, &[c(l(b'A'))]),
    row(EditDuplicate, E, &[c(l(b'D'))]),
    row(EditNewline, E, &[k(Enter)]),
    row(EditIndent, E, &[k(Tab)]),
    row(EditUnindent, E, &[s(Tab)]),
    row(EditBackspace, E, &[k(Backspace)]),
    row(EditDelete, E, &[k(Delete)]),
    row(EditDeleteWordLeft, E, &[c(Backspace)]),
    row(EditDeleteWordRight, E, &[c(Delete)]),
    // Ctrl+Alt+стрелка - история, а не слово.
    row(NavBack, E, &[a(Left)]),
    row(NavForward, E, &[a(Right)]),
    row(CaretLeft, E, &[k(Left)]),
    row(CaretRight, E, &[k(Right)]),
    row(CaretUp, E, &[k(Up)]),
    row(CaretDown, E, &[k(Down)]),
    row(CaretWordLeft, E, &[c(Left)]),
    row(CaretWordRight, E, &[c(Right)]),
    row(CaretLineStart, E, &[k(Home)]),
    row(CaretLineEnd, E, &[k(End)]),
    row(CaretFileStart, E, &[c(Home)]),
    row(CaretFileEnd, E, &[c(End)]),
    row(CaretPageUp, E, &[k(PageUp)]),
    row(CaretPageDown, E, &[k(PageDown)]),
    row(CaretLeftSelect, E, &[s(Left)]),
    row(CaretRightSelect, E, &[s(Right)]),
    row(CaretUpSelect, E, &[s(Up)]),
    row(CaretDownSelect, E, &[s(Down)]),
    row(CaretWordLeftSelect, E, &[cs(Left)]),
    row(CaretWordRightSelect, E, &[cs(Right)]),
    row(CaretLineStartSelect, E, &[s(Home)]),
    row(CaretLineEndSelect, E, &[s(End)]),
    row(CaretFileStartSelect, E, &[cs(Home)]),
    row(CaretFileEndSelect, E, &[cs(End)]),
    row(CaretPageUpSelect, E, &[s(PageUp)]),
    row(CaretPageDownSelect, E, &[s(PageDown)]),
    row(CaretSelectNext, E, &[a(l(b'J'))]),
    row(CaretDropLast, E, &[sa(l(b'J'))]),
    row(CaretSelectEvery, E, &[cas(l(b'J'))]),
    row(CaretAddAbove, E, &[ca(Up)]),
    row(CaretAddBelow, E, &[ca(Down)]),
    row(CaretSingle, E, &[]),
    row(CodeDefinition, E, &[c(l(b'B'))]),
    row(CodeImplementation, E, &[ca(l(b'B'))]),
    row(CodeUsages, E, &[a(F(7)), s(F(12))]),
    row(CodeSignature, E, &[c(l(b'P'))]),
    row(CodeFixes, E, &[a(Enter)]),
    row(CodeNextChange, E, &[k(F(7))]),
    row(CodePrevChange, E, &[s(F(7))]),
    row(DocsRaw, E, &[]),
    row(DocsRendered, E, &[]),
    row(ViewWrap, E, &[a(l(b'Z'))]),
    row(SignaturePrev, &[Signature], &[k(Up)]),
    row(SignatureNext, &[Signature], &[k(Down)]),
    // Правка поля строки ввода - раньше её переключателей: Ctrl+Alt+C копирует.
    fixed(CaretLeft, P, &[k(Left)]),
    fixed(CaretRight, P, &[k(Right)]),
    fixed(CaretWordLeft, P, &[c(Left)]),
    fixed(CaretWordRight, P, &[c(Right)]),
    fixed(CaretLineStart, P, &[k(Home)]),
    fixed(CaretLineEnd, P, &[k(End)]),
    fixed(CaretLeftSelect, P, &[s(Left)]),
    fixed(CaretRightSelect, P, &[s(Right)]),
    fixed(CaretWordLeftSelect, P, &[cs(Left)]),
    fixed(CaretWordRightSelect, P, &[cs(Right)]),
    fixed(CaretLineStartSelect, P, &[s(Home)]),
    fixed(CaretLineEndSelect, P, &[s(End)]),
    fixed(EditBackspace, &[Prompt, Completion, Menu], &[k(Backspace)]),
    fixed(EditDelete, P, &[k(Delete)]),
    fixed(EditDeleteWordLeft, P, &[c(Backspace)]),
    fixed(EditDeleteWordRight, P, &[c(Delete)]),
    fixed(EditCopy, P, &[c(l(b'C'))]),
    fixed(EditCut, P, &[c(l(b'X'))]),
    fixed(EditPaste, P, &[c(l(b'V'))]),
    fixed(EditUndo, P, &[c(l(b'Z'))]),
    fixed(EditRedo, P, &[cs(l(b'Z')), c(l(b'Y'))]),
    fixed(EditSelectAll, P, &[c(l(b'A'))]),
    row(FindInFile, G, &[c(l(b'F'))]),
    row(ReplaceInFile, G, &[c(l(b'R'))]),
    row(FindNext, &[Editor, Prompt], &[k(F(3))]),
    row(FindPrev, &[Editor, Prompt], &[s(F(3))]),
    row(FindCase, P, &[a(l(b'C'))]),
    row(FindWord, P, &[a(l(b'W'))]),
    row(FindRegex, P, &[a(l(b'R'))]),
    row(FindSelectFound, P, &[a(Enter)]),
    row(
        ListOpenAside,
        &[Prompt, PromptList, Tree, Menu],
        &[s(Enter)],
    ),
    row(TreeNewFile, &[Tree], &[k(Insert)]),
    row(TreeNewFolder, &[Tree], &[]),
    row(TreeRename, &[Tree], &[s(F(6)), k(F(2))]),
    row(TreeDelete, &[Tree], &[k(Delete)]),
    row(ViewZoomIn, &[Viewer], &[k(Equal), k(NumAdd)]),
    row(ViewZoomOut, &[Viewer], &[k(Minus), k(NumSubtract)]),
    row(ViewZoomToggle, &[Viewer], &[k(Digit(0))]),
    row(ArchiveUnpack, &[Viewer], &[k(Enter)]),
    row(RecentForget, &[Menu, Welcome], &[k(Delete)]),
    fixed(CommonCancel, EVERYWHERE, &[k(Esc)]),
    fixed(ListUp, LISTS, &[k(Up)]),
    fixed(ListDown, LISTS, &[k(Down)]),
    fixed(ListPageUp, LISTS, &[k(PageUp)]),
    fixed(ListPageDown, LISTS, &[k(PageDown)]),
    fixed(ListFirst, PICKS, &[k(Home)]),
    fixed(ListLast, PICKS, &[k(End)]),
    fixed(
        ListAccept,
        &[Menu, Modal, Question, Prompt, PromptList, Welcome, Tree],
        &[k(Enter)],
    ),
    fixed(CompletionInsert, &[Completion], &[k(Tab)]),
    fixed(ListExtendUp, &[Tree], &[s(Up)]),
    fixed(ListExtendDown, &[Tree], &[s(Down)]),
    fixed(TreeCollapse, &[Tree], &[k(Left)]),
    fixed(TreeExpand, &[Tree], &[k(Right)]),
    fixed(ButtonPress, BUTTONS, &[k(Space)]),
    fixed(FocusNext, FOCUS, &[k(Tab)]),
    fixed(FocusPrev, FOCUS, &[s(Tab)]),
    fixed(ChoicePrev, &[Settings, Modal, Question], &[k(Left)]),
    fixed(ChoiceNext, &[Settings], &[k(Right), k(Enter), k(Space)]),
    fixed(ChoiceNext, BUTTONS, &[k(Right)]),
    fixed(
        UsagesFilter,
        &[Menu],
        &[
            k(Digit(1)),
            k(Digit(2)),
            k(Digit(3)),
            k(Digit(4)),
            k(Digit(5)),
            k(Digit(6)),
            k(Digit(7)),
        ],
    ),
];

/// Значение `key.*` без сочетаний.
pub(crate) const NONE: &str = "none";

/// Раскладка: умолчания и переопределения пользователя по порядку файла настроек.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Bindings {
    own: Vec<(Act, Vec<Stroke>)>,
}

/// Почему сочетание не назначено.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Refusal {
    /// У действия нет перенастраиваемых сочетаний.
    Fixed(Act),
    /// В этом контексте сочетание у неизменяемого действия.
    Locked(Stroke, Context),
    /// Клавиша без Ctrl, Alt и Super набирает текст в этом контексте.
    Types(Stroke, Context),
    /// Сочетание уже назначено пользователем другому действию в этом контексте.
    Collision {
        stroke: Stroke,
        context: Context,
        first: Act,
    },
}

/// Сочетание действия в контексте.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bound {
    pub(crate) act: Act,
    pub(crate) context: Context,
    pub(crate) stroke: Stroke,
    pub(crate) fixed: bool,
}

/// Контекст, сочетания которого работают и в `context`, если у него своего такого нет.
/// В вопросе о файле - только сочетания с Ctrl.
pub(crate) fn parent(context: Context, stroke: Stroke) -> Option<Context> {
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
pub(super) fn changeable(act: Act) -> Option<&'static Binding> {
    DEFAULTS.iter().find(|row| row.act == act && !row.fixed)
}

impl Bindings {
    fn own(&self, act: Act) -> Option<&[Stroke]> {
        let own = self.own.iter().find(|(owned, _)| *owned == act);

        own.map(|(_, strokes)| strokes.as_slice())
    }

    /// Пользовательское действие с этим сочетанием в контексте.
    fn owner(&self, context: Context, stroke: Stroke) -> Option<Act> {
        self.own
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
    pub(crate) fn table(&self) -> Vec<Bound> {
        let mut table = Vec::new();
        for row in DEFAULTS {
            let own = (!row.fixed).then(|| self.own(row.act)).flatten();
            for &context in row.contexts {
                for &stroke in own.unwrap_or(row.strokes) {
                    let taken =
                        !row.fixed && own.is_none() && self.owner(context, stroke).is_some();
                    if !taken {
                        table.push(Bound {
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
    pub(crate) fn strokes(&self, act: Act) -> Vec<Stroke> {
        strokes_in(&self.table(), act)
    }

    /// Изменено ли действие пользователем.
    pub(crate) fn changed(&self, act: Act) -> bool {
        self.own(act).is_some()
    }

    /// Назначает действию сочетания `strokes` целиком; список, равный умолчанию, снимает
    /// переопределение.
    pub(crate) fn set(&mut self, act: Act, strokes: Vec<Stroke>) -> Result<(), Refusal> {
        let row = changeable(act).ok_or(Refusal::Fixed(act))?;
        let table = self.table();
        for &stroke in &strokes {
            for &context in row.contexts {
                let bare = !stroke.mods.has(Mods::CTRL)
                    && !stroke.mods.has(Mods::ALT)
                    && !stroke.mods.has(Mods::SUPER);
                if bare && stroke.key.types() && types_in(context) {
                    return Err(Refusal::Types(stroke, context));
                }
                let same = table.iter().filter(|bound| {
                    bound.context == context && bound.stroke == stroke && bound.act != act
                });
                for bound in same {
                    if bound.fixed {
                        return Err(Refusal::Locked(stroke, context));
                    }
                    if self.changed(bound.act) {
                        return Err(Refusal::Collision {
                            stroke,
                            context,
                            first: bound.act,
                        });
                    }
                }
            }
        }
        self.own.retain(|(owned, _)| *owned != act);
        if strokes != row.strokes {
            self.own.push((act, strokes));
        }

        Ok(())
    }

    /// Действие на сочетание `stroke` в цепочке контекстов `chain` (ближний к месту первым).
    /// Сначала точное совпадение; без него - сочетание с той же клавишей, модификаторы которого
    /// все зажаты, а из таких - с наибольшим их числом.
    pub(crate) fn find(&self, stroke: Stroke, chain: &[Context]) -> Option<Act> {
        let table = self.table();
        let exact = chain.iter().find_map(|&context| {
            let bound = table
                .iter()
                .find(|bound| bound.context == context && bound.stroke == stroke);
            bound.map(|bound| bound.act)
        });
        // Из равных - первое по таблице умолчаний во всей цепочке.
        let loose = || {
            let mut best: Option<(u32, Act)> = None;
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
    pub(crate) fn same(&self, stroke: Stroke) -> Vec<(Act, Context)> {
        let table = self.table();

        table
            .iter()
            .filter(|bound| bound.stroke == stroke)
            .map(|bound| (bound.act, bound.context))
            .collect()
    }

    /// Одно сочетание у двух действий в одном контексте: (контекст, сочетание, первое, второе).
    pub(crate) fn collisions(&self) -> Vec<(Context, Stroke, Act, Act)> {
        let table = self.table();
        let mut found = Vec::new();
        for (at, first) in table.iter().enumerate() {
            for second in &table[at + 1..] {
                if (first.context, first.stroke) == (second.context, second.stroke)
                    && first.act != second.act
                {
                    found.push((first.context, first.stroke, first.act, second.act));
                }
            }
        }

        found
    }

    /// Одно сочетание в контексте и в его предке: (контекст, сочетание, действие в нём,
    /// действие предка). Работает действие контекста.
    pub(crate) fn overlaps(&self) -> Vec<(Context, Stroke, Act, Act)> {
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
    pub(crate) fn labels(&self) -> Labels {
        Labels::new(Act::ALL.iter().filter_map(|&act| {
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
pub(crate) fn strokes_in(table: &[Bound], act: Act) -> Vec<Stroke> {
    let first = table.iter().find(|bound| bound.act == act && !bound.fixed);
    let context = first.map(|bound| bound.context);

    table
        .iter()
        .filter(|bound| bound.act == act && Some(bound.context) == context)
        .map(|bound| bound.stroke)
        .collect()
}

/// Действие по id файла настроек.
pub(crate) fn act(id: &str) -> Option<Act> {
    Act::ALL.iter().copied().find(|act| act.id() == id)
}

/// Значение `key.*`: сочетания через ", " в каноническом виде; `none` - без сочетаний.
pub(crate) fn write(strokes: &[Stroke]) -> String {
    if strokes.is_empty() {
        return NONE.to_owned();
    }
    let names: Vec<String> = strokes.iter().map(|stroke| stroke.file_name()).collect();

    names.join(", ")
}

/// Разбирает значение `key.*`; ошибка - часть, которую не удалось понять. Регистр и порядок
/// модификаторов не важны.
pub(crate) fn parse(value: &str) -> Result<Vec<Stroke>, String> {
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
fn stroke(piece: &str) -> Option<Stroke> {
    let mut parts: Vec<&str> = piece.split('+').map(str::trim).collect();
    let key = KeyName::from_file_name(parts.pop()?)?;
    let mut mods = Mods::NONE;
    for part in parts {
        let (named, _) = Mods::NAMES
            .iter()
            .find(|(_, name)| name.eq_ignore_ascii_case(part))?;
        mods = mods.with(*named);
    }

    Some(Stroke::new(mods, key))
}
