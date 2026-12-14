//! Список компонентов: `components!` строит по нему `Parts`, имена `Part`, сообщения `Msg`,
//! ответы `Answer` и доставку сообщения адресату.

use super::ask::{Message, Ticket};
use super::component::{AnyPart, Component, Cx, Fallen, Listed, Slot, Step};
#[cfg(test)]
use super::harness::probe::{Echo, Probe, Tally};
use crate::{
    chat::Talk,
    chrome::{busy::Busy, need::Need, notice::Notice, popup::Popup, setup::Setup},
    config::Config,
    editor::{Panes, Texts, blink::Blink, board::Board, pointer::Mouse},
    files::{Files, disk::Disk, file_ops::FileOps},
    guard::Guard,
    history::History,
    keymap::Keymap,
    lang::{diag::Diag, hints::Hints, nav::Nav, parse::Parse},
    layout::Layout,
    lsp::language_servers::Servers,
    search::{Search, prompt::Prompt},
    session::state::Session,
    vcs::Vcs,
    viewers::Viewers,
};

macro_rules! components {
    ($($(#[$on:meta])* $vis:vis $field:ident: $C:ident),* $(,)?) => {
        /// Все компоненты.
        #[cfg_attr(test, derive(Debug))]
        pub(crate) struct Parts {
            $($(#[$on])* $vis $field: Slot<$C>,)*
        }

        /// Компоненты для сборки `Parts`.
        pub(super) struct Kit { $($(#[$on])* pub(super) $field: $C,)* }

        /// Имена компонентов в порядке списка: в нём идут сбросы и сроки.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub(crate) enum Part {
            $($(#[$on])* $C,)*
        }

        /// Сообщение компоненту.
        #[derive(Debug)]
        pub(crate) enum Msg {
            $($(#[$on])* $C(<$C as Component>::Msg),)*
        }

        /// Ответ отвечающего спросившему, в коробке: ответы серверов велики.
        #[derive(Debug)]
        #[allow(dead_code)]
        pub(crate) enum Answer {
            $($(#[$on])* $C(Box<<$C as Component>::Answer>),)*
        }

        $(
            $(#[$on])*
            impl From<<$C as Component>::Msg> for Msg {
                fn from(msg: <$C as Component>::Msg) -> Msg {
                    Msg::$C(msg)
                }
            }
            $(#[$on])*
            impl Listed for $C {
                fn msg(msg: Self::Msg) -> Msg {
                    Msg::$C(msg)
                }

                fn answer(answer: Self::Answer) -> Answer {
                    Answer::$C(Box::new(answer))
                }
            }
            /// Компонент для чтения кадром и обвязкой сценариев (`view.rs`).
            $(#[$on])*
            impl super::component::Has<$C> for Parts {
                fn part(&self) -> &$C {
                    &self.$field
                }
            }
        )*

        impl Msg {
            /// Ответ по билету - сообщением спросившему `part`; `None` - он не спрашивает.
            pub(super) fn answered(part: Part, ticket: Ticket, answer: Answer) -> Option<Msg> {
                match part {
                    $($(#[$on])* Part::$C => Message::answered(ticket, answer).map(Msg::$C),)*
                }
            }
        }

        impl Parts {
            pub(crate) fn drawing(&mut self) -> Drawing<'_> {
                let Parts { texts, panes, viewers, disk, session, setup, popup, config, prompt, search, files, review, mouse, blink, .. } = self;
                Drawing { texts, panes, viewers, disk, session, setup, popup, config, prompt, search, files, review, mouse, blink }
            }
            pub(super) fn new(kit: Kit) -> Parts {
                Parts { $($(#[$on])* $field: Slot::new(kit.$field),)* }
            }
            pub(super) fn all(&mut self) -> Vec<&mut dyn AnyPart> {
                let mut all: Vec<&mut dyn AnyPart> = Vec::new();
                $($(#[$on])* all.push(&mut self.$field);)*
                all
            }

            pub(super) fn get(&mut self, part: Part) -> &mut dyn AnyPart {
                match part {
                    $($(#[$on])* Part::$C => &mut self.$field,)*
                }
            }

            /// Сообщение адресату под его границей паник.
            pub(super) fn deliver(&mut self, msg: Msg, cx: &mut Cx) -> Result<Vec<Step>, Fallen> {
                match msg {
                    $($(#[$on])* Msg::$C(msg) => {
                        #[cfg(test)]
                        (self.$field).arrive(super::harness::Kind::Msg, || format!("{msg:?}"));
                        (self.$field)
                            .attempt(|part, fx| part.handle(msg, cx, fx))
                            .map(|((), steps)| steps)
                    })*
                }
            }
        }
    };
}

/// Части кадра: приватные (К15) - на чтение, которые кадр правит (до Т22а) - на запись.
pub(crate) struct Drawing<'a> {
    pub(crate) texts: &'a Texts,
    pub(crate) panes: &'a Panes,
    pub(crate) viewers: &'a mut Viewers,
    pub(crate) disk: &'a Disk,
    pub(crate) session: &'a Session,
    pub(crate) setup: &'a mut Setup,
    pub(crate) popup: &'a mut Popup,
    pub(crate) config: &'a Config,
    pub(crate) prompt: &'a Prompt,
    pub(crate) search: &'a Search,
    pub(crate) files: &'a Files,
    pub(crate) review: &'a Vcs,
    pub(crate) mouse: &'a mut Mouse,
    pub(crate) blink: &'a Blink,
}

components!(
    pub(crate) texts: Texts,
    pub(crate) panes: Panes,
    history: History,
    pub(crate) session: Session,
    pub(crate) guard: Guard,
    layout: Layout,
    pub(crate) blink: Blink,
    busy: Busy,
    notice: Notice,
    parse: Parse,
    diag: Diag,
    hints: Hints,
    nav: Nav,
    lsp: Servers,
    review: Vcs,
    pub(crate) config: Config,
    pub(crate) need: Need,
    pub(crate) setup: Setup,
    pub(crate) popup: Popup,
    files: Files,
    file_ops: FileOps,
    pub(crate) disk: Disk,
    pub(crate) prompt: Prompt,
    search: Search,
    pub(crate) viewers: Viewers,
    talk: Talk,
    board: Board,
    pub(crate) mouse: Mouse,
    keymap: Keymap,
    #[cfg(test)]
    pub(crate) probe: Probe,
    #[cfg(test)]
    pub(crate) echo: Echo,
    #[cfg(test)]
    pub(crate) tally: Tally,
);
