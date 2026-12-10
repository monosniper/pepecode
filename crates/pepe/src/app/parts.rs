//! Список компонентов: `components!` строит по нему `Parts`, имена `Part`, сообщения `Msg`,
//! ответы `Answer` и доставку сообщения адресату.

use super::ask::{Message, Ticket};
use super::component::{AnyPart, Component, Cx, Fallen, Listed, Slot, Step};
use crate::{
    chat::chats::Talk,
    chrome::{Chrome, busy::Busy, notice::Notice},
    editor::{Tabs, blink::Blink, board::Board, jump::History, pointer::Mouse},
    files::{FileOps, Files, save_and_close::Guard},
    lang::Lang,
    lsp::language_servers::Servers,
    project::session::Session,
    search::Finder,
    vcs::Vcs,
    viewers::Viewers,
};

macro_rules! components {
    ($($vis:vis $field:ident: $C:ident),* $(,)?) => {
        /// Все компоненты.
        pub(crate) struct Parts {
            $($vis $field: Slot<$C>,)*
        }

        /// Имена компонентов в порядке списка: в нём идут сбросы и сроки.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub(crate) enum Part {
            $($C,)*
        }

        /// Сообщение компоненту.
        #[derive(Debug)]
        pub(crate) enum Msg {
            $($C(<$C as Component>::Msg),)*
        }

        /// Ответ отвечающего спросившему.
        #[derive(Debug)]
        pub(crate) enum Answer {
            $($C(<$C as Component>::Answer),)*
        }

        const COUNT: usize = [$(stringify!($C)),*].len();

        $(
            impl From<<$C as Component>::Msg> for Msg {
                fn from(msg: <$C as Component>::Msg) -> Msg {
                    Msg::$C(msg)
                }
            }

            impl Listed for $C {
                fn msg(msg: Self::Msg) -> Msg {
                    Msg::$C(msg)
                }

                fn answer(answer: Self::Answer) -> Answer {
                    Answer::$C(answer)
                }
            }
        )*

        impl Msg {
            /// Ответ по билету - сообщением спросившему `part`; `None` - он не спрашивает.
            pub(super) fn answered(part: Part, ticket: Ticket, answer: Answer) -> Option<Msg> {
                match part {
                    $(Part::$C => Message::answered(ticket, answer).map(Msg::$C),)*
                }
            }
        }

        impl Parts {
            pub(super) fn all(&mut self) -> [&mut dyn AnyPart; COUNT] {
                [$(&mut self.$field as &mut dyn AnyPart),*]
            }

            pub(super) fn get(&mut self, part: Part) -> &mut dyn AnyPart {
                match part {
                    $(Part::$C => &mut self.$field,)*
                }
            }

            /// Сообщение адресату под его границей паник.
            pub(super) fn deliver(&mut self, msg: Msg, cx: &mut Cx) -> Result<Vec<Step>, Fallen> {
                match msg {
                    $(Msg::$C(msg) => (self.$field)
                        .attempt(|part, fx| part.handle(msg, cx, fx))
                        .map(|((), steps)| steps),)*
                }
            }
        }
    };
}

components!(
    pub(crate) tabs: Tabs,
    pub(crate) history: History,
    pub(crate) session: Session,
    pub(crate) guard: Guard,
    pub(crate) blink: Blink,
    pub(crate) busy: Busy,
    pub(crate) notice: Notice,
    pub(crate) lang: Lang,
    pub(crate) lsp: Servers,
    pub(crate) review: Vcs,
    pub(crate) chrome: Chrome,
    pub(crate) files: Files,
    pub(crate) file_ops: FileOps,
    pub(crate) find: Finder,
    pub(crate) viewers: Viewers,
    pub(crate) talk: Talk,
    pub(crate) board: Board,
    pub(crate) mouse: Mouse,
);
