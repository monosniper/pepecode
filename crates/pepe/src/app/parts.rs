//! Список компонентов: `components!` строит по нему `Parts`, имена `Part`, сообщения `Msg`,
//! ответы `Answer` и доставку сообщения адресату.

use super::ask::{Message, Ticket};
use super::component::{AnyPart, Component, Cx, Fallen, Listed, Slot, Step};
#[cfg(test)]
use super::harness::probe::{Echo, Probe, Tally};
use crate::{
    chat::Talk,
    chrome::{Chrome, busy::Busy, need::Need, notice::Notice, popup::Popup},
    config::Config,
    editor::{Panes, Texts, blink::Blink, board::Board, pointer::Mouse},
    files::{Files, disk::Disk, file_ops::FileOps},
    guard::Guard,
    history::History,
    keymap::Keymap,
    lang::{diag::Diag, hints::Hints, nav::Nav, parse::Parse},
    layout::Layout,
    lsp::language_servers::Servers,
    project::session::Session,
    search::{Search, prompt::Prompt},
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

components!(
    pub(crate) texts: Texts,
    pub(crate) panes: Panes,
    pub(crate) history: History,
    pub(crate) session: Session,
    pub(crate) guard: Guard,
    pub(crate) layout: Layout,
    pub(crate) blink: Blink,
    pub(crate) busy: Busy,
    pub(crate) notice: Notice,
    pub(crate) parse: Parse,
    pub(crate) diag: Diag,
    pub(crate) hints: Hints,
    pub(crate) nav: Nav,
    pub(crate) lsp: Servers,
    pub(crate) review: Vcs,
    pub(crate) config: Config,
    pub(crate) need: Need,
    pub(crate) chrome: Chrome,
    pub(crate) popup: Popup,
    pub(crate) files: Files,
    pub(crate) file_ops: FileOps,
    pub(crate) disk: Disk,
    pub(crate) prompt: Prompt,
    pub(crate) search: Search,
    pub(crate) viewers: Viewers,
    talk: Talk,
    pub(crate) board: Board,
    pub(crate) mouse: Mouse,
    keymap: Keymap,
    #[cfg(test)]
    pub(crate) probe: Probe,
    #[cfg(test)]
    pub(crate) echo: Echo,
    #[cfg(test)]
    pub(crate) tally: Tally,
);
