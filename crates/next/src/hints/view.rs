use std::path::PathBuf;

use crate::exec::{Key, One};

/// Показанная подсказка: файл, место слова, текст.
#[derive(Clone, Debug, PartialEq)]
pub struct HoverView {
    pub path: PathBuf,
    pub at: (usize, usize),
    pub text: String,
}

pub struct Hover;

impl Key for Hover {
    type Pub = One<super::Hints>;
    type Id = ();
    type Value = HoverView;
}
