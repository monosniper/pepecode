//! Умолчания раскладки: сочетания каждого действия по контекстам.
//! Id действий (`Act::id`) не меняются: по ним файл настроек находит действие.

use pepe_ui::keys::{
    Act::{self, *},
    Context::{self, *},
    KeyName::{self, *},
    Mods, Stroke,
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
    Completion, Menu, PromptList, Settings, Welcome, Tree, Viewer,
];
/// Списки с первой и последней строкой и выбором.
const PICKS: &[Context] = &[Menu, Welcome, Tree, Viewer];
const BUTTONS: &[Context] = &[Modal, Question];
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
    row(EditCopy, EDIT, &[c(l(b'C'))]),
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
    row(NavBack, E, &[a(Left)]),
    row(NavForward, E, &[a(Right)]),
    row(DocsRaw, E, &[]),
    row(DocsRendered, E, &[]),
    row(ViewWrap, E, &[a(l(b'Z'))]),
    row(SignaturePrev, &[Signature], &[k(Up)]),
    row(SignatureNext, &[Signature], &[k(Down)]),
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
        &[Menu, Modal, Prompt, PromptList, Welcome, Tree],
        &[k(Enter)],
    ),
    fixed(CompletionInsert, &[Completion], &[k(Tab), k(Enter)]),
    fixed(ListExtendUp, &[Tree], &[s(Up)]),
    fixed(ListExtendDown, &[Tree], &[s(Down)]),
    fixed(TreeCollapse, &[Tree], &[k(Left)]),
    fixed(TreeExpand, &[Tree], &[k(Right)]),
    fixed(FocusNext, BUTTONS, &[k(Tab), k(Right)]),
    fixed(FocusPrev, BUTTONS, &[s(Tab), k(Left)]),
    fixed(ButtonPress, BUTTONS, &[k(Space)]),
    fixed(FocusNext, &[Settings, Prompt], &[k(Tab)]),
    fixed(FocusPrev, &[Settings], &[s(Tab)]),
    fixed(ChoicePrev, &[Settings], &[k(Left)]),
    fixed(ChoiceNext, &[Settings], &[k(Right), k(Enter), k(Space)]),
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
    fixed(EditBackspace, P, &[k(Backspace)]),
    fixed(EditDelete, P, &[k(Delete)]),
    fixed(EditDeleteWordLeft, P, &[c(Backspace)]),
    fixed(EditDeleteWordRight, P, &[c(Delete)]),
    fixed(EditCopy, P, &[c(l(b'C'))]),
    fixed(EditCut, P, &[c(l(b'X'))]),
    fixed(EditPaste, P, &[c(l(b'V'))]),
    fixed(EditUndo, P, &[c(l(b'Z'))]),
    fixed(EditRedo, P, &[cs(l(b'Z')), c(l(b'Y'))]),
    fixed(EditSelectAll, P, &[c(l(b'A'))]),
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
