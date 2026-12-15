use crate::exec::{Key, One, view::AreaId};

/// Содержимое окошка или меню.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogView {
    pub title: String,
    pub options: Vec<String>,
    /// Выбранный клавишами вариант.
    pub chosen: usize,
}

pub struct Dialog;

impl Key for Dialog {
    type Pub = One<super::Popup>;
    type Id = AreaId;
    type Value = DialogView;
}
