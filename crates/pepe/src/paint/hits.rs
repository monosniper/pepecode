//! Карта попаданий кадра: каждый нажимаемый и наводимый элемент при отрисовке оставляет в ней
//! своё место, слой, что он такое (`Target`), вид указателя над ним и подсказку. Наведение,
//! нажатие, вид указателя, подсветка и подсказка берутся только из карты прошлого кадра.

use std::sync::Arc;

use winit::window::{CursorIcon, ResizeDirection};

use super::{Area, Canvas, Layout, Painter, Rect, Target, chrome::SPACE};

/// Ширина полосы у края окна, за которую меняют его размер.
const EDGE: f32 = 5.0;

/// Слой элемента: верхний слой закрывает нижние, в слое - нарисованный позже.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    /// Части окна и всё, что лежит в них вровень.
    #[default]
    Base,
    /// Окошки и подсказки поверх редактора.
    Over,
    /// Окошки посреди редактора, закрывающие его.
    Modal,
    /// Всплывающие списки и окошки поверх всего окна.
    Popup,
    /// Края окна, за которые меняют его размер.
    Edge,
}

/// Часть окна: от неё зависят колесо, правая кнопка и жесты.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zone {
    /// Предпросмотр справа от редактора.
    Aside,
    /// Граница между текстом и предпросмотром, за которую её тянут.
    AsideGrip,
    /// Правая граница колонки авторов строк.
    BlameGrip,
    /// Край окна, за который меняют его размер.
    Edge(ResizeDirection),
    /// Заголовок окна.
    Title,
    Panel,
    /// Граница панели файлов, за которую её тянут.
    Grip,
    /// Зазор между двумя панелями редактора, за который их делят.
    PaneGrip,
    /// Остров панели редактора, которая не принимает клавиши.
    Other,
    Tabs,
    /// Полоса над просмотром файла не с текстом.
    Bar,
    /// Редактор: текст, картинка, PDF, архив, экран настроек или стартовый.
    Pane,
    /// Строка статуса.
    Status,
    /// Поверхность окошка или списка: под ней ничего не наводится и не нажимается.
    Float,
}

/// Место в карте.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// Прямоугольник в пикселях окна.
    pub rect: Rect,
    pub layer: Layer,
    pub target: Target,
    pub icon: CursorIcon,
    /// Подсказка, всплывающая над элементом.
    pub tip: Option<Tip>,
}

/// Подсказка элемента: текст и ошибка ли это (текст красный).
#[derive(Clone, Debug, PartialEq)]
pub struct Tip {
    pub text: Arc<str>,
    pub error: bool,
}

/// Карта кадра: места в порядке отрисовки.
#[derive(Default)]
pub struct Hits {
    hits: Vec<Hit>,
}

impl Hits {
    pub fn add(&mut self, hit: Hit) {
        self.hits.push(hit);
    }

    /// Места под точкой окна `point` сверху вниз.
    pub fn under(&self, point: (f64, f64)) -> Vec<&Hit> {
        let mut found: Vec<(usize, &Hit)> = (self.hits.iter().enumerate())
            .filter(|(_, hit)| hit.rect.contains(point))
            .collect();
        found.sort_by_key(|&(index, hit)| std::cmp::Reverse((hit.layer, index)));

        found.into_iter().map(|(_, hit)| hit).collect()
    }

    /// Верхнее место под точкой окна `point`.
    pub fn at(&self, point: (f64, f64)) -> Option<&Hit> {
        self.under(point).into_iter().next()
    }

    /// Место элемента `target`; у повторённого - нарисованное последним.
    pub fn find(&self, target: Target) -> Option<&Hit> {
        self.hits.iter().rev().find(|hit| hit.target == target)
    }

    /// Часть окна под точкой: верхняя из частей, если над ней нет поверхности окошка.
    pub fn zone(&self, point: (f64, f64)) -> Option<Zone> {
        self.under(point)
            .into_iter()
            .find_map(|hit| match hit.target {
                Target::Zone(zone) => Some(zone),
                _ => None,
            })
    }
}

impl Painter {
    /// Оставляет в карте кадра элемент `target` на месте `rect` холста `canvas`, в его слое:
    /// видимая в холсте часть, в пикселях окна. При отрисовке другой панели элементы не
    /// оставляются: она вся - одно место.
    pub(super) fn hit(&mut self, canvas: &Canvas, rect: Rect, target: Target, icon: CursorIcon) {
        self.hit_tip(canvas, rect, target, icon, None);
    }

    /// То же с подсказкой `tip`.
    pub(super) fn hit_tip(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        target: Target,
        icon: CursorIcon,
        tip: Option<Tip>,
    ) {
        if self.mute {
            return;
        }
        let area = canvas.area;
        let left = rect.left.max(0.0);
        let right = rect.right().min(area.width as f32);
        let top = rect.top.max(0);
        let bottom = (rect.top + rect.height as i32).min(area.height as i32);
        if right <= left || bottom <= top {
            return;
        }
        let rect = Rect {
            left: area.left as f32 + left,
            top: area.top as i32 + top,
            width: right - left,
            height: (bottom - top) as usize,
        };
        let layer = canvas.layer;
        self.hits.add(Hit {
            rect,
            layer,
            target,
            icon,
            tip,
        });
    }

    /// Поверхность окошка или списка на месте `rect`: под ней ничего не наводится.
    pub(super) fn surface(&mut self, canvas: &Canvas, rect: Rect) {
        self.hit(canvas, rect, Target::Zone(Zone::Float), CursorIcon::Default);
    }

    /// Весь холст `canvas` - часть окна `zone` с видом указателя `icon`.
    pub fn zone(&mut self, canvas: &Canvas, zone: Zone, icon: CursorIcon) {
        let rect = Rect {
            left: 0.0,
            top: 0,
            width: canvas.area.width as f32,
            height: canvas.area.height,
        };
        self.hit(canvas, rect, Target::Zone(zone), icon);
    }

    /// Части окна раскладки `layout` (`other` - раскладка другой панели) в карте кадра; края
    /// окна - только у неразвёрнутого (`maximized`) окна.
    pub fn regions(&mut self, canvas: &mut Canvas, scale: f32, layout: &Layout, maximized: bool) {
        let space = SPACE * scale;
        let area = |area: Area| Rect {
            left: area.left as f32,
            top: area.top as i32,
            width: area.width as f32,
            height: area.height,
        };
        let (title, status, panel) = (layout.title, layout.status, layout.panel);
        let middle = Rect {
            left: 0.0,
            top: title.height as i32,
            width: canvas.area.width as f32,
            height: status.top.saturating_sub(title.height),
        };
        let mut zones = vec![
            (area(layout.own), Zone::Pane),
            (area(layout.tabs), Zone::Tabs),
        ];
        if layout.bar.height > 0 {
            zones.push((area(layout.bar), Zone::Bar));
        }
        let pane_right = (layout.pane.left + layout.pane.width) as f32;
        if layout.preview.width > 0 {
            zones.push((area(layout.preview), Zone::Aside));
            let grip = match layout.island {
                true => {
                    let from = (layout.sheet.left + layout.sheet.width) as f32;
                    (from, layout.preview.left as f32 - from)
                }
                false => (pane_right - space / 2.0, space),
            };
            let rect = Rect {
                left: grip.0,
                width: grip.1,
                ..middle
            };
            zones.push((rect, Zone::AsideGrip));
        }
        if layout.blame.width > 0 {
            let rect = Rect {
                left: (layout.blame.left + layout.blame.width) as f32 - space / 2.0,
                width: space,
                ..area(layout.blame)
            };
            zones.push((rect, Zone::BlameGrip));
        }
        let panel_right = (panel.left + panel.width) as f32;
        zones.push((
            Rect {
                width: panel_right,
                ..middle
            },
            Zone::Panel,
        ));
        if panel.width > 0 {
            let rect = Rect {
                left: panel_right,
                width: space,
                ..middle
            };
            zones.push((rect, Zone::Grip));
        }
        if layout.other.width > 0 {
            zones.push((area(layout.other), Zone::Other));
        }
        if let Some((from, gap)) = super::pane_gap(layout) {
            let rect = Rect {
                left: from as f32,
                width: gap as f32,
                ..middle
            };
            zones.push((rect, Zone::PaneGrip));
        }
        zones.push((area(title), Zone::Title));
        zones.push((area(status), Zone::Status));
        for (rect, zone) in zones {
            let icon = match zone {
                Zone::Grip | Zone::PaneGrip | Zone::AsideGrip | Zone::BlameGrip => {
                    CursorIcon::EwResize
                }
                _ => CursorIcon::Default,
            };
            self.hit(canvas, rect, Target::Zone(zone), icon);
        }
        if maximized {
            return;
        }
        let edges = canvas.above(Layer::Edge);
        let (width, height) = (edges.area.width as f32, edges.area.height);
        let band = EDGE * scale;
        let (thick, tall) = (band.ceil() as usize, height as i32 - band.ceil() as i32);
        let side = |left, top, width, height| Rect {
            left,
            top,
            width,
            height,
        };
        use ResizeDirection::*;
        for (rect, direction) in [
            (side(0.0, 0, width, thick), North),
            (side(0.0, tall, width, thick), South),
            (side(0.0, 0, band, height), West),
            (side(width - band, 0, band, height), East),
            (side(0.0, 0, band, thick), NorthWest),
            (side(width - band, 0, band, thick), NorthEast),
            (side(0.0, tall, band, thick), SouthWest),
            (side(width - band, tall, band, thick), SouthEast),
        ] {
            let icon = CursorIcon::from(direction);
            self.hit(&edges, rect, Target::Zone(Zone::Edge(direction)), icon);
        }
    }

    /// Карта нарисованного кадра.
    pub fn hits(&self) -> &Hits {
        &self.hits
    }

    /// Новый кадр: карта собирается заново.
    pub fn begin(&mut self) {
        self.hits.hits.clear();
        self.fields.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::Area;

    fn rect(left: f32, top: i32, width: f32, height: usize) -> Rect {
        Rect {
            left,
            top,
            width,
            height,
        }
    }

    #[test]
    fn upper_layer_covers_lower_and_later_covers_earlier() {
        let mut painter = Painter::new();
        let mut pixels = vec![0; 100 * 100];
        let area = Area {
            left: 10,
            top: 20,
            width: 50,
            height: 50,
        };
        let mut canvas = Canvas::new(&mut pixels, 100, area);
        painter.zone(&canvas, Zone::Pane, CursorIcon::Text);
        let popup = canvas.above(Layer::Popup);
        painter.hit(
            &popup,
            rect(0.0, 0, 20.0, 20),
            Target::Row(1),
            CursorIcon::Pointer,
        );
        painter.hit(
            &canvas,
            rect(0.0, 0, 30.0, 30),
            Target::Row(2),
            CursorIcon::Pointer,
        );
        painter.hit(
            &canvas,
            rect(5.0, 5, 30.0, 30),
            Target::Row(3),
            CursorIcon::Pointer,
        );
        let hits = painter.hits();
        // В пикселях окна: холст начинается с (10, 20).
        assert_eq!(
            hits.at((12.0, 22.0)).map(|hit| &hit.target),
            Some(&Target::Row(1))
        );
        assert_eq!(
            hits.at((36.0, 46.0)).map(|hit| &hit.target),
            Some(&Target::Row(3))
        );
        assert_eq!(
            hits.at((12.0, 48.0)).map(|hit| &hit.target),
            Some(&Target::Row(2))
        );
        let at = hits.at((50.0, 60.0)).expect("область холста");
        assert_eq!(
            (at.target, at.icon),
            (Target::Zone(Zone::Pane), CursorIcon::Text)
        );
        assert!(hits.at((5.0, 5.0)).is_none());
        assert_eq!(hits.zone((12.0, 22.0)), Some(Zone::Pane));
    }

    #[test]
    fn places_are_cut_by_their_canvas_and_a_card_hides_what_is_under_it() {
        let mut painter = Painter::new();
        let mut pixels = vec![0; 100 * 100];
        let area = Area {
            left: 0,
            top: 0,
            width: 40,
            height: 40,
        };
        let mut canvas = Canvas::new(&mut pixels, 100, area);
        painter.zone(&canvas, Zone::Panel, CursorIcon::Default);
        painter.hit(
            &canvas,
            rect(30.0, 0, 30.0, 10),
            Target::Row(0),
            CursorIcon::Pointer,
        );
        let over = canvas.above(Layer::Over);
        painter.surface(&over, rect(0.0, 20, 40.0, 20));
        let hits = painter.hits();
        assert_eq!(
            hits.at((35.0, 5.0)).map(|hit| &hit.target),
            Some(&Target::Row(0))
        );
        assert_eq!(hits.at((45.0, 5.0)), None);
        // Над поверхностью окошка: ни строки панели, ни самой панели.
        let top = hits.at((5.0, 30.0)).expect("поверхность");
        assert_eq!(top.target, Target::Zone(Zone::Float));
        assert_eq!(hits.zone((5.0, 30.0)), Some(Zone::Float));
    }

    #[test]
    fn muted_painting_leaves_nothing() {
        let mut painter = Painter::new();
        let mut pixels = vec![0; 10 * 10];
        let area = Area {
            left: 0,
            top: 0,
            width: 10,
            height: 10,
        };
        let canvas = Canvas::new(&mut pixels, 10, area);
        painter.mute = true;
        painter.hit(
            &canvas,
            rect(0.0, 0, 5.0, 5),
            Target::Row(0),
            CursorIcon::Pointer,
        );
        painter.mute = false;
        assert!(painter.hits().at((1.0, 1.0)).is_none());
        painter.hit(
            &canvas,
            rect(0.0, 0, 5.0, 5),
            Target::Row(0),
            CursorIcon::Pointer,
        );
        assert!(painter.hits().find(Target::Row(0)).is_some());
        painter.begin();
        assert!(painter.hits().find(Target::Row(0)).is_none());
    }

    #[test]
    fn regions_cover_the_window_and_edges_lie_on_top_of_everything() {
        let (width, height) = (1000, 562);
        let layout = crate::paint::layout(width, height, 1.0, 260.0, 1, 0.0, 0.5, None);
        let mut pixels = vec![0; width * height];
        let mut painter = Painter::new();
        let mut paint = |painter: &mut Painter, maximized| {
            painter.begin();
            let mut canvas = crate::paint::tests::whole(&mut pixels, width);
            painter.regions(&mut canvas, 1.0, &layout, maximized);
        };
        paint(&mut painter, false);
        let zone = |painter: &Painter, x, y| painter.hits().zone((x, y));
        let icon = |painter: &Painter, x, y| painter.hits().at((x, y)).map(|hit| hit.icon);
        let middle = (layout.pane.top + layout.pane.height / 2) as f64;
        let (pane, panel) = (layout.pane, layout.panel);
        assert_eq!(zone(&painter, 500.0, 15.0), Some(Zone::Title));
        assert_eq!(zone(&painter, 100.0, middle), Some(Zone::Panel));
        let grip = (panel.left + panel.width) as f64 + 3.0;
        assert_eq!(zone(&painter, grip, middle), Some(Zone::Grip));
        assert_eq!(icon(&painter, grip, middle), Some(CursorIcon::EwResize));
        let tabs = (layout.tabs.top + 5) as f64;
        assert_eq!(
            zone(&painter, (pane.left + 20) as f64, tabs),
            Some(Zone::Tabs)
        );
        assert_eq!(
            zone(&painter, (pane.left + 20) as f64, middle),
            Some(Zone::Pane)
        );
        let aside = (layout.preview.left + 20) as f64;
        assert_eq!(zone(&painter, aside, middle), Some(Zone::Aside));
        let border = (pane.left + pane.width) as f64;
        assert_eq!(zone(&painter, border, middle), Some(Zone::AsideGrip));
        assert_eq!(
            zone(&painter, 500.0, (height - 10) as f64),
            Some(Zone::Status)
        );
        // Края окна - поверх всего; у развёрнутого окна их нет.
        let corner = Some(Zone::Edge(ResizeDirection::NorthWest));
        assert_eq!(zone(&painter, 2.0, 2.0), corner);
        assert_eq!(
            painter.hits().at((2.0, 2.0)).map(|hit| hit.layer),
            Some(Layer::Edge)
        );
        let east = Some(Zone::Edge(ResizeDirection::East));
        assert_eq!(zone(&painter, (width - 2) as f64, middle), east);
        paint(&mut painter, true);
        assert_eq!(zone(&painter, 2.0, 2.0), Some(Zone::Title));
    }
}
