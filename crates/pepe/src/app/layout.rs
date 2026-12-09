//! Раскладка окна: от чего она зависит, части окна, масштаб, область редактора и число строк.

use winit::window::Window;

use super::App;
use crate::paint::{self, Area};

/// То, от чего зависит раскладка окна.
#[derive(Clone, Copy)]
pub(super) struct Split {
    /// Ширина панели файлов в пикселях до масштабирования; ноль - панель спрятана.
    pub(super) panel: f32,
    /// Открыт проект: спрятанная панель оставляет полоску у края окна.
    pub(super) project: bool,
    /// Число рядов вкладок на экране, по расчёту последнего кадра.
    pub(super) tab_rows: usize,
    /// Во сколько раз интерфейс крупнее исходного: из размера шрифта в настройках.
    pub(super) zoom: f32,
    /// Ширина колонки авторов строк в пикселях до масштабирования; ноль - колонки нет.
    pub(super) blame: f32,
    /// Ширина, которую колонка авторов получает, когда она есть; её меняют, таская границу.
    pub(super) blame_width: f32,
    /// Справа от редактора - предпросмотр Markdown.
    pub(super) preview: bool,
    /// Доля места редактора под предпросмотром Markdown; её меняют, таская границу.
    pub(super) share: f32,
    /// Показан файл не с текстом: над ним полоса просмотра.
    pub(super) viewer: bool,
    /// Предпросмотр - таблица: он стоит отдельным островом.
    pub(super) island: bool,
    /// Две панели редактора: доля левой и раскладывается ли правая; `None` - панель одна.
    pub(super) halves: Option<paint::Halves>,
    /// Число рядов вкладок другой панели на экране и показан ли в ней файл не с текстом.
    pub(super) other_rows: usize,
    pub(super) other_viewer: bool,
}

impl App {
    /// Область редактора и масштаб при нынешнем размере окна; `None` - окна ещё нет.
    pub(super) fn pane_frame(&self) -> Option<(paint::Area, f32)> {
        self.sheet(self.active)
    }

    /// Область редактора панели, в которой показана вкладка `tab`, и масштаб; `None` - окна
    /// нет или вкладка не показана.
    pub(super) fn sheet(&self, tab: usize) -> Option<(paint::Area, f32)> {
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
pub(super) fn text_height(window: &Window, split: Split) -> f64 {
    pane(window, split).height as f64
}

/// Масштаб интерфейса: масштаб окна, умноженный на размер шрифта из настроек.
pub(super) fn scale(window: &Window, split: Split) -> f32 {
    window.scale_factor() as f32 * split.zoom
}

pub(super) fn layout(window: &Window, split: Split) -> paint::Layout {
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
pub(super) fn other_layout(window: &Window, split: Split) -> Option<paint::Layout> {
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
pub(super) fn pane(window: &Window, split: Split) -> Area {
    layout(window, split).pane
}

/// Число строк текста, целиком помещающихся в окно.
pub(super) fn rows(window: &Window, split: Split) -> usize {
    paint::page(pane(window, split).height, scale(window, split))
}
