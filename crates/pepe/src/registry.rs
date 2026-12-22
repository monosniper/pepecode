//! Единственное место списков: компоненты, службы, события, роды видов, виды областей,
//! обработчики действий по умолчанию. Запись - одна строка.

use std::path::PathBuf;

use pepe_core::Snapshot;
use pepe_lib::{
    editor::tabs::{PathForm, TabsToClose},
    lsp::LocationKind,
    lsp::SignatureTrigger,
};

pub(crate) use crate::config::view::{Keymap, Style};
use crate::{
    config::msg::ConfigMsg,
    exec::{
        Msg, ViewReader,
        input::{Action, HitSpot, KeyAction},
        view::{AreaKey, FileQuestionId, OpenCause, Point},
    },
    files::msg::FilesMsg,
    hints::msg::HintsMsg,
    history::msg::HistoryMsg,
    nav::msg::NavMsg,
    panes::msg::PanesMsg,
    preview::msg::PreviewMsg,
    search::msg::SearchMsg,
    session::msg::SessionMsg,
    settings_screen::msg::SettingsScreenMsg,
    texts::{msg::TextsMsg, view::Text},
    unsaved_changes::msg::UnsavedChangesMsg,
    vcs::msg::VcsMsg,
};

/// Компоненты: имя, поле исполнителя, тип.
macro_rules! components {
    ($into:ident) => {
        $into! {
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
            Completion: completion = crate::completion::Completion;
            Nav: nav = crate::nav::Nav;
            Search: search = crate::search::Search;
            Popup: popup = crate::popup::Popup;
            SettingsScreen: settings_screen = crate::settings_screen::SettingsScreen;
            Status: status = crate::status::Status;
            UnsavedChanges: unsaved_changes = crate::unsaved_changes::UnsavedChanges;
            Viewers: viewers = crate::viewers::Viewers;
            Vcs: vcs = crate::vcs::Vcs;
            Session: session = crate::session::Session;
            ClaudeChats: claude_chats = crate::claude_chats::ClaudeChats;
            #[cfg(test)] EchoProbe: echo_probe = crate::scenarios::probes::EchoProbe;
            #[cfg(test)] ObserverProbe: observer_probe = crate::scenarios::probes::ObserverProbe;
        }
    };
}
pub(crate) use components;

/// Службы: кто отвечает на вопросы.
macro_rules! services {
    ($into:ident) => {
        $into! {
            Highlighting = crate::highlighting::Highlighting;
            Servers = crate::servers::Servers;
            Popup = crate::popup::Popup;
            Requirements = crate::requirements::Requirements;
            Disk = crate::disk::Disk;
            UnsavedChanges = crate::unsaved_changes::UnsavedChanges;
        }
    };
}
pub(crate) use services;

/// События владельцев.
macro_rules! events {
    ($into:ident) => {
        $into! {
            Texts = crate::texts::msg::TextsEvent;
            Panes = crate::panes::msg::PanesEvent;
            Disk = crate::disk::msg::DiskEvent;
            FileOps = crate::file_ops::msg::FileOpsEvent;
            Highlighting = crate::highlighting::msg::HighlightingEvent;
        }
    };
}
pub(crate) use events;

/// Роды видов: имя, поле опубликованного, тип рода.
macro_rules! view_types {
    ($into:ident) => {
        $into! {
            Window: window = crate::exec::view::Window;
            Project: project = crate::exec::view::Project;
            Stack: stack = crate::exec::view::Stack;
            Area: area = crate::exec::view::Area;
            Place: place = crate::exec::view::Place;
            FileQuestion: file_question = crate::exec::view::FileQuestion;
            PointerTarget: pointer_target = crate::exec::view::PointerTarget;
            Tooltip: tooltip = crate::exec::view::Tooltip;
            HeldModifiers: held_modifiers = crate::exec::view::HeldModifiers;
            Keymap: keymap = crate::config::view::Keymap;
            Style: style = crate::config::view::Style;
            WrapSetting: wrap_setting = crate::config::view::WrapSetting;
            ChangedFoldersSetting: changed_folders_setting = crate::config::view::ChangedFoldersSetting;
            InlaySetting: inlay_setting = crate::config::view::InlaySetting;
            CurrentSettings: current_settings = crate::config::view::CurrentSettings;
            Split: split = crate::layout::view::Split;
            WindowLayout: window_layout = crate::layout::view::WindowLayout;
            Favicon: favicon = crate::layout::view::Favicon;
            ToolCommands: tool_commands = crate::config::view::ToolCommands;
            CheckSettings: check_settings = crate::config::view::CheckSettings;
            Languages: languages = crate::config::view::Languages;
            ShownFiles: shown_files = crate::panes::view::ShownFiles;
            Tabs: tabs = crate::panes::view::Tabs;
            PaneRects: pane_rects = crate::panes::view::PaneRects;
            NewPanePreview: new_pane_preview = crate::panes::view::NewPanePreview;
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
            InlayHints: inlay_hints = crate::hints::view::InlayHints;
            SignatureHint: signature_hint = crate::hints::view::SignatureHint;
            Breadcrumbs: breadcrumbs = crate::hints::view::Breadcrumbs;
            Prompt: prompt = crate::search::view::Prompt;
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
            StatusInput: status_input = crate::status::view::StatusInput;
            BranchLabel: branch_label = crate::vcs::view::BranchLabel;
            BlameColumn: blame_column = crate::vcs::view::BlameColumn;
            ReviewStep: review_step = crate::vcs::view::ReviewStep;
            PreviewPane: preview_pane = crate::preview::view::PreviewPane;
            PreviewState: preview_state = crate::preview::view::PreviewState;
            PreviewSelection: preview_selection = crate::preview::view::PreviewSelection;
            SettingsState: settings_state = crate::settings_screen::view::SettingsState;
            SettingsOffset: settings_offset = crate::settings_screen::view::SettingsOffset;
            PermissionRequest: permission_request = crate::claude_chats::view::PermissionRequest;
            #[cfg(test)] ActionCount: action_count = crate::scenarios::probes::ActionCount;
            #[cfg(test)] ObserverLog: observer_log = crate::scenarios::probes::ObserverLog;
            #[cfg(test)] TextPresence: text_presence = crate::scenarios::probes::TextPresence;
        }
    };
}
pub(crate) use view_types;

/// Область у своего владельца.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AreaId {
    Root,
    WindowBackground,
    /// Граница окна, за которую меняют его размер.
    ResizeBorder,
    /// Скруглённые углы панелей.
    PaneCorners,
    Editor,
    /// Полоса вкладок левой или правой панели.
    TabBar {
        right: bool,
    },
    /// Перетаскиваемое под указателем: вкладка, строки дерева.
    DragPreview,
    Text(PathBuf),
    InputLine,
    /// Экран настроек.
    Settings,
    /// Поле экрана настроек: поиск вкладки "Клавиши", узел GitLab.
    SettingsField,
    /// Затемнение под окошком поиска по проекту.
    Backdrop,
    Modal,
    Menu,
    /// Список дополнения.
    Completion,
    /// Окошко вопроса о файле.
    FileQuestion(FileQuestionId),
    InfoPopup,
    /// Подсказка параметров у курсора.
    Signature,
    /// Подсказка места под указателем.
    Tooltip,
    /// Файл открывается: клавиши правки ждут.
    Opening,
    /// Строка статуса.
    Status,
    /// Панель файлов.
    FilesPanel,
    /// Дерево в панели файлов.
    Tree,
    /// Список владельца на месте дерева.
    PanelList,
    /// Свёрнутая панель файлов.
    CollapsedPanel,
    /// Поле имени в строке дерева.
    NameField,
    /// Вид вкладки не текста.
    Viewer(PathBuf),
    /// Колонка авторов строк слева от текста.
    Blame(PathBuf),
    /// Предпросмотр справа от текста.
    Preview(PathBuf),
    /// Полоса хлебных крошек под текстом.
    Breadcrumbs(PathBuf),
    /// Стартовый экран.
    Welcome,
}

/// Значок работы в строке статуса. Его показывает работа (`Query::indicator`) или вид чужого
/// процесса (`Activity`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkIndicator {
    Opening,
    Listing,
    Saving,
    ChoosingFolder,
    Searching,
    ReadingChats,
    Replacing,
    SavingSettings,
    Chatting,
    LoadingBranches,
    PreparingReview,
    SwitchingBranch,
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

/// Значки, которые ещё никто не показывает: номер задачи, с которой появится владелец.
#[cfg(test)]
pub(crate) const UNUSED_INDICATORS: &[(u8, &[WorkIndicator])] = &[];

/// Тексты с несохранёнными правками.
pub(crate) fn edited<'a>(views: &ViewReader<'a>) -> impl Iterator<Item = &'a Snapshot> {
    let views = *views;
    let texts = views
        .ids::<Text>()
        .filter_map(move |path| views.read::<Text>(path));

    texts.filter(|text| text.dirty).map(|text| &text.snapshot)
}

/// Переход: у значка в тексте - его цели, иначе - по действию.
fn navigation_msg(key: KeyAction, spot: HitSpot, at: AreaKey) -> Option<Msg> {
    Some(match (key, spot, at.area) {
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

/// Обработчик по умолчанию действия, нажатого указателем в точке окна `point`: о точке знает
/// только меню проекта, оно встаёт под заголовком у неё.
pub(crate) fn default_handler_at(
    act: Action,
    spot: HitSpot,
    point: Point,
    at: AreaKey,
) -> Option<Msg> {
    match act {
        Action::MainMenu => {
            let cause = OpenCause { action: act, spot };
            let at = Some(point);

            Some(SessionMsg::Menu { origin: cause, at }.into())
        }
        act => default_handler(act, spot, at),
    }
}

/// Обработчик действия по умолчанию: сообщение его владельцу; `at` - область, от которой
/// действие пришло. Обработчика по умолчанию нет у действий, которые берут только области.
pub(crate) fn default_handler(act: Action, spot: HitSpot, at: AreaKey) -> Option<Msg> {
    if let Action::Key(
        key @ (KeyAction::CodeDefinition | KeyAction::CodeImplementation | KeyAction::CodeUsages),
    ) = act
    {
        return navigation_msg(key, spot, at);
    }
    let cause = OpenCause { action: act, spot };
    let key = match act {
        Action::Quit => return Some(UnsavedChangesMsg::Quit.into()),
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
        Action::Key(key) => key,
    };
    let close = |action| PanesMsg::Close(action).into();
    let copy = |form| PanesMsg::CopyPath(form).into();

    Some(match key {
        KeyAction::FileSave => PanesMsg::SaveShown.into(),
        KeyAction::CodeSignature => HintsMsg::Signature(SignatureTrigger::Manual).into(),
        KeyAction::DocsRaw => HintsMsg::Docs { raw: true }.into(),
        KeyAction::DocsRendered => HintsMsg::Docs { raw: false }.into(),
        KeyAction::ProjectOpen => SessionMsg::Choose.into(),
        KeyAction::TabsClose => close(TabsToClose::This),
        KeyAction::TabsCloseOthers => close(TabsToClose::Others),
        KeyAction::TabsCloseRight => close(TabsToClose::Right),
        KeyAction::TabsClosePane => close(TabsToClose::All),
        KeyAction::TabsToLeftPane => PanesMsg::MoveTab { right: false }.into(),
        KeyAction::TabsToRightPane => PanesMsg::MoveTab { right: true }.into(),
        KeyAction::PathCopy => copy(PathForm::Full),
        KeyAction::PathCopyFromRoot => copy(PathForm::FromRoot),
        KeyAction::PathCopyName => copy(PathForm::Name),
        KeyAction::PanelFiles => FilesMsg::TogglePanelFocus.into(),
        KeyAction::NavBack => HistoryMsg::Step { back: true }.into(),
        KeyAction::NavForward => HistoryMsg::Step { back: false }.into(),
        KeyAction::CommonCancel => SearchMsg::Cancel.into(),
        KeyAction::FindNext => SearchMsg::Step { back: false }.into(),
        KeyAction::FindPrev => SearchMsg::Step { back: true }.into(),
        KeyAction::FindInFile | KeyAction::ReplaceInFile => {
            let replace = key == KeyAction::ReplaceInFile;

            SearchMsg::Find { cause, replace }.into()
        }
        KeyAction::FindProject | KeyAction::ReplaceProject => {
            let replace = key == KeyAction::ReplaceProject;

            SearchMsg::Grep { cause, replace }.into()
        }
        KeyAction::FindFile => SearchMsg::File(cause).into(),
        KeyAction::PaneLeft => PanesMsg::FocusPane { right: false }.into(),
        KeyAction::PaneRight => PanesMsg::FocusPane { right: true }.into(),
        KeyAction::TabsNext => PanesMsg::Cycle(1).into(),
        KeyAction::TabsPrev => PanesMsg::Cycle(-1).into(),
        KeyAction::ViewWrap => TextsMsg::Wrap.into(),
        KeyAction::CodeSizeReset => ConfigMsg::CodeSize { step: None }.into(),
        KeyAction::GitBlame => VcsMsg::Blame.into(),
        KeyAction::GitReview => VcsMsg::OpenReview.into(),
        KeyAction::GitBranches | KeyAction::GitCheckout => {
            let checkout = key == KeyAction::GitCheckout;

            VcsMsg::OpenBranches {
                origin: cause,
                checkout,
            }
            .into()
        }
        KeyAction::CodeNextChange => VcsMsg::Jump(1).into(),
        KeyAction::CodePrevChange => VcsMsg::Jump(-1).into(),
        KeyAction::ViewPreview => PreviewMsg::Toggle.into(),
        KeyAction::SettingsOpen | KeyAction::SettingsConnections => {
            let connections = key == KeyAction::SettingsConnections;

            SettingsScreenMsg::Toggle { connections }.into()
        }
        _ => return None,
    })
}
