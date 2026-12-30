use crate::exec::view::{Place, PlaceId};
use std::path::PathBuf;

use pepe_lib::editor::split_tree::{PaneId, PaneLimits, PanePlaces, SplitTree};
use pepe_ui::draw::{
    PixelRect, Scale,
    layout::{MIN_PANE_HEIGHT, MIN_PANE_WIDTH, PaneParts, SPACE},
    parts::TAB_ROWS,
};

use crate::exec::{
    ComponentId, SinglePublisher, TrackingReader, ViewReader, ViewType,
    view::{AreaId, AreaKey, Point, Rect},
};

/// Какая доля страницы у каждого её края открывает новую панель для брошенной вкладки.
pub(crate) const EDGE_SHARE: f64 = 0.2;

/// Зазор между панелями и наименьший размер панели при масштабе `scale`.
pub(crate) fn pane_limits(scale: Scale) -> PaneLimits {
    PaneLimits {
        gap: scale.size(SPACE),
        min_width: scale.size(MIN_PANE_WIDTH),
        min_height: scale.size(MIN_PANE_HEIGHT),
    }
}

/// Сколько рядов вкладок помещается в панель `rect`: в панели ниже двух наименьших - один, уже двух
/// наименьших - два.
pub(crate) fn max_tab_rows(rect: PixelRect, scale: Scale) -> usize {
    let limits = pane_limits(scale);
    if rect.height < 2 * limits.min_height {
        1
    } else if rect.width < 2 * limits.min_width {
        2
    } else {
        TAB_ROWS
    }
}

/// Область текста файла `path`.
pub fn text_area(path: PathBuf) -> AreaKey {
    AreaKey::new(ComponentId::Texts, AreaId::Text(path))
}

/// Полоса вкладок панели.
pub const fn tab_bar_area(pane: PaneId) -> AreaKey {
    AreaKey {
        component: ComponentId::Panes,
        area: AreaId::TabBar(pane),
    }
}

/// Какой файл показан в каждой панели и какая панель активна.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownFilesView {
    /// Панели слева направо и сверху вниз.
    pub panes: Vec<(PaneId, Option<PathBuf>)>,
    pub active_pane: PaneId,
}

impl ShownFilesView {
    /// Файл активной панели.
    pub fn active(&self) -> Option<&PathBuf> {
        let active = self
            .panes
            .iter()
            .find(|(pane, _)| *pane == self.active_pane);

        active.and_then(|(_, path)| path.as_ref())
    }

    /// Файлы, показанные в панелях.
    pub fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.panes.iter().filter_map(|(_, path)| path.as_ref())
    }

    /// Файлы остальных панелей.
    pub fn inactive(&self) -> impl Iterator<Item = &PathBuf> {
        let panes = self.panes.iter();

        panes
            .filter(|(pane, _)| *pane != self.active_pane)
            .filter_map(|(_, path)| path.as_ref())
    }

    /// Панель, в которой показан файл.
    pub fn pane_of(&self, path: &PathBuf) -> Option<PaneId> {
        let pane_and_path = self
            .panes
            .iter()
            .find(|(_, shown_path)| shown_path.as_ref() == Some(path));

        pane_and_path.map(|(pane, _)| *pane)
    }
}

pub struct ShownFiles;

impl ViewType for ShownFiles {
    type Publisher = SinglePublisher<super::Panes>;
    type Id = ();
    type Value = ShownFilesView;
}

/// Текст, который показывает предпросмотр поверх вкладок.
pub fn search_preview_text<'a>(views: &ViewReader<'a>) -> Option<&'a PathBuf> {
    let is_on_top = |id: &&PlaceId| views.read::<Place>(id).is_some_and(|place| place.on_top);
    let mut preview_places = views.ids::<Place>().filter(is_on_top);

    preview_places.find_map(text_of_place)
}

/// Текст, место которого `id`; `None` - это место другой области.
pub(super) fn text_of_place(id: &PlaceId) -> Option<&PathBuf> {
    match &id.area {
        AreaKey {
            component: ComponentId::Texts,
            area: AreaId::Text(path),
        } => Some(path),
        _ => None,
    }
}

/// Текст перед пользователем: предпросмотр, а без него вкладка активной панели.
pub fn current_text<'a>(views: &ViewReader<'a>) -> Option<&'a PathBuf> {
    search_preview_text(views).or_else(|| views.read::<ShownFiles>(&())?.active())
}

/// Вкладки одной панели.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaneTabs {
    pub id: PaneId,
    pub tabs: Vec<PathBuf>,
    pub shown_path: Option<PathBuf>,
    /// Верхний видимый ряд полосы.
    pub first_visible_row: usize,
}

/// Вкладки панелей по порядку и дерево разрезов.
#[derive(Clone, Debug, PartialEq)]
pub struct TabsView {
    pub panes: Vec<PaneTabs>,
    pub splits: SplitTree,
}

pub struct Tabs;

impl ViewType for Tabs {
    type Publisher = SinglePublisher<super::Panes>;
    type Id = ();
    type Value = TabsView;
}

/// Места панелей целиком и границ между ними.
pub struct SplitLayout;

impl ViewType for SplitLayout {
    type Publisher = SinglePublisher<super::Panes>;
    type Id = ();
    type Value = PanePlaces;
}

/// Место панели, в которой показан файл `path`: вместе с полосой вкладок и предпросмотром.
pub fn pane_rect(path: &PathBuf, views: &mut TrackingReader) -> Option<PixelRect> {
    let pane = views.read::<ShownFiles>(&())?.pane_of(path)?;
    let places = views.read::<SplitLayout>(&())?;
    let (_, rect) = places.panes.iter().find(|(id, _)| *id == pane)?;

    Some(*rect)
}

/// Панель, которая ближе всех к точке окна.
pub(super) fn nearest_pane(places: &PanePlaces, at: Point) -> Option<PaneId> {
    let distance = |rect: PixelRect| {
        let rect = Rect::from(rect);
        let nearest_x = at.x.clamp(rect.x, rect.x + rect.width);
        let nearest_y = at.y.clamp(rect.y, rect.y + rect.height);

        (at.x - nearest_x).hypot(at.y - nearest_y)
    };
    let nearest = (places.panes.iter())
        .filter(|(_, rect)| !rect.is_empty())
        .min_by(|(_, first), (_, second)| distance(*first).total_cmp(&distance(*second)));

    nearest.map(|(pane, _)| *pane)
}

/// Из каких частей состоят панели: полоса вкладок, страница, текст.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaneRectsView {
    pub panes: Vec<(PaneId, PaneParts)>,
    /// Место предпросмотра справа от текста активной панели и зазор между ними.
    pub preview: Option<(PixelRect, usize)>,
}

impl PaneRectsView {
    pub fn pane(&self, id: PaneId) -> Option<PaneParts> {
        let pane = self.panes.iter().find(|(pane, _)| *pane == id);

        pane.map(|(_, parts)| *parts)
    }

    pub fn pages(&self) -> impl Iterator<Item = PixelRect> {
        self.panes.iter().map(|(_, parts)| parts.page)
    }
}

pub struct PaneRects;

/// Место текста активной панели: по видам `ShownFiles` и `PaneRects`.
pub fn active_text_area(views: &ViewReader) -> PixelRect {
    let shown_files = views.read::<ShownFiles>(&());
    let panes = shown_files.zip(views.read::<PaneRects>(&()));
    let active_pane = panes.and_then(|(shown_files, panes)| panes.pane(shown_files.active_pane));

    active_pane.map_or(Default::default(), |active_pane| active_pane.text)
}

impl ViewType for PaneRects {
    type Publisher = SinglePublisher<super::Panes>;
    type Id = ();
    type Value = PaneRectsView;
}

/// Место, которое займёт перетаскиваемая вкладка, если отпустить её сейчас: новая панель или
/// страница нынешней.
pub struct DropPreview;

impl ViewType for DropPreview {
    type Publisher = SinglePublisher<super::Panes>;
    type Id = ();
    type Value = Option<Rect>;
}

/// Место текста `rect` вместе с полем над ним: от верха страницы панели, взятой из вида
/// `PaneRects`.
pub fn page_rect(rect: Rect, views: &ViewReader) -> PixelRect {
    let area = rect.area();
    let panes = views.read::<PaneRects>(&());
    let page = panes.and_then(|panes| {
        panes.pages().find(|page| {
            let is_same_column = page.left <= area.left && area.left < page.left + page.width;
            is_same_column && page.top <= area.top && area.top <= page.top + page.height
        })
    });
    let top = page.map_or(area.top, |page| page.top);

    PixelRect {
        top,
        height: area.top + area.height - top,
        ..area
    }
}
