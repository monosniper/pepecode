//! Единственное место списков: компоненты, службы, события, семейства ключей, виды областей,
//! дома действий. Запись - одна строка.

use std::path::PathBuf;

use pepe_core::Snapshot;

pub(crate) use crate::config::view::Style;
use crate::{
    exec::{
        Msg, Seen,
        input::{Act, Source},
        view::{AreaRef, Origin, StandingId},
    },
    guard::msg::GuardMsg,
    panes::msg::PanesMsg,
    popup::msg::PopupMsg,
    search::msg::SearchMsg,
    texts::view::Text,
};

/// Компоненты: имя, поле исполнителя, тип.
macro_rules! components {
    ($into:ident) => {
        $into! {
            Config: config = crate::config::Config;
            Layout: layout = crate::layout::Layout;
            Panes: panes = crate::panes::Panes;
            Texts: texts = crate::texts::Texts;
            Disk: disk = crate::disk::Disk;
            Parse: parse = crate::parse::Parse;
            Servers: servers = crate::servers::Servers;
            Need: need = crate::need::Need;
            Hints: hints = crate::hints::Hints;
            Search: search = crate::search::Search;
            Popup: popup = crate::popup::Popup;
            Status: status = crate::status::Status;
            Guard: guard = crate::guard::Guard;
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
        }
    };
}
pub(crate) use services;

/// События владельцев.
macro_rules! events {
    ($into:ident) => {
        $into! {
            Texts = crate::texts::msg::TextsEvent;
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
            Wants: wants = crate::exec::view::Wants;
            Standing: standing = crate::exec::view::Standing;
            Style: style = crate::config::view::Style;
            Wraps: wraps = crate::config::view::Wraps;
            Favicon: favicon = crate::layout::view::Favicon;
            Tools: tools = crate::config::view::Tools;
            Languages: languages = crate::config::view::Languages;
            Shown: shown = crate::panes::view::Shown;
            Text: text = crate::texts::view::Text;
            Viewport: viewport = crate::texts::view::Viewport;
            Caret: caret = crate::texts::view::Caret;
            Journal: journal = crate::texts::view::Journal;
            Decor: decor = crate::texts::view::Decor;
            Writing: writing = crate::disk::view::Writing;
            Problems: problems = crate::servers::view::Problems;
            Outline: outline = crate::servers::view::Outline;
            Hover: hover = crate::hints::view::Hover;
            Prompt: prompt = crate::search::view::Prompt;
            Dialog: dialog = crate::popup::view::Dialog;
            Working: working = crate::exec::view::Working;
            Activity: activity = crate::exec::view::Activity;
            Quitting: quitting = crate::guard::view::Quitting;
            Served: served = crate::servers::view::Served;
            Running: running = crate::servers::view::Running;
            Environment: environment = crate::need::view::Environment;
            Notice: notice = crate::status::view::Notice;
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
    /// Рама вокруг островов.
    Edges,
    Editor,
    Text(PathBuf),
    Prompt,
    /// Окошко предпросмотра файла.
    Preview,
    Modal,
    Menu,
    /// Окошко стоящего вопроса.
    Standing(StandingId),
    Tip,
    /// Строка статуса.
    Status,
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
pub(crate) const UNLIT: &[(u8, &[Sign])] = &[
    (8, &[Sign::Listing, Sign::Moving, Sign::Copying]),
    (13, &[Sign::SavingSettings]),
    (14, &[Sign::Searching, Sign::Replacing]),
    (18, &[Sign::Branching, Sign::Viewing, Sign::Switching]),
    (19, &[Sign::ReadingVideoFrame]),
    (21, &[Sign::Connecting]),
    (22, &[Sign::Chatting]),
    (23, &[Sign::Choosing]),
];

/// Тексты с несохранёнными правками.
pub(crate) fn edited<'a>(seen: &Seen<'a>) -> impl Iterator<Item = &'a Snapshot> {
    let seen = *seen;
    let texts = seen
        .ids::<Text>()
        .filter_map(move |path| seen.see::<Text>(path));

    texts.filter(|text| text.dirty).map(|text| &text.snapshot)
}

/// Дом действия: сообщение его владельцу; `at` - область, от которой действие пришло.
pub(crate) fn home(act: Act, source: Source, at: AreaRef) -> Option<Msg> {
    let origin = Origin { act, source };
    let menu = |origin| PopupMsg::menu(origin, at);

    Some(match act {
        Act::Quit => GuardMsg::Quit.into(),
        Act::CloseTab => PanesMsg::CloseShown.into(),
        Act::Cancel => SearchMsg::Cancel.into(),
        Act::FindNext => SearchMsg::Step { back: false }.into(),
        Act::FindPrev => SearchMsg::Step { back: true }.into(),
        Act::Find => SearchMsg::Find(origin).into(),
        Act::OpenFile => SearchMsg::File(origin).into(),
        Act::PanelLeft => PanesMsg::Side { right: false }.into(),
        Act::PanelRight => PanesMsg::Side { right: true }.into(),
        Act::NextTab => PanesMsg::Next.into(),
        Act::MainMenu => menu(origin).into(),
        Act::TextMenu => menu(origin).into(),
        _ => return None,
    })
}
