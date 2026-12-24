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

/// Метка на кнопке ветки: текст и чем он окрашен.
#[derive(Clone, Debug, PartialEq)]
pub struct HeadingMark {
    pub text: String,
    pub kind: MarkKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Ahead,
    Behind,
    Merging,
}

/// Что написано на кнопках проекта и ветки. Если имя пустое, кнопки нет.
#[derive(Clone, Copy)]
pub struct Heading<'a> {
    pub project: &'a str,
    pub branch: &'a str,
    /// Метки после имени ветки: сколько не отправлено, сколько не забрано, идёт ли слияние.
    pub marks: &'a [HeadingMark],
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

    /// Ширина кнопок проекта и ветки без имени: поля, значки и промежутки.
    pub fn icons_widths(scale: f32) -> [f32; 2] {
        let icon = Size::S16.width(scale);

        [
            (2.0 * PAD + ICON + 2.0 * GAP) * scale + icon,
            (2.0 * PAD + 2.0 * GAP) * scale + 2.0 * icon,
        ]
    }

    /// Левый и правый край кнопок проекта и ветки в заголовке шириной `width`. Если кнопки нет, её
    /// края совпадают. Кнопки не заходят на кнопки окна: длинным именам достаётся поровну, а
    /// короткое место уступает. `measure` измеряет ширину текста начертанием.
    pub fn button_edges(
        measure: &mut dyn FnMut(Face, &str) -> f32,
        (width, scale): (usize, f32),
        heading: Heading,
    ) -> [(f32, f32); 2] {
        let left = LEFT * scale;
        let window_left = window_center(0, width, scale) - WINDOW_BUTTON_SIZE / 2.0 * scale;
        let room = window_left - left - 2.0 * GAP * scale;
        let icons_widths = Self::icons_widths(scale);
        let mut full_width = |face, name: &str, icons_width: f32| match name {
            "" => 0.0,
            name => icons_width + measure(face, name),
        };
        let full_widths = [
            full_width(Face::Strong, heading.project, icons_widths[0]),
            full_width(Face::Body, heading.branch, icons_widths[1]),
        ];
        let marks = heading.marks.iter().filter(|_| !heading.branch.is_empty());
        let marks_width: f32 = marks
            .map(|mark| measure(Face::Caption, &mark.text) + GAP * scale)
            .sum();
        let full_widths = [full_widths[0], full_widths[1] + marks_width];
        // Кнопка, в которой не осталось места имени, не показывается.
        let fitted = |index: usize, max_width: f32| match full_widths[index].min(max_width) {
            width if width > icons_widths[index] => width,
            _ => 0.0,
        };
        let project_width = fitted(0, (room - full_widths[1]).max(room / 2.0));
        let branch_width = fitted(1, room - project_width);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_give_way_to_the_window_buttons() {
        let edges = |width: usize, project: &str, branch: &str| {
            let heading = Heading {
                project,
                branch,
                marks: &[],
                checkout: true,
            };
            let measure = &mut |_, text: &str| 10.0 * text.chars().count() as f32;

            TitleBarLayout::button_edges(measure, (width, 1.0), heading)
        };
        let (short, long) = ("имя", "x".repeat(100));
        for (project, branch) in [(short, &*long), (&*long, short), (&long, &long)] {
            let wide = edges(4000, project, branch);
            for width in 100..1000 {
                let [project_edges, branch_edges] = edges(width, project, branch);
                let window_left = window_center(0, width, 1.0) - WINDOW_BUTTON_SIZE / 2.0;
                assert!(branch_edges.1 < window_left || branch_edges.0 == branch_edges.1);
                assert!(project_edges.1 < window_left || project_edges.0 == project_edges.1);
                assert!(project_edges.1 < branch_edges.0);
                if width > 500 && project == short {
                    assert_eq!(project_edges, wide[0], "короткое имя видно целиком");
                }
            }
        }
    }
}
