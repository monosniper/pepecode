use std::{path::PathBuf, sync::Arc};

use pepe_ui::{draw::Names, git_status::GitStatuses};

use crate::{
    config::view::ChangedFolders,
    exec::{Key, Many, One, Part, Seen},
};

/// Подпись кнопки ветки в заголовке: текущая ветка, в окне просмотра - что просматривается.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeadingView {
    pub branch: String,
    /// Окно просмотра: ветку не сменить.
    pub review: bool,
}

pub struct Heading;

impl Key for Heading {
    type Pub = One<super::Vcs>;
    type Id = ();
    type Value = HeadingView;
}

/// Что красит имена файлов: состояния в git.
#[derive(Clone, Debug, PartialEq)]
pub struct NamePaintView {
    pub root: PathBuf,
    pub statuses: Arc<GitStatuses>,
}

/// Цвет имён файлов от знающего: id - кто.
pub struct NamePaint;

impl Key for NamePaint {
    type Pub = Many;
    type Id = Part;
    type Value = NamePaintView;
}

/// Чем красить имена файлов; `None` - красить некому.
pub fn names<'a>(seen: &Seen<'a>) -> Option<Names<'a>> {
    let paint = seen
        .ids::<NamePaint>()
        .find_map(|id| seen.see::<NamePaint>(id))?;

    let folders = seen.see::<ChangedFolders>(&()).copied().unwrap_or(true);

    Some((paint.root.as_path(), &*paint.statuses, folders))
}

/// Колонка авторов строк у показанного текста: её ширина при масштабе 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AuthorsView {
    pub width: f32,
}

pub struct Authors;

impl Key for Authors {
    type Pub = One<super::Vcs>;
    type Id = PathBuf;
    type Value = AuthorsView;
}

/// Ширина колонки в пикселях в панели шириной `room`: не больше её половины.
pub fn authors_width(authors: AuthorsView, ui: f32, room: usize) -> usize {
    ((authors.width * ui) as usize).min(room / 2)
}

/// Идущий шаг подготовки окна просмотра (`branch_review::STEPS`); нет - она не идёт.
pub struct Preparing;

impl Key for Preparing {
    type Pub = One<super::Vcs>;
    type Id = ();
    type Value = usize;
}
