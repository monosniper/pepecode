use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

use pepe_core::Node;
use pepe_ui::{git_status::GitStatuses, keys::KeyAction, text::UiText};

use crate::exec::{
    AnyPublisher, ComponentId, SinglePublisher, ViewReader, ViewType,
    view::{AreaId, AreaKey, PlaceView},
};

/// Доля высоты дерева над строкой, которую в нём показывают, если её не было видно.
pub(crate) const SPACE_ABOVE_SHARE: f64 = 1.0 / 3.0;

const fn files_area(area: AreaId) -> AreaKey {
    AreaKey {
        component: ComponentId::Files,
        area,
    }
}

/// Панель файлов: шапка, дерево или список, подвал.
pub const PANEL: AreaKey = files_area(AreaId::FilesPanel);
/// Дерево в панели.
pub const TREE: AreaKey = files_area(AreaId::Tree);
pub const COLLAPSED_PANEL: AreaKey = files_area(AreaId::CollapsedPanel);

/// Область списка владельца `component` на месте дерева.
pub const fn panel_list_area(component: ComponentId) -> AreaKey {
    AreaKey {
        component,
        area: AreaId::PanelList,
    }
}

/// Открыта строка со своим списком или полем в строке дерева - файл по имени, окошко веток, имя
/// в дереве: список в панели, который владелец просит показать, не показывается.
pub fn is_covered_by_list(views: &ViewReader) -> bool {
    let order = views
        .read::<crate::exec::view::Stack>(&())
        .map(|it| &it.order);
    let open = |area: &AreaKey| order.is_some_and(|order| order.contains(area));
    let prompt = views.read::<crate::search::view::Prompt>(&());
    let file = prompt.is_some_and(|it| it.kind == crate::search::view::SearchKind::File);
    let branches = AreaKey {
        component: ComponentId::Vcs,
        area: AreaId::InputLine,
    };
    let name = AreaKey {
        component: ComponentId::FileOps,
        area: AreaId::NameField,
    };

    (file && open(&crate::search::view::INPUT_LINE)) || open(&branches) || open(&name)
}

/// Список владельца `ComponentId` на месте дерева. Опубликованный занимает место дерева и берёт фокус,
/// из нескольких - открытый последним; его область - `panel_list_area(component)`. Убирает его владелец, по
/// `CommonCancel` своей области тоже: так дерево возвращает сегмент шапки.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelListView {
    /// Подпись сегмента.
    pub label: UiText,
    /// Сколько в нём строк.
    pub count: usize,
}

pub struct PanelList;

impl ViewType for PanelList {
    type Publisher = AnyPublisher;
    type Id = ComponentId;
    type Value = PanelListView;
}

/// Сегмент шапки владельца `ComponentId` без списка на месте дерева: нажатие - действие `act`, оно
/// открывает список. Пока какой-нибудь список показан, сегментов нет.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelTabView {
    pub label: UiText,
    /// Сколько строк будет в списке.
    pub count: usize,
    pub act: KeyAction,
}

pub struct PanelTab;

impl ViewType for PanelTab {
    type Publisher = AnyPublisher;
    type Id = ComponentId;
    type Value = PanelTabView;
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
pub struct TreeRowView {
    pub path: PathBuf,
    pub depth: usize,
    pub dir: bool,
    pub open: bool,
    pub marked: bool,
}

impl TreeRowView {
    pub(super) fn new(node: &Node, marked: bool) -> Self {
        TreeRowView {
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
pub struct FileTreeView {
    /// Сколько строк во всём дереве.
    pub count: usize,
    pub selected: Option<usize>,
    pub marked: usize,
    /// Место в строках.
    pub top: f64,
    pub lines: Vec<TreeRowView>,
    /// Фокус у панели: и пока открыта строка ввода, к которой он ушёл из неё.
    pub has_focus: bool,
    /// Показанный по просьбе путь: его строка видна выбранной и без фокуса у панели.
    pub revealed_path: Option<PathBuf>,
    /// Папка, в которую ляжет перетаскиваемое.
    pub drop_target: Option<PathBuf>,
}

pub struct FileTree;

impl ViewType for FileTree {
    type Publisher = SinglePublisher<super::Files>;
    type Id = ();
    type Value = FileTreeView;
}

/// Место поля имени в дереве; `None` - поля нет или его строки нет.
pub struct NameFieldRect;

impl ViewType for NameFieldRect {
    type Publisher = SinglePublisher<super::Files>;
    type Id = ();
    type Value = Option<PlaceView>;
}

/// Как красить имена файлов во вкладках, дереве и списках: что знает о файлах публикующий.
#[derive(Clone, Debug, PartialEq)]
pub enum FileDecorationsView {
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
    type Value = FileDecorationsView;
}

/// Файлы с замечаниями по порядку путей: волна под именем.
pub fn files_with_problems<'a>(views: &ViewReader<'a>) -> &'a [(PathBuf, bool)] {
    let painted = views
        .ids::<FileDecorations>()
        .filter_map(|id| views.read::<FileDecorations>(id));
    let mut problems = painted.filter_map(|paint| match paint {
        FileDecorationsView::Problems(list) => Some(&**list),
        FileDecorationsView::Git { .. } => None,
    });

    problems.next().unwrap_or(&[])
}
