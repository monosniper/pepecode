use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

use pepe_core::Node;
use pepe_ui::{git_status::GitStatuses, keys::Act, text::Text};

use crate::exec::{
    AnyPublisher, ComponentId, SinglePublisher, ViewReader, ViewType,
    view::{AreaId, AreaRef, PlaceView},
};

const fn own(area: AreaId) -> AreaRef {
    AreaRef {
        component: ComponentId::Files,
        area,
    }
}

/// Панель файлов: шапка, дерево или список, подвал.
pub const PANEL: AreaRef = own(AreaId::FilesPanel);
/// Дерево в панели.
pub const TREE: AreaRef = own(AreaId::Tree);
/// Полоска спрятанной панели.
pub const RAIL: AreaRef = own(AreaId::CollapsedPanel);

/// Область списка владельца `part` на месте дерева.
pub const fn listing(part: ComponentId) -> AreaRef {
    AreaRef {
        component: part,
        area: AreaId::PanelList,
    }
}

/// Открыта строка со своим списком или полем в строке дерева - файл по имени, окошко веток, имя
/// в дереве: список в панели, который владелец просит показать, не показывается.
pub fn covered(seen: &ViewReader) -> bool {
    let order = seen
        .read::<crate::exec::view::Stack>(&())
        .map(|it| &it.order);
    let open = |area: &AreaRef| order.is_some_and(|order| order.contains(area));
    let prompt = seen.read::<crate::search::view::Prompt>(&());
    let file = prompt.is_some_and(|it| it.kind == crate::search::view::Kind::File);
    let branches = AreaRef {
        component: ComponentId::Vcs,
        area: AreaId::InputLine,
    };
    let name = AreaRef {
        component: ComponentId::FileOps,
        area: AreaId::NameField,
    };

    (file && open(&crate::layout::view::PROMPT)) || open(&branches) || open(&name)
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

pub struct PanelList;

impl ViewType for PanelList {
    type Publisher = AnyPublisher;
    type Id = ComponentId;
    type Value = ListingView;
}

/// Сегмент шапки владельца `Part` без списка на месте дерева: нажатие - действие `act`, оно
/// открывает список. Пока какой-нибудь список показан, сегментов нет.
#[derive(Clone, Debug, PartialEq)]
pub struct SegmentView {
    pub label: Text,
    /// Сколько строк будет в списке.
    pub count: usize,
    pub act: Act,
}

pub struct PanelTab;

impl ViewType for PanelTab {
    type Publisher = AnyPublisher;
    type Id = ComponentId;
    type Value = SegmentView;
}

/// Раскрытые в дереве каталоги.
pub struct ExpandedFolders;

impl ViewType for ExpandedFolders {
    type Publisher = SinglePublisher<super::Files>;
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

pub struct FileTree;

impl ViewType for FileTree {
    type Publisher = SinglePublisher<super::Files>;
    type Id = ();
    type Value = TreeView;
}

/// Место поля имени в дереве; `None` - поля нет или его строки нет.
pub struct NameFieldPlace;

impl ViewType for NameFieldPlace {
    type Publisher = SinglePublisher<super::Files>;
    type Id = ();
    type Value = Option<PlaceView>;
}

/// Как красить имена файлов во вкладках, дереве и списках: что знает о файлах публикующий.
#[derive(Clone, Debug, PartialEq)]
pub enum NamePaintView {
    /// Файлы с замечаниями по порядку путей и есть ли среди замечаний ошибка: волна под именем.
    Problems(Arc<[(PathBuf, bool)]>),
    /// Состояния файлов в git проекта `root`: цвет имени.
    Git {
        root: PathBuf,
        statuses: Arc<GitStatuses>,
    },
}

/// Цвет имён файлов от знающего: id - кто.
pub struct FileDecorations;

impl ViewType for FileDecorations {
    type Publisher = AnyPublisher;
    type Id = ComponentId;
    type Value = NamePaintView;
}

/// Файлы с замечаниями по порядку путей: волна под именем.
pub fn flagged<'a>(seen: &ViewReader<'a>) -> &'a [(PathBuf, bool)] {
    let painted = seen
        .ids::<FileDecorations>()
        .filter_map(|id| seen.read::<FileDecorations>(id));
    let mut problems = painted.filter_map(|paint| match paint {
        NamePaintView::Problems(list) => Some(&**list),
        NamePaintView::Git { .. } => None,
    });

    problems.next().unwrap_or(&[])
}
