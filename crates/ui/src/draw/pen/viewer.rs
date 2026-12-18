//! Вид вкладки не текста: полоса над ним, надпись посреди, картинка с панелью масштаба или
//! кнопкой проигрывания, архив с карточкой и таблицей; места их кнопок.

use std::sync::Arc;

use super::{Fill, Ghost, Pen, Solid, visible_rows};
use crate::{
    draw::{Area, Chip, Elevation, Face, Icon, Item, Size},
    paint::{
        ArchiveSheet, ImageView, Notice, PdfPages, PdfStrip, Rect, ViewBar, Zoom, ZoomButton,
        kit::BADGE,
        row_height,
        viewers::{
            archive::{self, BETWEEN, CARD_PAD, CELL_PAD, ICON_GAP, MARGIN, RADIUS, card_height},
            image::{
                DOCK, DOCK_BOTTOM, DOCK_BUTTON, DOCK_GAP, DOCK_PAD, FIT, MUTED, PERCENT, PLAY,
                RULE, ZOOM_BUTTONS,
            },
            viewer::{
                BADGE_GAP, BAR_GAP, BAR_LEFT, BAR_RIGHT, BUTTON, DETAIL_GAP, PILL_AT, VIEW_BAR,
            },
        },
    },
    text::{Phrase, Text, t},
};

/// Место вида под нажатием.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewSpot {
    /// Кнопка проигрывателя на кадре видео.
    Play,
    /// Кнопка проигрывателя в полосе над видом.
    Player,
    Zoom(ZoomButton),
    /// Сама картинка: начало протяжки.
    Picture,
    /// Кнопка распаковки архива.
    Unpack,
    /// Миниатюра страницы PDF.
    Thumb(usize),
}

impl Pen<'_> {
    /// Полоса над видом и сам вид в месте `area` от верха листа.
    pub fn view_parts(&self, area: Area) -> (Area, Area) {
        let height = self.look.scale.size(VIEW_BAR).min(area.height);
        let bar = Area { height, ..area };
        let pane = Area {
            top: area.top + height,
            height: area.height - height,
            ..area
        };

        (bar, pane)
    }

    /// Места кнопок полосы `bar` шириной `width`: справа налево от правого поля.
    pub fn bar_places(&self, width: usize, bar: &ViewBar) -> Vec<Rect> {
        let scale = self.look.scale;
        let height = scale.size(VIEW_BAR);
        let tall = scale.size(BUTTON);
        let top = (height as i32 - tall as i32) / 2;
        let mut right = width as f32 - self.ui(BAR_RIGHT);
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
                right -= self.ui(BAR_GAP);
                place
            })
            .collect();
        places.reverse();

        places
    }

    /// Полоса `bar` в месте `(width, height)`: черта снизу, кнопки; под указателем - кнопка
    /// `lit`.
    pub fn view_bar(&mut self, (width, height): (usize, usize), bar: &ViewBar, lit: Option<usize>) {
        let theme = &self.look.theme;
        let (background, hair, text, dim, muted) = (
            theme.background,
            theme.hair,
            theme.text,
            theme.dim,
            theme.muted,
        );
        let scale = self.look.scale;
        self.out.fill((0.0, width as f32), 0, height, background);
        let line = scale.size(1.0);
        self.out
            .fill((0.0, width as f32), (height - line) as i32, line, hair);
        let places = self.bar_places(width, bar);
        let gap = self.ui(BAR_GAP);
        let limit = places.first().map_or(width as f32, |place| place.left) - gap;
        let mut left = self.ui(BAR_LEFT);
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
            let ghost = Ghost {
                rect: *place,
                radius: 4.0,
                surface: background,
                lit: lit == Some(at),
                on: false,
                disabled: false,
            };
            self.labeled_button((sign, label, Face::Caption), ghost, text);
        }
    }

    /// Пилюля сведений `text` в левом верхнем углу вида.
    pub fn view_pill(&mut self, text: &str) {
        if !text.is_empty() {
            let scale = self.look.scale;
            let at = (self.ui(PILL_AT), scale.size(PILL_AT) as i32);
            let chip = Chip {
                face: Face::Small,
                text,
                hint: "",
            };
            chip.paint(self.out, self.look, self.fonts, at);
        }
    }

    /// Значок `icon` цвета `tint` посередине плашки с левым верхним углом `at`.
    fn icon_badge(&mut self, (left, top): (f32, i32), (icon, tint): (Icon, u32)) {
        let scale = self.look.scale;
        let badge = scale.size(BADGE);
        let edges = (left, left + badge as f32);
        let radius = self.ui(6.0);
        self.out
            .round(edges, (top, badge), radius, self.look.theme.hover);
        let x = left + (badge as f32 - scale.icon(Size::S20)) / 2.0;
        self.icon(icon, Size::S20, (x, top, badge), tint);
    }

    /// Надпись `notice` посреди места `(width, height)`: значок на плашке, заголовок и пояснение.
    pub fn notice(&mut self, (width, height): (usize, usize), notice: &Notice) {
        let (scale, theme) = (self.look.scale, &self.look.theme);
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
        let tint = if notice.error { error } else { dim };
        self.icon_badge((left, y), (notice.sign, tint));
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
impl Pen<'_> {
    /// Середина и радиус кнопки проигрывания в месте `room`.
    pub fn play_place(&self, room: (usize, usize)) -> ((f32, f32), f32) {
        let radius = (self.look.scale.size(PLAY) / 2) as f32;

        ((room.0 as f32 / 2.0, room.1 as f32 / 2.0), radius)
    }

    /// Панель масштаба в месте `room` и места её кнопок по порядку `ZOOM_BUTTONS`: внизу
    /// посередине.
    pub fn zoom_places(&self, (width, height): (usize, usize)) -> (Rect, [(ZoomButton, Rect); 4]) {
        let scale = self.look.scale;
        let dock = scale.size(DOCK);
        let button = scale.size(DOCK_BUTTON);
        let fit = self.labeled_width(Face::Caption, FIT);
        let gap = self.ui(DOCK_GAP);
        let widths = [button as f32, self.ui(PERCENT.0), button as f32, fit];
        let inner: f32 = widths.iter().sum::<f32>() + 2.0 * gap + self.ui(RULE);
        let total = inner + 2.0 * self.ui(DOCK_PAD);
        let top = height as i32 - (scale.size(DOCK_BOTTOM) + dock) as i32;
        let frame = Rect {
            left: ((width as f32 - total) / 2.0).round(),
            top,
            width: total,
            height: dock,
        };
        let mut left = frame.left + self.ui(DOCK_PAD);
        let places = [0, 1, 2, 3].map(|index| {
            let tall = match index {
                1 => scale.size(PERCENT.1),
                _ => button,
            };
            if index == 3 {
                left += self.ui(RULE) - gap;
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
    /// видео или панелью масштаба; под указателем - `lit`.
    pub fn image(&mut self, room: (usize, usize), shot: ImageView, lit: Option<ViewSpot>) {
        if !self.picture(room, shot) {
            return;
        }
        match shot.video {
            true => self.play_button(room, lit == Some(ViewSpot::Play)),
            false => self.zoom_dock(room, shot.zoom.scale, lit),
        }
    }

    /// SVG в предпросмотре в месте `room`: последняя удачная картинка `shot` с панелью масштаба;
    /// при ошибке разбора `error` картинка приглушена, поверх - надпись с местом ошибки.
    pub fn svg(
        &mut self,
        room: (usize, usize),
        (shot, error): (Option<ImageView>, Option<&str>),
        lit: Option<ViewSpot>,
    ) {
        let theme = self.look.theme;
        let (width, height) = room;
        self.out.fill((0.0, width as f32), 0, height, theme.inset);
        let drawn = shot.filter(|&shot| self.picture(room, shot));
        match (error, drawn) {
            (Some(error), _) => {
                self.out.push(Item::Veil {
                    edges: (0, width),
                    top: 0,
                    height,
                    color: theme.inset,
                    alpha: MUTED,
                });
                let notice = Notice {
                    sign: Icon::Image,
                    error: true,
                    title: t(Text::SvgNotParsed).into(),
                    detail: error.into(),
                };
                self.notice(room, &notice);
            }
            (None, Some(shot)) => self.zoom_dock(room, shot.zoom.scale, lit),
            (None, None) => {}
        }
        // Черта между текстом и предпросмотром.
        let hair = self.look.scale.ui.max(1.0);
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
        self.out.push(Item::Zoomed {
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
        let reach = 64.0 * f64::from(self.look.scale.ui);
        let (from, to) = (left.max(-reach), right.min(room.0 as f64 + reach));
        let (high, low) = (top.max(-reach), bottom.min(room.1 as f64 + reach));
        if from < to && high < low {
            self.out.push(Item::Shadow {
                edges: (from as f32, to as f32),
                top: high.round() as i32,
                height: (low - high).round() as usize,
                lift: Elevation::Sheet,
            });
        }
        let hair = self.look.theme.hair;
        let (l, r) = ((left - 1.0) as f32, (right + 1.0) as f32);
        self.out.fill((l, r), top as i32 - 1, 1, hair);
        self.out.fill((l, r), bottom.ceil() as i32, 1, hair);
        let tall = (bottom.ceil() - top.floor()).max(0.0) as usize;
        self.out.fill((l, l + 1.0), top as i32, tall, hair);
        self.out.fill((r - 1.0, r), top as i32, tall, hair);

        true
    }

    /// Панель масштаба с процентами `zoom` в месте `room`.
    fn zoom_dock(&mut self, room: (usize, usize), zoom: f32, lit: Option<ViewSpot>) {
        let theme = &self.look.theme;
        let (raised, dim, text) = (theme.raised, theme.dim, theme.text);
        let (frame, places) = self.zoom_places(room);
        self.float(frame, Elevation::Low);
        // Мельче и крупнее отключены на пределе масштаба.
        let ghost = |(button, rect), radius| Ghost {
            rect,
            radius,
            surface: raised,
            lit: lit == Some(ViewSpot::Zoom(button)),
            on: false,
            disabled: zoom_off(button, zoom),
        };
        let [minus, percent, plus, fit] = places;
        self.icon_button((Icon::Minus, dim), ghost(minus, 4.0));
        self.icon_button((Icon::Plus, dim), ghost(plus, 4.0));
        self.ghost(ghost(percent, 6.0), text);
        let percent = percent.1;
        let label = format!("{:.0}%", zoom * 100.0);
        let x = percent.left + (percent.width - self.width(Face::Mono, &label)) / 2.0;
        let y = self
            .look
            .scale
            .centered(Face::Mono, percent.top, percent.height);
        self.write(Face::Mono, &label, (x, y), text);
        let rule = fit.1.left - self.ui(RULE) / 2.0 - self.ui(DOCK_GAP) / 2.0;
        let hair = self.raised_hair();
        let line = self.look.scale.size(1.0) as f32;
        self.out
            .fill((rule, rule + line), frame.top, frame.height, hair);
        self.labeled_button((Icon::Fit, FIT, Face::Caption), ghost(fit, 4.0), text);
    }

    /// Кнопка проигрывания посреди места `room`: круг на поднятой поверхности и треугольник.
    fn play_button(&mut self, room: (usize, usize), lit: bool) {
        let ((x, y), radius) = self.play_place(room);
        let rect = Rect {
            left: x - radius,
            top: (y - radius) as i32,
            width: 2.0 * radius,
            height: (2.0 * radius) as usize,
        };
        self.float(rect, Elevation::Round);
        let theme = &self.look.theme;
        let (raised, text) = (theme.raised, theme.text);
        let ghost = Ghost {
            rect,
            radius: radius / self.look.scale.ui,
            surface: raised,
            lit,
            on: false,
            disabled: false,
        };
        self.ghost(ghost, text);
        let side = self.look.scale.icon(Size::S20);
        self.icon(
            Icon::Play,
            Size::S20,
            (x - side / 2.0, rect.top, rect.height),
            text,
        );
    }
}

/// Кнопка масштаба `button` отключена при масштабе `zoom`.
pub fn zoom_off(button: ZoomButton, zoom: f32) -> bool {
    match button {
        ZoomButton::Out => zoom <= Zoom::LEAST,
        ZoomButton::In => zoom >= Zoom::MOST,
        ZoomButton::Toggle | ZoomButton::Fit => false,
    }
}

/// Архив.
impl Pen<'_> {
    /// Кнопка распаковки с подписью `label` в месте шириной `width`: справа в карточке.
    pub fn unpack_place(&self, width: usize, label: &str) -> Rect {
        let scale = self.look.scale;
        let wide = self.solid_width(archive::BUTTON, (None, label, None));
        let right = width as f32 - self.ui(MARGIN + CARD_PAD);
        let tall = scale.size(archive::BUTTON);
        let card = card_height(scale.ui);

        Rect {
            left: right - wide,
            top: (scale.size(MARGIN) + (card - tall) / 2) as i32,
            width: wide,
            height: tall,
        }
    }

    /// Архив `sheet` во всё место `(width, height)`; кнопка распаковки под указателем - `lit`.
    pub fn archive(&mut self, (width, height): (usize, usize), sheet: ArchiveSheet, lit: bool) {
        let (scale, theme) = (self.look.scale, &self.look.theme);
        let (background, strong, hair) = (theme.background, theme.strong, theme.hair);
        let (dim, text, muted) = (theme.dim, theme.text, theme.muted);
        self.out.fill((0.0, width as f32), 0, height, background);
        let margin = self.ui(MARGIN);
        let (left, right) = (margin, width as f32 - margin);
        let ring = scale.size(1.0);
        let radius = self.ui(RADIUS);
        let card = card_height(scale.ui);
        let top = scale.size(MARGIN) as i32;
        let framed = |pen: &mut Pen, top: i32, tall: usize, color| {
            let ring = (radius, ring as f32);
            pen.ringed((left, right), (top, tall), ring, (color, background));
        };
        framed(self, top, card, strong);
        let badge = scale.size(BADGE);
        let x = left + self.ui(16.0);
        let badge_top = top + scale.size(CARD_PAD) as i32;
        self.icon_badge((x, badge_top), (Icon::Archive, dim));
        let x = x + badge as f32 + self.ui(12.0);
        let lines = scale.line(Face::Strong) + scale.size(2.0) + scale.line(Face::Small);
        let y = badge_top + (badge as i32 - lines as i32) / 2;
        self.write(Face::Strong, sheet.name, (x, y), text);
        let y = y + (scale.line(Face::Strong) + scale.size(2.0)) as i32;
        self.write(Face::Small, sheet.summary, (x, y), muted);
        let solid = Solid {
            rect: self.unpack_place(width, sheet.button),
            kind: Fill::Primary,
            surface: background,
            lit: lit && !sheet.busy,
            disabled: sheet.busy,
            focus: false,
            sign: None,
            label: sheet.button,
            key: None,
        };
        self.solid(solid);
        let table = top + (card + scale.size(BETWEEN)) as i32;
        let bottom = height as i32 - scale.size(MARGIN) as i32;
        if bottom <= table {
            return;
        }
        framed(self, table, (bottom - table) as usize, hair);
        let row = row_height(scale.ui);
        let pad = self.ui(CELL_PAD);
        let head = scale.centered(Face::Label, table, row);
        self.write(Face::Label, t(Text::Name), (left + pad, head), dim);
        let size_right = right - pad;
        let at = (size_right - self.width(Face::Label, t(Text::Size)), head);
        self.write(Face::Label, t(Text::Size), at, dim);
        let rule = table + row as i32;
        let edges = (left + ring as f32, right - ring as f32);
        self.out.fill(edges, rule, ring, hair);
        let from = (rule + ring as i32).max(0) as usize;
        let rows = (bottom as usize).saturating_sub(from + ring);
        let part = Area {
            left: left as usize + ring,
            top: from,
            width: (right - left) as usize,
            height: rows,
        };
        self.part(part, |pen| {
            if let Some(notice) = sheet.notice {
                return pen.notice((part.width, part.height), notice);
            }
            let pad = pad - ring as f32;
            let size_right = size_right - left - ring as f32;
            for (index, y) in visible_rows(sheet.top, row, rows, sheet.entries.len()) {
                let (path, shown) = &sheet.entries[index];
                let (folder, name) = match path.rfind('/') {
                    Some(at) => path.split_at(at + 1),
                    None => ("", path.as_str()),
                };
                let (sign, color) = pen.file_icon(name, dim);
                pen.icon(sign, Size::S16, (pad, y, row), color);
                let mut x = pad + scale.icon(Size::S16) + pen.ui(ICON_GAP);
                let text_top = scale.centered(Face::Body, y, row);
                x += pen.write(Face::Body, folder, (x, text_top), dim);
                pen.write(Face::Body, name, (x, text_top), text);
                let at = (
                    size_right - pen.width(Face::Small, shown),
                    scale.centered(Face::Small, y, row),
                );
                pen.write(Face::Small, shown, at, muted);
            }
        });
    }
}

/// PDF.
impl Pen<'_> {
    /// Страницы `pages` во всё место `(width, height)` на `inset` с чертой вокруг каждой.
    /// Страница без картинки нужной ширины - белый лист с номером, пока она рисуется.
    pub fn pdf(&mut self, (width, height): (usize, usize), pages: PdfPages) {
        let PdfPages {
            placed,
            drawn,
            left,
            width: wide,
            top,
        } = pages;
        let (scale, theme) = (self.look.scale, &self.look.theme);
        let (inset, hair_color) = (theme.inset, theme.hair);
        self.out.fill((0.0, width as f32), 0, height, inset);
        let top = top.round() as i64;
        let hair = scale.size(1.0);
        for (page, &(at, tall)) in placed.iter().enumerate() {
            let y = at as i64 - top;
            if y + tall as i64 <= 0 || y >= height as i64 {
                continue;
            }
            self.out.push(Item::Shadow {
                edges: (left as f32, (left + wide) as f32),
                top: y as i32,
                height: tall,
                lift: Elevation::Sheet,
            });
            let ring = left.saturating_sub(hair) as f32;
            let outer = (ring, (left + wide + hair) as f32);
            self.out
                .fill(outer, y as i32 - hair as i32, tall + 2 * hair, hair_color);
            let picture = drawn.get(&page).filter(|(drawn, _)| *drawn == wide);
            let Some((_, picture)) = picture else {
                let sheet = (left as f32, (left + wide) as f32);
                self.out.fill(sheet, y as i32, tall, 0xffffff);
                let label = Phrase::Page(page + 1).to_string();
                let x = left as f32 + (wide as f32 - self.width(Face::Small, &label)) / 2.0;
                let middle = scale.centered(Face::Small, y as i32, tall);
                self.write(Face::Small, &label, (x, middle), 0x808080);
                continue;
            };
            self.out.push(Item::Page {
                picture: Arc::clone(picture),
                rows: picture.height.min(tall),
                at: (left, y),
            });
        }
    }

    /// Места миниатюр полосы `strip`, которые видны в месте высотой `height` шириной `width`:
    /// страница и место с номером под ней.
    pub fn thumb_places(
        &self,
        (width, height): (usize, usize),
        strip: &PdfStrip,
    ) -> Vec<(usize, Rect)> {
        let scale = self.look.scale;
        let label = scale.line(Face::Small);
        let gap = scale.size(4.0);
        let top = strip.top.round() as i64;
        let left = strip.left as f32;
        (strip.placed.iter().enumerate())
            .filter_map(|(page, &(at, tall))| {
                let y = at as i64 - top;
                let hidden = y + (tall + gap + label) as i64 <= 0 || y >= height as i64;
                let place = Rect {
                    left,
                    top: y as i32,
                    width: width as f32 - left,
                    height: tall + gap + label,
                };
                (!hidden).then_some((page, place))
            })
            .collect()
    }

    /// Полоса миниатюр `strip` до правого края места `(width, height)` на фоне острова с чертой
    /// слева: у каждой миниатюры черта, у текущей страницы - кольцо 2 `accent`, под указателем
    /// (`lit`) - черта ярче; номер под миниатюрой.
    pub fn pdf_strip(
        &mut self,
        (width, height): (usize, usize),
        strip: PdfStrip,
        lit: Option<usize>,
    ) {
        let (scale, theme) = (self.look.scale, &self.look.theme);
        let (background, hair_color) = (theme.background, theme.hair);
        let (accent, dim, text) = (theme.accent, theme.dim, theme.text);
        let gap = scale.size(4.0);
        let places = self.thumb_places((width, height), &strip);
        let PdfStrip {
            placed,
            thumbs,
            left,
            width: wide,
            pad,
            current,
            ..
        } = strip;
        self.out
            .fill((left as f32, width as f32), 0, height, background);
        let hair = scale.size(1.0);
        self.out
            .fill((left as f32, (left + hair) as f32), 0, height, hair_color);
        let x = left + pad;
        for (page, place) in places {
            let (y, tall) = (i64::from(place.top), placed[page].1);
            let (ring, color) = match (page == current, lit == Some(page)) {
                (true, _) => (scale.size(2.0), accent),
                (false, true) => (hair, dim),
                _ => (hair, hair_color),
            };
            let edges = ((x - ring) as f32, (x + wide + ring) as f32);
            self.out
                .fill(edges, y as i32 - ring as i32, tall + 2 * ring, color);
            match thumbs.get(&page) {
                Some(picture) => self.out.push(Item::Page {
                    picture: Arc::clone(picture),
                    rows: picture.height.min(tall),
                    at: (x, y),
                }),
                None => self
                    .out
                    .fill((x as f32, (x + wide) as f32), y as i32, tall, 0xffffff),
            }
            let number = (page + 1).to_string();
            let middle = x as f32 + (wide as f32 - self.width(Face::Small, &number)) / 2.0;
            let color = if page == current { text } else { dim };
            let at = (middle, (y + (tall + gap) as i64) as i32);
            self.write(Face::Small, &number, at, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        draw::pen::tests::same_in,
        paint::{BarButton, Painter, Target},
        picture::Picture,
    };

    const SIZE: (usize, usize) = (600, 400);

    #[test]
    fn bar_and_notice_and_pill_are_drawn_as_by_the_painter() {
        let actions = [(BarButton::Player, Icon::External, "Открыть в плеере")];
        let bar = ViewBar {
            name: "clip.mp4",
            details: &["docs", "1.5 КБ"],
            aside: "стр. 1 из 3",
            actions: &actions,
        };
        for (lit, hover) in [
            (None, Target::Nothing),
            (Some(0), Target::Bar(BarButton::Player)),
        ] {
            same_in(
                SIZE,
                |painter, canvas, ui| {
                    painter.hover(hover);
                    let mut strip = canvas.part(0, 0, SIZE.0, crate::paint::size(VIEW_BAR, ui));
                    painter.view_bar(&mut strip, ui, &bar);
                },
                |pen| {
                    let (strip, _) = pen.view_parts(Area {
                        left: 0,
                        top: 0,
                        width: SIZE.0,
                        height: SIZE.1,
                    });
                    pen.part(strip, |pen| {
                        pen.view_bar((strip.width, strip.height), &bar, lit)
                    });
                },
            );
        }
        let notice = |detail: &str| Notice {
            sign: Icon::Film,
            error: !detail.is_empty(),
            title: "Кадр не получен".into(),
            detail: detail.into(),
        };
        for detail in ["", "ffprobe: не найден"] {
            let notice = notice(detail);
            same_in(
                SIZE,
                |painter, canvas, ui| {
                    painter.notice(canvas, ui, &notice);
                    painter.view_pill(canvas, ui, "4 × 2 · PNG · 75 Б");
                },
                |pen| {
                    pen.notice(SIZE, &notice);
                    pen.view_pill("4 × 2 · PNG · 75 Б");
                },
            );
        }
    }

    #[test]
    fn picture_with_its_dock_or_play_is_drawn_as_by_the_painter() {
        let picture = Arc::new(Picture {
            width: 4,
            height: 2,
            pixels: [0xffff_0000, 0x8000_00ff, 0xff00_ff00, 0x0000_0000].repeat(2),
            frames: Vec::new(),
        });
        let zooms = [
            (30.0, (2.0, 1.0)),
            (Zoom::LEAST, (2.0, 1.0)),
            (200.0, (0.5, 0.2)),
        ];
        let lits = [
            (None, Target::Nothing),
            (
                Some(ViewSpot::Zoom(ZoomButton::In)),
                Target::Zoom(ZoomButton::In),
            ),
            (
                Some(ViewSpot::Zoom(ZoomButton::Toggle)),
                Target::Zoom(ZoomButton::Toggle),
            ),
            (Some(ViewSpot::Play), Target::Play),
        ];
        for (scale, center) in zooms {
            for video in [false, true] {
                for (lit, hover) in lits {
                    let shot = ImageView {
                        picture: &picture,
                        zoom: Zoom { scale, center },
                        frame: 0,
                        video,
                    };
                    same_in(
                        SIZE,
                        |painter, canvas, ui| {
                            painter.hover(hover);
                            let height = canvas.area.height;
                            painter.image(canvas, ui, height, shot);
                        },
                        |pen| pen.image(SIZE, shot, lit),
                    );
                }
            }
        }
    }

    #[test]
    fn svg_with_its_dock_or_error_is_drawn_as_by_the_painter() {
        let picture = Arc::new(Picture {
            width: 4,
            height: 2,
            pixels: [0xffff_0000, 0x8000_00ff, 0xff00_ff00, 0x0000_0000].repeat(2),
            frames: Vec::new(),
        });
        let shot = ImageView {
            picture: &picture,
            zoom: Zoom {
                scale: 30.0,
                center: (2.0, 1.0),
            },
            frame: 0,
            video: false,
        };
        for (shot, error) in [
            (Some(shot), None),
            (Some(shot), Some("строка 2: нет >")),
            (None, Some("строка 1")),
        ] {
            same_in(
                SIZE,
                |painter, canvas, ui| painter.svg(canvas, ui, shot, error),
                |pen| pen.svg(SIZE, (shot, error), None),
            );
        }
    }

    #[test]
    fn archive_is_drawn_as_by_the_painter() {
        let entries = [
            ("src/a.txt".to_owned(), "5 Б".to_owned()),
            ("b.rs".to_owned(), "2.0 КБ".to_owned()),
        ];
        let reading = Notice {
            sign: Icon::Archive,
            error: false,
            title: "Читается содержимое".into(),
            detail: String::new(),
        };
        for (notice, busy, lit) in [
            (None, false, false),
            (None, false, true),
            (None, true, true),
            (Some(&reading), false, false),
        ] {
            let sheet = || ArchiveSheet {
                name: "a.zip",
                summary: "ZIP · 2 файла",
                button: "Распаковать в папку a/",
                busy,
                entries: &entries,
                top: 0.5,
                notice,
            };
            let hover = if lit { Target::Unpack } else { Target::Nothing };
            same_in(
                SIZE,
                |painter, canvas, ui| {
                    painter.hover(hover);
                    painter.archive(canvas, ui, sheet());
                },
                |pen| pen.archive(SIZE, sheet(), lit),
            );
        }
    }

    /// Страница 0xRRGGBB без прозрачности: полосы разного цвета.
    fn sheet(width: usize, height: usize) -> Arc<Picture> {
        let pixels = (0..width * height)
            .map(|at| [0x00ff_0000, 0x0000_ff00, 0x0000_00ff][at / width % 3])
            .collect();
        Arc::new(Picture {
            width,
            height,
            pixels,
            frames: Vec::new(),
        })
    }

    #[test]
    fn pdf_pages_and_strip_are_drawn_as_by_the_painter() {
        use std::collections::HashMap;
        let placed = [(16, 150), (182, 150), (348, 90)];
        let drawn: HashMap<_, _> = [(0, (200, sheet(200, 150))), (1, (120, sheet(120, 90)))].into();
        let thumbs_placed = [(30, 60), (130, 60), (230, 40)];
        let thumbs: HashMap<_, _> = [(1, sheet(40, 60))].into();
        for top in [0.0, 40.4, 300.0] {
            let pages = || PdfPages {
                placed: &placed,
                drawn: &drawn,
                left: 120,
                width: 200,
                top,
            };
            for (lit, hover) in [
                (None, Target::Nothing),
                (Some(0), Target::Thumb(0)),
                (Some(1), Target::Thumb(1)),
            ] {
                let strip = || PdfStrip {
                    placed: &thumbs_placed,
                    thumbs: &thumbs,
                    left: 440,
                    width: 40,
                    pad: 60,
                    top: top / 4.0,
                    current: 1,
                };
                same_in(
                    SIZE,
                    |painter, canvas, ui| {
                        painter.hover(hover);
                        painter.pdf(canvas, ui, pages());
                        painter.pdf_strip(canvas, ui, strip());
                    },
                    |pen| {
                        pen.pdf(SIZE, pages());
                        pen.pdf_strip(SIZE, strip(), lit);
                    },
                );
            }
        }
    }

    #[test]
    fn thumbs_are_where_the_painter_hits() {
        use std::collections::HashMap;
        let thumbs_placed = [(30, 60), (130, 60), (230, 40), (500, 40)];
        let thumbs = HashMap::new();
        let strip = || PdfStrip {
            placed: &thumbs_placed,
            thumbs: &thumbs,
            left: 440,
            width: 40,
            pad: 60,
            top: 20.0,
            current: 0,
        };
        for ui in [1.0, 1.5, 2.0] {
            let mut painter = Painter::new();
            let (mut out, fonts) = (crate::draw::Display::default(), crate::draw::Fonts::new());
            let look = crate::draw::Look {
                scale: crate::draw::Scale { ui, code: 1.0 },
                ..crate::draw::USUAL.clone()
            };
            let pen = Pen {
                out: &mut out,
                look: &look,
                fonts: &fonts,
            };
            let places = pen.thumb_places(SIZE, &strip());
            assert_eq!(places.iter().map(|it| it.0).collect::<Vec<_>>(), [0, 1, 2]);
            let mut pixels = vec![0; SIZE.0 * SIZE.1];
            let mut canvas = crate::paint::tests::whole(&mut pixels, SIZE.0);
            painter.pdf_strip(&mut canvas, ui, strip());
            for (page, place) in places {
                for (x, y) in [
                    (place.left + 1.0, place.top + 1),
                    (
                        place.left + place.width - 1.0,
                        place.top + place.height as i32 - 1,
                    ),
                ] {
                    let hit = painter
                        .hits()
                        .at((f64::from(x), f64::from(y)))
                        .map(|hit| hit.target);
                    assert_eq!(hit, Some(Target::Thumb(page)), "масштаб {ui}");
                }
            }
        }
    }

    #[test]
    fn places_are_where_the_painter_hits() {
        let mut painter = Painter::new();
        let (mut out, fonts) = (crate::draw::Display::default(), crate::draw::Fonts::new());
        let look = &crate::draw::USUAL;
        let pen = Pen {
            out: &mut out,
            look,
            fonts: &fonts,
        };
        let (frame, places) = pen.zoom_places(SIZE);
        let mut pixels = vec![0; SIZE.0 * SIZE.1];
        let picture = Arc::new(Picture {
            width: 2,
            height: 2,
            pixels: vec![0xff00_0000; 4],
            frames: Vec::new(),
        });
        let shot = ImageView {
            picture: &picture,
            zoom: Zoom {
                scale: 1.0,
                center: (1.0, 1.0),
            },
            frame: 0,
            video: false,
        };
        let mut canvas = crate::paint::tests::whole(&mut pixels, SIZE.0);
        painter.image(&mut canvas, 1.0, SIZE.1, shot);
        assert!(frame.width > 0.0);
        for (button, place) in places {
            let middle = (
                f64::from(place.left + place.width / 2.0),
                f64::from(place.top) + place.height as f64 / 2.0,
            );
            let hit = painter.hits().at(middle).map(|hit| hit.target);
            assert_eq!(hit, Some(Target::Zoom(button)));
        }
        let label = "Распаковать в папку a/";
        let place = pen.unpack_place(SIZE.0, label);
        assert_eq!(place.top, 16 + (60 - 28) / 2);
        let ((x, y), radius) = pen.play_place(SIZE);
        assert_eq!(((x, y), radius), ((300.0, 200.0), 32.0));
    }
}
