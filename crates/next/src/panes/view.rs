use std::path::PathBuf;

use pepe_ui::{
    draw::{Area, Scale},
    paint::{Island, halves},
};

use crate::exec::{
    Key, One, Part,
    view::{AreaId, AreaRef},
};

/// Область текста файла `path`.
pub fn text_area(path: PathBuf) -> AreaRef {
    AreaRef::new(Part::Texts, AreaId::Text(path))
}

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

/// Доля левой панели.
const SHARE: f32 = 0.5;

/// Острова левой и правой панели в области редактора `editor`; правого нет, пока в нём ничего не
/// показано.
pub fn islands(editor: Area, shown: Option<&ShownView>, scale: Scale) -> [Option<Island>; 2] {
    let rows = 1;
    if shown.is_none_or(|it| it.shown[1].is_none()) {
        return [Some(Island::new(editor, scale.ui, rows)), None];
    }
    let (left, (from, right)) = halves(editor.width, scale.ui, SHARE);
    let area = |from: usize, width: usize| Area {
        left: editor.left + from,
        width,
        ..editor
    };

    [area(0, left), area(from, right)].map(|area| Some(Island::new(area, scale.ui, rows)))
}

pub struct Shown;

impl Key for Shown {
    type Pub = One<super::Panes>;
    type Id = ();
    type Value = ShownView;
}
