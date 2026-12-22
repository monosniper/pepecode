//! Список рисования.

use std::sync::Arc;

use super::{FloatingShape, Icon, Line, PixelRect, Size};
use crate::{draw::parts::viewer::image::ZoomState, picture::Picture, syntax::Span, theme::ROMAN};

/// Примитив. Места - в пикселях от левого верхнего угла области, в которой он лежит.
#[derive(Clone, Debug)]
pub enum Item {
    /// Дальше, до своего `EndClip`, - внутри области: её угол - начало отсчёта, за её края рисунок не
    /// выходит.
    BeginClip(PixelRect),
    EndClip,
    Fill {
        edges: (f32, f32),
        top: i32,
        height: usize,
        color: u32,
    },
    /// Заливка долей `alpha` из 255.
    FillAlpha {
        edges: (usize, usize),
        top: usize,
        height: usize,
        color: u32,
        alpha: u32,
    },
    Round {
        edges: (f32, f32),
        top: i32,
        height: usize,
        radius: f32,
        color: u32,
    },
    /// Прямоугольник с полукруглыми концами, долей `alpha` из 255.
    Pill {
        edges: (usize, usize),
        top: usize,
        height: usize,
        color: u32,
        alpha: u32,
    },
    /// Квадрат от `center` в сторону `toward` вне круга радиуса `radius`.
    Fillet {
        center: (f32, f32),
        radius: f32,
        toward: (f32, f32),
        color: u32,
    },
    /// Дуга кольца: доля оборота `sweep` от доли `from` сверху по часовой.
    Ring {
        center: (f32, f32),
        radius: f32,
        thick: f32,
        from: f32,
        sweep: f32,
        color: u32,
    },
    /// Волна от края до края над нижним краем `bottom`.
    Squiggle {
        edges: (f32, f32),
        bottom: i32,
        color: u32,
    },
    Text {
        line: Arc<Line>,
        at: (f32, i32),
        color: u32,
        /// Курсив или полужирный (`theme::{ROMAN, ITALIC, BOLD}`).
        font_style: u8,
        tint: Option<LineColors>,
    },
    Icon {
        icon: Icon,
        size: Size,
        at: (f32, i32),
        color: u32,
    },
    /// Тень возвышения `shape` под окошком; само окошко рисуют поверх.
    Shadow {
        edges: (f32, f32),
        top: i32,
        height: usize,
        shape: FloatingShape,
    },
    /// Затемнение всей области, кроме окошка возвышения `shape`.
    Scrim {
        edges: (f32, f32),
        top: i32,
        height: usize,
        shape: FloatingShape,
    },
    /// Точки 0xAARRGGBB по строкам шириной `width`.
    Picture {
        pixels: Arc<[u32]>,
        width: usize,
        at: (usize, usize),
    },
    /// Первые `rows` строк картинки как есть, без прозрачности, левым верхним углом в `at`:
    /// нарисованная страница PDF.
    Page {
        picture: Arc<Picture>,
        rows: usize,
        at: (usize, i64),
    },
    /// Кадр `frame` картинки в масштабе `zoom` на всё место `room` от угла области: ближайшим
    /// пикселем на подложке `inset` темы.
    ZoomedPicture {
        picture: Arc<Picture>,
        zoom: ZoomState,
        frame: usize,
        room: (usize, usize),
    },
    /// Картинка, уменьшенная до `size` на фоне `background` темы, левым верхним углом в `at`.
    ScaledPicture {
        picture: Arc<Picture>,
        size: (usize, usize),
        at: (usize, i64),
    },
}

/// Цвета подсветки строки: участки в байтах строки файла и байт, с которого начинается
/// разложенное.
#[derive(Clone, Debug)]
pub struct LineColors {
    pub spans: Arc<[Span]>,
    pub base: usize,
}

/// Упорядоченный список примитивов.
#[derive(Clone, Debug, Default)]
pub struct DrawList {
    items: Vec<Item>,
}

/// Строка текста в списке: место в координатах окна, без обрезки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawnText<'a> {
    pub text: &'a str,
    pub left: f32,
    pub top: i32,
    pub width: f32,
    pub color: u32,
}

impl DrawList {
    pub fn push(&mut self, item: Item) {
        self.items.push(item);
    }

    /// Нарисованное `draw` - внутри `rect` этой области.
    pub fn part(&mut self, rect: PixelRect, draw: impl FnOnce(&mut DrawList)) {
        self.push(Item::BeginClip(rect));
        draw(self);
        self.push(Item::EndClip);
    }

    pub fn fill(&mut self, edges: (f32, f32), top: i32, height: usize, color: u32) {
        self.push(Item::Fill {
            edges,
            top,
            height,
            color,
        });
    }

    pub fn round(
        &mut self,
        edges: (f32, f32),
        (top, height): (i32, usize),
        radius: f32,
        color: u32,
    ) {
        self.push(Item::Round {
            edges,
            top,
            height,
            radius,
            color,
        });
    }

    /// Строка от точки `at` одним цветом; верх - верх строки начертания.
    pub fn text(&mut self, line: &Arc<Line>, at: (f32, i32), color: u32) {
        self.code(line, at, color, None);
    }

    /// Строка кода: цвета участков - из `tint`, остальное - `color`.
    pub fn code(&mut self, line: &Arc<Line>, at: (f32, i32), color: u32, tint: Option<LineColors>) {
        self.push(Item::Text {
            line: Arc::clone(line),
            at,
            color,
            font_style: ROMAN,
            tint,
        });
    }

    pub fn icon(&mut self, icon: Icon, size: Size, at: (f32, i32), color: u32) {
        self.push(Item::Icon {
            icon,
            size,
            at,
            color,
        });
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Строки текста по порядку рисования.
    pub fn texts(&self) -> Vec<DrawnText<'_>> {
        let (mut origins, mut texts) = (vec![(0, 0)], Vec::new());
        for item in &self.items {
            let (x, y) = origins.last().copied().unwrap_or_default();
            match item {
                Item::BeginClip(area) => origins.push((x + area.left, y + area.top)),
                Item::EndClip => _ = origins.pop(),
                Item::Text {
                    line, at, color, ..
                } => texts.push(DrawnText {
                    text: line.text(),
                    left: x as f32 + at.0,
                    top: y as i32 + at.1,
                    width: line.width(),
                    color: *color,
                }),
                _ => {}
            }
        }

        texts
    }
}
