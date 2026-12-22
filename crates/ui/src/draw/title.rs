//! Заголовок окна: места кнопок проекта и ветки слева и кнопок окна справа. Рамку окна рисует сам
//! редактор.

use crate::draw::{Face, Size};

/// Высота заголовка (`size-titlebar`).
const HEIGHT: f32 = 38.0;
/// Размеры кнопок проекта и ветки: левый край первой, высота, поля, промежуток между частями кнопки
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

/// Что написано на кнопках проекта и ветки. Если имя пустое, кнопки нет.
#[derive(Clone, Copy)]
pub struct Heading<'a> {
    pub project: &'a str,
    pub branch: &'a str,
    /// Ветку можно переключить: тогда кнопка ветки нажимается.
    pub checkout: bool,
}

pub struct TitleBarLayout;

impl TitleBarLayout {
    /// Сторона значка приложения, промежуток между частями кнопки и её поля.
    pub const ICON: f32 = ICON;
    pub const GAP: f32 = GAP;
    pub const PAD: f32 = PAD;
    pub const WINDOW: [TitleButton; 3] = WINDOW;

    /// Верх и высота кнопок проекта и ветки в заголовке высотой `height`.
    pub fn button(height: usize, scale: f32) -> (i32, usize) {
        let button_height = crate::draw::geom::scaled(BUTTON, scale);

        ((height as i32 - button_height as i32) / 2, button_height)
    }

    /// Верх и сторона круглых кнопок окна.
    pub fn window_button(height: usize, scale: f32) -> (i32, usize) {
        let button_side = crate::draw::geom::scaled(WINDOW_BUTTON_SIZE, scale);

        ((height as i32 - button_side as i32) / 2, button_side)
    }

    /// Середина кнопки окна номер `index` (слева направо) в заголовке шириной `width`.
    pub fn center(index: usize, width: usize, scale: f32) -> f32 {
        window_center(index, width, scale)
    }

    /// Левый и правый край кнопок проекта и ветки. Если кнопки нет, её края совпадают. `measure`
    /// измеряет ширину текста начертанием.
    pub fn button_edges(
        measure: &mut dyn FnMut(Face, &str) -> f32,
        scale: f32,
        heading: Heading,
    ) -> [(f32, f32); 2] {
        let project_width = match heading.project {
            "" => 0.0,
            name => {
                let name_width = measure(Face::Strong, name);
                let chevron = Size::S16.width(scale);
                (2.0 * PAD + ICON + 2.0 * GAP) * scale + name_width + chevron
            }
        };
        let branch_width = match heading.branch {
            "" => 0.0,
            name => {
                let name_width = measure(Face::Body, name);
                let icons_width = Size::S16.width(scale) + Size::S16.width(scale);
                (2.0 * PAD + 2.0 * GAP) * scale + name_width + icons_width
            }
        };
        let left = LEFT * scale;
        let branch_left = left + project_width + GAP * scale;

        [
            (left, left + project_width),
            (branch_left, branch_left + branch_width),
        ]
    }
}

fn window_center(index: usize, width: usize, scale: f32) -> f32 {
    width as f32
        - (RIGHT + WINDOW_BUTTON_SIZE / 2.0 + (2 - index) as f32 * WINDOW_BUTTON_STEP) * scale
}
