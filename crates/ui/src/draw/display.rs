//! Список рисования: что нарисует область. Компонент складывает в него примитивы, а растр потом
//! переносит их на холст.

use std::sync::Arc;

use super::{FloatingShape, Icon, Label, LabelRow, Line, PixelRect, Rect, Size};
use crate::{draw::parts::viewer::image::ZoomState, picture::Picture, syntax::Span};

/// Примитив. Места даны в пикселях от левого верхнего угла области, в которой он лежит.
#[derive(Clone, Debug)]
pub enum Item {
    /// Начинает вложенную область, которая длится до своего `EndClip`. Места отсчитываются от её
    /// угла, и за её края рисунок не выходит.
    BeginClip(PixelRect, ClipKind),
    EndClip,
    Fill {
        edges: (f32, f32),
        top: i32,
        height: usize,
        color: u32,
    },
    /// Полупрозрачная заливка: `alpha` - непрозрачность из 255.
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
    /// Прямоугольник с полукруглыми концами по длинной стороне, `alpha` - непрозрачность из 255.
    Pill {
        edges: (usize, usize),
        top: usize,
        height: usize,
        color: u32,
        alpha: u32,
    },
    /// Часть квадрата, которая лежит вне круга радиуса `radius`; квадрат построен от `center` в
    /// сторону `corner_direction`.
    Fillet {
        center: (f32, f32),
        radius: f32,
        corner_direction: (f32, f32),
        color: u32,
    },
    /// Дуга кольца: начинается от доли оборота `from`, считая сверху по часовой стрелке, и занимает
    /// долю `sweep`.
    Ring {
        center: (f32, f32),
        radius: f32,
        thick: f32,
        from: f32,
        sweep: f32,
        color: u32,
    },
    /// Волнистая черта от края до края над нижним краем `bottom`.
    Squiggle {
        edges: (f32, f32),
        bottom: i32,
        color: u32,
    },
    /// Строка надписи; получить её можно только из `Label`.
    Text(LabelRow),
    Icon {
        icon: Icon,
        size: Size,
        at: (f32, i32),
        color: u32,
    },
    /// Тень под окошком вида `shape`. Само окошко рисуют поверх неё.
    Shadow {
        edges: (f32, f32),
        top: i32,
        height: usize,
        shape: FloatingShape,
    },
    /// Затемнение всей области. `None` - без выреза: окошко рисуют поверх. У окошка, которое лежит
    /// под затемнением, вырез по его месту и виду.
    Scrim(Option<(Rect, FloatingShape)>),
    /// Картинка из точек 0xAARRGGBB в строках шириной `width`.
    Picture {
        pixels: Arc<[u32]>,
        width: usize,
        at: (usize, usize),
    },
    /// Первые `rows` строк картинки в её размере и без прозрачности, левым верхним углом в `at`.
    /// Так рисуется страница PDF.
    Page {
        picture: Arc<Picture>,
        rows: usize,
        at: (usize, i64),
    },
    /// Кадр `frame` картинки в масштабе `zoom`: занимает от угла области всё место `room`.
    /// В увеличенной точка берёт ближайший пиксель, в уменьшенной - среднее; под картинкой - цвет
    /// `inset` темы.
    ZoomedPicture {
        picture: Arc<Picture>,
        zoom: ZoomState,
        frame: usize,
        room: (usize, usize),
    },
    /// Картинка, уменьшенная до `size`, на фоне `background` темы, левым верхним углом в `at`.
    ScaledPicture {
        picture: Arc<Picture>,
        size: (usize, usize),
        at: (usize, i64),
    },
}

/// Как содержимое вложенной области относится к её краям.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipKind {
    /// Часть, которая раскладывает содержимое в свой размер: надписи помещаются в неё целиком.
    Part,
    /// Окно, под которым содержимое сдвигается: надписи у его краёв бывают видны частично.
    Viewport,
}

/// Цвета подсветки строки: участки в байтах строки файла и байт, с которого начинается разложенный
/// текст.
#[derive(Clone, Debug)]
pub struct LineColors {
    pub spans: Arc<[Span]>,
    pub base: usize,
}

#[derive(Clone, Debug, Default)]
pub struct DrawList {
    items: Vec<Item>,
    /// Вложенные области, внутри которых сейчас рисуют: вид и высота.
    clips: Vec<(ClipKind, usize)>,
    /// Место курсора, куда идёт набор: сколько примитивов было перед ним, левый край, верх, ширина
    /// и высота в той области, где он стоит.
    text_caret: Option<(usize, (f32, i32, f32, usize))>,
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

    /// Рисует через `draw` внутри `rect` этой области то, что раскладывается в её размер.
    pub fn part(&mut self, rect: PixelRect, draw: impl FnOnce(&mut DrawList)) {
        self.clip((rect, ClipKind::Part), draw);
    }

    /// Рисует через `draw` внутри `rect` этой области то, что под ней сдвигается.
    pub fn viewport(&mut self, rect: PixelRect, draw: impl FnOnce(&mut DrawList)) {
        self.clip((rect, ClipKind::Viewport), draw);
    }

    fn clip(&mut self, (rect, kind): (PixelRect, ClipKind), draw: impl FnOnce(&mut DrawList)) {
        self.push(Item::BeginClip(rect, kind));
        self.clips.push((kind, rect.height));
        draw(self);
        self.clips.pop();
        self.push(Item::EndClip);
    }

    /// Прокручена ли надпись с рамкой `frame` за верх или низ окна прокрутки, в котором рисуют.
    pub(super) fn is_scrolled_away(&self, frame: Rect) -> bool {
        match self.clips.last() {
            Some(&(ClipKind::Viewport, height)) => {
                let bottom = i64::from(frame.top).saturating_add_unsigned(frame.height as u64);

                frame.top as i64 >= height as i64 || bottom <= 0
            }
            _ => false,
        }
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

    /// Рисует строку без рамки (`Fit::Unbounded`) от точки `at` одним цветом. Верх точки - это верх
    /// строки начертания.
    pub fn text(&mut self, line: &Arc<Line>, at: (f32, i32), color: u32) {
        self.label(&Label::unbounded(line, at), color);
    }

    /// То же начертанием `font_style` (`theme::{ROMAN, ITALIC, BOLD}`).
    pub fn styled_text(
        &mut self,
        line: &Arc<Line>,
        at: (f32, i32),
        (color, font_style): (u32, u8),
    ) {
        self.label_runs(&Label::unbounded(line, at), |_| (color, font_style));
    }

    /// Рисует строку кода без рамки (`Fit::Unbounded`): участки красятся цветами `tint`, остальное -
    /// `color`.
    pub fn code(&mut self, line: &Arc<Line>, at: (f32, i32), color: u32, tint: Option<LineColors>) {
        self.code_label(&Label::unbounded(line, at), color, tint);
    }

    pub fn icon(&mut self, icon: Icon, size: Size, at: (f32, i32), color: u32) {
        self.push(Item::Icon {
            icon,
            size,
            at,
            color,
        });
    }

    /// Отмечает место курсора, куда идёт набор: у него метод ввода показывает свои окна. Сам курсор
    /// рисуют отдельно, и когда он мигает, место остаётся.
    pub fn mark_text_caret(&mut self, edges: (f32, f32), top: i32, height: usize) {
        self.text_caret = Some((self.items.len(), (edges.0, top, edges.1 - edges.0, height)));
    }

    /// Место курсора в координатах окна: левый край, верх, ширина и высота.
    pub fn text_caret(&self) -> Option<(f32, i32, f32, usize)> {
        let (item_count, (left, top, width, height)) = self.text_caret?;
        let mut origins = vec![(0, 0)];
        for item in &self.items[..item_count] {
            let (x, y) = origins.last().copied().unwrap_or_default();
            match item {
                Item::BeginClip(area, _) => origins.push((x + area.left, y + area.top)),
                Item::EndClip => _ = origins.pop(),
                _ => {}
            }
        }
        let (x, y) = origins.last().copied().unwrap_or_default();

        Some((x as f32 + left, y as i32 + top, width, height))
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Примитивы по порядку рисования, без границ вложенных областей; с каждым - угол области, в
    /// которой он лежит, в координатах окна.
    pub fn placed(&self) -> impl Iterator<Item = ((usize, usize), &Item)> {
        let mut corners = vec![(0, 0)];

        self.items.iter().filter_map(move |item| {
            let (x, y) = corners.last().copied().unwrap_or_default();
            match item {
                Item::BeginClip(area, _) => corners.push((x + area.left, y + area.top)),
                Item::EndClip => _ = corners.pop(),
                item => return Some(((x, y), item)),
            }

            None
        })
    }

    /// Строки текста по порядку рисования.
    pub fn texts(&self) -> Vec<DrawnText<'_>> {
        let texts = self.placed().filter_map(|((x, y), item)| match item {
            Item::Text(row) => Some(DrawnText {
                text: row.line().text(),
                left: x as f32 + row.at().0,
                top: y as i32 + row.at().1,
                width: row.line().width(),
                color: row.color(),
            }),
            _ => None,
        });

        texts.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{Face, Fit, Fonts, Scale};

    /// Надпись, прокрученная за верх или низ окна, в список не попадает, а видимая частично - есть.
    #[test]
    fn label_scrolled_out_of_a_viewport_is_left_out() {
        let fonts = Fonts::new();
        let area = PixelRect {
            left: 0,
            top: 0,
            width: 100,
            height: 40,
        };
        let shown_tops = |is_viewport: bool| {
            let mut list = DrawList::default();
            let draw = |out: &mut DrawList| {
                for top in [-20, -19, 39, 40] {
                    let frame = Rect {
                        left: 0.0,
                        top,
                        width: 90.0,
                        height: 20,
                    };
                    let scale = Scale::DEFAULT;
                    let label = fonts.label(Face::Body, "текст", frame, Fit::CutEnd, scale);
                    out.label(&label, 0);
                }
            };
            match is_viewport {
                true => list.viewport(area, draw),
                false => list.part(area, draw),
            }

            list.texts().iter().map(|it| it.top).collect::<Vec<_>>()
        };
        assert_eq!(shown_tops(true), [-19, 39]);
        assert_eq!(shown_tops(false), [-20, -19, 39, 40]);
    }

    #[test]
    fn text_caret_is_told_in_window_pixels() {
        let part = |left, top| PixelRect {
            left,
            top,
            width: 50,
            height: 20,
        };
        let mut list = DrawList::default();
        assert_eq!(list.text_caret(), None);
        list.part(part(100, 200), |out| out.fill((0.0, 5.0), 0, 5, 0));
        list.part(part(10, 30), |out| {
            out.part(part(3, 4), |_| {});
            out.part(part(5, 7), |out| {
                out.mark_text_caret((2.5, 4.5), -1, 18);
                out.fill((2.5, 4.5), -1, 18, 0);
            });
        });
        assert_eq!(list.text_caret(), Some((17.5, 36, 2.0, 18)));
    }
}
