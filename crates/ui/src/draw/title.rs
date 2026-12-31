//! Заголовок окна: места кнопок проекта и ветки слева и кнопок окна справа. Рамку окна рисует сам
//! редактор.

use crate::{
    draw::{Face, Size},
    text::{UiText, t},
};

/// Высота заголовка (`size-titlebar`).
const HEIGHT: f32 = 38.0;
/// Размеры кнопок проекта и ветки: левый край первой, высота, поля, промежуток между частями кнопки
/// и между кнопками, сторона значка приложения.
const LEFT: f32 = 4.0;
const BUTTON: f32 = 28.0;
const PAD: f32 = 8.0;
const GAP: f32 = 6.0;
const ICON: f32 = 20.0;
/// Сколько места остаётся названию запроса рядом с кнопкой, у которой есть надпись.
const REQUEST_TITLE: f32 = 160.0;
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
    OpenRequest,
    CloseRequest,
    RefreshRequest,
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

/// Что написано на кнопках слева. Если имя пустое, кнопки нет.
#[derive(Clone, Copy)]
pub struct Heading<'a> {
    pub project: &'a str,
    pub branch: &'a str,
    /// На эту ветку идёт переключение: ветку и запрос не выбрать.
    pub is_switching: bool,
    /// Метки после имени ветки: сколько не отправлено, сколько не забрано, идёт ли слияние.
    pub marks: &'a [HeadingMark],
    /// Открытый запрос на слияние: его плашка стоит вместо кнопки ветки.
    pub request: Option<RequestHeading<'a>>,
}

/// Плашка запроса на слияние.
#[derive(Clone, Copy)]
pub struct RequestHeading<'a> {
    pub number: &'a str,
    pub title: &'a str,
    /// Какая ветка в какую идёт.
    pub branches: &'a str,
    /// Надпись кнопки, которая проверяет запрос или показывает его новые коммиты.
    pub refresh_label: &'a str,
    /// То же для тесного заголовка: стоит рядом со значком; пусто - остаётся один значок.
    pub refresh_mark: &'a str,
    /// На сервере есть коммиты, которые не показаны.
    pub has_unseen_commits: bool,
}

impl Heading<'_> {
    /// Надпись кнопки, которая открывает запрос или закрывает открытый.
    pub fn request_label(&self) -> Option<UiText> {
        match self.request {
            Some(_) => Some(UiText::CloseRequest),
            None if self.branch.is_empty() => None,
            None => Some(UiText::OpenRequest),
        }
    }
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

    /// Ширина плашки запроса без названия.
    pub fn request_width(
        measure: &mut dyn FnMut(Face, &str) -> f32,
        scale: f32,
        request: RequestHeading,
    ) -> f32 {
        let parts = [request.number, request.branches];
        let texts: f32 = (parts.into_iter().filter(|text| !text.is_empty()))
            .map(|text| measure(Face::Body, text) + GAP * scale)
            .sum();

        2.0 * PAD * scale + Size::S16.width(scale) + texts
    }

    /// Ширина кнопки со значком и надписью `label`; без надписи - с одним значком.
    pub fn text_button_width(
        measure: &mut dyn FnMut(Face, &str) -> f32,
        scale: f32,
        label: &str,
    ) -> f32 {
        let text = match label {
            "" => 0.0,
            label => 2.0 * GAP * scale + measure(Face::Body, label),
        };

        2.0 * PAD * scale + Size::S16.width(scale) + text
    }

    /// Левый и правый край кнопки проекта, кнопки ветки или плашки запроса, кнопки, которая
    /// открывает или закрывает запрос, и кнопки, которая его обновляет, в заголовке шириной `width`.
    /// Если кнопки нет, её края совпадают. Кнопки не заходят на кнопки окна: длинным именам
    /// достаётся поровну, а короткое место уступает. Кнопка обновления стоит между плашкой запроса и
    /// его закрытием; если названию запроса тесно, вместо надписи у неё метка, а если плашке не
    /// хватает места и так, кнопки нет. `measure` измеряет ширину текста начертанием.
    pub fn button_edges(
        measure: &mut dyn FnMut(Face, &str) -> f32,
        (width, scale): (usize, f32),
        heading: Heading,
    ) -> [(f32, f32); 4] {
        let left = LEFT * scale;
        let window_left = window_center(0, width, scale) - WINDOW_BUTTON_SIZE / 2.0 * scale;
        let room = window_left - left - 2.0 * GAP * scale;
        let request_button = (heading.request_label()).map_or(0.0, |label| {
            Self::text_button_width(measure, scale, t(label))
        });
        let refresh_buttons = heading.request.map_or([0.0; 2], |request| {
            [request.refresh_label, request.refresh_mark]
                .map(|label| Self::text_button_width(measure, scale, label))
        });
        let icons_widths = Self::icons_widths(scale);
        let mut full_width = |face, name: &str, icons_width: f32| match name {
            "" => 0.0,
            name => icons_width + measure(face, name),
        };
        let project_full = full_width(Face::Strong, heading.project, icons_widths[0]);
        let (branch_full, branch_least) = match heading.request {
            Some(request) => {
                let min_width = Self::request_width(measure, scale, request);
                let title = measure(Face::Body, request.title) + GAP * scale;

                (min_width + title, min_width)
            }
            None => {
                let marks = heading.marks.iter().filter(|_| !heading.branch.is_empty());
                let marks_width: f32 = marks
                    .map(|mark| measure(Face::Caption, &mark.text) + GAP * scale)
                    .sum();
                let name = match heading.branch {
                    "" => 0.0,
                    name => icons_widths[1] + measure(Face::Body, name),
                };

                (name + marks_width, icons_widths[1] + marks_width)
            }
        };
        // Кнопка, в которой не осталось места имени, не показывается.
        let fitted_width = |full: f32, min_width: f32, max_width: f32| match full.min(max_width) {
            width if width > min_width => width,
            _ => 0.0,
        };
        let names_widths = |names_room: f32| {
            let project_room = (names_room - branch_full).max(names_room / 2.0);
            let project_width = fitted_width(project_full, icons_widths[0], project_room);
            let branch_room = names_room - project_width;

            (
                project_width,
                fitted_width(branch_full, branch_least, branch_room),
            )
        };
        let names_room = room - request_button;
        let [labelled, marked] = refresh_buttons;
        let roomy_width = branch_full.min(branch_least + REQUEST_TITLE * scale);
        let labelled_widths = names_widths(names_room - labelled);
        let marked_widths = names_widths(names_room - marked);
        let (widths, refresh_width) = if labelled_widths.1 >= roomy_width {
            (labelled_widths, labelled)
        } else if marked_widths.1 > 0.0 {
            (marked_widths, marked)
        } else {
            (names_widths(names_room), 0.0)
        };
        let (project_width, branch_width) = widths;
        let branch_left = left + project_width + GAP * scale;
        let refresh_left = branch_left + branch_width;
        let request_left = refresh_left + refresh_width;
        // Без имени ветки или запроса его кнопка непонятна.
        let request_width = if branch_width > 0.0 {
            request_button
        } else {
            0.0
        };

        [
            (left, left + project_width),
            (branch_left, branch_left + branch_width),
            (request_left, request_left + request_width),
            (refresh_left, refresh_left + refresh_width),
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

    /// В тесном заголовке кнопка ветки либо вмещает свои метки, либо не показана.
    #[test]
    fn marks_of_the_branch_stay_inside_its_button() {
        let marks = ["↑12", "слияние"].map(|text| HeadingMark {
            text: text.into(),
            kind: MarkKind::Ahead,
        });
        let heading = Heading {
            project: "проект",
            branch: "длинная-ветка",
            is_switching: false,
            marks: &marks,
            request: None,
        };
        let letters: usize = marks.iter().map(|mark| mark.text.chars().count()).sum();
        let marks_width = 10.0 * letters as f32 + GAP * marks.len() as f32;
        let least = TitleBarLayout::icons_widths(1.0)[1] + marks_width;
        for width in 100..1000 {
            let measure = &mut |_, text: &str| 10.0 * text.chars().count() as f32;
            let [_, (left, right), ..] =
                TitleBarLayout::button_edges(measure, (width, 1.0), heading);
            assert!(left == right || right - left > least, "{width}");
        }
    }

    /// Кнопка обновления стоит между плашкой запроса и его закрытием. В тесном заголовке её нет, а
    /// закрыть запрос можно и там, где для неё нет места.
    #[test]
    fn refresh_button_gives_way_to_the_request() {
        let edges = |width: usize, refresh_label: &str| {
            let heading = Heading {
                project: "проект",
                branch: "",
                is_switching: false,
                marks: &[],
                request: Some(RequestHeading {
                    number: "!4812",
                    title: "название",
                    branches: "ветка → trunk",
                    refresh_label,
                    refresh_mark: "↓2",
                    has_unseen_commits: false,
                }),
            };
            let measure = &mut |_, text: &str| 10.0 * text.chars().count() as f32;

            TitleBarLayout::button_edges(measure, (width, 1.0), heading)
        };
        let is_shown = |edges: (f32, f32)| edges.1 > edges.0;
        let label = "Обновить ↓2";
        let measure = &mut |_: Face, text: &str| 10.0 * text.chars().count() as f32;
        let widths = [label, "↓2", ""].map(|label| match label {
            "" => 0.0,
            label => TitleBarLayout::text_button_width(measure, 1.0, label),
        });
        let mut seen = [0; 3];
        for width in 100..1500 {
            let [_, request, close, refresh] = edges(width, label);
            let window_left = window_center(0, width, 1.0) - WINDOW_BUTTON_SIZE / 2.0;
            assert!(!is_shown(close) || close.1 < window_left, "{width}");
            assert_eq!((request.1, refresh.1), (refresh.0, close.0), "{width}");
            assert!(!is_shown(refresh) || is_shown(close), "{width}");
            if is_shown(close) {
                let width = refresh.1 - refresh.0;
                let look = widths.iter().position(|it| (it - width).abs() < 0.01);
                seen[look.expect("надпись, метка или ничего")] += 1;
            }
        }
        assert!(seen.iter().all(|&count| count > 0), "{seen:?}");
        assert!(is_shown(edges(1400, label)[3]));
    }

    #[test]
    fn long_names_give_way_to_the_window_buttons() {
        let edges = |width: usize, project: &str, branch: &str| {
            let heading = Heading {
                project,
                branch,
                is_switching: false,
                marks: &[],
                request: None,
            };
            let measure = &mut |_, text: &str| 10.0 * text.chars().count() as f32;

            TitleBarLayout::button_edges(measure, (width, 1.0), heading)
        };
        let (short, long) = ("имя", "x".repeat(100));
        for (project, branch) in [(short, &*long), (&*long, short), (&long, &long)] {
            let wide_edges = edges(4000, project, branch);
            for width in 100..1000 {
                let [project_edges, branch_edges, request_edges, _] = edges(width, project, branch);
                let window_left = window_center(0, width, 1.0) - WINDOW_BUTTON_SIZE / 2.0;
                assert!(branch_edges.1 < window_left || branch_edges.0 == branch_edges.1);
                assert!(project_edges.1 < window_left || project_edges.0 == project_edges.1);
                assert!(project_edges.1 < branch_edges.0);
                assert!(request_edges.1 < window_left || request_edges.0 == request_edges.1);
                if width > 500 && project == short {
                    assert_eq!(project_edges, wide_edges[0], "короткое имя видно целиком");
                }
            }
        }
    }
}
