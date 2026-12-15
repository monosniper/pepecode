use std::path::PathBuf;

use crate::exec::{Key, One};

/// Показанное в левой и правой панели.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownView {
    pub shown: [Option<PathBuf>; 2],
    pub right: bool,
}

impl ShownView {
    /// Файл активной панели.
    pub fn active(&self) -> Option<&PathBuf> {
        self.shown[usize::from(self.right)].as_ref()
    }
}

pub struct Shown;

impl Key for Shown {
    type Pub = One<super::Panes>;
    type Id = ();
    type Value = ShownView;
}
