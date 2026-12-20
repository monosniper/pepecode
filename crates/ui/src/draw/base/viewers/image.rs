//! Картинка во вкладке и SVG в предпросмотре справа: масштаб, сдвиг, панель масштаба внизу
//! посередине и кнопка проигрывания над кадром видео.

use std::sync::{Arc, Weak};

use crate::draw::base::kit::{ZoomButton, blend};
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
