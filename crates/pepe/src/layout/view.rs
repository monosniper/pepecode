use crate::vcs::view::{BranchLabel, BranchLabelView, OpenedRequest};
use std::{sync::Arc, time::Instant};

use pepe_core::visible_path;
use pepe_ui::{
    draw::{
        PixelRect,
        title::{Heading, RequestHeading},
    },
    picture::Picture,
    text::{Phrase, UiText, t},
};

use crate::exec::{
    ComponentId, SinglePublisher, ViewReader, ViewType,
    view::{AreaId, AreaKey, Point, Project},
};

/// Ширина панели файлов до масштабирования: начальная (она же после двойного щелчка по границе) и
/// наименьшая.
pub(crate) const DEFAULT_PANEL_WIDTH: f32 = 272.0;
pub(crate) const MIN_PANEL_WIDTH: f32 = 120.0;

pub const WINDOW_BACKGROUND: AreaKey = AreaKey {
    component: ComponentId::Layout,
    area: AreaId::WindowBackground,
};

/// Имя проекта в заголовке: имя его каталога, а у корня диска - сам путь.
pub fn project_name(views: &ViewReader) -> String {
    // У запроса на слияние имя того проекта, из которого он открыт.
    let request = views
        .read::<OpenedRequest>(&())
        .map(|request| &request.home);
    let Some(root) = request.or_else(|| views.read::<Project>(&())) else {
        return String::new();
    };
    let name = root.file_name().unwrap_or(root.as_os_str());

    visible_path(name).into_text()
}

/// Надписи заголовка: проект, ветка и открытый запрос на слияние.
pub struct HeadingTexts {
    project: String,
    branch: BranchLabelView,
    request: Option<RequestTexts>,
}

struct RequestTexts {
    number: String,
    title: String,
    branches: String,
    refresh_label: String,
    refresh_mark: String,
    /// Подсказка кнопки "Обновить MR".
    refresh_note: String,
    has_unseen_commits: bool,
}

impl HeadingTexts {
    pub fn new(views: &ViewReader) -> Self {
        let project = project_name(views);
        let branch = views
            .read::<BranchLabel>(&())
            .filter(|_| !project.is_empty());
        let request = views.read::<OpenedRequest>(&()).map(|request| {
            let info = &request.info;
            let branches = match &*info.source {
                "" => format!("→ {}", info.target),
                source => format!("{source} → {}", info.target),
            };

            let number = request.number;
            let (refresh_label, refresh_note) = match request.unseen_commit_count {
                Some(count) => (
                    Phrase::RefreshRequest(count).to_string(),
                    Phrase::NewCommitsToShow { number, count }.to_string(),
                ),
                None => (
                    t(UiText::RefreshRequest).to_owned(),
                    t(UiText::CheckRequest).to_owned(),
                ),
            };

            RequestTexts {
                number: format!("!{number}"),
                title: info.title.clone(),
                branches,
                refresh_label,
                refresh_mark: match request.unseen_commit_count {
                    Some(0) => "↓".to_owned(),
                    Some(count) => format!("↓{count}"),
                    None => String::new(),
                },
                refresh_note,
                has_unseen_commits: request.unseen_commit_count.is_some(),
            }
        });

        HeadingTexts {
            project,
            branch: branch.cloned().unwrap_or_default(),
            request,
        }
    }

    /// С какого времени идёт переключение на ветку из заголовка.
    pub fn switching_since(&self) -> Option<Instant> {
        self.branch.switching_since
    }

    /// Что скажет подсказка кнопки "Обновить MR"; без открытого запроса кнопки нет.
    pub fn refresh_note(&self) -> Option<&str> {
        self.request.as_ref().map(|request| &*request.refresh_note)
    }

    pub fn heading(&self) -> Heading<'_> {
        Heading {
            project: &self.project,
            branch: &self.branch.branch,
            is_switching: self.branch.switching_since.is_some(),
            marks: &self.branch.marks,
            request: (self.request.as_ref()).map(|request| RequestHeading {
                number: &request.number,
                title: &request.title,
                branches: &request.branches,
                refresh_label: &request.refresh_label,
                refresh_mark: &request.refresh_mark,
                has_unseen_commits: request.has_unseen_commits,
            }),
        }
    }
}

/// Значок приложения. Сравнивается по адресу, а не по точкам.
#[derive(Clone, Debug)]
pub struct FaviconView(pub Arc<Picture>);

/// Значок приложения, уменьшенный для заголовка: сторона в пикселях и точки. Считается один раз на
/// масштаб, а не в каждом кадре.
#[derive(Clone, Debug, PartialEq)]
pub struct TitleIconView {
    pub size: usize,
    pub pixels: Arc<[u32]>,
}

pub struct TitleIcon;

impl ViewType for TitleIcon {
    type Publisher = SinglePublisher<super::Layout>;
    type Id = ();
    type Value = TitleIconView;
}

impl PartialEq for FaviconView {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

pub struct Favicon;

impl ViewType for Favicon {
    type Publisher = SinglePublisher<super::Layout>;
    type Id = ();
    type Value = FaviconView;
}

pub const RESIZE_BORDER: AreaKey = AreaKey {
    component: ComponentId::Layout,
    area: AreaId::ResizeBorder,
};
pub const TOOLTIP: AreaKey = AreaKey {
    component: ComponentId::Layout,
    area: AreaId::Tooltip,
};

/// Ширина панели файлов до масштабирования; ноль - её нет.
pub struct FilesPanelWidth;

impl ViewType for FilesPanelWidth {
    type Publisher = SinglePublisher<super::Layout>;
    type Id = ();
    type Value = f32;
}

/// Части окна между заголовком и строкой статуса. У той, которой нет, нулевая ширина.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindowLayoutView {
    pub panel: PixelRect,
    pub collapsed_panel: PixelRect,
    /// Место панелей редактора.
    pub editor: PixelRect,
    /// Зазор за панелью файлов: за него тянут её границу.
    pub panel_divider: Option<PixelRect>,
}

pub struct WindowLayout;

impl ViewType for WindowLayout {
    type Publisher = SinglePublisher<super::Layout>;
    type Id = ();
    type Value = WindowLayoutView;
}

/// Скруглённые углы страниц, которые рисуются поверх текста.
pub const PANE_CORNERS: AreaKey = AreaKey {
    component: ComponentId::Layout,
    area: AreaId::PaneCorners,
};

/// Точка окна под кнопкой проекта в заголовке: там открывается меню проекта.
pub fn project_menu_point(views: &ViewReader) -> Option<Point> {
    super::project_menu_point(views)
}
