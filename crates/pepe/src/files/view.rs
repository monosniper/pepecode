use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

use pepe_core::Node;
use pepe_ui::{git_status::GitStatuses, keys::KeyAction, text::UiText};

use crate::exec::{
    AnyPublisher, ComponentId, SinglePublisher, ViewReader, ViewType,
    view::{AreaId, AreaKey, PlaceView},
};

/// На какой доле высоты дерева окажется строка, к которой оно прокручено, если её не было видно.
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

/// Область списка, который компонент `component` показывает на месте дерева.
pub const fn panel_list_area(component: ComponentId) -> AreaKey {
    AreaKey {
        component,
        area: AreaId::PanelList,
    }
}

/// Открыта ли строка, рядом с которой списку в панели не место: поиск файла по имени, окошко веток
/// или имя в дереве. Пока она открыта, списки на месте дерева не показываются.
pub fn is_covered_by_list(views: &ViewReader) -> bool {
    let order = views
        .read::<crate::exec::view::Stack>(&())
        .map(|it| &it.order);
    let is_open = |area: &AreaKey| order.is_some_and(|order| order.contains(area));
    let prompt = views.read::<crate::search::view::Prompt>(&());
    let is_file_search = prompt.is_some_and(|it| it.kind == crate::search::view::SearchKind::File);
    let branches = AreaKey {
        component: ComponentId::Vcs,
        area: AreaId::InputLine,
    };

    (is_file_search && is_open(&crate::search::view::INPUT_LINE))
        || is_open(&branches)
        || is_open(&crate::file_ops::view::NAME)
}

/// Список компонента `ComponentId` на месте дерева. Опубликованный список занимает место дерева и
/// берёт фокус; из нескольких виден открытый последним. Его область - `panel_list_area(component)`.
/// Убирает список его владелец, в том числе по `CommonCancel` в этой области: его шлёт сегмент
/// шапки, возвращающий дерево.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelListView {
    /// Подпись сегмента.
    pub label: UiText,
    /// Сколько в списке строк.
    pub count: usize,
    /// Это вкладка панели, а не список на время: она занимает и место подвала и не закрывается,
    /// когда открывают строку со своим списком.
    pub is_tab: bool,
}

pub struct PanelList;

impl ViewType for PanelList {
    type Publisher = AnyPublisher;
    type Id = ComponentId;
    type Value = PanelListView;
}

/// Сегмент шапки, который откроет список компонента `ComponentId` действием `act`. Пока показан
/// список другого компонента, таких сегментов нет.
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
    type Value = Vec<PanelTabView>;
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
    pub is_marked: bool,
}

impl TreeRowView {
    pub(super) fn new(node: &Node, is_marked: bool) -> Self {
        TreeRowView {
            path: node.path.clone(),
            depth: node.depth,
            dir: node.dir,
            open: node.open,
            is_marked,
        }
    }
}

/// Дерево файлов; прокрутка - та, к которой оно придёт после анимации.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileTreeView {
    /// Сколько строк во всём дереве.
    pub count: usize,
    pub selected: Option<usize>,
    pub marked_count: usize,
    /// Прокрутка в строках.
    pub top: f64,
    pub lines: Vec<TreeRowView>,
    /// Фокус в панели либо в строке ввода, которая вернёт его ей.
    pub has_focus: bool,
    /// Путь, который просили показать: его строка видна выбранной и без фокуса в панели.
    pub revealed_path: Option<PathBuf>,
    /// Директория, в которую ляжет перетаскиваемое.
    pub drop_target: Option<PathBuf>,
}

pub struct FileTree;

impl ViewType for FileTree {
    type Publisher = SinglePublisher<super::Files>;
    type Id = ();
    type Value = FileTreeView;
}

/// Где в окне поле имени; `None`, если поля или его строки в дереве нет.
pub struct NameFieldRect;

impl ViewType for NameFieldRect {
    type Publisher = SinglePublisher<super::Files>;
    type Id = ();
    type Value = Option<PlaceView>;
}

/// Чем помечать имена файлов во вкладках, дереве и списках.
#[derive(Clone, Debug, PartialEq)]
pub enum FileDecorationsView {
    /// Файлы с замечаниями по порядку путей и есть ли среди замечаний ошибка: имя подчёркивается
    /// волной.
    Problems(Arc<[(PathBuf, bool)]>),
    /// Состояния файлов в git проекта `root`: от них зависит цвет имени.
    Git {
        root: PathBuf,
        statuses: Arc<GitStatuses>,
    },
}

/// Пометки имён файлов от компонента с этим id.
pub struct FileDecorations;

impl ViewType for FileDecorations {
    type Publisher = AnyPublisher;
    type Id = ComponentId;
    type Value = FileDecorationsView;
}

/// Файлы с замечаниями по порядку путей и есть ли среди замечаний ошибка.
pub fn files_with_problems<'a>(views: &ViewReader<'a>) -> &'a [(PathBuf, bool)] {
    let decorations = views
        .ids::<FileDecorations>()
        .filter_map(|id| views.read::<FileDecorations>(id));
    let mut problems = decorations.filter_map(|decorations| match decorations {
        FileDecorationsView::Problems(list) => Some(&**list),
        FileDecorationsView::Git { .. } => None,
    });

    problems.next().unwrap_or(&[])
}
