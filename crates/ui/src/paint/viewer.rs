//! Общие части вкладок просмотра: полоса над просмотром (имя, сведения, кнопки), пилюля
//! сведений в углу и надпись посреди просмотра (нетекстовый файл, ход и ошибки загрузки).

use super::{Canvas, Face, Painter, Rect, Target, button::Ghost, hits::Role, size};
use super::{Icon, Size};

/// Высота полосы над просмотром (`size-head`).
pub(crate) const VIEW_BAR: f32 = 36.0;
/// Поля полосы слева и справа, промежуток между её пунктами.
const BAR_LEFT: f32 = 12.0;
const BAR_RIGHT: f32 = 6.0;
const BAR_GAP: f32 = 4.0;
/// Высота кнопки полосы (`pc-btn-sm`).
const BUTTON: f32 = 24.0;
/// Пилюля сведений: отступ от угла просмотра.
const PILL_AT: f32 = 12.0;
/// Плашка значка (надпись посреди просмотра, карточка архива).
pub(super) const BADGE: f32 = 36.0;
/// Надпись посреди просмотра: промежутки до заголовка и до пояснения.
const BADGE_GAP: f32 = 12.0;
const DETAIL_GAP: f32 = 4.0;

/// Полоса над просмотром: имя файла, сведения через точку, подпись справа и кнопки
/// (значок и подпись).
pub struct ViewBar<'a> {
    pub name: &'a str,
    pub facts: &'a [&'a str],
    pub aside: &'a str,
    pub actions: &'a [(Icon, &'a str)],
}

/// Надпись посреди просмотра: значок, ошибка ли это, заголовок и пояснение.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub sign: Icon,
    pub error: bool,
    pub title: String,
    pub detail: String,
}

impl Painter {
    /// Места кнопок полосы шириной `width`: справа налево от правого поля.
    fn bar_places(&mut self, scale: f32, width: usize, bar: &ViewBar) -> Vec<Rect> {
        let height = size(VIEW_BAR, scale);
        let tall = size(BUTTON, scale);
        let top = (height as i32 - tall as i32) / 2;
        let mut right = width as f32 - BAR_RIGHT * scale;
        let mut places: Vec<_> = (bar.actions.iter().rev())
            .map(|&(_, label)| {
                let wide = self.labeled_width(Face::Caption, label, scale);
                right -= wide;
                let place = Rect {
                    left: right,
                    top,
                    width: wide,
                    height: tall,
                };
                right -= BAR_GAP * scale;
                place
            })
            .collect();
        places.reverse();

        places
    }

    /// Рисует полосу `bar` во всю область `canvas`: черта снизу, кнопки с подсветкой.
    /// В карте попаданий: кнопки - `Target::Bar` (`Button`).
    pub fn view_bar(&mut self, canvas: &mut Canvas, scale: f32, bar: &ViewBar) {
        let theme = self.theme;
        let (width, height) = (canvas.area.width, canvas.area.height);
        canvas.fill(0.0, width as f32, 0, height, theme.background);
        let hair = size(1.0, scale);
        canvas.fill(0.0, width as f32, (height - hair) as i32, hair, theme.hair);
        let places = self.bar_places(scale, width, bar);
        let limit = places.first().map_or(width as f32, |place| place.left) - BAR_GAP * scale;
        let gap = BAR_GAP * scale;
        let mut left = BAR_LEFT * scale;
        let top = |face: Face| face.centered(0, height, scale);
        left += self.write(
            canvas,
            scale,
            Face::Strong,
            bar.name,
            (left, top(Face::Strong)),
            theme.text,
        );
        for fact in bar.facts.iter().filter(|fact| !fact.is_empty()) {
            let dot = self.measure(Face::Caption, "·", scale);
            let wide = self.measure(Face::Small, fact, scale);
            if left + 2.0 * gap + dot + wide > limit {
                break;
            }
            left += gap;
            left += self.write(
                canvas,
                scale,
                Face::Caption,
                "·",
                (left, top(Face::Caption)),
                theme.dim,
            );
            left += gap;
            left += self.write(
                canvas,
                scale,
                Face::Small,
                fact,
                (left, top(Face::Small)),
                theme.muted,
            );
        }
        if !bar.aside.is_empty() {
            let wide = self.measure(Face::Small, bar.aside, scale);
            let x = limit - wide;
            if x > left + gap {
                self.write(
                    canvas,
                    scale,
                    Face::Small,
                    bar.aside,
                    (x, top(Face::Small)),
                    theme.dim,
                );
            }
        }
        for (index, (place, &(sign, label))) in places.iter().zip(bar.actions).enumerate() {
            let ghost = Ghost {
                rect: *place,
                radius: 4.0,
                surface: theme.background,
                target: Target::Bar(index),
                role: Role::Button,
                disabled: false,
            };
            self.labeled_button(
                canvas,
                scale,
                (sign, label, Face::Caption),
                ghost,
                theme.text,
            );
        }
    }

    /// Пилюля сведений `text` в левом верхнем углу просмотра.
    pub fn view_pill(&mut self, canvas: &mut Canvas, scale: f32, text: &str) {
        if !text.is_empty() {
            let at = (PILL_AT * scale, size(PILL_AT, scale) as i32);
            self.chip(canvas, scale, at, (Face::Small, text), "");
        }
    }

    /// Значок `icon` цвета `tint` посередине плашки `BADGE` с левым верхним углом `at`.
    pub(super) fn icon_badge(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (left, top): (f32, i32),
        (icon, tint): (Icon, u32),
    ) {
        let badge = size(BADGE, scale);
        let edge = (left, left + badge as f32);
        canvas.round(edge, top, badge, 6.0 * scale, self.theme.hover);
        let at = (
            left + (badge as f32 - Size::S20.width(scale)) / 2.0,
            Size::S20.top(top, badge, scale),
        );
        self.icons.draw(canvas, scale, icon, Size::S20, at, tint);
    }

    /// Надпись `notice` посреди области `canvas`: значок на плашке, заголовок и пояснение.
    pub(crate) fn notice(&mut self, canvas: &mut Canvas, scale: f32, notice: &Notice) {
        let theme = self.theme;
        let (width, height) = (canvas.area.width as f32, canvas.area.height);
        let badge = size(BADGE, scale);
        let title = Face::Title.line(scale);
        let detail = Face::Caption.line(scale);
        let tall = badge
            + size(BADGE_GAP, scale)
            + title
            + match notice.detail.is_empty() {
                true => 0,
                false => size(DETAIL_GAP, scale) + detail,
            };
        let mut y = (height as i32 - tall as i32) / 2;
        let left = (width - badge as f32) / 2.0;
        let tint = if notice.error { theme.error } else { theme.dim };
        self.icon_badge(canvas, scale, (left, y), (notice.sign, tint));
        y += (badge + size(BADGE_GAP, scale)) as i32;
        let wide = self.measure(Face::Title, &notice.title, scale);
        let x = ((width - wide) / 2.0).max(0.0);
        self.write(
            canvas,
            scale,
            Face::Title,
            &notice.title,
            (x, y),
            theme.text,
        );
        if !notice.detail.is_empty() {
            y += (title + size(DETAIL_GAP, scale)) as i32;
            let wide = self.measure(Face::Caption, &notice.detail, scale);
            let x = ((width - wide) / 2.0).max(0.0);
            let color = theme.muted;
            self.write(canvas, scale, Face::Caption, &notice.detail, (x, y), color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::Icon;

    #[test]
    fn icon_badge_is_a_square_of_hover_with_the_icon_in_the_middle() {
        let mut painter = Painter::new();
        let theme = painter.theme;
        let width = 60;
        let mut pixels = vec![0; width * 60];
        let canvas = &mut crate::paint::tests::whole(&mut pixels, width);
        painter.icon_badge(canvas, 1.0, (10.0, 10), (Icon::Archive, theme.error));
        assert_eq!(pixels[12 * width + 28], theme.hover);
        let inner = (18..38).flat_map(|y| (18..38).map(move |x| y * width + x));
        assert!(inner.into_iter().any(|at| pixels[at] != theme.hover));
        assert_eq!(pixels[50 * width + 28], 0);
    }

    #[test]
    fn bar_buttons_are_hit_where_they_are_drawn_from_the_right() {
        let mut painter = Painter::new();
        let actions = [(Icon::External, "Открыть в плеере")];
        let bar = ViewBar {
            name: "clip.mp4",
            facts: &["docs"],
            aside: "",
            actions: &actions,
        };
        let places = painter.bar_places(1.0, 800, &bar);
        let place = places[0];
        assert!((place.right() - 794.0).abs() < 0.5);
        let middle = (
            f64::from(place.left + place.width / 2.0),
            f64::from(place.top) + 12.0,
        );
        let mut pixels = vec![0; 800 * 36];
        let mut canvas = crate::paint::tests::whole(&mut pixels, 800);
        painter.view_bar(&mut canvas, 1.0, &bar);
        let at = |point| painter.hits().at(point).map(|hit| hit.target);
        assert_eq!(at(middle), Some(Target::Bar(0)));
        assert_eq!(at((20.0, 18.0)), None);
        painter.view_pill(&mut canvas, 1.0, "1 × 1 · PNG");
        let notice = Notice {
            sign: Icon::File,
            error: false,
            title: "двоичный файл".into(),
            detail: "WOFF2 · 15.5 КБ".into(),
        };
        painter.notice(&mut canvas, 1.0, &notice);
        assert!(pixels.iter().any(|&pixel| pixel != pixels[0]));
    }
}
