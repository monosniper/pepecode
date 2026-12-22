//! Вид вкладки не текста: полоса над ним, надпись посреди, картинка с панелью масштаба или
//! кнопкой проигрывания; места их кнопок. Архив и PDF - в подмодулях.

pub(crate) mod image;

use std::sync::Arc;

use super::{GhostButton, Painter};
use crate::{
    draw::{
        Face, FloatingShape, Icon, Item, PixelRect, Rect, Size, TooltipLabel,
        buttons::{BarButton, ZoomButton},
        icons::BADGE,
        parts::viewer::image::{
            FIT, ImageView, MUTED, PERCENT, PLAY, RULE, ZOOM_BAR_BOTTOM, ZOOM_BAR_BUTTON,
            ZOOM_BAR_GAP, ZOOM_BAR_HEIGHT, ZOOM_BAR_PAD, ZOOM_BUTTONS, ZoomState,
        },
    },
    text::{UiText, t},
};

pub(crate) mod archive;
pub(crate) mod pdf;

/// Место вида под нажатием.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewerSpot {
    /// Кнопка проигрывателя на кадре видео.
    Play,
    /// Кнопка проигрывателя в полосе над видом.
    Player,
    Zoom(ZoomButton),
    /// Сама картинка: начало перетаскивания.
    Picture,
    /// Кнопка распаковки архива.
    Unpack,
    /// Миниатюра страницы PDF.
    Thumb(usize),
}

impl Painter<'_> {
    /// Полоса над видом и сам вид в месте `rect` от верха страницы панели.
    pub fn viewer_parts(&self, rect: PixelRect) -> (PixelRect, PixelRect) {
        let height = self.style.scale.size(VIEW_BAR).min(rect.height);
        let bar = PixelRect { height, ..rect };
        let pane = PixelRect {
            top: rect.top + height,
            height: rect.height - height,
            ..rect
        };

        (bar, pane)
    }

    /// Места кнопок полосы `bar` шириной `width`: справа налево от правого поля.
    pub fn bar_button_rects(&self, width: usize, bar: &ViewerBar) -> Vec<Rect> {
        let scale = self.style.scale;
        let height = scale.size(VIEW_BAR);
        let tall = scale.size(BUTTON);
        let top = (height as i32 - tall as i32) / 2;
        let mut right = width as f32 - self.scaled(BAR_RIGHT);
        let mut places: Vec<_> = (bar.actions.iter().rev())
            .map(|&(_, _, label)| {
                let wide = self.labeled_width(Face::Caption, label);
                right -= wide;
                let place = Rect {
                    left: right,
                    top,
                    width: wide,
                    height: tall,
                };
                right -= self.scaled(BAR_GAP);
                place
            })
            .collect();
        places.reverse();

        places
    }

    /// Полоса `bar` в месте `(width, height)`: черта снизу, кнопки; под указателем - кнопка
    /// `hovered`.
    pub fn view_bar(
        &mut self,
        (width, height): (usize, usize),
        bar: &ViewerBar,
        hovered: Option<usize>,
    ) {
        let theme = &self.style.theme;
        let (background, hair, text, dim, muted) = (
            theme.background,
            theme.hair,
            theme.text,
            theme.dim,
            theme.muted,
        );
        let scale = self.style.scale;
        self.out.fill((0.0, width as f32), 0, height, background);
        let line = scale.size(1.0);
        self.out
            .fill((0.0, width as f32), (height - line) as i32, line, hair);
        let places = self.bar_button_rects(width, bar);
        let gap = self.scaled(BAR_GAP);
        let limit = places.first().map_or(width as f32, |place| place.left) - gap;
        let mut left = self.scaled(BAR_LEFT);
        let top = |face: Face| scale.centered(face, 0, height);
        left += self.write(Face::Strong, bar.name, (left, top(Face::Strong)), text);
        for fact in bar.details.iter().filter(|fact| !fact.is_empty()) {
            let dot = self.width(Face::Caption, "·");
            let wide = self.width(Face::Small, fact);
            if left + 2.0 * gap + dot + wide > limit {
                break;
            }
            left += gap;
            left += self.write(Face::Caption, "·", (left, top(Face::Caption)), dim);
            left += gap;
            left += self.write(Face::Small, fact, (left, top(Face::Small)), muted);
        }
        if !bar.aside.is_empty() {
            let x = limit - self.width(Face::Small, bar.aside);
            if x > left + gap {
                self.write(Face::Small, bar.aside, (x, top(Face::Small)), dim);
            }
        }
        for (at, (place, &(_, sign, label))) in places.iter().zip(bar.actions).enumerate() {
            let ghost = GhostButton {
                rect: *place,
                radius: 4.0,
                surface: background,
                hovered: hovered == Some(at),
                is_on: false,
                disabled: false,
            };
            self.labeled_button((sign, label, Face::Caption), ghost, text);
        }
    }

    /// Пилюля сведений `text` в левом верхнем углу вида.
    pub fn view_pill(&mut self, text: &str) {
        if !text.is_empty() {
            let scale = self.style.scale;
            let at = (self.scaled(PILL_MARGIN), scale.size(PILL_MARGIN) as i32);
            let chip = TooltipLabel {
                face: Face::Small,
                text,
                hint: "",
            };
            chip.paint(self.out, self.style, self.fonts, at);
        }
    }

    /// Значок `icon` цвета `tint` посередине фона под ним с левым верхним углом `at`.
    fn icon_badge(&mut self, (left, top): (f32, i32), (icon, tint): (Icon, u32)) {
        let scale = self.style.scale;
        let badge = scale.size(BADGE);
        let edges = (left, left + badge as f32);
        let radius = self.scaled(6.0);
        self.out
            .round(edges, (top, badge), radius, self.style.theme.hover);
        let x = left + (badge as f32 - scale.icon(Size::S20)) / 2.0;
        self.icon(icon, Size::S20, (x, top, badge), tint);
    }

    /// Надпись `notice` посреди места `(width, height)`: значок на фоне, заголовок и пояснение.
    pub fn notice(&mut self, (width, height): (usize, usize), notice: &Notice) {
        let (scale, theme) = (self.style.scale, &self.style.theme);
        let (error, dim, text, muted) = (theme.error, theme.dim, theme.text, theme.muted);
        let width = width as f32;
        let badge = scale.size(BADGE);
        let title = scale.line(Face::Title);
        let tall = badge
            + scale.size(BADGE_GAP)
            + title
            + match notice.detail.is_empty() {
                true => 0,
                false => scale.size(DETAIL_GAP) + scale.line(Face::Caption),
            };
        let mut y = (height as i32 - tall as i32) / 2;
        let left = (width - badge as f32) / 2.0;
        let tint = if notice.is_error { error } else { dim };
        self.icon_badge((left, y), (notice.icon, tint));
        y += (badge + scale.size(BADGE_GAP)) as i32;
        let x = ((width - self.width(Face::Title, &notice.title)) / 2.0).max(0.0);
        self.write(Face::Title, &notice.title, (x, y), text);
        if !notice.detail.is_empty() {
            y += (title + scale.size(DETAIL_GAP)) as i32;
            let x = ((width - self.width(Face::Caption, &notice.detail)) / 2.0).max(0.0);
            self.write(Face::Caption, &notice.detail, (x, y), muted);
        }
    }
}

/// Картинка.
impl Painter<'_> {
    /// Середина и радиус кнопки проигрывания в месте `room`.
    pub fn play_button_circle(&self, room: (usize, usize)) -> ((f32, f32), f32) {
        let radius = (self.style.scale.size(PLAY) / 2) as f32;

        ((room.0 as f32 / 2.0, room.1 as f32 / 2.0), radius)
    }

    /// Панель масштаба в месте `room` и места её кнопок по порядку `ZOOM_BUTTONS`: внизу
    /// посередине.
    pub fn zoom_button_rects(
        &self,
        (width, height): (usize, usize),
    ) -> (Rect, [(ZoomButton, Rect); 4]) {
        let scale = self.style.scale;
        let dock = scale.size(ZOOM_BAR_HEIGHT);
        let button = scale.size(ZOOM_BAR_BUTTON);
        let fit = self.labeled_width(Face::Caption, FIT);
        let gap = self.scaled(ZOOM_BAR_GAP);
        let widths = [button as f32, self.scaled(PERCENT.0), button as f32, fit];
        let inner: f32 = widths.iter().sum::<f32>() + 2.0 * gap + self.scaled(RULE);
        let total = inner + 2.0 * self.scaled(ZOOM_BAR_PAD);
        let top = height as i32 - (scale.size(ZOOM_BAR_BOTTOM) + dock) as i32;
        let frame = Rect {
            left: ((width as f32 - total) / 2.0).round(),
            top,
            width: total,
            height: dock,
        };
        let mut left = frame.left + self.scaled(ZOOM_BAR_PAD);
        let places = [0, 1, 2, 3].map(|index| {
            let tall = match index {
                1 => scale.size(PERCENT.1),
                _ => button,
            };
            if index == 3 {
                left += self.scaled(RULE) - gap;
            }
            let place = Rect {
                left,
                top: top + (dock as i32 - tall as i32) / 2,
                width: widths[index],
                height: tall,
            };
            left += widths[index] + gap;
            (ZOOM_BUTTONS[index], place)
        });

        (frame, places)
    }

    /// Картинка по `shot` в месте `room` с тенью и чертой вокруг, кнопкой проигрывания у кадра
    /// видео или панелью масштаба; под указателем - `hovered`.
    pub fn image(&mut self, room: (usize, usize), shot: ImageView, hovered: Option<ViewerSpot>) {
        if !self.picture(room, shot) {
            return;
        }
        match shot.video {
            true => self.play_button(room, hovered == Some(ViewerSpot::Play)),
            false => self.draw_zoom_bar(room, shot.zoom.scale, hovered),
        }
    }

    /// SVG в предпросмотре в месте `room`: последняя удачная картинка `shot` с панелью масштаба;
    /// при ошибке разбора `error` картинка приглушена, поверх - надпись с местом ошибки.
    pub fn svg(
        &mut self,
        room: (usize, usize),
        (shot, error): (Option<ImageView>, Option<&str>),
        hovered: Option<ViewerSpot>,
    ) {
        let theme = self.style.theme;
        let (width, height) = room;
        self.out.fill((0.0, width as f32), 0, height, theme.inset);
        let drawn = shot.filter(|&shot| self.picture(room, shot));
        match (error, drawn) {
            (Some(error), _) => {
                self.out.push(Item::FillAlpha {
                    edges: (0, width),
                    top: 0,
                    height,
                    color: theme.inset,
                    alpha: MUTED,
                });
                let notice = Notice {
                    icon: Icon::Image,
                    is_error: true,
                    title: t(UiText::SvgNotParsed).into(),
                    detail: error.into(),
                };
                self.notice(room, &notice);
            }
            (None, Some(shot)) => self.draw_zoom_bar(room, shot.zoom.scale, hovered),
            (None, None) => {}
        }
        // Черта между текстом и предпросмотром.
        let hair = self.style.scale.ui.max(1.0);
        self.out.fill((0.0, hair), 0, height, theme.hair);
    }

    /// Картинка с тенью и чертой; `false` - рисовать некуда или нечего.
    fn picture(&mut self, room: (usize, usize), shot: ImageView) -> bool {
        let picture = shot.picture;
        let size = (picture.width, picture.height);
        if room.0 == 0 || room.1 == 0 || size.0 == 0 || size.1 == 0 {
            return false;
        }
        let zoom = shot.zoom;
        self.out.push(Item::ZoomedPicture {
            picture: Arc::clone(picture),
            zoom,
            frame: shot.frame,
            room,
        });
        let scale_of = f64::from(zoom.scale);
        let left = room.0 as f64 / 2.0 - zoom.center.0 * scale_of;
        let top = room.1 as f64 / 2.0 - zoom.center.1 * scale_of;
        let (right, bottom) = (
            left + size.0 as f64 * scale_of,
            top + size.1 as f64 * scale_of,
        );
        // Тень - от видимой части картинки с запасом за край места.
        let reach = 64.0 * f64::from(self.style.scale.ui);
        let (from, to) = (left.max(-reach), right.min(room.0 as f64 + reach));
        let (high, low) = (top.max(-reach), bottom.min(room.1 as f64 + reach));
        if from < to && high < low {
            self.out.push(Item::Shadow {
                edges: (from as f32, to as f32),
                top: high.round() as i32,
                height: (low - high).round() as usize,
                shape: FloatingShape::Page,
            });
        }
        let hair = self.style.theme.hair;
        let (l, r) = ((left - 1.0) as f32, (right + 1.0) as f32);
        self.out.fill((l, r), top as i32 - 1, 1, hair);
        self.out.fill((l, r), bottom.ceil() as i32, 1, hair);
        let tall = (bottom.ceil() - top.floor()).max(0.0) as usize;
        self.out.fill((l, l + 1.0), top as i32, tall, hair);
        self.out.fill((r - 1.0, r), top as i32, tall, hair);

        true
    }

    /// Панель масштаба с процентами `zoom` в месте `room`.
    fn draw_zoom_bar(&mut self, room: (usize, usize), zoom: f32, hovered: Option<ViewerSpot>) {
        let theme = &self.style.theme;
        let (raised, dim, text) = (theme.raised, theme.dim, theme.text);
        let (frame, places) = self.zoom_button_rects(room);
        self.float(frame, FloatingShape::Popup);
        // Мельче и крупнее отключены на пределе масштаба.
        let ghost = |(button, rect), radius| GhostButton {
            rect,
            radius,
            surface: raised,
            hovered: hovered == Some(ViewerSpot::Zoom(button)),
            is_on: false,
            disabled: is_zoom_disabled(button, zoom),
        };
        let [minus, percent, plus, fit] = places;
        self.icon_button((Icon::Minus, dim), ghost(minus, 4.0));
        self.icon_button((Icon::Plus, dim), ghost(plus, 4.0));
        self.ghost(ghost(percent, 6.0), text);
        let percent = percent.1;
        let label = format!("{:.0}%", zoom * 100.0);
        let x = percent.left + (percent.width - self.width(Face::Mono, &label)) / 2.0;
        let y = self
            .style
            .scale
            .centered(Face::Mono, percent.top, percent.height);
        self.write(Face::Mono, &label, (x, y), text);
        let rule = fit.1.left - self.scaled(RULE) / 2.0 - self.scaled(ZOOM_BAR_GAP) / 2.0;
        let hair = self.raised_hair();
        let line = self.style.scale.size(1.0) as f32;
        self.out
            .fill((rule, rule + line), frame.top, frame.height, hair);
        self.labeled_button((Icon::Fit, FIT, Face::Caption), ghost(fit, 4.0), text);
    }

    /// Кнопка проигрывания посреди места `room`: круг с тенью и треугольник.
    fn play_button(&mut self, room: (usize, usize), hovered: bool) {
        let ((x, y), radius) = self.play_button_circle(room);
        let rect = Rect {
            left: x - radius,
            top: (y - radius) as i32,
            width: 2.0 * radius,
            height: (2.0 * radius) as usize,
        };
        self.float(rect, FloatingShape::Circle);
        let theme = &self.style.theme;
        let (raised, text) = (theme.raised, theme.text);
        let ghost = GhostButton {
            rect,
            radius: radius / self.style.scale.ui,
            surface: raised,
            hovered,
            is_on: false,
            disabled: false,
        };
        self.ghost(ghost, text);
        let side = self.style.scale.icon(Size::S20);
        self.icon(
            Icon::Play,
            Size::S20,
            (x - side / 2.0, rect.top, rect.height),
            text,
        );
    }
}

/// Кнопка масштаба `button` отключена при масштабе `zoom`.
pub fn is_zoom_disabled(button: ZoomButton, zoom: f32) -> bool {
    match button {
        ZoomButton::Out => zoom <= ZoomState::MIN,
        ZoomButton::In => zoom >= ZoomState::MAX,
        ZoomButton::Toggle | ZoomButton::Fit => false,
    }
}

/// Высота полосы над просмотром (`size-head`).
pub(crate) const VIEW_BAR: f32 = 36.0;
/// Поля полосы слева и справа, промежуток между её пунктами.
pub(crate) const BAR_LEFT: f32 = 12.0;
pub(crate) const BAR_RIGHT: f32 = 6.0;
pub(crate) const BAR_GAP: f32 = 4.0;
/// Высота кнопки полосы (`pc-btn-sm`).
pub(crate) const BUTTON: f32 = 24.0;
/// Пилюля сведений: отступ от угла просмотра.
pub(crate) const PILL_MARGIN: f32 = 12.0;
/// Надпись посреди просмотра: промежутки до заголовка и до пояснения.
pub(crate) const BADGE_GAP: f32 = 12.0;
pub(crate) const DETAIL_GAP: f32 = 4.0;

/// Полоса над просмотром: имя файла, сведения через точку, подпись справа и кнопки
/// (значок и подпись).
pub struct ViewerBar<'a> {
    pub name: &'a str,
    pub details: &'a [&'a str],
    pub aside: &'a str,
    pub actions: &'a [(BarButton, Icon, &'a str)],
}

/// Надпись посреди просмотра: значок, ошибка ли это, заголовок и пояснение.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub icon: Icon,
    pub is_error: bool,
    pub title: String,
    pub detail: String,
}
