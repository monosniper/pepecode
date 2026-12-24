use std::path::PathBuf;

use crate::exec::{
    ComponentId,
    view::{AreaId, AreaKey},
};

/// Область вкладки git, чей файл страницы - `path`.
pub fn diff_area(path: PathBuf) -> AreaKey {
    AreaKey::new(ComponentId::Diffs, AreaId::Viewer(path))
}
