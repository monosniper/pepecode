use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

use pepe_core::Node;
use pepe_ui::text::Text;

use crate::exec::{
    Key, Many, One, Part, Seen,
    view::{AreaId, AreaRef, PlaceView},
};

const fn own(area: AreaId) -> AreaRef {
    AreaRef {
        part: Part::Files,
        area,
    }
}

/// Панель файлов: шапка, дерево или список, подвал.
pub const PANEL: AreaRef = own(AreaId::Panel);
/// Дерево в панели.
pub const TREE: AreaRef = own(AreaId::Tree);
/// Полоска спрятанной панели.
pub const RAIL: AreaRef = own(AreaId::Rail);

/// Область списка владельца `part` на месте дерева.
pub const fn listing(part: Part) -> AreaRef {
    AreaRef {
        part,
        area: AreaId::Listing,
    }
}

/// Список владельца `Part` на месте дерева. Опубликованный занимает место дерева и берёт клавиши,
/// из нескольких - открытый последним; его область - `listing(part)`. Убирает его владелец, по
/// `CommonCancel` своей области тоже: так дерево возвращает сегмент шапки.
#[derive(Clone, Debug, PartialEq)]
pub struct ListingView {
    /// Подпись сегмента.
    pub label: Text,
    /// Сколько в нём строк.
    pub count: usize,
}

pub struct Listing;

impl Key for Listing {
    type Pub = Many;
    type Id = Part;
    type Value = ListingView;
}

/// Раскрытые в дереве каталоги.
pub struct Folders;

impl Key for Folders {
    type Pub = One<super::Files>;
    type Id = ();
    type Value = BTreeSet<PathBuf>;
}

/// Видимая строка дерева.
#[derive(Clone, Debug, PartialEq)]
pub struct LineView {
    pub path: PathBuf,
    pub depth: usize,
    pub dir: bool,
    pub open: bool,
    pub marked: bool,
}

impl LineView {
    pub(super) fn new(node: &Node, marked: bool) -> Self {
        LineView {
            path: node.path.clone(),
            depth: node.depth,
            dir: node.dir,
            open: node.open,
            marked,
        }
    }
}

/// Дерево в месте, где оно встанет.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TreeView {
    /// Сколько строк во всём дереве.
    pub count: usize,
    pub selected: Option<usize>,
    pub marked: usize,
    /// Место в строках.
    pub top: f64,
    pub lines: Vec<LineView>,
    /// Клавиши у панели: и пока открыта строка ввода, к которой они ушли из неё.
    pub keys: bool,
    /// Показанный по просьбе путь: его строка видна выбранной и без клавиш у панели.
    pub found: Option<PathBuf>,
    /// Папка, в которую ляжет несомое.
    pub drop: Option<PathBuf>,
}

pub struct Tree;

impl Key for Tree {
    type Pub = One<super::Files>;
    type Id = ();
    type Value = TreeView;
}

/// Место поля имени в дереве; `None` - поля нет или его строки нет.
pub struct NamePlace;

impl Key for NamePlace {
    type Pub = One<super::Files>;
    type Id = ();
    type Value = Option<PlaceView>;
}

/// Как красить имена файлов во вкладках, дереве и списках: что знает о файлах публикующий.
#[derive(Clone, Debug, PartialEq)]
pub enum NamePaintView {
    /// Файлы с замечаниями по порядку путей и есть ли среди замечаний ошибка: волна под именем.
    Problems(Arc<[(PathBuf, bool)]>),
}

/// Цвет имён файлов от знающего: id - кто.
pub struct NamePaint;

impl Key for NamePaint {
    type Pub = Many;
    type Id = Part;
    type Value = NamePaintView;
}

/// Файлы с замечаниями по порядку путей: волна под именем.
pub fn flagged<'a>(seen: &Seen<'a>) -> &'a [(PathBuf, bool)] {
    let mut painted = seen
        .ids::<NamePaint>()
        .filter_map(|id| seen.see::<NamePaint>(id));
    let problems = painted.next().map(|paint| {
        let NamePaintView::Problems(list) = paint;

        &**list
    });

    problems.unwrap_or(&[])
}
