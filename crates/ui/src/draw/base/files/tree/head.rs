//! Шапка панели файлов (переключатель и кнопки) и подвал.

use super::{BUTTON, GAP, HAIR};
use crate::draw::base::{
    Face, Painter, Rect,
    editor::layout::SPACE,
    kit::{Area, Canvas, Ghost, Icon, Role, Target},
};
use crate::text::{Text, t};

/// Поле сегмента переключателя шапки.
pub(crate) const SEGMENT_PAD: f32 = 8.0;
/// Надпись кнопки настроек в подвале панели.
pub(crate) const SETTINGS: &str = t(Text::Settings);

/// Высота подвала панели (`size-head`).
pub fn footer_height(scale: f32) -> usize {
    crate::draw::base::size(crate::draw::base::HEAD, scale)
}

/// Шапка панели файлов: переключатель того, что в панели (надписи и счётчики, включённый
/// `on`), и кнопка нового файла справа.
#[derive(Clone, Copy)]
pub struct Head<'a> {
    pub segments: &'a [(String, Option<usize>)],
    pub on: usize,
    pub add: bool,
}

/// Нажимаемое место шапки панели.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadSpot {
    Segment(usize),
    Add,
    /// Спрятать панель файлов в полоску у края окна.
    Hide,
}

impl Painter {
    /// Левый и правый край каждого сегмента переключателя шапки.
    fn segments(&mut self, scale: f32, head: Head) -> Vec<(f32, f32)> {
        let mut left = SPACE * scale;
        (head.segments.iter())
            .map(|(label, count)| {
                let mut width = 2.0 * SEGMENT_PAD * scale + self.measure(Face::Label, label, scale);
                if let Some(count) = count {
                    width += GAP * scale + self.measure(Face::Small, count.to_string(), scale);
                }
                let place = (left, left + width);
                left += width + 2.0 * scale;

                place
            })
            .collect()
    }

    /// Левый край кнопки нового файла в шапке шириной `width`.
    fn add_left(width: usize, scale: f32) -> f32 {
        width as f32 - (SPACE + 2.0 * BUTTON + GAP) * scale
    }

    /// Рисует шапку панели файлов: переключатель (включённый сегмент на подложке) и кнопку
    /// нового файла.
    /// В карте попаданий: сегменты - `HeadSpot::Segment` (`Toggle`), кнопки - `HeadSpot::Add` и
    /// `HeadSpot::Hide` (`Button`), все в `Target::Head`.
    pub fn header(&mut self, canvas: &mut Canvas, scale: f32, head: Head) {
        let theme = self.theme;
        let width = canvas.area.width;
        let height = crate::draw::base::size(crate::draw::base::HEAD, scale);
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let side = crate::draw::base::size(BUTTON, scale);
        let top = (height - side) as i32 / 2;
        // Переключатель из одного варианта не показывается.
        let shown = if head.segments.len() > 1 {
            head.segments
        } else {
            &[]
        };
        let places = self.segments(scale, head);
        for (index, ((label, count), place)) in shown.iter().zip(places).enumerate() {
            let ghost = Ghost {
                rect: Rect {
                    left: place.0,
                    top,
                    width: place.1 - place.0,
                    height: side,
                },
                radius: 6.0,
                surface: theme.chrome,
                target: Target::Head(HeadSpot::Segment(index)),
                role: Role::Toggle,
                // Щелчок по показанному дереву ничего не делает.
                disabled: index == 0 && index == head.on,
            };
            let color = self.ghost(canvas, scale, ghost, index == head.on, theme.muted);
            let left = place.0 + SEGMENT_PAD * scale;
            let at = (left, Face::Label.centered(top, side, scale));
            let written = self.write(canvas, scale, Face::Label, label, at, color);
            if let Some(count) = count {
                let at = (
                    left + written + GAP * scale,
                    Face::Small.centered(top, side, scale),
                );
                self.write(canvas, scale, Face::Small, count.to_string(), at, theme.dim);
            }
        }
        if head.add {
            let left = Self::add_left(width, scale);
            let ghost = Ghost {
                rect: Rect {
                    left,
                    top,
                    width: side as f32,
                    height: side,
                },
                radius: 4.0,
                surface: theme.chrome,
                target: Target::Head(HeadSpot::Add),
                role: Role::Button,
                disabled: false,
            };
            self.icon_button(canvas, scale, (Icon::Plus, theme.muted), ghost, false);
        }
        // Кнопка, прячущая панель, - самая правая; "+" - левее неё.
        let left = width as f32 - (SPACE + BUTTON) * scale;
        let ghost = Ghost {
            rect: Rect {
                left,
                top,
                width: side as f32,
                height: side,
            },
            radius: 4.0,
            surface: theme.chrome,
            target: Target::Head(HeadSpot::Hide),
            role: Role::Button,
            disabled: false,
        };
        self.icon_button(
            canvas,
            scale,
            (Icon::ChevronLeft, theme.muted),
            ghost,
            false,
        );
    }

    /// Рисует подвал панели файлов: волосяная черта сверху и кнопка настроек - значок и
    /// надпись, подсвеченные под указателем; подвал лежит поверх дерева и списка.
    /// В карте попаданий: кнопка настроек - `Target::Footer` (`Button`).
    pub fn footer(&mut self, canvas: &mut Canvas, scale: f32) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let footer = footer_height(scale);
        let top = height.saturating_sub(footer) as i32;
        canvas.fill(0.0, width as f32, top, footer, theme.chrome);
        let hair = crate::draw::base::on_frame(&theme, HAIR);
        canvas.fill(
            0.0,
            width as f32,
            top,
            crate::draw::base::size(1.0, scale),
            hair,
        );
        let (left, right) = self.footer_button(scale);
        let side = crate::draw::base::size(BUTTON, scale);
        let button_top = top + (footer as i32 - side as i32) / 2;
        let ghost = Ghost {
            rect: Rect {
                left,
                top: button_top,
                width: right - left,
                height: side,
            },
            radius: 4.0,
            surface: theme.chrome,
            target: Target::Footer,
            role: Role::Button,
            disabled: false,
        };
        let sign = (Icon::Sliders, SETTINGS, Face::Body);
        self.labeled_button(canvas, scale, sign, ghost, theme.muted);
    }

    /// Левый и правый край кнопки настроек в подвале.
    fn footer_button(&mut self, scale: f32) -> (f32, f32) {
        let left = SPACE * scale;

        (left, left + self.labeled_width(Face::Body, SETTINGS, scale))
    }
}
