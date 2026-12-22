//! Заголовок окна: кнопки проекта и ветки слева, кнопки окна справа. Рамку окна рисует сам
//! редактор.

use crate::draw::{Face, Size};

/// Высота заголовка (`size-titlebar`).
const HEIGHT: f32 = 38.0;
/// Кнопки проекта и ветки: левый край первой, высота, отступы внутри, промежуток между частями
/// и между кнопками, сторона значка приложения.
const LEFT: f32 = 4.0;
const BUTTON: f32 = 28.0;
const PAD: f32 = 8.0;
const GAP: f32 = 6.0;
const ICON: f32 = 20.0;
/// Круглые кнопки окна: сторона, шаг между центрами, отступ от правого края.
const WINDOW_BUTTON_SIZE: f32 = 24.0;
const WINDOW_BUTTON_STEP: f32 = 36.0;
const RIGHT: f32 = 4.0;

/// Кнопка заголовка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TitleButton {
    /// Проект: список проектов.
    Project,
    /// Ветка: переключение ветки.
    Branch,
    Minimize,
    Maximize,
    Close,
}

const WINDOW: [TitleButton; 3] = [
    TitleButton::Minimize,
    TitleButton::Maximize,
    TitleButton::Close,
];

pub fn title_height(scale: f32) -> usize {
    crate::draw::geom::scaled(HEIGHT, scale)
}

/// Что написано на кнопках проекта и ветки; пустое имя - кнопки нет.
#[derive(Clone, Copy)]
pub struct Heading<'a> {
    pub project: &'a str,
    pub branch: &'a str,
    /// Ветку можно переключить: кнопка ветки нажимается.
    pub checkout: bool,
}

/// Места кнопок заголовка.
pub struct TitleBarLayout;

impl TitleBarLayout {
    /// Сторона значка приложения и промежуток между частями кнопки.
    pub const ICON: f32 = ICON;
    pub const GAP: f32 = GAP;
    pub const PAD: f32 = PAD;
    pub const WINDOW: [TitleButton; 3] = WINDOW;

    /// Верх и высота кнопок проекта и ветки в заголовке высотой `height`.
    pub fn button(height: usize, scale: f32) -> (i32, usize) {
        let button = crate::draw::geom::scaled(BUTTON, scale);

        ((height as i32 - button as i32) / 2, button)
    }

    /// Верх и сторона круглых кнопок окна.
    pub fn window_button(height: usize, scale: f32) -> (i32, usize) {
        let round = crate::draw::geom::scaled(WINDOW_BUTTON_SIZE, scale);

        ((height as i32 - round as i32) / 2, round)
    }

    /// Середина кнопки окна номер `index` в заголовке шириной `width`.
    pub fn center(index: usize, width: usize, scale: f32) -> f32 {
        window_center(index, width, scale)
    }

    /// Левый и правый край кнопок проекта и ветки, у отсутствующей они совпадают; `measure` - ширина текста начертанием.
    pub fn button_edges(
        measure: &mut dyn FnMut(Face, &str) -> f32,
        scale: f32,
        heading: Heading,
    ) -> [(f32, f32); 2] {
        let project = match heading.project {
            "" => 0.0,
            name => {
                let name = measure(Face::Strong, name);
                let chevron = Size::S16.width(scale);
                (2.0 * PAD + ICON + 2.0 * GAP) * scale + name + chevron
            }
        };
        let branch = match heading.branch {
            "" => 0.0,
            name => {
                let name = measure(Face::Body, name);
                let signs = Size::S16.width(scale) + Size::S16.width(scale);
                (2.0 * PAD + 2.0 * GAP) * scale + name + signs
            }
        };
        let left = LEFT * scale;
        let second = left + project + GAP * scale;

        [(left, left + project), (second, second + branch)]
    }
}

/// Середина кнопки окна номер `index` слева направо в заголовке шириной `width`.
fn window_center(index: usize, width: usize, scale: f32) -> f32 {
    width as f32
        - (RIGHT + WINDOW_BUTTON_SIZE / 2.0 + (2 - index) as f32 * WINDOW_BUTTON_STEP) * scale
}
