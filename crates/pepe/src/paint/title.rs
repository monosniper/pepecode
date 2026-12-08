//! Заголовок окна: кнопки проекта и ветки слева, кнопки окна справа. Рамку окна рисует сам
//! редактор.

use super::{Canvas, Face, Icon, Painter, Rect, Size, Target, blend, button::Ghost, hits::Role};
use crate::picture::Picture;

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
    super::size(HEIGHT, scale)
}

/// Что написано на кнопках проекта и ветки; пустое имя - кнопки нет.
#[derive(Clone, Copy)]
pub struct Heading<'a> {
    pub project: &'a str,
    pub branch: &'a str,
    /// Ветку можно переключить: кнопка ветки нажимается.
    pub checkout: bool,
}

impl Painter {
    /// Левый и правый край кнопок проекта и ветки; у отсутствующей кнопки края совпадают.
    fn heading_places(&mut self, scale: f32, heading: Heading) -> [(f32, f32); 2] {
        let project = match heading.project {
            "" => 0.0,
            name => {
                let name = self.measure(Face::Strong, name, scale);
                let chevron = Size::S16.width(scale);
                (2.0 * PAD + ICON + 2.0 * GAP) * scale + name + chevron
            }
        };
        let branch = match heading.branch {
            "" => 0.0,
            name => {
                let name = self.measure(Face::Body, name, scale);
                let signs = Size::S16.width(scale) + Size::S16.width(scale);
                (2.0 * PAD + 2.0 * GAP) * scale + name + signs
            }
        };
        let left = LEFT * scale;
        let second = left + project + GAP * scale;

        [(left, left + project), (second, second + branch)]
    }

    /// Левый край кнопки ветки: под ней встаёт окошко веток.
    pub fn branch_left(&mut self, scale: f32, heading: Heading) -> f32 {
        self.heading_places(scale, heading)[1].0
    }

    /// Рисует заголовок: кнопки проекта (значок приложения, имя, стрелка) и ветки слева, кнопки
    /// окна справа; `maximized` - окно развёрнуто.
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
            self.favicon_scaled = Some((side, shrink(picture, side)));
        }
        let [project, branch] = self.heading_places(scale, heading);
        let button = super::size(BUTTON, scale);
        let button_top = (height as i32 - button as i32) / 2;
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
                let (x, top) = (left as usize, height.saturating_sub(side) / 2);
                for (y, source) in pixels.chunks_exact(side).enumerate() {
                    let row = canvas.row(top + y);
                    for (column, &pixel) in source.iter().enumerate() {
                        if let Some(target) = row.get_mut(x + column) {
                            *target = blend(*target, pixel & 0xff_ffff, pixel >> 24);
                        }
                    }
                }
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
        let round = super::size(ROUND, scale);
        let round_top = (height as i32 - round as i32) / 2;
        for (index, button) in WINDOW.into_iter().enumerate() {
            let center = window_center(index, width, scale);
            let alpha = match hovered == Some(button) {
                true => super::FILL_ACTIVE,
                false => super::FILL_HOVER,
            };
            let half = round as f32 / 2.0;
            let place = Rect {
                left: center - half,
                top: round_top,
                width: round as f32,
                height: round,
            };
            self.hit(canvas, place, Target::Title(button), Role::Button);
            let fill = super::on_frame(&theme, alpha);
            canvas.round((center - half, center + half), round_top, round, half, fill);
            let color = if hovered == Some(button) {
                theme.text
            } else {
                theme.muted
            };
            glyph(
                canvas,
                button,
                maximized,
                (center, height as f32 / 2.0),
                scale,
                color,
            );
        }
    }
}

/// Середина кнопки окна номер `index` слева направо в заголовке шириной `width`.
fn window_center(index: usize, width: usize, scale: f32) -> f32 {
    width as f32 - (RIGHT + ROUND / 2.0 + (2 - index) as f32 * STEP) * scale
}

/// Картинка, уменьшенная до квадрата `side`: каждый пиксель - среднее по своему участку
/// исходной картинки с учётом прозрачности. Пиксели 0xAARRGGBB.
pub(super) fn shrink(picture: &Picture, side: usize) -> Vec<u32> {
    let mut pixels = Vec::with_capacity(side * side);
    for y in 0..side {
        let rows = y * picture.height / side
            ..((y + 1) * picture.height / side).max(y * picture.height / side + 1);
        for x in 0..side {
            let columns = x * picture.width / side
                ..((x + 1) * picture.width / side).max(x * picture.width / side + 1);
            let (mut sum, mut count) = ([0u64; 4], 0u64);
            for row in rows.clone() {
                for column in columns.clone() {
                    let pixel = picture.pixels[row * picture.width + column];
                    let alpha = u64::from(pixel >> 24);
                    sum[0] += alpha;
                    for (channel, shift) in [(1, 16), (2, 8), (3, 0)] {
                        sum[channel] += u64::from((pixel >> shift) & 0xff) * alpha;
                    }
                    count += 1;
                }
            }
            let alpha = sum[0] / count.max(1);
            let channel = |index: usize| (sum[index] / sum[0].max(1)) as u32;
            pixels.push((alpha as u32) << 24 | channel(1) << 16 | channel(2) << 8 | channel(3));
        }
    }

    pixels
}

/// Значок кнопки окна с центром в `center`: черта, квадрат (два квадрата у развёрнутого окна)
/// или крест.
fn glyph(
    canvas: &mut Canvas,
    button: Button,
    maximized: bool,
    center: (f32, f32),
    scale: f32,
    color: u32,
) {
    let half = (4.0 * scale).round();
    let thick = scale.round().max(1.0);
    let (x, y) = center;
    let square = |canvas: &mut Canvas, left: f32, top: f32, side: f32| {
        let (top, side_px) = (top as i32, side as usize);
        canvas.fill(left, left + side, top, thick as usize, color);
        canvas.fill(
            left,
            left + side,
            top + side_px as i32 - thick as i32,
            thick as usize,
            color,
        );
        canvas.fill(left, left + thick, top, side_px, color);
        canvas.fill(left + side - thick, left + side, top, side_px, color);
    };
    match button {
        Button::Minimize => canvas.fill(x - half, x + half, y as i32, thick as usize, color),
        Button::Maximize if maximized => {
            let side = half * 1.6;
            let shift = half * 0.4;
            square(canvas, x - half + shift, y - half - shift, side);
            square(canvas, x - half, y - half + shift, side);
        }
        Button::Maximize => square(canvas, x - half, y - half, 2.0 * half),
        _ => cross(canvas, center, half, scale, color),
    }
}

/// Крест из двух диагоналей толщиной в пиксель с центром в `center`, полуширина `half`.
pub(super) fn cross(canvas: &mut Canvas, (x, y): (f32, f32), half: f32, scale: f32, color: u32) {
    let thick = scale.round().max(1.0);
    for step in 0..(2.0 * half) as i32 {
        let offset = step as f32 - half;
        for (px, py) in [(x + offset, y + offset), (x - offset - 1.0, y + offset)] {
            canvas.fill(px, px + thick, py as i32, thick as usize, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::window::CursorIcon;

    #[test]
    fn shrinking_averages_and_keeps_transparency() {
        // 2x2: два белых непрозрачных пикселя и два прозрачных.
        let picture = Picture {
            width: 2,
            height: 2,
            pixels: vec![0xffff_ffff, 0, 0, 0xffff_ffff],
            frames: Vec::new(),
        };
        assert_eq!(shrink(&picture, 1), vec![0x7fff_ffff]);
    }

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
        let area = super::super::Area {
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
        let aim = painter.hits().aim((middle_x, middle));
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
