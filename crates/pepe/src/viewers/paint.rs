//! Рисование вида и места его кнопок: полоса над видом, картинка с панелью масштаба или кнопкой
//! проигрывания, надписи, страницы PDF с миниатюрами, архив.

use std::{path::Path, time::Instant};

use pepe_lib::{
    infra::util::{folder, name, size},
    viewers::{
        kind::{ContentKind, format_of},
        zoom::zoom_in,
    },
};
use pepe_ui::{
    draw::{
        self, DrawList, Icon, UiStyle,
        buttons::BarButton,
        parts::{ArchiveView, ImageView, Notice, Painter, ViewerBar, ViewerSpot, is_zoom_disabled},
    },
    text::{CountNoun, Phrase, UiText, t},
};

use super::{
    ArchiveTab, PictureTab, TabContent, ViewerTab, pdf::frame_in, unreadable, view::viewer_area,
};
use crate::{
    exec::{
        ViewReader,
        input::{CursorIcon, HitInfo, HitSpot},
        view::{Point, Project, Rect},
    },
    panes::view::{PaneRects, ShownFiles},
    texts::view::Text,
    widget::with_measuring_pen,
};

/// Полоса над видом и сам вид места текста `rect`: полоса встаёт на отступ страницы
/// панели над текстом.
pub(super) fn parts(rect: Rect, views: &ViewReader) -> (draw::PixelRect, draw::PixelRect) {
    let area = rect.area();
    let panes = views.read::<PaneRects>(&());
    let sheet = panes.and_then(|panes| {
        panes.pages().find(|sheet| {
            let across = sheet.left <= area.left && area.left < sheet.left + sheet.width;
            across && sheet.top <= area.top && area.top <= sheet.top + sheet.height
        })
    });
    let top = sheet.map_or(area.top, |sheet| sheet.top);
    let whole = draw::PixelRect {
        top,
        height: area.top + area.height - top,
        ..area
    };

    with_measuring_pen(views.style(), views.fonts(), |painter| {
        painter.viewer_parts(whole)
    })
}

/// Место вида файла `path` под полосой; нет места - вид не на экране.
pub(super) fn pane(path: &Path, views: &ViewReader) -> Option<Rect> {
    let place = views.place(&viewer_area(path.to_owned()))?;
    let rect = Some(place.1.rect).filter(|rect| !rect.is_empty())?;

    Some(Rect::from(parts(rect, views).1)).filter(|rect| !rect.is_empty())
}

/// Подписи полосы над видом.
struct ViewerHeader {
    name: String,
    details: Vec<String>,
    aside: String,
    actions: Vec<(BarButton, Icon, &'static str)>,
}

impl ViewerHeader {
    /// Имя, папка, у PDF - число страниц, объём и текущая страница, у видео - кнопка плеера.
    fn new(path: &Path, sheet: &ViewerTab, views: &ViewReader) -> ViewerHeader {
        let root = views.read::<Project>(&()).cloned().unwrap_or_default();
        let actions = match sheet.is_playable(path) {
            true => vec![(BarButton::Player, Icon::External, t(UiText::OpenInPlayer))],
            false => Vec::new(),
        };
        let mut details = vec![folder(path, &root)];
        let mut aside = String::new();
        if let TabContent::Pdf(Some(book)) = &sheet.content {
            let count = book.pages.len();
            details.push(Phrase::Count(CountNoun::Pages, count).to_string());
            details.extend(bytes(path, views).map(size));
            aside = Phrase::PageOf {
                page: book.current + 1,
                pages: count,
            }
            .to_string();
        }

        ViewerHeader {
            name: name(path),
            details,
            aside,
            actions,
        }
    }

    fn paint(&self, rect: draw::PixelRect, hovered: bool, painter: &mut Painter) {
        let details: Vec<&str> = self.details.iter().map(String::as_str).collect();
        let bar = ViewerBar {
            name: &self.name,
            details: &details,
            aside: &self.aside,
            actions: &self.actions,
        };
        let hovered_spot = hovered.then_some(0);
        painter.part(rect, |painter| {
            painter.view_bar((rect.width, rect.height), &bar, hovered_spot)
        });
    }

    /// Кнопка полосы под точкой `at` от угла полосы.
    fn button_at(&self, width: usize, at: (f64, f64), painter: &Painter) -> Option<usize> {
        let details: Vec<&str> = Vec::new();
        let bar = ViewerBar {
            name: &self.name,
            details: &details,
            aside: "",
            actions: &self.actions,
        };
        let places = painter.bar_button_rects(width, &bar);

        places.iter().position(|place| place.contains(at))
    }
}

impl ViewerTab {
    /// Видео открывает программа системы.
    pub(super) fn is_playable(&self, path: &Path) -> bool {
        matches!(&self.content, TabContent::Picture(shot) if shot.video.is_some())
            || ContentKind::of(path) == ContentKind::Video
    }
}

/// Размер файла `path` по отметке диска.
fn bytes(path: &Path, views: &ViewReader) -> Option<u64> {
    views
        .read::<Text>(&path.to_owned())?
        .disk
        .map(|(_, bytes)| bytes)
}

/// Сведения о картинке или кадре видео: размер, формат, кадры, объём.
fn info_text(path: &Path, shot: &PictureTab, bytes: Option<u64>) -> String {
    let picture = &shot.picture;
    let mut facts = vec![format!("{} × {}", picture.width, picture.height)];
    match &shot.video {
        Some(info) => facts.push(info.clone()),
        None => facts.push(format_of(path)),
    }
    let frames = picture.frames.len();
    if frames > 1 {
        facts.push(Phrase::Count(CountNoun::Frames, frames).to_string());
    }
    facts.extend(bytes.map(size));
    facts.retain(|fact| !fact.is_empty());

    facts.join(" · ")
}

/// Надпись посреди вида файла `path`: ход и отказы.
fn note(path: &Path, shows: &TabContent) -> Option<Notice> {
    let notice = |is_error, title: UiText, detail: &str| Notice {
        icon: Icon::Film,
        is_error,
        title: t(title).into(),
        detail: detail.into(),
    };

    match shows {
        TabContent::Frame(None) => Some(notice(false, UiText::GettingFrame, "")),
        TabContent::Frame(Some(error)) => Some(notice(true, UiText::FrameFailed, error)),
        TabContent::Broken(error) => Some(notice(true, unreadable(path), error)),
        _ => None,
    }
}

impl ArchiveTab {
    /// Сведения об архиве объёмом `bytes`: формат, объём, число файлов, размер после распаковки.
    fn summary(&self, bytes: Option<u64>) -> String {
        let mut facts = vec![self.format.name().to_owned()];
        facts.extend(bytes.map(size));
        if let Some(Ok(listing)) = &self.listing {
            facts.push(Phrase::Count(CountNoun::Files, listing.count).to_string());
            facts.push(Phrase::AfterUnpack(&size(listing.size)).to_string());
        }

        facts.join(" · ")
    }

    /// Надпись на месте таблицы: список читается или не прочитан.
    fn notice(&self) -> Option<Notice> {
        let (is_error, title, detail) = match &self.listing {
            None => (false, t(UiText::ReadingContents), ""),
            Some(Err(error)) => (true, t(UiText::ArchiveUnreadable), error.as_str()),
            Some(Ok(_)) => return None,
        };

        Some(Notice {
            icon: Icon::Archive,
            is_error,
            title: title.into(),
            detail: detail.into(),
        })
    }
}

impl PictureTab {
    /// Картинка в месте `room` в кадре `frame`.
    fn view(&self, room: (usize, usize), frame: usize) -> ImageView<'_> {
        ImageView {
            picture: &self.picture,
            zoom: zoom_in(&self.picture, self.zoom, room),
            frame,
            video: self.video.is_some(),
        }
    }
}

/// Вид файла `path` показан в активной панели: только у него идёт анимация.
pub(super) fn active(path: &Path, views: &ViewReader) -> bool {
    let shown = views.read::<ShownFiles>(&());

    shown
        .and_then(|shown| shown.active())
        .is_some_and(|it| it.as_path() == path)
}

impl ViewerTab {
    /// Вид в месте текста `rect`: полоса и под ней картинка, надпись или архив.
    pub(super) fn paint(
        &self,
        path: &Path,
        (rect, now): (Rect, Instant),
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let (bar, area) = parts(rect, views);
        let active = active(path, views);
        let hovered = match views.hovered_spot(&viewer_area(path.to_owned())) {
            Some(HitSpot::Viewer(spot)) if active => Some(spot),
            _ => None,
        };
        let painter = &mut Painter {
            out,
            style,
            fonts: views.fonts(),
        };
        ViewerHeader::new(path, self, views).paint(
            bar,
            hovered == Some(ViewerSpot::Player),
            painter,
        );
        let (room, bytes) = ((area.width, area.height), bytes(path, views));
        painter.part(area, |painter| {
            let background = painter.style.theme.background;
            painter
                .out
                .fill((0.0, area.width as f32), 0, area.height, background);
            match &self.content {
                TabContent::Picture(shot) => {
                    let frame = match active {
                        true => shot.frame(now).map_or(0, |(frame, _)| frame),
                        false => 0,
                    };
                    painter.image(room, shot.view(room, frame), hovered);
                    painter.view_pill(&info_text(path, shot, bytes));
                }
                TabContent::Archive(packed) => {
                    let name = name(path);
                    let (summary, button) = (packed.summary(bytes), packed.button());
                    let notice = packed.notice();
                    let entries = match &packed.listing {
                        Some(Ok(listing)) => &listing.entries[..],
                        _ => &[],
                    };
                    let sheet = ArchiveView {
                        name: &name,
                        summary: &summary,
                        button: &button,
                        busy: packed.unpacking,
                        entries,
                        top: packed.list_scroll.drawn_top(now),
                        notice: notice.as_ref(),
                    };
                    painter.archive(room, sheet, hovered == Some(ViewerSpot::Unpack));
                }
                TabContent::Pdf(Some(book)) => {
                    let thumb = match hovered {
                        Some(ViewerSpot::Thumb(page)) => Some(page),
                        _ => None,
                    };
                    let frame = frame_in(area.into(), views);
                    book.paint((room, frame), (now, thumb), painter);
                }
                shows => {
                    if let Some(notice) = note(path, shows) {
                        painter.notice(room, &notice);
                    }
                }
            }
        });
    }

    /// Что под точкой `at` вида в месте текста `rect` в `now`: кнопки полосы, проигрывания,
    /// масштаба, распаковки, миниатюры PDF, сама картинка.
    pub(super) fn under(
        &self,
        path: &Path,
        (rect, at, now): (Rect, Point, Instant),
        views: &ViewReader,
    ) -> HitInfo {
        // Кнопки другой панели не нажимаются и не подсвечиваются.
        if !active(path, views) {
            return HitInfo::default();
        }
        let (bar, area) = parts(rect, views);
        let inside = |within: draw::PixelRect| {
            let (x, y) = (at.x - within.left as f64, at.y - within.top as f64);
            Rect::from(within).contains(at).then_some((x, y))
        };
        let spot = with_measuring_pen(views.style(), views.fonts(), |painter| {
            if let Some(at) = inside(bar) {
                let button = ViewerHeader::new(path, self, views).button_at(bar.width, at, painter);
                return button.map(|_| (ViewerSpot::Player, false));
            }
            let at = inside(area)?;
            let room = (area.width, area.height);
            match &self.content {
                TabContent::Picture(shot) if shot.video.is_some() => {
                    let ((x, y), radius) = painter.play_button_circle(room);
                    let play = pepe_ui::draw::Rect {
                        left: x - radius,
                        top: (y - radius) as i32,
                        width: 2.0 * radius,
                        height: (2.0 * radius) as usize,
                    };
                    Some(match play.contains(at) {
                        true => (ViewerSpot::Play, false),
                        false => (ViewerSpot::Picture, false),
                    })
                }
                TabContent::Picture(shot) => {
                    let zoom = shot.view(room, 0).zoom.scale;
                    let (_, places) = painter.zoom_button_rects(room);
                    let button = places.into_iter().find(|(_, place)| place.contains(at));
                    Some(match button {
                        Some((button, _)) => {
                            (ViewerSpot::Zoom(button), is_zoom_disabled(button, zoom))
                        }
                        None => (ViewerSpot::Picture, false),
                    })
                }
                TabContent::Archive(packed) => {
                    let place = painter.unpack_button_rect(area.width, &packed.button());
                    place
                        .contains(at)
                        .then_some((ViewerSpot::Unpack, packed.unpacking))
                }
                TabContent::Pdf(Some(book)) => {
                    let frame = frame_in(area.into(), views);
                    let page = book.thumb_at((room, frame), (at, now), painter);
                    page.map(|page| (ViewerSpot::Thumb(page), false))
                }
                _ => None,
            }
        });
        let (hit_spot, cursor_icon) = match spot {
            None | Some((_, true)) => (HitSpot::Unnamed, CursorIcon::Default),
            Some((ViewerSpot::Picture, _)) => {
                (HitSpot::Viewer(ViewerSpot::Picture), CursorIcon::Grab)
            }
            Some((spot, _)) => (HitSpot::Viewer(spot), CursorIcon::Pointer),
        };

        let deaf_under_menu = matches!(spot, Some((ViewerSpot::Play | ViewerSpot::Player, _)));

        HitInfo {
            spot: hit_spot,
            cursor_icon,
            click_only_closes_menu: deaf_under_menu,
            ..HitInfo::default()
        }
    }
}
