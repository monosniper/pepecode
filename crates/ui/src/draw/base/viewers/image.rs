//! Картинка во вкладке и SVG в предпросмотре справа: масштаб, сдвиг, панель масштаба внизу
//! посередине и кнопка проигрывания над кадром видео.

use std::sync::{Arc, Weak};

use crate::draw::base::{
    Face, Notice, Painter, Rect,
    kit::{Canvas, Elevation, Ghost, Icon, Layer, Role, Size, Target, ZoomButton, blend},
    size,
};
use crate::picture::Picture;
use crate::text::{Text, t};

/// Кнопки масштаба по порядку.
pub(crate) const ZOOM_BUTTONS: [ZoomButton; 4] = [
    ZoomButton::Out,
    ZoomButton::Toggle,
    ZoomButton::In,
    ZoomButton::Fit,
];
/// Панель масштаба (`vw-dock`): высота, отступ снизу, поля, промежуток между кнопками.
pub(crate) const DOCK: f32 = 36.0;
pub(crate) const DOCK_BOTTOM: f32 = 16.0;
pub(crate) const DOCK_PAD: f32 = 4.0;
pub(crate) const DOCK_GAP: f32 = 2.0;
/// Кнопка-значок 24, поле процентов 52x28, черта с полями 4.
pub(crate) const DOCK_BUTTON: f32 = 24.0;
pub(crate) const PERCENT: (f32, f32) = (52.0, 28.0);
pub(crate) const RULE: f32 = 9.0;
pub(crate) const FIT: &str = t(Text::Fit);
/// Кнопка проигрывания: диаметр.
pub(crate) const PLAY: f32 = 64.0;
/// Непрозрачность приглушения последней удачной картинки SVG под ошибкой разбора.
pub(crate) const MUTED: u32 = 0xc0;

/// Масштаб картинки и её точка (в пикселях картинки), стоящая в середине области.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    pub scale: f32,
    pub center: (f64, f64),
}

impl Zoom {
    /// Наименьший масштаб.
    pub const LEAST: f32 = 0.02;
    /// Наибольший масштаб.
    pub const MOST: f32 = 32.0;
}

/// Ключ нарисованной области: её размер, масштаб, середина и кадр анимации.
type Key = ((usize, usize), u32, (u64, u64), usize);

/// Ключ таблицы колонок: ширина области и картинки, масштаб и середина по горизонтали.
type ColumnsKey = (usize, usize, u32, u64);

/// Нарисованная область картинки. Буфер и таблица колонок живут между кадрами анимации: смена
/// кадра перерисовывает пиксели в тот же буфер.
#[derive(Default)]
pub(crate) struct Scaled {
    /// Картинка, нарисованная в `pixels`; закрытая вкладка её отпускает.
    of: Weak<Picture>,
    key: Option<Key>,
    pixels: Vec<u32>,
    /// Колонка картинки для каждой колонки области.
    columns: Option<(ColumnsKey, Vec<Option<usize>>)>,
}

impl Scaled {
    /// Картинка сменилась: область рисуется заново.
    pub(crate) fn reset(&mut self) {
        (self.key, self.columns) = (None, None);
    }

    /// Точки области `room` с картинкой `shot` ближайшим пикселем на подложке `inset`; сама
    /// картинка и её размер - не пустые.
    pub(crate) fn render(&mut self, shot: ImageView, room: (usize, usize), inset: u32) -> &[u32] {
        let picture = shot.picture;
        let drawn = Arc::downgrade(picture);
        if !self.of.ptr_eq(&drawn) {
            self.reset();
            self.of = drawn;
        }
        let size = (picture.width, picture.height);
        let zoom = shot.zoom;
        let frame = shot.frame.min(picture.frames.len().saturating_sub(1));
        let shown = match frame {
            0 => &picture.pixels,
            _ => &picture.frames[frame].0,
        };
        let center = (zoom.center.0.to_bits(), zoom.center.1.to_bits());
        let key = (room, zoom.scale.to_bits(), center, frame);
        if self.key != Some(key) {
            self.key = Some(key);
            let pixels = &mut self.pixels;
            pixels.clear();
            pixels.resize(room.0 * room.1, inset);
            let step = 1.0 / f64::from(zoom.scale);
            let left = zoom.center.0 - room.0 as f64 / 2.0 * step;
            let top = zoom.center.1 - room.1 as f64 / 2.0 * step;
            let wanted = (room.0, size.0, zoom.scale.to_bits(), center.0);
            if self
                .columns
                .as_ref()
                .is_none_or(|(known, _)| *known != wanted)
            {
                let columns = (0..room.0).map(|x| {
                    let source = left + (x as f64 + 0.5) * step;
                    (source >= 0.0 && source < size.0 as f64).then_some(source as usize)
                });
                self.columns = Some((wanted, columns.collect()));
            }
            let columns = self
                .columns
                .as_ref()
                .map_or(&[][..], |(_, columns)| columns);
            for (y, row) in pixels.chunks_exact_mut(room.0).enumerate() {
                let source = top + (y as f64 + 0.5) * step;
                if source < 0.0 || source >= size.1 as f64 {
                    continue;
                }
                let line = &shown[source as usize * size.0..][..size.0];
                for (target, column) in row.iter_mut().zip(columns) {
                    if let Some(column) = column {
                        let pixel = line[*column];
                        *target = blend(inset, pixel & 0xff_ffff, pixel >> 24);
                    }
                }
            }
        }

        &self.pixels
    }
}

/// Масштаб, при котором картинка `size` вписана в область `room` целиком, не крупнее 100%.
pub fn fit_zoom(size: (usize, usize), room: (usize, usize)) -> f32 {
    let (fitted, _) = crate::picture::fit(size, room);

    fitted as f32 / size.0.max(1) as f32
}

/// Какая картинка и как рисуется в этом кадре.
#[derive(Clone, Copy)]
pub struct ImageView<'a> {
    pub picture: &'a Arc<Picture>,
    pub zoom: Zoom,
    /// Кадр анимации.
    pub frame: usize,
    /// Картинка - кадр видео: поверх неё кнопка проигрывания.
    pub video: bool,
}

impl Painter {
    /// Середина и радиус кнопки проигрывания в области `room`.
    fn play_place(scale: f32, room: (usize, usize)) -> ((f32, f32), f32) {
        let radius = (size(PLAY, scale) / 2) as f32;

        ((room.0 as f32 / 2.0, room.1 as f32 / 2.0), radius)
    }

    /// Панель масштаба в области `room` и места её кнопок: внизу посередине.
    fn zoom_places(
        &mut self,
        scale: f32,
        (width, height): (usize, usize),
    ) -> (Rect, [Rect; ZOOM_BUTTONS.len()]) {
        let dock = size(DOCK, scale);
        let button = size(DOCK_BUTTON, scale);
        let fit = self.labeled_width(Face::Caption, FIT, scale);
        let gap = DOCK_GAP * scale;
        let widths = [button as f32, PERCENT.0 * scale, button as f32, fit];
        let inner: f32 = widths.iter().sum::<f32>() + 2.0 * gap + RULE * scale;
        let total = inner + 2.0 * DOCK_PAD * scale;
        let top = height as i32 - (size(DOCK_BOTTOM, scale) + dock) as i32;
        let frame = Rect {
            left: ((width as f32 - total) / 2.0).round(),
            top,
            width: total,
            height: dock,
        };
        let mut left = frame.left + DOCK_PAD * scale;
        let places = [0, 1, 2, 3].map(|index| {
            let tall = match index {
                1 => size(PERCENT.1, scale),
                _ => button,
            };
            if index == 3 {
                left += RULE * scale - gap;
            }
            let place = Rect {
                left,
                top: top + (dock as i32 - tall as i32) / 2,
                width: widths[index],
                height: tall,
            };
            left += widths[index] + gap;
            place
        });

        (frame, places)
    }

    /// Панель масштаба с процентами `zoom` в области `room`: кнопки с подсветкой.
    fn zoom_dock(&mut self, canvas: &mut Canvas, scale: f32, room: (usize, usize), zoom: f32) {
        let theme = self.theme;
        let (frame, places) = self.zoom_places(scale, room);
        let canvas = &mut canvas.above(Layer::Over);
        self.float(canvas, scale, frame, Elevation::Low);
        // Мельче и крупнее отключены на пределе масштаба.
        let ghost = |rect, radius, button| Ghost {
            rect,
            radius,
            surface: theme.raised,
            target: Target::Zoom(button),
            role: Role::Button,
            disabled: match button {
                ZoomButton::Out => zoom <= Zoom::LEAST,
                ZoomButton::In => zoom >= Zoom::MOST,
                ZoomButton::Toggle | ZoomButton::Fit => false,
            },
        };
        let [minus, percent, plus, fit] = places;
        self.icon_button(
            canvas,
            scale,
            (Icon::Minus, theme.dim),
            ghost(minus, 4.0, ZoomButton::Out),
            false,
        );
        self.icon_button(
            canvas,
            scale,
            (Icon::Plus, theme.dim),
            ghost(plus, 4.0, ZoomButton::In),
            false,
        );
        self.ghost(
            canvas,
            scale,
            ghost(percent, 6.0, ZoomButton::Toggle),
            false,
            theme.text,
        );
        let label = format!("{:.0}%", zoom * 100.0);
        let wide = self.measure(Face::Mono, &label, scale);
        let x = percent.left + (percent.width - wide) / 2.0;
        let y = Face::Mono.centered(percent.top, percent.height, scale);
        self.write(canvas, scale, Face::Mono, &label, (x, y), theme.text);
        let rule = fit.left - (RULE * scale) / 2.0 - DOCK_GAP * scale / 2.0;
        let hair = self.raised_hair();
        canvas.fill(
            rule,
            rule + size(1.0, scale) as f32,
            frame.top,
            frame.height,
            hair,
        );
        let sign = (Icon::Fit, FIT, Face::Caption);
        self.labeled_button(
            canvas,
            scale,
            sign,
            ghost(fit, 4.0, ZoomButton::Fit),
            theme.text,
        );
    }

    /// Кнопка проигрывания посреди области `room`: круг на `raised` с тенью и треугольник.
    fn play_button(&mut self, canvas: &mut Canvas, scale: f32, room: (usize, usize)) {
        let theme = self.theme;
        let ((x, y), radius) = Self::play_place(scale, room);
        let rect = Rect {
            left: x - radius,
            top: (y - radius) as i32,
            width: 2.0 * radius,
            height: (2.0 * radius) as usize,
        };
        let canvas = &mut canvas.above(Layer::Over);
        self.float(canvas, scale, rect, Elevation::Round);
        let ghost = Ghost {
            rect,
            radius: radius / scale,
            surface: theme.raised,
            target: Target::Play,
            role: Role::Button,
            disabled: false,
        };
        self.ghost(canvas, scale, ghost, false, theme.text);
        let side = Size::S20.width(scale);
        let at = (x - side / 2.0, Size::S20.top(rect.top, rect.height, scale));
        self.icons
            .draw(canvas, scale, Icon::Play, Size::S20, at, theme.text);
    }

    /// Рисует картинку в области высотой `height` по `shot` ближайшим пикселем на `inset`
    /// с чертой вокруг, кнопку проигрывания у кадра видео и панель масштаба.
    pub(crate) fn image(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        height: usize,
        shot: ImageView,
    ) {
        if !self.picture(canvas, scale, height, shot) {
            return;
        }
        let room = (canvas.area.width, height);
        if shot.video {
            self.play_button(canvas, scale, room);
        } else {
            self.zoom_dock(canvas, scale, room, shot.zoom.scale);
        }
    }

    /// SVG в предпросмотре справа: последняя удачная картинка `shot` с панелью масштаба; при
    /// ошибке разбора `error` картинка приглушена, поверх - надпись с местом ошибки.
    pub fn svg(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        shot: Option<ImageView>,
        error: Option<&str>,
    ) {
        let theme = self.theme;
        let (width, height) = (canvas.area.width, canvas.area.height);
        canvas.fill(0.0, width as f32, 0, height, theme.inset);
        let drawn = shot.filter(|&shot| self.picture(canvas, scale, height, shot));
        match (error, drawn) {
            (Some(error), _) => {
                canvas.scrim((theme.inset, MUTED), None);
                let notice = Notice {
                    sign: Icon::Image,
                    error: true,
                    title: t(Text::SvgNotParsed).into(),
                    detail: error.into(),
                };
                self.notice(canvas, scale, &notice);
            }
            (None, Some(shot)) => self.zoom_dock(canvas, scale, (width, height), shot.zoom.scale),
            (None, None) => {}
        }
        // Черта между текстом и предпросмотром.
        canvas.fill(0.0, scale.max(1.0), 0, height, theme.hair);
    }

    /// Картинка по `shot` в области высотой `height` с тенью и чертой вокруг; `false` -
    /// рисовать некуда или нечего.
    fn picture(&mut self, canvas: &mut Canvas, scale: f32, height: usize, shot: ImageView) -> bool {
        let theme = self.theme;
        let picture = shot.picture;
        let room = (canvas.area.width, height);
        let size = (picture.width, picture.height);
        if room.0 == 0 || height == 0 || size.0 == 0 || size.1 == 0 {
            return false;
        }
        let zoom = shot.zoom;
        let pixels = self.scaled.render(shot, room, theme.inset);
        canvas.blit((pixels, room.0), room.1, 0, 0);
        let whole = Rect {
            left: 0.0,
            top: 0,
            width: room.0 as f32,
            height: room.1,
        };
        self.hit(canvas, whole, Target::Picture, Role::Drag);
        // Черта вокруг картинки (`line-hair`), снаружи от неё.
        let scale_of = f64::from(zoom.scale);
        let left = room.0 as f64 / 2.0 - zoom.center.0 * scale_of;
        let top = room.1 as f64 / 2.0 - zoom.center.1 * scale_of;
        let (right, bottom) = (
            left + size.0 as f64 * scale_of,
            top + size.1 as f64 * scale_of,
        );
        // Тень (`shadow-e1`) - от видимой части картинки с запасом за край области: за краем
        // её не видно, а маска не растёт с увеличением.
        let reach = 64.0 * f64::from(scale);
        let (from, to) = (left.max(-reach), right.min(room.0 as f64 + reach));
        let (high, low) = (top.max(-reach), bottom.min(room.1 as f64 + reach));
        if from < to && high < low {
            let rect = Rect {
                left: from as f32,
                top: high.round() as i32,
                width: (to - from) as f32,
                height: (low - high).round() as usize,
            };
            self.shadow(canvas, scale, rect, Elevation::Sheet);
        }
        let hair = theme.hair;
        let (l, r) = ((left - 1.0) as f32, (right + 1.0) as f32);
        canvas.fill(l, r, top as i32 - 1, 1, hair);
        canvas.fill(l, r, bottom.ceil() as i32, 1, hair);
        let tall = (bottom.ceil() - top.floor()).max(0.0) as usize;
        canvas.fill(l, l + 1.0, top as i32, tall, hair);
        canvas.fill(r - 1.0, r, top as i32, tall, hair);

        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn zoom_buttons_and_play_lie_above_the_picture() {
        let mut painter = Painter::new();
        let (width, height) = (800, 500);
        let picture = Arc::new(crate::picture::Picture {
            width: 2,
            height: 2,
            pixels: vec![0xff00_0000; 4],
            frames: Vec::new(),
        });
        let mut pixels = vec![0; width * height];
        let area = crate::draw::base::Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        let mut paint = |painter: &mut Painter, video| {
            let shot = ImageView {
                picture: &picture,
                zoom: crate::draw::base::Zoom {
                    scale: 1.0,
                    center: (1.0, 1.0),
                },
                frame: 0,
                video,
            };
            painter.begin();
            painter.image(
                &mut Canvas::new(&mut pixels, width, area),
                1.0,
                height,
                shot,
            );
        };
        let at =
            |painter: &Painter, point| painter.hits().at(point).map(|hit| (hit.target, hit.role));
        paint(&mut painter, false);
        let (_, places) = painter.zoom_places(1.0, (width, height));
        for (&button, place) in ZOOM_BUTTONS.iter().zip(&places) {
            let middle = (
                f64::from(place.left + place.width / 2.0),
                f64::from(place.top) + place.height as f64 / 2.0,
            );
            let hit = painter.hits().at(middle).expect("кнопка масштаба");
            assert_eq!((hit.target, hit.layer), (Target::Zoom(button), Layer::Over));
        }
        assert_eq!(
            at(&painter, (10.0, 10.0)),
            Some((Target::Picture, Role::Drag))
        );
        // Кнопка проигрывания - посередине кадра видео.
        paint(&mut painter, true);
        assert_eq!(
            at(&painter, (400.0, 250.0)).map(|hit| hit.0),
            Some(Target::Play)
        );
        assert_eq!(
            at(&painter, (10.0, 10.0)).map(|hit| hit.0),
            Some(Target::Picture)
        );
    }

    #[test]
    fn picture_is_drawn_at_its_zoom_around_the_center() {
        let mut painter = Painter::new();
        // 2x1: красный и полупрозрачный синий.
        let picture = crate::picture::Picture {
            width: 2,
            height: 1,
            pixels: vec![0xffff_0000, 0x8000_00ff],
            frames: Vec::new(),
        };
        let picture = Arc::new(picture);
        // Масштаб 100: в области 400x200 картинка 200x100 по центру, панель - внизу.
        let shot = ImageView {
            picture: &picture,
            zoom: Zoom {
                scale: 100.0,
                center: (1.0, 0.5),
            },
            frame: 0,
            video: false,
        };
        let mut pixels = vec![0; 400 * 200];
        let mut canvas = crate::draw::base::tests::whole(&mut pixels, 400);
        painter.image(&mut canvas, 1.0, 200, shot);
        let inset = painter.theme.inset;
        assert_eq!(pixels[100 * 400 + 150], 0xff0000);
        assert_eq!(pixels[100 * 400 + 250], blend(inset, 0x0000ff, 0x80));
        assert_eq!(pixels[100 * 400 + 20], inset);
        // Другая картинка с тем же видом рисуется заново.
        let green = Arc::new(crate::picture::Picture {
            width: 2,
            height: 1,
            pixels: vec![0xff00_ff00; 2],
            frames: Vec::new(),
        });
        let mut canvas = crate::draw::base::tests::whole(&mut pixels, 400);
        painter.image(
            &mut canvas,
            1.0,
            200,
            ImageView {
                picture: &green,
                ..shot
            },
        );
        assert_eq!(pixels[100 * 400 + 150], 0x00ff00);
        assert_eq!(fit_zoom((200, 100), (100, 100)), 0.5);
        assert_eq!(fit_zoom((20, 10), (100, 100)), 1.0);
    }
}
