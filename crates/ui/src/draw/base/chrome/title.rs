//! Заголовок окна: кнопки проекта и ветки слева, кнопки окна справа. Рамку окна рисует сам
//! редактор.

use crate::draw::base::{
    Face, Painter, Rect,
    kit::{Canvas, Ghost, Icon, Role, Size, Target},
};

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
const ROUND: f32 = 24.0;
const STEP: f32 = 36.0;
const RIGHT: f32 = 4.0;

/// Кнопка заголовка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    /// Проект: список проектов.
    Project,
    /// Ветка: переключение ветки.
    Branch,
    Minimize,
    Maximize,
    Close,
}

const WINDOW: [Button; 3] = [Button::Minimize, Button::Maximize, Button::Close];

pub fn title_height(scale: f32) -> usize {
    crate::draw::base::size(HEIGHT, scale)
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
pub struct Title;

impl Title {
    /// Сторона значка приложения и промежуток между частями кнопки.
    pub const ICON: f32 = ICON;
    pub const GAP: f32 = GAP;
    pub const PAD: f32 = PAD;
    pub const WINDOW: [Button; 3] = WINDOW;

    /// Верх и высота кнопок проекта и ветки в заголовке высотой `height`.
    pub fn button(height: usize, scale: f32) -> (i32, usize) {
        let button = crate::draw::base::size(BUTTON, scale);

        ((height as i32 - button as i32) / 2, button)
    }

    /// Верх и сторона круглых кнопок окна.
    pub fn round(height: usize, scale: f32) -> (i32, usize) {
        let round = crate::draw::base::size(ROUND, scale);

        ((height as i32 - round as i32) / 2, round)
    }

    /// Середина кнопки окна номер `index` в заголовке шириной `width`.
    pub fn center(index: usize, width: usize, scale: f32) -> f32 {
        window_center(index, width, scale)
    }

    /// Левый и правый край кнопок проекта и ветки, у отсутствующей они совпадают; `measure` - ширина текста начертанием.
    pub fn places(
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

impl Painter {
    fn heading_places(&mut self, scale: f32, heading: Heading) -> [(f32, f32); 2] {
        Title::places(
            &mut |face, text| self.measure(face, text, scale),
            scale,
            heading,
        )
    }

    /// Левый край кнопки ветки: под ней встаёт окошко веток.
    pub fn branch_left(&mut self, scale: f32, heading: Heading) -> f32 {
        self.heading_places(scale, heading)[1].0
    }

    /// Рисует заголовок: кнопки проекта (значок приложения, имя, стрелка) и ветки слева, кнопки
    /// окна справа; `maximized` - окно развёрнуто.
    /// В карте попаданий: кнопки - `Target::Title` (`Button`).
    pub fn title(&mut self, canvas: &mut Canvas, scale: f32, heading: Heading, maximized: bool) {
        let hovered = match self.hover {
            Target::Title(button) => Some(button),
            _ => None,
        };
        let theme = self.theme;
        let (width, height) = (canvas.area.width, canvas.area.height);
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let side = (ICON * scale).round() as usize;
        let stale = (self.favicon_scaled.as_ref()).is_none_or(|(size, _)| *size != side);
        if let Some(picture) = self.favicon.as_ref().filter(|_| stale) {
            self.favicon_scaled = Some((side, crate::picture::shrink(picture, (side, side))));
        }
        let [project, branch] = self.heading_places(scale, heading);
        let (button_top, button) = Title::button(height, scale);
        for (place, kind) in [(project, Button::Project), (branch, Button::Branch)] {
            if place.1 > place.0 {
                let ghost = Ghost {
                    rect: Rect {
                        left: place.0,
                        top: button_top,
                        width: place.1 - place.0,
                        height: button,
                    },
                    radius: 6.0,
                    surface: theme.chrome,
                    target: Target::Title(kind),
                    role: Role::Button,
                    // Без переключения веток кнопка ветки только показывает ветку.
                    disabled: kind == Button::Branch && !heading.checkout,
                };
                self.ghost(canvas, scale, ghost, false, theme.muted);
            }
        }
        let icon_top = Size::S16.top(0, height, scale);
        if project.1 > project.0 {
            let left = project.0 + PAD * scale;
            if let Some((_, pixels)) = &self.favicon_scaled {
                let at = (left as usize, height.saturating_sub(side) / 2);
                canvas.stamp((pixels, side), at);
            }
            let at = (
                left + (ICON + GAP) * scale,
                Face::Strong.centered(0, height, scale),
            );
            let name = self.write(canvas, scale, Face::Strong, heading.project, at, theme.text);
            let chevron = at.0 + name + GAP * scale;
            self.icons.draw(
                canvas,
                scale,
                Icon::ChevronDown,
                Size::S16,
                (chevron, icon_top),
                theme.muted,
            );
        }
        if branch.1 > branch.0 {
            let left = branch.0 + PAD * scale;
            self.icons.draw(
                canvas,
                scale,
                Icon::Branch,
                Size::S16,
                (left, icon_top),
                theme.muted,
            );
            let left = left + Size::S16.width(scale) + GAP * scale;
            let at = (left, Face::Body.centered(0, height, scale));
            let name = self.write(canvas, scale, Face::Body, heading.branch, at, theme.muted);
            let chevron = left + name + GAP * scale;
            self.icons.draw(
                canvas,
                scale,
                Icon::ChevronDown,
                Size::S16,
                (chevron, icon_top),
                theme.muted,
            );
        }
        let (round_top, round) = Title::round(height, scale);
        for (index, button) in WINDOW.into_iter().enumerate() {
            let center = window_center(index, width, scale);
            let alpha = match hovered == Some(button) {
                true => crate::draw::base::FILL_ACTIVE,
                false => crate::draw::base::FILL_HOVER,
            };
            let half = round as f32 / 2.0;
            let place = Rect {
                left: center - half,
                top: round_top,
                width: round as f32,
                height: round,
            };
            self.hit(canvas, place, Target::Title(button), Role::Button);
            let fill = crate::draw::base::on_frame(&theme, alpha);
            canvas.round((center - half, center + half), round_top, round, half, fill);
            let color = if hovered == Some(button) {
                theme.text
            } else {
                theme.muted
            };
            let sign = match button {
                Button::Minimize => Icon::WinMin,
                Button::Maximize if maximized => Icon::WinRestore,
                Button::Maximize => Icon::WinMax,
                _ => Icon::X,
            };
            let at = (
                center - Size::S16.width(scale) / 2.0,
                Size::S16.top(round_top, round, scale),
            );
            self.icons.draw(canvas, scale, sign, Size::S16, at, color);
        }
    }
}

/// Середина кнопки окна номер `index` слева направо в заголовке шириной `width`.
fn window_center(index: usize, width: usize, scale: f32) -> f32 {
    width as f32 - (RIGHT + ROUND / 2.0 + (2 - index) as f32 * STEP) * scale
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::window::CursorIcon;

    #[test]
    fn buttons_leave_their_places_in_the_map() {
        let mut painter = Painter::new();
        let heading = Heading {
            project: "core",
            branch: "main",
            checkout: true,
        };
        let (width, height) = (1000, title_height(1.0));
        let mut pixels = vec![0; width * height];
        let area = crate::draw::base::Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        let middle = height as f64 / 2.0;
        let mut at = |painter: &mut Painter, heading, x| {
            painter.begin();
            painter.title(
                &mut Canvas::new(&mut pixels, width, area),
                1.0,
                heading,
                false,
            );
            painter.hits().at((x, middle)).map(|hit| hit.target)
        };
        assert_eq!(at(&mut painter, heading, 999.0), None);
        assert_eq!(
            at(&mut painter, heading, 1000.0 - 16.0),
            Some(Target::Title(Button::Close))
        );
        assert_eq!(
            at(&mut painter, heading, 1000.0 - 52.0),
            Some(Target::Title(Button::Maximize))
        );
        assert_eq!(
            at(&mut painter, heading, 1000.0 - 88.0),
            Some(Target::Title(Button::Minimize))
        );
        assert_eq!(at(&mut painter, heading, 1000.0 - 34.0), None);
        assert_eq!(at(&mut painter, heading, 2.0), None);
        assert_eq!(
            at(&mut painter, heading, 10.0),
            Some(Target::Title(Button::Project))
        );
        assert_eq!(at(&mut painter, heading, 500.0), None);
        let [project, branch] = painter.heading_places(1.0, heading);
        let middle_x = f64::from(branch.0 + branch.1) / 2.0;
        assert_eq!(
            at(&mut painter, heading, middle_x),
            Some(Target::Title(Button::Branch))
        );
        assert!(project.1 < branch.0);
        // Ветку не переключают: её кнопка отключена.
        let fixed = Heading {
            checkout: false,
            ..heading
        };
        assert_eq!(
            at(&mut painter, fixed, middle_x),
            Some(Target::Title(Button::Branch))
        );
        let aim = painter.hits().pointer_hit((middle_x, middle));
        assert_eq!((aim.hot, aim.icon), (Target::Nothing, CursorIcon::Default));
        // Без ветки её кнопки нет.
        let alone = Heading {
            branch: "",
            ..heading
        };
        let [_, none] = painter.heading_places(1.0, alone);
        assert_eq!(none.0, none.1);
    }
}
