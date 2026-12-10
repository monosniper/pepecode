//! Раскладка окна: от чего она зависит, части окна, масштаб, область редактора и число строк.

use winit::window::Window;

use crate::paint::{self, Area};

/// Наименьшая ширина панели файлов, до которой её сужают мышью.
pub(crate) const PANEL_MIN: f32 = 120.0;
/// Пределы ширины колонки авторов, которую тянут мышью.
pub(crate) const BLAME_MIN: f32 = 80.0;
pub(crate) const BLAME_MAX: f32 = 600.0;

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
    /// Под показанным файлом хлебные крошки.
    pub(crate) crumbs: bool,
    /// Предпросмотр - таблица: он стоит отдельным островом.
    pub(crate) island: bool,
    /// Две панели редактора: доля левой и раскладывается ли правая; `None` - панель одна.
    pub(crate) halves: Option<paint::PaneSplit>,
    /// Число рядов вкладок другой панели на экране и показан ли в ней файл не с текстом.
    pub(crate) other_rows: usize,
    pub(crate) other_viewer: bool,
    pub(crate) other_crumbs: bool,
    /// Окно теста без дисплея: кадр рисуется в память (`App::draw_to`).
    #[cfg(test)]
    pub(crate) screen: Option<Screen>,
}

/// Окно, под которое раскладывается кадр: размер в пикселях, масштаб и развёрнуто ли оно.
#[derive(Clone, Copy)]
pub(crate) struct Screen {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) factor: f64,
    pub(crate) maximized: bool,
}

impl From<&Window> for Screen {
    fn from(window: &Window) -> Self {
        let size = window.inner_size();
        Screen {
            width: size.width,
            height: size.height,
            factor: window.scale_factor(),
            maximized: window.is_maximized(),
        }
    }
}

/// Высота области текста в окне, в пикселях, включая неполную нижнюю строку: по ней можно
/// кликнуть, и автопрокрутка с неё не начинается.
pub(crate) fn text_height(window: impl Into<Screen>, split: Split) -> f64 {
    pane(window, split).height as f64
}

/// Масштаб интерфейса: масштаб окна, умноженный на размер шрифта из настроек.
pub(crate) fn scale(window: impl Into<Screen>, split: Split) -> f32 {
    window.into().factor as f32 * split.zoom
}

pub(crate) fn layout(window: impl Into<Screen>, split: Split) -> paint::Layout {
    let window = window.into();
    let size = (window.width, window.height);

    let layout = paint::layout(
        size.0 as usize,
        size.1 as usize,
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
    match (split.viewer, split.crumbs) {
        (true, _) => layout.with_view_bar(scale(window, split)),
        (false, true) => layout.with_crumbs(scale(window, split)),
        (false, false) => layout,
    }
}

/// Раскладка другой панели редактора: её вкладки, лист и текст; без неё - `None`.
pub(crate) fn other_layout(window: impl Into<Screen>, split: Split) -> Option<paint::Layout> {
    let halves = split.halves?;
    let window = window.into();
    let size = (window.width, window.height);
    let scale = scale(window, split);
    let layout = paint::layout(
        size.0 as usize,
        size.1 as usize,
        scale,
        split.panel,
        split.project,
        split.other_rows,
        0.0,
        0.0,
        Some(paint::PaneSplit {
            right: !halves.right,
            ..halves
        }),
    );

    Some(match (split.other_viewer, split.other_crumbs) {
        (true, _) => layout.with_view_bar(scale),
        (false, true) => layout.with_crumbs(scale),
        (false, false) => layout,
    })
}

/// Редактор в окне: всё правее панели файлов и ниже вкладок.
pub(crate) fn pane(window: impl Into<Screen>, split: Split) -> Area {
    layout(window, split).pane
}

/// Число строк текста, целиком помещающихся в окно.
pub(crate) fn rows(window: impl Into<Screen>, split: Split) -> usize {
    let window = window.into();
    paint::page(pane(window, split).height, scale(window, split))
}
