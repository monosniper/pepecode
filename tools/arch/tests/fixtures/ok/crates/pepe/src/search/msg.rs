//! Сообщения Search.

#[derive(Debug)]
pub(crate) enum SearchMsg {
    Find { text: String },
}
