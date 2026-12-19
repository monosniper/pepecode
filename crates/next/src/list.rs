//! Единственное место списков: компоненты, службы, события, семейства ключей, виды областей,
//! дома действий. Запись - одна строка.

use std::path::PathBuf;

use pepe_core::Snapshot;
use pepe_lib::{
    editor::tabs::{CloseAction, PathForm},
    lsp::Call,
    lsp::Places,
};

pub(crate) use crate::config::view::{Keymap, Style};
use crate::{
    config::msg::ConfigMsg,
    exec::{
        Msg, Seen,
        input::{Act, K, Source},
        view::{AreaRef, Origin, Point, StandingId},
    },
    files::msg::FilesMsg,
    guard::msg::GuardMsg,
    hints::msg::HintsMsg,
    history::msg::HistoryMsg,
    nav::msg::NavMsg,
    panes::msg::PanesMsg,
    preview::msg::PreviewMsg,
    search::msg::SearchMsg,
    session::msg::SessionMsg,
    setup::msg::SetupMsg,
    texts::{msg::TextsMsg, view::Text},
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
            Parse: parse = crate::parse::Parse;
            Servers: servers = crate::servers::Servers;
            Diag: diag = crate::diag::Diag;
            Need: need = crate::need::Need;
            Hints: hints = crate::hints::Hints;
            Completion: completion = crate::completion::Completion;
            Nav: nav = crate::nav::Nav;
            Search: search = crate::search::Search;
            Popup: popup = crate::popup::Popup;
            Setup: setup = crate::setup::Setup;
            Status: status = crate::status::Status;
            Guard: guard = crate::guard::Guard;
            Viewers: viewers = crate::viewers::Viewers;
            Vcs: vcs = crate::vcs::Vcs;
            Session: session = crate::session::Session;
            Talk: talk = crate::talk::Talk;
            #[cfg(test)] Echo: echo = crate::scenarios::probes::Echo;
            #[cfg(test)] Witness: witness = crate::scenarios::probes::Witness;
        }
    };
}
pub(crate) use components;

/// Службы: кто отвечает на вопросы.
macro_rules! services {
    ($into:ident) => {
        $into! {
            Parse = crate::parse::Parse;
            Servers = crate::servers::Servers;
            Popup = crate::popup::Popup;
            Need = crate::need::Need;
            Disk = crate::disk::Disk;
            Guard = crate::guard::Guard;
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
            Parse = crate::parse::msg::ParseEvent;
        }
    };
}
pub(crate) use events;

/// Семейства ключей: имя, поле опубликованного, тип ключа.
macro_rules! families {
    ($into:ident) => {
        $into! {
            Window: window = crate::exec::view::Window;
            Project: project = crate::exec::view::Project;
            Stack: stack = crate::exec::view::Stack;
            Area: area = crate::exec::view::Area;
            Place: place = crate::exec::view::Place;
            Standing: standing = crate::exec::view::Standing;
            Hot: hot = crate::exec::view::Hot;
            Tip: tip = crate::exec::view::Tip;
            Held: held = crate::exec::view::Held;
            Keymap: keymap = crate::config::view::Keymap;
            Style: style = crate::config::view::Style;
            Wraps: wraps = crate::config::view::Wraps;
            ChangedFolders: changed_folders = crate::config::view::ChangedFolders;
            InlayHints: inlay_hints = crate::config::view::InlayHints;
            Tuning: tuning = crate::config::view::Tuning;
            Split: split = crate::layout::view::Split;
            Rooms: rooms = crate::layout::view::Rooms;
            Favicon: favicon = crate::layout::view::Favicon;
            Tools: tools = crate::config::view::Tools;
            Checks: checks = crate::config::view::Checks;
            Languages: languages = crate::config::view::Languages;
            Shown: shown = crate::panes::view::Shown;
            Tabs: tabs = crate::panes::view::Tabs;
            Islands: islands = crate::panes::view::Islands;
            Landing: landing = crate::panes::view::Landing;
            Text: text = crate::texts::view::Text;
            Viewport: viewport = crate::texts::view::Viewport;
            Caret: caret = crate::texts::view::Caret;
            Journal: journal = crate::texts::view::Journal;
            Pointed: pointed = crate::texts::view::Pointed;
            Kept: kept = crate::texts::view::Kept;
            Closed: closed = crate::session::view::Closed;
            Recent: recent = crate::session::view::Recent;
            Decor: decor = crate::texts::view::Decor;
            Writing: writing = crate::disk::view::Writing;
            Problems: problems = crate::servers::view::Problems;
            Outline: outline = crate::servers::view::Outline;
            Checked: checked = crate::diag::view::Checked;
            Fault: fault = crate::diag::view::Fault;
            Listing: listing = crate::files::view::Listing;
            Segment: segment = crate::files::view::Segment;
            Folders: folders = crate::files::view::Folders;
            Tree: tree = crate::files::view::Tree;
            NamePlace: name_place = crate::files::view::NamePlace;
            NamePaint: name_paint = crate::files::view::NamePaint;
            Naming: naming = crate::file_ops::view::Naming;
            Clip: clip = crate::file_ops::view::Clip;
            Hover: hover = crate::hints::view::Hover;
            Offer: offer = crate::completion::view::Offer;
            Inlaid: inlaid = crate::hints::view::Inlaid;
            Signed: signed = crate::hints::view::Signed;
            Crumbs: crumbs = crate::hints::view::Crumbs;
            Prompt: prompt = crate::search::view::Prompt;
            Dialog: dialog = crate::popup::view::Dialog;
            Listed: listed = crate::popup::view::Listed;
            Working: working = crate::exec::view::Working;
            Activity: activity = crate::exec::view::Activity;
            Quitting: quitting = crate::guard::view::Quitting;
            Served: served = crate::servers::view::Served;
            Running: running = crate::servers::view::Running;
            Environment: environment = crate::need::view::Environment;
            Notice: notice = crate::status::view::Notice;
            Viewed: viewed = crate::viewers::view::Viewed;
            Asking: asking = crate::status::view::Asking;
            Heading: heading = crate::vcs::view::Heading;
            Authors: authors = crate::vcs::view::Authors;
            Preparing: preparing = crate::vcs::view::Preparing;
            Aside: aside = crate::preview::view::Aside;
            Previewed: previewed = crate::preview::view::Previewed;
            Chosen: chosen = crate::preview::view::Chosen;
            Screen: screen = crate::setup::view::Screen;
            Permit: permit = crate::talk::view::Permit;
            #[cfg(test)] Mark: mark = crate::scenarios::probes::Mark;
            #[cfg(test)] Note: note = crate::scenarios::probes::Note;
            #[cfg(test)] Has: has = crate::scenarios::probes::Has;
        }
    };
}
pub(crate) use families;

/// Область у своего владельца.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AreaId {
    Root,
    Frame,
    /// Края окна, за которые меняют его размер.
    Rim,
    /// Рама вокруг островов.
    Edges,
    Editor,
    /// Полоса вкладок левой или правой панели.
    Strip {
        right: bool,
    },
    /// Несомое под указателем: вкладка, строки дерева.
    Ghost,
    Text(PathBuf),
    Prompt,
    /// Экран настроек.
    Setup,
    /// Поле экрана настроек: поиск вкладки "Клавиши", узел GitLab.
    SetupField,
    /// Затемнение под окошком поиска по проекту.
    Veil,
    Modal,
    Menu,
    /// Список дополнения.
    Completion,
    /// Окошко стоящего вопроса.
    Standing(StandingId),
    Tip,
    /// Подсказка параметров у курсора.
    Signature,
    /// Подсказка места под указателем.
    Label,
    /// Файл открывается: клавиши правки ждут.
    Opening,
    /// Строка статуса.
    Status,
    /// Панель файлов.
    Panel,
    /// Дерево в панели файлов.
    Tree,
    /// Список владельца на месте дерева.
    Listing,
    /// Полоска спрятанной панели файлов.
    Rail,
    /// Поле имени в строке дерева.
    Name,
    /// Вид вкладки не текста.
    View(PathBuf),
    /// Колонка авторов строк слева от текста.
    Blame(PathBuf),
    /// Предпросмотр справа от текста.
    Preview(PathBuf),
    /// Полоса крошек под текстом.
    Crumbs(PathBuf),
    /// Стартовый экран.
    Welcome,
}

/// Знак работы в строке статуса. Его зажигает работа (`Query::sign`) или вид чужого процесса
/// (`Activity`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Opening,
    Listing,
    Saving,
    Choosing,
    Searching,
    Replacing,
    SavingSettings,
    Chatting,
    Branching,
    Viewing,
    Switching,
    Connecting,
    Defining,
    Providing,
    Indexing,
    Referencing,
    ReadingVideoFrame,
    Moving,
    Copying,
    CheckingEnvironment,
    Installing,
}

/// Знаки, которых зажечь некому: номер задачи плана, с которой появится хозяин.
#[cfg(test)]
pub(crate) const UNLIT: &[(u8, &[Sign])] = &[];

/// Тексты с несохранёнными правками.
pub(crate) fn edited<'a>(seen: &Seen<'a>) -> impl Iterator<Item = &'a Snapshot> {
    let seen = *seen;
    let texts = seen
        .ids::<Text>()
        .filter_map(move |path| seen.see::<Text>(path));

    texts.filter(|text| text.dirty).map(|text| &text.snapshot)
}

/// Действия, чьего хозяина ещё нет: номер задачи плана (П6, П8..), с которой он появится.
pub(crate) const LATER: &[(u8, &[K])] = &[];

/// Места, чьё нажатие ждёт своей задачи: её номер. Ждущих сейчас нет.
pub(crate) fn later_place(_: Source) -> Option<u8> {
    None
}

/// Переход: у знака текста - его цели, иначе - по действию.
fn nav(key: K, source: Source, at: AreaRef) -> Option<Msg> {
    Some(match (key, source, at.area) {
        (_, Source::Sign(line), AreaId::Text(path)) => NavMsg::Sign { path, line }.into(),
        (K::CodeImplementation, ..) => NavMsg::Define(Places::Implementation).into(),
        (K::CodeUsages, ..) => NavMsg::Define(Places::References).into(),
        _ => NavMsg::Follow.into(),
    })
}

/// Дом действия, нажатого указателем в точке окна `point`: о точке знает только меню проекта,
/// оно встаёт под заголовком у неё.
pub(crate) fn pointed(act: Act, source: Source, point: Point, at: AreaRef) -> Option<Msg> {
    match act {
        Act::MainMenu => {
            let origin = Origin { act, source };
            let at = Some(point);

            Some(SessionMsg::Menu { origin, at }.into())
        }
        act => home(act, source, at),
    }
}

/// Дом действия: сообщение его владельцу; `at` - область, от которой действие пришло. Дома нет у
/// действий, которые берут только области, и у ждущих в `LATER`.
pub(crate) fn home(act: Act, source: Source, at: AreaRef) -> Option<Msg> {
    if let Act::Key(key @ (K::CodeDefinition | K::CodeImplementation | K::CodeUsages)) = act {
        return nav(key, source, at);
    }
    let origin = Origin { act, source };
    let key = match act {
        Act::Quit => return Some(GuardMsg::Quit.into()),
        Act::MainMenu => {
            return Some(SessionMsg::Menu { origin, at: None }.into());
        }
        Act::Menu => return None,
        Act::Key(key) => key,
    };
    let close = |action| PanesMsg::Close(action).into();
    let copy = |form| PanesMsg::CopyPath(form).into();

    Some(match key {
        K::FileSave => PanesMsg::SaveShown.into(),
        K::CodeSignature => HintsMsg::Signature(Call::Invoked).into(),
        K::DocsRaw => HintsMsg::Docs { raw: true }.into(),
        K::DocsRendered => HintsMsg::Docs { raw: false }.into(),
        K::ProjectOpen => SessionMsg::Choose.into(),
        K::TabsClose => close(CloseAction::This),
        K::TabsCloseOthers => close(CloseAction::Others),
        K::TabsCloseRight => close(CloseAction::Right),
        K::TabsClosePane => close(CloseAction::All),
        K::TabsToLeftPane => PanesMsg::Carry { right: false }.into(),
        K::TabsToRightPane => PanesMsg::Carry { right: true }.into(),
        K::PathCopy => copy(PathForm::Full),
        K::PathCopyFromRoot => copy(PathForm::FromRoot),
        K::PathCopyName => copy(PathForm::Name),
        K::PanelFiles => FilesMsg::Panel.into(),
        K::NavBack => HistoryMsg::Step { back: true }.into(),
        K::NavForward => HistoryMsg::Step { back: false }.into(),
        K::CommonCancel => SearchMsg::Cancel.into(),
        K::FindNext => SearchMsg::Step { back: false }.into(),
        K::FindPrev => SearchMsg::Step { back: true }.into(),
        K::FindInFile | K::ReplaceInFile => {
            let replace = key == K::ReplaceInFile;

            SearchMsg::Find { origin, replace }.into()
        }
        K::FindProject | K::ReplaceProject => {
            let replace = key == K::ReplaceProject;

            SearchMsg::Grep { origin, replace }.into()
        }
        K::FindFile => SearchMsg::File(origin).into(),
        K::PaneLeft => PanesMsg::Side { right: false }.into(),
        K::PaneRight => PanesMsg::Side { right: true }.into(),
        K::TabsNext => PanesMsg::Cycle(1).into(),
        K::TabsPrev => PanesMsg::Cycle(-1).into(),
        K::ViewWrap => TextsMsg::Wrap.into(),
        K::CodeSizeReset => ConfigMsg::CodeSize { step: None }.into(),
        K::GitBlame => VcsMsg::Blame.into(),
        K::GitReview => VcsMsg::Changes.into(),
        K::GitBranches | K::GitCheckout => {
            let checkout = key == K::GitCheckout;

            VcsMsg::Ask { origin, checkout }.into()
        }
        K::CodeNextChange => VcsMsg::Jump(1).into(),
        K::CodePrevChange => VcsMsg::Jump(-1).into(),
        K::ViewPreview => PreviewMsg::Toggle.into(),
        K::SettingsOpen | K::SettingsConnections => {
            let connections = key == K::SettingsConnections;

            SetupMsg::Toggle { connections }.into()
        }
        _ => return None,
    })
}
