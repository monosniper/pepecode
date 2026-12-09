//! Раскладка окна: от чего она зависит, части окна, масштаб, область редактора и число строк.

use winit::window::Window;

use crate::app::App;
use crate::paint::{self, Area};

/// То, от чего зависит раскладка окна.
#[derive(Clone, Copy)]
pub(crate) struct Split {
    /// Ширина панели файлов в пикселях до масштабирования; ноль - панель спрятана.
    pub(crate) panel: f32,
    /// Открыт проект: спрятанная панель оставляет полоску у края окна.
    pub(crate) project: bool,
    /// Число рядов вкладок на экране, по расчёту последнего кадра.
    pub(crate) tab_rows: usize,
    /// Во сколько раз интерфейс крупнее исходного: из размера шрифта в настройках.
    pub(crate) zoom: f32,
    /// Ширина колонки авторов строк в пикселях до масштабирования; ноль - колонки нет.
    pub(crate) blame: f32,
    /// Ширина, которую колонка авторов получает, когда она есть; её меняют, таская границу.
    pub(crate) blame_width: f32,
    /// Справа от редактора - предпросмотр Markdown.
    pub(crate) preview: bool,
    /// Доля места редактора под предпросмотром Markdown; её меняют, таская границу.
    pub(crate) share: f32,
    /// Показан файл не с текстом: над ним полоса просмотра.
    pub(crate) viewer: bool,
    /// Предпросмотр - таблица: он стоит отдельным островом.
    pub(crate) island: bool,
    /// Две панели редактора: доля левой и раскладывается ли правая; `None` - панель одна.
    pub(crate) halves: Option<paint::Halves>,
    /// Число рядов вкладок другой панели на экране и показан ли в ней файл не с текстом.
    pub(crate) other_rows: usize,
    pub(crate) other_viewer: bool,
}

impl App {
    /// Область редактора и масштаб при нынешнем размере окна; `None` - окна ещё нет.
    pub(crate) fn pane_frame(&self) -> Option<(paint::Area, f32)> {
        self.sheet(self.active)
    }

    /// Область редактора панели, в которой показана вкладка `tab`, и масштаб; `None` - окна
    /// нет или вкладка не показана.
    pub(crate) fn sheet(&self, tab: usize) -> Option<(paint::Area, f32)> {
        let window = self.surface.as_ref()?.window();
        let area = match tab == self.active {
            true => pane(window, self.split),
            false if self.panes.shown_other() == Some(tab) => {
                other_layout(window, self.split)?.pane
            }
            false => return None,
        };

        Some((area, scale(window, self.split)))
    }
}

/// Высота области текста в окне, в пикселях, включая неполную нижнюю строку: по ней можно
/// кликнуть, и автопрокрутка с неё не начинается.
pub(crate) fn text_height(window: &Window, split: Split) -> f64 {
    pane(window, split).height as f64
}

/// Масштаб интерфейса: масштаб окна, умноженный на размер шрифта из настроек.
pub(crate) fn scale(window: &Window, split: Split) -> f32 {
    window.scale_factor() as f32 * split.zoom
}

pub(crate) fn layout(window: &Window, split: Split) -> paint::Layout {
    let size = window.inner_size();

    let layout = paint::layout(
        size.width as usize,
        size.height as usize,
        scale(window, split),
        split.panel,
        split.project,
        split.tab_rows,
        split.blame,
        if split.preview { split.share } else { 0.0 },
        split.halves,
    );

    let layout = match split.island {
        true => layout.with_island(scale(window, split)),
        false => layout,
    };
    match split.viewer {
        true => layout.with_view_bar(scale(window, split)),
        false => layout,
    }
}

/// Раскладка другой панели редактора: её вкладки, лист и текст; без неё - `None`.
pub(crate) fn other_layout(window: &Window, split: Split) -> Option<paint::Layout> {
    let halves = split.halves?;
    let size = window.inner_size();
    let scale = scale(window, split);
    let layout = paint::layout(
        size.width as usize,
        size.height as usize,
        scale,
        split.panel,
        split.project,
        split.other_rows,
        0.0,
        0.0,
        Some(paint::Halves {
            right: !halves.right,
            ..halves
        }),
    );

    Some(match split.other_viewer {
        true => layout.with_view_bar(scale),
        false => layout,
    })
}

/// Редактор в окне: всё правее панели файлов и ниже вкладок.
pub(crate) fn pane(window: &Window, split: Split) -> Area {
    layout(window, split).pane
}

/// Число строк текста, целиком помещающихся в окно.
pub(crate) fn rows(window: &Window, split: Split) -> usize {
    paint::page(pane(window, split).height, scale(window, split))
}
