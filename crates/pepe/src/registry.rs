//! Списки всего, из чего собран редактор: компоненты, службы, события, типы видов и области, а ещё
//! обработчики действий по умолчанию. Новая запись - одна строка.

use std::path::PathBuf;

use pepe_lib::{
    editor::{
        split_tree::{PaneId, Side},
        tabs::{PathForm, TabsToClose},
    },
    lsp::LocationKind,
    lsp::SignatureTrigger,
};

pub(crate) use crate::config::view::{CodeFontSetting, Keymap, Style, UiLanguageSetting};
use crate::{
    changes::msg::{ChangesMsg, LastCommitPurpose},
    config::msg::ConfigMsg,
    diffs::msg::{DiffsMsg, HistoryOf, HistoryRequest},
    exec::{
        AfterExit, Msg, ViewReader,
        input::{Action, HitSpot, KeyAction},
        view::{AreaKey, FileQuestionId, OpenCause, Point},
    },
    files::msg::FilesMsg,
    formatting::msg::FormattingMsg,
    hints::msg::HintsMsg,
    history::msg::HistoryMsg,
    nav::msg::NavMsg,
    panes::msg::PanesMsg,
    preview::msg::PreviewMsg,
    search::msg::{GrepStart, SearchMsg},
    session::msg::SessionMsg,
    settings_screen::msg::SettingsScreenMsg,
    symbol_rename::msg::SymbolRenameMsg,
    texts::{
        msg::TextsMsg,
        view::{Text, TextView},
    },
    unsaved_changes::msg::UnsavedChangesMsg,
    vcs::msg::PanelView,
    vcs::msg::VcsMsg,
};

/// Компоненты: имя, поле в `Components`, тип.
macro_rules! components {
    ($callback:ident) => {
        $callback! {
            Config: config = crate::config::Config;
            Layout: layout = crate::layout::Layout;
            Panes: panes = crate::panes::Panes;
            Texts: texts = crate::texts::Texts;
            History: history = crate::history::History;
            Disk: disk = crate::disk::Disk;
            Files: files = crate::files::Files;
            FileOps: file_ops = crate::file_ops::FileOps;
            Preview: preview = crate::preview::Preview;
            Highlighting: highlighting = crate::highlighting::Highlighting;
            Servers: servers = crate::servers::Servers;
            Diag: diag = crate::diag::Diag;
            Requirements: requirements = crate::requirements::Requirements;
            Hints: hints = crate::hints::Hints;
            FileOutline: file_outline = crate::file_outline::FileOutline;
            Completion: completion = crate::completion::Completion;
            Nav: nav = crate::nav::Nav;
            SymbolRename: symbol_rename = crate::symbol_rename::SymbolRename;
            Search: search = crate::search::Search;
            Popup: popup = crate::popup::Popup;
            SettingsScreen: settings_screen = crate::settings_screen::SettingsScreen;
            Status: status = crate::status::Status;
            UnsavedChanges: unsaved_changes = crate::unsaved_changes::UnsavedChanges;
            Viewers: viewers = crate::viewers::Viewers;
            Vcs: vcs = crate::vcs::Vcs;
            Changes: changes = crate::changes::Changes;
            Diffs: diffs = crate::diffs::Diffs;
            Session: session = crate::session::Session;
            ClaudeChats: claude_chats = crate::claude_chats::ClaudeChats;
            Updates: updates = crate::updates::Updates;
            Formatting: formatting = crate::formatting::Formatting;
            #[cfg(test)] EchoProbe: echo_probe = crate::scenarios::probes::EchoProbe;
            #[cfg(test)] ObserverProbe: observer_probe = crate::scenarios::probes::ObserverProbe;
        }
    };
}
pub(crate) use components;

/// Компоненты, которые отвечают на вопросы.
macro_rules! services {
    ($callback:ident) => {
        $callback! {
            Highlighting = crate::highlighting::Highlighting;
            Servers = crate::servers::Servers;
            Popup = crate::popup::Popup;
            Requirements = crate::requirements::Requirements;
            Disk = crate::disk::Disk;
            UnsavedChanges = crate::unsaved_changes::UnsavedChanges;
            Vcs = crate::vcs::Vcs;
        }
    };
}
pub(crate) use services;

/// События компонентов.
macro_rules! events {
    ($callback:ident) => {
        $callback! {
            Texts = crate::texts::msg::TextsEvent;
            Panes = crate::panes::msg::PanesEvent;
            Disk = crate::disk::msg::DiskEvent;
            FileOps = crate::file_ops::msg::FileOpsEvent;
            Highlighting = crate::highlighting::msg::HighlightingEvent;
        }
    };
}
pub(crate) use events;

/// Типы видов: имя, поле в `Published`, тип.
macro_rules! view_types {
    ($callback:ident) => {
        $callback! {
            Window: window = crate::exec::view::Window;
            Project: project = crate::exec::view::Project;
            RunningVersion: running_version = crate::exec::view::RunningVersion;
            Stack: stack = crate::exec::view::Stack;
            Area: area = crate::exec::view::Area;
            Place: place = crate::exec::view::Place;
            FileQuestion: file_question = crate::exec::view::FileQuestion;
            PointerTarget: pointer_target = crate::exec::view::PointerTarget;
            Tooltip: tooltip = crate::exec::view::Tooltip;
            HeldModifiers: held_modifiers = crate::exec::view::HeldModifiers;
            Keymap: keymap = crate::config::view::Keymap;
            Style: style = crate::config::view::Style;
            UiLanguageSetting: ui_language_setting = crate::config::view::UiLanguageSetting;
            CodeFontSetting: code_font_setting = crate::config::view::CodeFontSetting;
            WrapSetting: wrap_setting = crate::config::view::WrapSetting;
            IndentationSetting: indentation_setting = crate::config::view::IndentationSetting;
            FormatSettings: format_settings = crate::config::view::FormatSettings;
            ChangedFoldersSetting: changed_folders_setting = crate::config::view::ChangedFoldersSetting;
            InlaySetting: inlay_setting = crate::config::view::InlaySetting;
            InvisiblesSetting: invisibles_setting = crate::config::view::InvisiblesSetting;
            CurrentSettings: current_settings = crate::config::view::CurrentSettings;
            FilesPanelWidth: files_panel_width = crate::layout::view::FilesPanelWidth;
            WindowLayout: window_layout = crate::layout::view::WindowLayout;
            Favicon: favicon = crate::layout::view::Favicon;
            TitleIcon: title_icon = crate::layout::view::TitleIcon;
            ToolCommands: tool_commands = crate::config::view::ToolCommands;
            CheckSettings: check_settings = crate::config::view::CheckSettings;
            Languages: languages = crate::config::view::Languages;
            ShownFiles: shown_files = crate::panes::view::ShownFiles;
            Tabs: tabs = crate::panes::view::Tabs;
            PaneRects: pane_rects = crate::panes::view::PaneRects;
            SplitLayout: split_layout = crate::panes::view::SplitLayout;
            DropPreview: drop_preview = crate::panes::view::DropPreview;
            Text: text = crate::texts::view::Text;
            Viewport: viewport = crate::texts::view::Viewport;
            Caret: caret = crate::texts::view::Caret;
            Journal: journal = crate::texts::view::Journal;
            HoveredChar: hovered_char = crate::texts::view::HoveredChar;
            TextViewState: text_view_state = crate::texts::view::TextViewState;
            ClosedFileState: closed_file_state = crate::session::view::ClosedFileState;
            RecentProjects: recent_projects = crate::session::view::RecentProjects;
            Decorations: decorations = crate::texts::view::Decorations;
            PendingWrite: pending_write = crate::disk::view::PendingWrite;
            Problems: problems = crate::servers::view::Problems;
            Outline: outline = crate::servers::view::Outline;
            ParsedTree: parsed_tree = crate::highlighting::view::ParsedTree;
            FileSymbols: file_symbols = crate::file_outline::view::FileSymbols;
            CheckProblems: check_problems = crate::diag::view::CheckProblems;
            HoveredProblem: hovered_problem = crate::diag::view::HoveredProblem;
            PanelList: panel_list = crate::files::view::PanelList;
            PanelTab: panel_tab = crate::files::view::PanelTab;
            ExpandedFolders: expanded_folders = crate::files::view::ExpandedFolders;
            FileTree: file_tree = crate::files::view::FileTree;
            NameFieldRect: name_field_rect = crate::files::view::NameFieldRect;
            FileDecorations: file_decorations = crate::files::view::FileDecorations;
            NameField: name_field = crate::file_ops::view::NameField;
            FileClipboard: file_clipboard = crate::file_ops::view::FileClipboard;
            Hover: hover = crate::hints::view::Hover;
            CompletionList: completion_list = crate::completion::view::CompletionList;
            LineGaps: line_gaps = crate::texts::view::LineGaps;
            InlayHints: inlay_hints = crate::hints::view::InlayHints;
            SignatureHint: signature_hint = crate::hints::view::SignatureHint;
            Breadcrumbs: breadcrumbs = crate::hints::view::Breadcrumbs;
            Prompt: prompt = crate::search::view::Prompt;
            RecentScopes: recent_scopes = crate::search::view::RecentScopes;
            Dialog: dialog = crate::popup::view::Dialog;
            OpenMenu: open_menu = crate::popup::view::OpenMenu;
            WorkIndicators: work_indicators = crate::exec::view::WorkIndicators;
            Activity: activity = crate::exec::view::Activity;
            ExitPending: exit_pending = crate::unsaved_changes::view::ExitPending;
            LanguageServer: language_server = crate::servers::view::LanguageServer;
            ServerActivity: server_activity = crate::servers::view::ServerActivity;
            Environment: environment = crate::requirements::view::Environment;
            Notice: notice = crate::status::view::Notice;
            ViewerContent: viewer_content = crate::viewers::view::ViewerContent;
            BranchLabel: branch_label = crate::vcs::view::BranchLabel;
            BlameColumn: blame_column = crate::vcs::view::BlameColumn;
            OpenedRequest: opened_request = crate::vcs::view::OpenedRequest;
            Repository: repository = crate::vcs::view::Repository;
            LfsPointers: lfs_pointers = crate::vcs::view::LfsPointers;
            LfsPull: lfs_pull = crate::vcs::view::LfsPull;
            ChangedFiles: changed_files = crate::changes::view::ChangedFiles;
            FilesSincePoint: files_since_point = crate::changes::view::FilesSincePoint;
            InlineHeader: inline_header = crate::changes::view::InlineHeader;
            ComparedCommit: compared_commit = crate::vcs::view::ComparedCommit;
            PreviewPane: preview_pane = crate::preview::view::PreviewPane;
            PreviewState: preview_state = crate::preview::view::PreviewState;
            PreviewSelection: preview_selection = crate::preview::view::PreviewSelection;
            SettingsState: settings_state = crate::settings_screen::view::SettingsState;
            SettingsWindow: settings_window = crate::settings_screen::view::SettingsWindow;
            SettingsKeys: settings_keys = crate::settings_screen::view::SettingsKeys;
            PermissionRequest: permission_request = crate::claude_chats::view::PermissionRequest;
            UpdateStatus: update_status = crate::updates::view::UpdateStatus;
            UpdateNotice: update_notice = crate::updates::view::UpdateNotice;
            NewReleases: new_releases = crate::updates::view::NewReleases;
            #[cfg(test)] ActionCount: action_count = crate::scenarios::probes::ActionCount;
            #[cfg(test)] ObserverLog: observer_log = crate::scenarios::probes::ObserverLog;
            #[cfg(test)] TextPresence: text_presence = crate::scenarios::probes::TextPresence;
        }
    };
}
pub(crate) use view_types;

/// Какая это область у своего компонента.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AreaId {
    Root,
    WindowBackground,
    /// Граница окна, за которую меняют его размер.
    ResizeBorder,
    PaneCorners,
    Editor,
    /// Полоса вкладок панели.
    TabBar(PaneId),
    /// То, что перетаскивают, рядом с указателем: вкладка или строки дерева.
    DragPreview,
    Text(PathBuf),
    InputLine,
    Settings,
    /// Поле экрана настроек: поиск вкладки "Клавиши", узел GitLab.
    SettingsField,
    /// Список под полем строки параметров поиска по проекту.
    ScopeList,
    /// Затемнение под окошком поиска по проекту.
    Backdrop,
    Modal,
    Menu,
    Completion,
    FileQuestion(FileQuestionId),
    InfoPopup,
    /// Окошко "Открыть MR".
    Requests,
    /// Шапка сравнения над текстом файла запроса на слияние.
    DiffHeader(PathBuf),
    Signature,
    Tooltip,
    /// Плашка обновления редактора.
    UpdateCard,
    /// Уведомления в углу окна: git и форматирования.
    Toasts,
    /// Окошко с выводом git.
    GitOutput,
    /// Экран вместо текста, пока файл открывается: клавиши правки не действуют.
    Opening,
    Status,
    FilesPanel,
    /// Дерево в панели файлов.
    Tree,
    /// Список, который компонент показывает на месте дерева.
    PanelList,
    CollapsedPanel,
    /// Поле имени: файла в строке дерева или символа в тексте.
    NameField,
    /// Окно с местами, которые затронет переименование символа.
    RenamePreview,
    /// Просмотр вкладки не с текстом.
    Viewer(PathBuf),
    /// Окно "Слияние".
    Merge,
    /// Окошко у кнопки коммита о сдвиге подмодуля в индексе.
    CommitGuard,
    /// Окошко изменения у полосы git.
    ChangeCard,
    /// Колонка авторов строк слева от текста.
    Blame(PathBuf),
    Preview(PathBuf),
    /// Полоса хлебных крошек под текстом.
    Breadcrumbs(PathBuf),
    Welcome,
}

/// Значок работы в строке статуса. Его показывает своя работа (`Query::indicator`) или вид
/// `Activity` о чужом процессе.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkIndicator {
    Opening,
    Listing,
    Saving,
    Formatting,
    ChoosingFolder,
    ChoosingFile,
    Searching,
    ReadingChats,
    Replacing,
    SavingSettings,
    Chatting,
    LoadingBranches,
    PreparingReview,
    SwitchingBranch,
    Pushing,
    Fetching,
    Merging,
    Committing,
    PullingLfs,
    Connecting,
    QueryingServer,
    InstallingServer,
    ScanningProject,
    IndexingUsages,
    ReadingVideoFrame,
    Moving,
    Copying,
    CheckingEnvironment,
    Installing,
}

/// Значки, которых ещё никто не показывает, и номер задачи, с которой это появится.
#[cfg(test)]
pub(crate) const UNUSED_INDICATORS: &[(u8, &[WorkIndicator])] = &[];

/// Тексты с несохранёнными правками.
pub(crate) fn edited<'a>(views: &ViewReader<'a>) -> impl Iterator<Item = &'a TextView> {
    let views = *views;
    let texts = views
        .ids::<Text>()
        .filter_map(move |path| views.read::<Text>(path));

    texts.filter(|text| text.is_dirty)
}

/// Сообщение о переходе: от значка реализаций у строки - к его целям, иначе - по действию.
fn navigation_msg(key: KeyAction, spot: HitSpot, area: AreaKey) -> Option<Msg> {
    Some(match (key, spot, area.area) {
        (_, HitSpot::ImplementationIcon(line), AreaId::Text(path)) => {
            NavMsg::MethodIconPressed { path, line }.into()
        }
        (KeyAction::CodeImplementation, ..) => {
            NavMsg::FindLocations(LocationKind::Implementation, None).into()
        }
        (KeyAction::CodeUsages, ..) => NavMsg::FindLocations(LocationKind::References, None).into(),
        _ => NavMsg::GoTo.into(),
    })
}

/// Обработчик по умолчанию для действия, вызванного нажатием в точке `point` окна. Точка нужна
/// только меню проекта: оно открывается под ней.
pub(crate) fn default_handler_at(
    action: Action,
    spot: HitSpot,
    point: Point,
    area: AreaKey,
) -> Option<Msg> {
    match action {
        Action::MainMenu => {
            let origin = OpenCause { action, spot };

            Some(
                SessionMsg::Menu {
                    origin,
                    at: Some(point),
                }
                .into(),
            )
        }
        action => default_handler(action, spot, area),
    }
}

/// Сообщение компоненту, который берёт действие по умолчанию; `area` - откуда действие пришло.
/// `None` - такого компонента нет: действие берут только области.
pub(crate) fn default_handler(action: Action, spot: HitSpot, area: AreaKey) -> Option<Msg> {
    if let Action::Key(
        key_action @ (KeyAction::CodeDefinition
        | KeyAction::CodeImplementation
        | KeyAction::CodeUsages),
    ) = action
    {
        return navigation_msg(key_action, spot, area);
    }
    let cause = OpenCause { action, spot };
    let key_action = match action {
        Action::Quit => return Some(UnsavedChangesMsg::Quit(AfterExit::Quit).into()),
        Action::MainMenu => {
            return Some(
                SessionMsg::Menu {
                    origin: cause,
                    at: None,
                }
                .into(),
            );
        }
        Action::Menu => return None,
        Action::Key(key_action) => key_action,
    };
    let close_tabs = |action| PanesMsg::Close(action).into();
    let copy_path = |form| PanesMsg::CopyPath(form).into();

    Some(match key_action {
        KeyAction::FileNew => TextsMsg::New { folder: None }.into(),
        KeyAction::FileSave => PanesMsg::SaveShown.into(),
        KeyAction::FileSaveAs => PanesMsg::SaveShownAs.into(),
        KeyAction::CodeRename => SymbolRenameMsg::Start.into(),
        KeyAction::CodeFormat => FormattingMsg::Format.into(),
        KeyAction::CodeSignature => HintsMsg::Signature(SignatureTrigger::Manual).into(),
        KeyAction::DocsRaw => HintsMsg::Docs { is_raw: true }.into(),
        KeyAction::DocsRendered => HintsMsg::Docs { is_raw: false }.into(),
        KeyAction::ProjectOpen => SessionMsg::Choose.into(),
        KeyAction::TabsClose => close_tabs(TabsToClose::This),
        KeyAction::TabsCloseOthers => close_tabs(TabsToClose::Others),
        KeyAction::TabsCloseRight => close_tabs(TabsToClose::Right),
        KeyAction::TabsClosePane => close_tabs(TabsToClose::All),
        KeyAction::TabsCloseAllPanes => close_tabs(TabsToClose::AllPanes),
        KeyAction::PaneClose => close_tabs(TabsToClose::Pane),
        KeyAction::PaneMerge => PanesMsg::Merge.into(),
        KeyAction::TabsToLeftPane => PanesMsg::MoveTab(Side::Left).into(),
        KeyAction::TabsToRightPane => PanesMsg::MoveTab(Side::Right).into(),
        KeyAction::TabsToUpperPane => PanesMsg::MoveTab(Side::Top).into(),
        KeyAction::TabsToLowerPane => PanesMsg::MoveTab(Side::Bottom).into(),
        KeyAction::TabsSplitRight => PanesMsg::SplitPane(Side::Right).into(),
        KeyAction::TabsSplitDown => PanesMsg::SplitPane(Side::Bottom).into(),
        KeyAction::PathCopy => copy_path(PathForm::Full),
        KeyAction::PathCopyFromRoot => copy_path(PathForm::FromRoot),
        KeyAction::PathCopyName => copy_path(PathForm::Name),
        KeyAction::PanelFiles => FilesMsg::TogglePanelFocus.into(),
        KeyAction::NavBack => HistoryMsg::Step { back: true }.into(),
        KeyAction::NavForward => HistoryMsg::Step { back: false }.into(),
        KeyAction::CommonCancel => SearchMsg::Cancel.into(),
        KeyAction::FindNext => SearchMsg::Step { back: false }.into(),
        KeyAction::FindPrev => SearchMsg::Step { back: true }.into(),
        KeyAction::FindInFile | KeyAction::ReplaceInFile => {
            let replace = key_action == KeyAction::ReplaceInFile;

            SearchMsg::Find { cause, replace }.into()
        }
        KeyAction::FindProject | KeyAction::ReplaceProject => {
            let replace = key_action == KeyAction::ReplaceProject;

            SearchMsg::Grep {
                cause,
                replace,
                start: GrepStart::Remembered,
            }
            .into()
        }
        KeyAction::FindFile => SearchMsg::File(cause).into(),
        KeyAction::FindSymbolInFile => SearchMsg::FileSymbol(cause).into(),
        KeyAction::FindSymbol => SearchMsg::Symbol(cause).into(),
        KeyAction::PaneLeft => PanesMsg::FocusNeighbour(Side::Left).into(),
        KeyAction::PaneRight => PanesMsg::FocusNeighbour(Side::Right).into(),
        KeyAction::PaneUp => PanesMsg::FocusNeighbour(Side::Top).into(),
        KeyAction::PaneDown => PanesMsg::FocusNeighbour(Side::Bottom).into(),
        KeyAction::TabsNext => PanesMsg::Cycle(1).into(),
        KeyAction::TabsPrev => PanesMsg::Cycle(-1).into(),
        KeyAction::ViewWrap => TextsMsg::Wrap.into(),
        KeyAction::CodeSizeReset => ConfigMsg::CodeSize { step: None }.into(),
        KeyAction::GitBlame => VcsMsg::Blame.into(),
        KeyAction::GitFileHistory => DiffsMsg::ShowHistory(HistoryRequest {
            path: None,
            of: HistoryOf::File,
        })
        .into(),
        KeyAction::GitLinesHistory => DiffsMsg::ShowHistory(HistoryRequest {
            path: None,
            of: HistoryOf::Selection,
        })
        .into(),
        KeyAction::GitPush => VcsMsg::Push.into(),
        KeyAction::GitUpdate => VcsMsg::Update.into(),
        KeyAction::GitChanges => ChangesMsg::Toggle.into(),
        KeyAction::GitCommitAndPush => ChangesMsg::CommitAndPush.into(),
        KeyAction::GitAmend => ChangesMsg::AskLastCommit(LastCommitPurpose::Amend).into(),
        KeyAction::GitUndoCommit => ChangesMsg::AskLastCommit(LastCommitPurpose::Undo).into(),
        KeyAction::GitReview => VcsMsg::OpenRequests.into(),
        KeyAction::GitCloseRequest => VcsMsg::CloseRequest.into(),
        KeyAction::GitRequestCommits => VcsMsg::ShowRequest(PanelView::Commits).into(),
        KeyAction::GitBranches => VcsMsg::OpenBranches(cause).into(),
        KeyAction::CodeNextChange => ChangesMsg::Jump(1).into(),
        KeyAction::CodePrevChange => ChangesMsg::Jump(-1).into(),
        KeyAction::ViewPreview => PreviewMsg::Toggle.into(),
        KeyAction::SettingsOpen | KeyAction::SettingsConnections => {
            let connections = key_action == KeyAction::SettingsConnections;

            SettingsScreenMsg::Toggle { connections }.into()
        }
        _ => return None,
    })
}
