//! Клавиши, какими их показывает интерфейс: действия, места, где действуют сочетания, сами
//! сочетания и их подписи. Умолчания, поиск действия по нажатию и разбор настроек - в приложении
//! (`keymap`).

use std::fmt::{self, Display, Formatter};

use crate::text;

/// Модификаторы сочетания: набор битов `CTRL`, `ALT`, `SHIFT`, `SUPER`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Mods(pub u8);

impl Mods {
    pub const NONE: Mods = Mods(0);
    pub const CTRL: Mods = Mods(1);
    pub const ALT: Mods = Mods(2);
    pub const SHIFT: Mods = Mods(4);
    pub const SUPER: Mods = Mods(8);
    /// Модификаторы в порядке записи и их имена.
    pub const NAMES: [(Mods, &str); 4] = [
        (Mods::CTRL, "Ctrl"),
        (Mods::ALT, "Alt"),
        (Mods::SHIFT, "Shift"),
        (Mods::SUPER, "Super"),
    ];

    pub const fn with(self, other: Mods) -> Mods {
        Mods(self.0 | other.0)
    }

    pub const fn has(self, other: Mods) -> bool {
        self.0 & other.0 == other.0
    }

    /// Сколько модификаторов зажато.
    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }
}

impl Display for Mods {
    /// Зажатые модификаторы с плюсом после каждого: "Ctrl+Alt+".
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        for (mods, name) in Mods::NAMES {
            if self.has(mods) {
                write!(f, "{name}+")?;
            }
        }

        Ok(())
    }
}

/// Клавиша сочетания. Буквы записаны латиницей, а прочие символы названы по месту на раскладке US.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum KeyName {
    /// Буква `b'A'..=b'Z'`.
    Letter(u8),
    Digit(u8),
    /// F1-F24.
    F(u8),
    /// Цифра цифрового блока.
    Num(u8),
    Enter,
    Tab,
    Esc,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Left,
    Right,
    Up,
    Down,
    Space,
    Comma,
    Period,
    Slash,
    Semicolon,
    Quote,
    BracketLeft,
    BracketRight,
    Backslash,
    Minus,
    Equal,
    Backquote,
    NumAdd,
    NumSubtract,
    NumMultiply,
    NumDivide,
    NumDecimal,
}

/// Клавиши, у которых есть имя: имя в файле настроек и подпись в интерфейсе.
const NAMED: [(KeyName, &str, &str); 31] = [
    (KeyName::Enter, "Enter", "Enter"),
    (KeyName::Tab, "Tab", "Tab"),
    (KeyName::Esc, "Esc", "Esc"),
    (KeyName::Backspace, "Backspace", "Backspace"),
    (KeyName::Delete, "Delete", "Delete"),
    (KeyName::Insert, "Insert", "Insert"),
    (KeyName::Home, "Home", "Home"),
    (KeyName::End, "End", "End"),
    (KeyName::PageUp, "PageUp", "PgUp"),
    (KeyName::PageDown, "PageDown", "PgDn"),
    (KeyName::Left, "Left", "←"),
    (KeyName::Right, "Right", "→"),
    (KeyName::Up, "Up", "↑"),
    (KeyName::Down, "Down", "↓"),
    (KeyName::Space, "Space", "Space"),
    (KeyName::Comma, "Comma", ","),
    (KeyName::Period, "Period", "."),
    (KeyName::Slash, "Slash", "/"),
    (KeyName::Semicolon, "Semicolon", ";"),
    (KeyName::Quote, "Quote", "'"),
    (KeyName::BracketLeft, "BracketLeft", "["),
    (KeyName::BracketRight, "BracketRight", "]"),
    (KeyName::Backslash, "Backslash", "\\"),
    (KeyName::Minus, "Minus", "-"),
    (KeyName::Equal, "Equal", "="),
    (KeyName::Backquote, "Backquote", "`"),
    (KeyName::NumAdd, "NumAdd", "Num+"),
    (KeyName::NumSubtract, "NumSubtract", "Num-"),
    (KeyName::NumMultiply, "NumMultiply", "Num*"),
    (KeyName::NumDivide, "NumDivide", "Num/"),
    (KeyName::NumDecimal, "NumDecimal", "Num."),
];

impl KeyName {
    pub fn all() -> impl Iterator<Item = KeyName> {
        let letters = (b'A'..=b'Z').map(KeyName::Letter);
        let digits = (0..10).map(KeyName::Digit);
        let functions = (1..=24).map(KeyName::F);
        let num_pad = (0..10).map(KeyName::Num);

        letters
            .chain(digits)
            .chain(functions)
            .chain(num_pad)
            .chain(NAMED.iter().map(|(key, _, _)| *key))
    }

    /// Имя в файле настроек: буква, цифра, `F5`, `Num5`, `Comma`.
    pub fn file_name(self) -> String {
        match self {
            KeyName::Letter(letter) => char::from(letter).to_string(),
            KeyName::Digit(digit) => digit.to_string(),
            KeyName::F(number) => format!("F{number}"),
            KeyName::Num(digit) => format!("Num{digit}"),
            named => Self::named(named).1.to_owned(),
        }
    }

    /// Клавиша по её имени в файле настроек или подписи в интерфейсе; регистр не важен.
    pub fn from_file_name(name: &str) -> Option<KeyName> {
        let is_named = |text: String| text.eq_ignore_ascii_case(name);

        KeyName::all().find(|key| is_named(key.file_name()) || is_named(key.to_string()))
    }

    /// Набирает ли клавиша текст, если не нажаты Ctrl, Alt и Super. Так делают буквы, цифры, прочие
    /// символы и пробел.
    pub fn types_text(self) -> bool {
        !matches!(
            self,
            KeyName::F(_)
                | KeyName::Enter
                | KeyName::Tab
                | KeyName::Esc
                | KeyName::Backspace
                | KeyName::Delete
                | KeyName::Insert
                | KeyName::Home
                | KeyName::End
                | KeyName::PageUp
                | KeyName::PageDown
                | KeyName::Left
                | KeyName::Right
                | KeyName::Up
                | KeyName::Down
        )
    }

    fn named(key: KeyName) -> (KeyName, &'static str, &'static str) {
        *NAMED.iter().find(|(named, _, _)| *named == key).unwrap()
    }
}

impl Display for KeyName {
    /// Подпись клавиши в интерфейсе: "A", "F5", "←", ",", "Num+".
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            KeyName::Letter(_) | KeyName::Digit(_) | KeyName::F(_) | KeyName::Num(_) => {
                f.write_str(&self.file_name())
            }
            named => f.write_str(Self::named(*named).2),
        }
    }
}

/// Сочетание: модификаторы и одна клавиша.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Shortcut {
    pub mods: Mods,
    pub key: KeyName,
}

impl Shortcut {
    pub const fn new(mods: Mods, key: KeyName) -> Shortcut {
        Shortcut { mods, key }
    }

    /// Запись для файла настроек, всегда в одном порядке: `Ctrl+Alt+Shift+Super+Comma`.
    pub fn file_name(self) -> String {
        format!("{}{}", self.mods, self.key.file_name())
    }
}

impl Display for Shortcut {
    /// Подпись в интерфейсе: "Ctrl+,", "Alt+Shift+←".
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        write!(f, "{}{}", self.mods, self.key)
    }
}

/// Группа действий во вкладке "Клавиши".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    General,
    Git,
    Edit,
    Text,
    Caret,
    MultiCaret,
    Code,
    Signature,
    Search,
    Tree,
    Viewer,
    Recent,
    /// Навигация и подтверждение, одинаковые во всём интерфейсе. Их нельзя перенастроить, и во
    /// вкладке они не показываются.
    Fixed,
}

impl Group {
    pub fn name(self) -> &'static str {
        text::group(self)
    }
}

/// Где действует сочетание.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Context {
    /// Перетаскивают вкладку или строку дерева.
    Drag,
    /// Открыт список дополнения.
    Completion,
    /// Открыто окошко посреди окна.
    Modal,
    /// Открыт всплывающий список, кроме дополнения.
    Menu,
    /// Показан вопрос о файле вкладки.
    Question,
    /// Предпросмотр поиска по проекту, когда фокус у его текста.
    Peek,
    /// Строка ввода.
    Prompt,
    /// Сообщение коммита.
    Message,
    /// Список под строкой ввода.
    PromptList,
    /// Всё окно.
    Global,
    /// Экран настроек.
    Settings,
    /// Стартовый экран.
    Welcome,
    /// Файл ещё открывается.
    Opening,
    /// Панель файлов.
    Tree,
    /// Список вкладки "Изменения".
    Changes,
    /// Вкладка "Сравнение".
    Comparison,
    /// Вкладка "История": набранное ищет коммит.
    History,
    /// Картинка, PDF, архив.
    Viewer,
    /// Текст вкладки.
    Editor,
    /// У текста вкладки открыта подсказка параметров, в которой есть перегрузки.
    Signature,
}

impl Context {
    /// Название места для пояснений, например "в редакторе".
    pub fn name(self) -> &'static str {
        text::context(self)
    }
}

impl fmt::Display for Context {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.name())
    }
}

macro_rules! define_actions {
    ($($act:ident $id:literal $group:ident,)*) => {
        /// Действие, которое можно вызвать сочетанием клавиш.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum KeyAction {
            $($act,)*
        }

        impl KeyAction {
            pub const ALL: &[KeyAction] = &[$(KeyAction::$act,)*];

            /// Имя в файле настроек: `key.<id>`. Менять его нельзя: по нему файл находит действие.
            pub const fn id(self) -> &'static str {
                match self {
                    $(KeyAction::$act => $id,)*
                }
            }

            pub const fn group(self) -> Group {
                match self {
                    $(KeyAction::$act => Group::$group,)*
                }
            }
        }
    };
}

define_actions!(
    SettingsOpen "settings.open" General,
    SettingsConnections "settings.connections" General,
    ErrorDetails "error.details" General,
    ProjectOpen "project.open" General,
    FileNew "file.new" General,
    FileSave "file.save" General,
    FileSaveAs "file.save_as" General,
    FindFile "find.file" General,
    FindSymbol "find.symbol" General,
    FindSymbolInFile "find.symbol_in_file" General,
    FindProject "find.project" General,
    ReplaceProject "replace.project" General,
    ViewPreview "view.preview" General,
    CodeSizeReset "view.code_size_reset" General,
    PanelFiles "panel.files" General,
    PaneLeft "pane.left" General,
    PaneRight "pane.right" General,
    PaneUp "pane.up" General,
    PaneDown "pane.down" General,
    PaneClose "pane.close" General,
    PaneMerge "pane.merge" General,
    TabsNext "tabs.next" General,
    TabsPrev "tabs.prev" General,
    TabsClose "tabs.close" General,
    TabsClosePane "tabs.close_pane" General,
    TabsCloseOthers "tabs.close_others" General,
    TabsCloseRight "tabs.close_right" General,
    TabsCloseAllPanes "tabs.close_all_panes" General,
    TabsToLeftPane "tabs.to_left_pane" General,
    TabsToRightPane "tabs.to_right_pane" General,
    TabsToUpperPane "tabs.to_upper_pane" General,
    TabsToLowerPane "tabs.to_lower_pane" General,
    TabsSplitRight "tabs.split_right" General,
    TabsSplitDown "tabs.split_down" General,
    PathCopy "path.copy" General,
    PathCopyFromRoot "path.copy_from_root" General,
    PathCopyName "path.copy_name" General,
    GitBranches "git.branches" Git,
    GitReview "git.review" Git,
    GitCloseRequest "git.close_mr" Git,
    GitRefreshRequest "git.refresh_mr" Git,
    GitRequestCommits "git.mr_commits" Git,
    GitBlame "git.blame" Git,
    GitPush "git.push" Git,
    GitUpdate "git.update" Git,
    GitChanges "git.changes" Git,
    GitCommit "git.commit" Git,
    GitStage "git.stage" Git,
    GitCommitAndPush "git.commit_and_push" Git,
    GitAmend "git.amend" Git,
    GitUndoCommit "git.undo_commit" Git,
    GitRevertFile "git.revert_file" Git,
    GitOpenFile "git.open_file" Git,
    GitFileHistory "git.file_history" Git,
    GitLinesHistory "git.lines_history" Git,
    GitMessagePrev "git.message_prev" Git,
    GitMessageNext "git.message_next" Git,
    EditCopy "edit.copy" Edit,
    EditCut "edit.cut" Edit,
    EditPaste "edit.paste" Edit,
    EditUndo "edit.undo" Edit,
    EditRedo "edit.redo" Edit,
    EditSelectAll "edit.select_all" Edit,
    EditDuplicate "edit.duplicate" Text,
    EditComment "edit.comment" Text,
    EditMoveLineUp "edit.move_line_up" Text,
    EditMoveLineDown "edit.move_line_down" Text,
    EditNewline "edit.newline" Text,
    EditIndent "edit.indent" Text,
    EditUnindent "edit.unindent" Text,
    EditBackspace "edit.backspace" Text,
    EditDelete "edit.delete" Text,
    EditDeleteWordLeft "edit.delete_word_left" Text,
    EditDeleteWordRight "edit.delete_word_right" Text,
    CaretLeft "caret.left" Caret,
    CaretRight "caret.right" Caret,
    CaretUp "caret.up" Caret,
    CaretDown "caret.down" Caret,
    CaretWordLeft "caret.word_left" Caret,
    CaretWordRight "caret.word_right" Caret,
    CaretLineStart "caret.line_start" Caret,
    CaretLineEnd "caret.line_end" Caret,
    CaretFileStart "caret.file_start" Caret,
    CaretFileEnd "caret.file_end" Caret,
    CaretPageUp "caret.page_up" Caret,
    CaretPageDown "caret.page_down" Caret,
    CaretLeftSelect "caret.left_select" Caret,
    CaretRightSelect "caret.right_select" Caret,
    CaretUpSelect "caret.up_select" Caret,
    CaretDownSelect "caret.down_select" Caret,
    CaretWordLeftSelect "caret.word_left_select" Caret,
    CaretWordRightSelect "caret.word_right_select" Caret,
    CaretLineStartSelect "caret.line_start_select" Caret,
    CaretLineEndSelect "caret.line_end_select" Caret,
    CaretFileStartSelect "caret.file_start_select" Caret,
    CaretFileEndSelect "caret.file_end_select" Caret,
    CaretPageUpSelect "caret.page_up_select" Caret,
    CaretPageDownSelect "caret.page_down_select" Caret,
    CaretSelectNext "caret.select_next" MultiCaret,
    CaretDropLast "caret.drop_last" MultiCaret,
    CaretSelectEvery "caret.select_every" MultiCaret,
    CaretAddAbove "caret.add_above" MultiCaret,
    CaretAddBelow "caret.add_below" MultiCaret,
    CaretSingle "caret.single" MultiCaret,
    CodeDefinition "code.definition" Code,
    CodeImplementation "code.implementation" Code,
    CodeUsages "code.usages" Code,
    CodeRename "code.rename" Code,
    CodeFormat "code.format" Code,
    CodeSignature "code.signature" Code,
    CodeFixes "code.fixes" Code,
    CodeNextChange "code.next_change" Code,
    CodePrevChange "code.prev_change" Code,
    NavBack "nav.back" Code,
    NavForward "nav.forward" Code,
    DocsRaw "docs.raw" Code,
    DocsRendered "docs.rendered" Code,
    ViewWrap "view.wrap" Code,
    SignaturePrev "signature.prev" Signature,
    SignatureNext "signature.next" Signature,
    FindInFile "find.in_file" Search,
    ReplaceInFile "replace.in_file" Search,
    FindNext "find.next" Search,
    FindPrev "find.prev" Search,
    FindCase "find.case" Search,
    FindWord "find.word" Search,
    FindRegex "find.regex" Search,
    FindDirectory "find.directory" Search,
    FindMask "find.mask" Search,
    FindNextFile "find.next_file" Search,
    FindPrevFile "find.prev_file" Search,
    FindOpen "find.open" Search,
    FindSelectFound "find.select_found" Search,
    ListOpenAside "list.open_aside" Search,
    TreeNewFile "tree.new_file" Tree,
    TreeNewFolder "tree.new_folder" Tree,
    TreeRename "tree.rename" Tree,
    TreeDelete "tree.delete" Tree,
    ViewZoomIn "view.zoom_in" Viewer,
    ViewZoomOut "view.zoom_out" Viewer,
    ViewZoomToggle "view.zoom_toggle" Viewer,
    ArchiveUnpack "archive.unpack" Viewer,
    RecentForget "recent.forget" Recent,
    CommonCancel "common.cancel" Fixed,
    ListUp "list.up" Fixed,
    ListDown "list.down" Fixed,
    ListPageUp "list.page_up" Fixed,
    ListPageDown "list.page_down" Fixed,
    ListFirst "list.first" Fixed,
    ListLast "list.last" Fixed,
    ListAccept "list.accept" Fixed,
    ListExtendUp "list.extend_up" Fixed,
    ListExtendDown "list.extend_down" Fixed,
    TreeCollapse "tree.collapse" Fixed,
    TreeExpand "tree.expand" Fixed,
    FocusNext "focus.next" Fixed,
    FocusPrev "focus.prev" Fixed,
    ChoicePrev "choice.prev" Fixed,
    ChoiceNext "choice.next" Fixed,
    ButtonPress "button.press" Fixed,
    CompletionInsert "completion.insert" Fixed,
    UsagesFilter "usages.filter" Fixed,
);

impl KeyAction {
    /// Имя действия в интерфейсе.
    pub fn name(self) -> &'static str {
        text::act(self)
    }
}

impl fmt::Display for KeyAction {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Подписи первых сочетаний действий. Если у действия нет сочетания, подпись пустая.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShortcutLabels(Vec<String>);

impl ShortcutLabels {
    pub const NONE: ShortcutLabels = ShortcutLabels(Vec::new());

    /// Собирает подписи из пар "действие - его первое сочетание".
    pub fn new(first_shortcuts: impl IntoIterator<Item = (KeyAction, Shortcut)>) -> ShortcutLabels {
        let mut labels = vec![String::new(); KeyAction::ALL.len()];
        for (action, shortcut) in first_shortcuts {
            labels[action as usize] = shortcut.to_string();
        }

        ShortcutLabels(labels)
    }

    /// Подпись сочетания действия; пустая, если сочетания нет.
    pub fn get(&self, action: KeyAction) -> &str {
        self.0.get(action as usize).map_or("", String::as_str)
    }
}
