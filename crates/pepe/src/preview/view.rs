use std::path::PathBuf;

use pepe_ui::draw::parts::{MarkdownPosition, ZoomState};

use crate::exec::{
    ComponentId, SinglePublisher, ViewType,
    input::KeyAction,
    view::{AreaId, AreaKey},
};

/// Какую долю места текста занимает предпросмотр: сначала, самую маленькую и самую большую.
pub(crate) const DEFAULT_SHARE: f32 = 0.5;
pub(super) const MIN_SHARE: f32 = 0.15;
pub(crate) const MAX_SHARE: f32 = 0.85;

/// Область предпросмотра файла `path`.
pub fn preview_area(path: PathBuf) -> AreaKey {
    AreaKey::new(ComponentId::Preview, AreaId::Preview(path))
}

/// Действия предпросмотра Markdown, когда клавиши принимает он: копирование выделенного.
pub const ACTS: &[KeyAction] = &[KeyAction::EditCopy];

/// Предпросмотр справа от показанного текста активной панели.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewPaneView {
    pub path: PathBuf,
    /// Какую долю места текста занимает предпросмотр.
    pub share: f32,
    /// Предпросмотр выглядит отдельной панелью: так показана таблица.
    pub is_separate_pane: bool,
}

/// Предпросмотр справа от текста. `None` - его нет: он выключен, показанный файл его не имеет или
/// открыто окошко поиска по проекту.
pub struct PreviewPane;

impl ViewType for PreviewPane {
    type Publisher = SinglePublisher<super::Preview>;
    type Id = ();
    type Value = Option<PreviewPaneView>;
}

/// Что показывает предпросмотр текста: разобранная ревизия, масштаб SVG и прокрутка вбок широких
/// блоков Markdown; `zoom` `None` - картинка вписана целиком.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreviewStateView {
    pub revision: Option<u64>,
    pub zoom: Option<ZoomState>,
    /// Номер первого блока документа и на сколько пикселей содержимое сдвинуто влево.
    pub wide_block_shifts: Vec<(usize, f64)>,
}

pub struct PreviewState;

impl ViewType for PreviewState {
    type Publisher = SinglePublisher<super::Preview>;
    type Id = PathBuf;
    type Value = PreviewStateView;
}

/// Выделение в предпросмотре: файл, начало и конец.
pub struct PreviewSelection;

impl ViewType for PreviewSelection {
    type Publisher = SinglePublisher<super::Preview>;
    type Id = ();
    type Value = Option<(PathBuf, MarkdownPosition, MarkdownPosition)>;
}
