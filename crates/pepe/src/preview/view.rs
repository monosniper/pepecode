use std::path::PathBuf;

use pepe_ui::draw::parts::{MarkdownPosition, ZoomState};

use crate::exec::{
    ComponentId, SinglePublisher, ViewType,
    input::KeyAction,
    view::{AreaId, AreaKey},
};

/// Доля места текста под предпросмотром: при запуске и после двойного щелчка по границе,
/// ближайшие к краям.
pub(crate) const DEFAULT_SHARE: f32 = 0.5;
pub(super) const MIN_SHARE: f32 = 0.15;
pub(crate) const MAX_SHARE: f32 = 0.85;

/// Область предпросмотра файла `path`.
pub fn preview_area(path: PathBuf) -> AreaKey {
    AreaKey::new(ComponentId::Preview, AreaId::Preview(path))
}

/// Действия предпросмотра Markdown, в котором щёлкнули: копия выделенного.
pub const ACTS: &[KeyAction] = &[KeyAction::EditCopy];

/// Предпросмотр справа от показанного текста активной панели.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewPaneView {
    pub path: PathBuf,
    /// Доля места текста под предпросмотром.
    pub share: f32,
    /// Отдельной панелью: таблица.
    pub is_separate_pane: bool,
}

/// Предпросмотр справа; `None` - его нет: выключен, у показанного файла его не бывает или
/// открыто окошко поиска по проекту.
pub struct PreviewPane;

impl ViewType for PreviewPane {
    type Publisher = SinglePublisher<super::Preview>;
    type Id = ();
    type Value = Option<PreviewPaneView>;
}

/// Готовое в предпросмотре текста: ревизия разобранного и масштаб SVG (`None` - вписана).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreviewStateView {
    pub revision: Option<u64>,
    pub zoom: Option<ZoomState>,
}

pub struct PreviewState;

impl ViewType for PreviewState {
    type Publisher = SinglePublisher<super::Preview>;
    type Id = PathBuf;
    type Value = PreviewStateView;
}

/// Выделенное в предпросмотре: файл, начало и конец.
pub struct PreviewSelection;

impl ViewType for PreviewSelection {
    type Publisher = SinglePublisher<super::Preview>;
    type Id = ();
    type Value = Option<(PathBuf, MarkdownPosition, MarkdownPosition)>;
}
