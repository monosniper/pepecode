//! Просмотр вкладки не с текстом: полоса с именем и кнопками, надпись посередине, картинка с
//! панелью масштаба или кнопкой проигрывания и места этих кнопок. Архив и PDF - в подмодулях.

pub(crate) mod image;

use std::sync::Arc;

use super::{
    GhostButton, Painter, Run,
    button::{narrowed, narrowed_heights},
};
use crate::{
    draw::{
        Align, Face, Fit, FloatingShape, Icon, Item, PixelRect, Rect, Size, TooltipLabel,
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
pub(crate) mod lfs;
pub(crate) mod pdf;

/// Что в просмотре под нажатием.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewerSpot {
    /// Кнопка проигрывания на кадре видео.
    Play,
    /// Кнопка проигрывателя в полосе над просмотром.
    Player,
    Zoom(ZoomButton),
    /// Сама картинка: за неё можно тянуть.
    Picture,
    /// Кнопка распаковки архива.
    Unpack,
    /// Миниатюра страницы PDF.
    Thumb(usize),
    /// Ссылка вкладки-страницы.
    MarkdownLink,
    /// Кнопка заглушки файла LFS.
    Lfs(lfs::LfsButton),
}

impl Painter<'_> {
    /// Делит место `rect` от верха страницы панели на полосу и сам просмотр под ней.
    pub fn viewer_parts(&self, rect: PixelRect) -> (PixelRect, PixelRect) {
        let height = self.style.scale.size(VIEW_BAR).min(rect.height);
        let bar = PixelRect { height, ..rect };
        let viewer = PixelRect {
            top: rect.top + height,
            height: rect.height - height,
            ..rect
        };

        (bar, viewer)
    }

    /// Места кнопок полосы `bar` шириной `width`. Они расставляются справа налево, от правого поля.
    pub fn bar_button_rects(&self, width: usize, bar: &ViewerBar) -> Vec<Rect> {
        let scale = self.style.scale;
        let height = scale.size(VIEW_BAR);
        let button_height = scale.size(BUTTON);
        let top = (height as i32 - button_height as i32) / 2;
        let mut right = width as f32 - self.scaled(BAR_RIGHT);
        let widths =
            (bar.actions.iter()).map(|(.., label)| self.labeled_width(Face::Caption, label));
        // В узкой полосе кнопки занимают не больше половины: остальное - имени.
        let widths = narrowed(widths.collect(), width as f32 / 2.0);
        let mut rects: Vec<_> = (widths.into_iter().rev())
            .map(|button_width| {
                right -= button_width;
                let rect = Rect {
                    left: right,
                    top,
                    width: button_width,
                    height: button_height,
                };
                right -= self.scaled(BAR_GAP);
                rect
            })
            .collect();
        rects.reverse();

        rects
    }

    /// Рисует полосу `bar` размера `(width, height)`: имя, сведения, кнопки и черту снизу;
    /// `hovered` - номер кнопки под указателем.
    pub fn view_bar(
        &mut self,
        (width, height): (usize, usize),
        bar: &ViewerBar,
        hovered: Option<usize>,
    ) {
        let theme = &self.style.theme;
        let (background, border_color, text, dim, muted) = (
            theme.background,
            theme.hair,
            theme.text,
            theme.dim,
            theme.muted,
        );
        let scale = self.style.scale;
        self.out.fill((0.0, width as f32), 0, height, background);
        let border = scale.size(1.0);
        self.out.fill(
            (0.0, width as f32),
            height.saturating_sub(border) as i32,
            border,
            border_color,
        );
        let button_rects = self.bar_button_rects(width, bar);
        let gap = self.scaled(BAR_GAP);
        let text_right = button_rects.first().map_or(width as f32, |rect| rect.left) - gap;
        let mut left = self.scaled(BAR_LEFT);
        let row_of = |edges| (edges, 0, height);
        let name = (Face::Strong, bar.name);
        left += self.write_row(name, row_of((left, text_right)), Fit::CutEnd, text);
        for detail in bar.details.iter().filter(|detail| !detail.is_empty()) {
            let dot_width = self.width(Face::Caption, "·");
            let detail_width = self.width(Face::Small, detail);
            if left + 2.0 * gap + dot_width + detail_width > text_right {
                break;
            }
            left += gap;
            let dot_row = row_of((left, text_right));
            left += self.write_row((Face::Caption, "·"), dot_row, Fit::CutEnd, dim);
            left += gap;
            let detail_row = row_of((left, text_right));
            left += self.write_row((Face::Small, detail), detail_row, Fit::CutEnd, muted);
        }
        if !bar.aside.is_empty() {
            let note_left = text_right - self.width(Face::Small, bar.aside);
            if note_left > left + gap {
                let note_row = row_of((note_left, text_right));
                self.write_row((Face::Small, bar.aside), note_row, Fit::CutEnd, dim);
            }
        }
        for (index, (rect, &(_, icon, label))) in button_rects.iter().zip(bar.actions).enumerate() {
            let ghost = GhostButton {
                rect: *rect,
                radius: 4.0,
                surface: background,
                hovered: hovered == Some(index),
                is_on: false,
                disabled: false,
            };
            self.labeled_button((icon, label, Face::Caption), ghost, text);
        }
    }

    /// Рисует плашку сведений `text` в левом верхнем углу просмотра шириной `width`.
    pub fn view_pill(&mut self, text: &str, width: usize) {
        if !text.is_empty() {
            let scale = self.style.scale;
            let at = (self.scaled(PILL_MARGIN), scale.size(PILL_MARGIN) as i32);
            let label = TooltipLabel {
                face: Face::Small,
                text,
                hint: "",
            };
            label.paint(self.out, (self.style, self.fonts), at, width);
        }
    }

    /// Рисует значок `icon` цвета `color` посередине фона с левым верхним углом (`left`, `top`).
    fn icon_badge(&mut self, (left, top): (f32, i32), (icon, color): (Icon, u32)) {
        let scale = self.style.scale;
        let badge_side = scale.size(BADGE);
        let edges = (left, left + badge_side as f32);
        let radius = self.scaled(6.0);
        self.out
            .round(edges, (top, badge_side), radius, self.style.theme.hover);
        let icon_left = left + (badge_side as f32 - scale.icon(Size::S20)) / 2.0;
        self.icon(icon, Size::S20, (icon_left, top, badge_side), color);
    }

    /// Рисует надпись `notice` посередине места `(width, height)`: значок на фоне, заголовок и
    /// пояснение, перенесённое по ширине места.
    pub fn notice(&mut self, (width, height): (usize, usize), notice: &Notice) {
        let (scale, theme) = (self.style.scale, &self.style.theme);
        let (error_color, dim, text, muted) = (theme.error, theme.dim, theme.text, theme.muted);
        let width = width as f32;
        let badge_side = scale.size(BADGE);
        let max_width = (width - 2.0 * self.scaled(NOTICE_PAD)).max(0.0);
        let runs: [Run; 2] = [
            (Face::Title, &notice.title),
            (Face::Caption, &notice.detail),
        ];
        let text_labels = |max_heights: [usize; 2]| {
            [0, 1].map(|index| {
                let frame = Rect {
                    left: (width - max_width) / 2.0,
                    top: 0,
                    width: max_width,
                    height: max_heights[index],
                };
                let (face, text) = runs[index];

                (self.fonts).label(face, text, frame, Fit::Wrap, scale)
            })
        };
        let has_detail = !notice.detail.is_empty();
        let detail_gap = if has_detail {
            scale.size(DETAIL_GAP)
        } else {
            0
        };
        let badge_room = badge_side + scale.size(BADGE_GAP);
        // В низком месте значок уступает заголовку, а длинные тексты кончаются многоточием.
        let has_badge = badge_room + detail_gap + 2 * scale.line(Face::Title) <= height;
        let badge_room = if has_badge { badge_room } else { 0 };
        let mut heights = text_labels([usize::MAX; 2]).map(|label| label.height());
        if !has_detail {
            heights[1] = 0;
        }
        let heights = narrowed_heights(heights, height.saturating_sub(badge_room + detail_gap));
        let labels = text_labels(heights).map(|label| label.in_own_height().aligned(Align::Center));
        let heights = [
            labels[0].height(),
            if has_detail { labels[1].height() } else { 0 },
        ];
        let total_height = badge_room + heights[0] + detail_gap + heights[1];
        let mut next_top = (height as i32 - total_height as i32) / 2;
        if has_badge {
            let left = (width - badge_side as f32) / 2.0;
            let icon_color = if notice.is_error { error_color } else { dim };
            self.icon_badge((left, next_top), (notice.icon, icon_color));
            next_top += badge_room as i32;
        }
        for ((label, height), color) in labels.into_iter().zip(heights).zip([text, muted]) {
            if height > 0 {
                let left = (width - label.width()) / 2.0;
                self.out.text(&label.moved_to((left, next_top)), color);
            }
            next_top += (height + detail_gap) as i32;
        }
    }
}

impl Painter<'_> {
    /// Центр и радиус кнопки проигрывания в месте размера `size`.
    pub fn play_button_circle(&self, size: (usize, usize)) -> ((f32, f32), f32) {
        let radius = (self.style.scale.size(PLAY) / 2) as f32;

        ((size.0 as f32 / 2.0, size.1 as f32 / 2.0), radius)
    }

    /// Место панели масштаба, которая стоит внизу посередине места `(width, height)`, и места её
    /// кнопок в порядке `ZOOM_BUTTONS`.
    pub fn zoom_button_rects(
        &self,
        (width, height): (usize, usize),
    ) -> (Rect, [(ZoomButton, Rect); 4]) {
        let scale = self.style.scale;
        let bar_height = scale.size(ZOOM_BAR_HEIGHT);
        let button_side = scale.size(ZOOM_BAR_BUTTON);
        let fit_width = self.labeled_width(Face::Caption, t(FIT));
        let gap = self.scaled(ZOOM_BAR_GAP);
        let widths = [
            button_side as f32,
            self.scaled(PERCENT.0),
            button_side as f32,
            fit_width,
        ];
        let content_width: f32 = widths.iter().sum::<f32>() + 2.0 * gap + self.scaled(RULE);
        let bar_width = content_width + 2.0 * self.scaled(ZOOM_BAR_PAD);
        let top = height as i32 - (scale.size(ZOOM_BAR_BOTTOM) + bar_height) as i32;
        let bar_rect = Rect {
            left: ((width as f32 - bar_width) / 2.0).round(),
            top,
            width: bar_width,
            height: bar_height,
        };
        let mut left = bar_rect.left + self.scaled(ZOOM_BAR_PAD);
        let button_rects = [0, 1, 2, 3].map(|index| {
            let button_height = match index {
                1 => scale.size(PERCENT.1),
                _ => button_side,
            };
            if index == 3 {
                left += self.scaled(RULE) - gap;
            }
            let rect = Rect {
                left,
                top: top + (bar_height as i32 - button_height as i32) / 2,
                width: widths[index],
                height: button_height,
            };
            left += widths[index] + gap;
            (ZOOM_BUTTONS[index], rect)
        });

        (bar_rect, button_rects)
    }

    /// Рисует картинку `image` в месте размера `size`: с тенью и линией вокруг, у кадра видео - с
    /// кнопкой проигрывания, у остальных - с панелью масштаба. `hovered` - что под указателем.
    pub fn image(&mut self, size: (usize, usize), image: ImageView, hovered: Option<ViewerSpot>) {
        if !self.paint_picture(size, image) {
            return;
        }
        match image.video {
            true => self.play_button(size, hovered == Some(ViewerSpot::Play)),
            false => self.draw_zoom_bar(size, image.zoom.scale, hovered),
        }
    }

    /// Рисует в предпросмотре размера `size` последнюю удачную картинку SVG `image` с панелью
    /// масштаба. Если SVG не разобран (`error`), картинка приглушена, а поверх неё - надпись с
    /// местом ошибки.
    pub fn svg(
        &mut self,
        size: (usize, usize),
        (image, error): (Option<ImageView>, Option<&str>),
        hovered: Option<ViewerSpot>,
    ) {
        let theme = self.style.theme;
        let (width, height) = size;
        self.out.fill((0.0, width as f32), 0, height, theme.inset);
        let painted = image.filter(|&image| self.paint_picture(size, image));
        match (error, painted) {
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
                self.notice(size, &notice);
            }
            (None, Some(image)) => self.draw_zoom_bar(size, image.zoom.scale, hovered),
            (None, None) => {}
        }
        // Черта между текстом и предпросмотром.
        let border = self.style.scale.ui.max(1.0);
        self.out.fill((0.0, border), 0, height, theme.hair);
    }

    /// Рисует картинку с тенью и линией вокруг. Возвращает `false`, если рисовать нечего или негде.
    fn paint_picture(&mut self, area_size: (usize, usize), image: ImageView) -> bool {
        let picture = image.picture;
        let size = (picture.width, picture.height);
        if area_size.0 == 0 || area_size.1 == 0 || size.0 == 0 || size.1 == 0 {
            return false;
        }
        let zoom = image.zoom;
        self.out.push(Item::ZoomedPicture {
            picture: Arc::clone(picture),
            zoom,
            frame: image.frame,
            room: area_size,
        });
        let scale = f64::from(zoom.scale);
        let left = area_size.0 as f64 / 2.0 - zoom.center.0 * scale;
        let top = area_size.1 as f64 / 2.0 - zoom.center.1 * scale;
        let (right, bottom) = (left + size.0 as f64 * scale, top + size.1 as f64 * scale);
        // Тень считается от видимой части картинки с запасом за краями места.
        let margin = 64.0 * f64::from(self.style.scale.ui);
        let (shadow_left, shadow_right) =
            (left.max(-margin), right.min(area_size.0 as f64 + margin));
        let (shadow_top, shadow_bottom) =
            (top.max(-margin), bottom.min(area_size.1 as f64 + margin));
        if shadow_left < shadow_right && shadow_top < shadow_bottom {
            self.out.push(Item::Shadow {
                edges: (shadow_left as f32, shadow_right as f32),
                top: shadow_top.round() as i32,
                height: (shadow_bottom - shadow_top).round() as usize,
                shape: FloatingShape::Page,
            });
        }
        let border_color = self.style.theme.hair;
        let (border_left, border_right) = ((left - 1.0) as f32, (right + 1.0) as f32);
        self.out
            .fill((border_left, border_right), top as i32 - 1, 1, border_color);
        self.out.fill(
            (border_left, border_right),
            bottom.ceil() as i32,
            1,
            border_color,
        );
        let border_height = (bottom.ceil() - top.floor()).max(0.0) as usize;
        self.out.fill(
            (border_left, border_left + 1.0),
            top as i32,
            border_height,
            border_color,
        );
        self.out.fill(
            (border_right - 1.0, border_right),
            top as i32,
            border_height,
            border_color,
        );

        true
    }

    /// Рисует панель масштаба с процентами `zoom` в месте размера `size`.
    fn draw_zoom_bar(&mut self, size: (usize, usize), zoom: f32, hovered: Option<ViewerSpot>) {
        let theme = &self.style.theme;
        let (raised, dim, text) = (theme.raised, theme.dim, theme.text);
        let (bar_rect, button_rects) = self.zoom_button_rects(size);
        self.float(bar_rect, FloatingShape::Popup);
        // Кнопки "мельче" и "крупнее" отключены на пределах масштаба.
        let ghost_button = |(button, rect), radius| GhostButton {
            rect,
            radius,
            surface: raised,
            hovered: hovered == Some(ViewerSpot::Zoom(button)),
            is_on: false,
            disabled: is_zoom_disabled(button, zoom),
        };
        let [minus, percent, plus, fit] = button_rects;
        self.icon_button((Icon::Minus, dim), ghost_button(minus, 4.0));
        self.icon_button((Icon::Plus, dim), ghost_button(plus, 4.0));
        self.ghost(ghost_button(percent, 6.0), text);
        let percent_rect = percent.1;
        let label = format!("{:.0}%", zoom * 100.0);
        let percent_row = (
            (percent_rect.left, percent_rect.right()),
            percent_rect.top,
            percent_rect.height,
        );
        self.write_centered((Face::Mono, &label), percent_row, text);
        let divider_left = fit.1.left - self.scaled(RULE) / 2.0 - self.scaled(ZOOM_BAR_GAP) / 2.0;
        let border_color = self.raised_hair();
        let border = self.style.scale.size(1.0) as f32;
        self.out.fill(
            (divider_left, divider_left + border),
            bar_rect.top,
            bar_rect.height,
            border_color,
        );
        self.labeled_button(
            (Icon::Fit, t(FIT), Face::Caption),
            ghost_button(fit, 4.0),
            text,
        );
    }

    /// Рисует кнопку проигрывания посередине места размера `size`: круг с тенью и треугольник.
    fn play_button(&mut self, size: (usize, usize), is_hovered: bool) {
        let ((center_x, center_y), radius) = self.play_button_circle(size);
        let rect = Rect {
            left: center_x - radius,
            top: (center_y - radius) as i32,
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
            hovered: is_hovered,
            is_on: false,
            disabled: false,
        };
        self.ghost(ghost, text);
        let icon_side = self.style.scale.icon(Size::S20);
        self.icon(
            Icon::Play,
            Size::S20,
            (center_x - icon_side / 2.0, rect.top, rect.height),
            text,
        );
    }
}

/// Отключена ли кнопка масштаба `button` при масштабе `zoom`.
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
/// Отступ плашки сведений от угла просмотра.
pub(crate) const PILL_MARGIN: f32 = 12.0;
/// Промежутки надписи посередине просмотра: до заголовка и до пояснения.
pub(crate) const BADGE_GAP: f32 = 12.0;
pub(crate) const DETAIL_GAP: f32 = 4.0;
/// Наименьшее поле по бокам надписи.
pub(crate) const NOTICE_PAD: f32 = 12.0;

/// Полоса над просмотром: имя файла, сведения через точку, подпись справа и кнопки со значком и
/// подписью.
pub struct ViewerBar<'a> {
    pub name: &'a str,
    pub details: &'a [&'a str],
    pub aside: &'a str,
    pub actions: &'a [(BarButton, Icon, &'a str)],
}

/// Надпись посередине просмотра: значок, ошибка ли это, заголовок и пояснение.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub icon: Icon,
    pub is_error: bool,
    pub title: String,
    pub detail: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, DrawnText, Fonts};

    /// Рисует `draw` и передаёт надписи в `check`.
    fn with_texts(draw: impl FnOnce(&mut Painter), check: impl FnOnce(Vec<DrawnText>)) {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        draw(&mut Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        });
        check(out.texts());
    }

    #[test]
    fn long_name_stops_before_the_buttons() {
        let bar = ViewerBar {
            name: &"имя".repeat(40),
            details: &["10 КБ"],
            aside: "подпись",
            actions: &[(BarButton::Player, Icon::Play, "Открыть")],
        };
        with_texts(
            |painter| painter.view_bar((300, 36), &bar, None),
            |texts| {
                let button = texts.iter().find(|it| it.text == "Открыть").unwrap();
                assert!(texts[0].text.ends_with('…'));
                assert!(texts[0].left + texts[0].width < button.left);
            },
        );
    }

    /// В полосе любой ширины сведения и подпись справа не заходят на имя, друг на друга и на кнопку.
    #[test]
    fn bar_texts_do_not_overlap_at_any_width() {
        let bar = ViewerBar {
            name: "картинка.png",
            details: &["640 x 480", "10 КБ"],
            aside: "подпись",
            actions: &[(BarButton::Player, Icon::Play, "Открыть")],
        };
        let mut counts = Vec::new();
        for width in (100..600).step_by(10) {
            with_texts(
                |painter| painter.view_bar((width, 36), &bar, None),
                |texts| {
                    let right = |text: &DrawnText| text.left + text.width;
                    for text in &texts {
                        let is_inside = text.left >= 0.0 && text.left + text.width <= width as f32;
                        assert!(is_inside, "{width}: {}", text.text);
                    }
                    for pair in texts.windows(2) {
                        assert!(right(&pair[0]) <= pair[1].left, "{width}: {}", pair[1].text);
                    }
                    counts.push(texts.len());
                },
            );
        }
        assert_eq!(counts.first(), Some(&2), "в узкой - имя и кнопка");
        assert_eq!(counts.last(), Some(&7), "в широкой - всё");
    }

    #[test]
    fn long_explanation_of_a_notice_is_wrapped() {
        let detail = "очень длинная ошибка разбора ".repeat(10);
        let notice = |detail: &str| Notice {
            icon: Icon::Image,
            is_error: true,
            title: "SVG не разобран".into(),
            detail: detail.into(),
        };
        with_texts(
            |painter| painter.notice((300, 400), &notice(&detail)),
            |texts| {
                let lines: Vec<&str> = texts[1..].iter().map(|it| it.text).collect();
                assert!(lines.len() > 1);
                assert_eq!(lines.join(" "), detail.trim_end());
                assert!(
                    texts
                        .iter()
                        .all(|it| it.left >= 0.0 && it.left + it.width <= 300.0)
                );
                let line_height = DEFAULT_STYLE.scale.line(Face::Body) as i32;
                let is_inside = |it: &DrawnText| it.top >= 0 && it.top + line_height <= 400;
                assert!(texts.iter().all(is_inside));
            },
        );
        with_texts(
            |painter| painter.notice((300, 400), &notice(&"x".repeat(200))),
            |texts| {
                let rows: Vec<&str> = texts[1..].iter().map(|it| it.text).collect();
                assert_eq!(rows.concat(), "x".repeat(200), "длинное слово режется");
            },
        );
    }
}
