//! Рисование вида и места его кнопок: полоса над видом, картинка с панелью масштаба или кнопкой
//! проигрывания, надписи, страницы PDF с миниатюрами, архив.

use std::{path::Path, time::Instant};

use pepe_lib::{
    infra::util::{folder, name, size},
    viewers::{
        kind::{ViewKind, format_of},
        zoom::zoom_in,
    },
};
use pepe_ui::{
    draw::{
        self, DrawList, Icon, UiStyle,
        hits::BarButton,
        pen::{ArchiveView, ImageView, Notice, Pen, ViewBar, ViewSpot, zoom_off},
    },
    text::{CountNoun, Phrase, UiText, t},
};

use super::{
    ArchiveTab, PictureTab, TabContent, ViewerTab, pdf::frame_in, unreadable, view::view_area,
};
use crate::{
    exec::{
        ViewReader,
        input::{Cursor, HitInfo, InputSource},
        view::{Point, Project, Rect},
    },
    panes::view::{PaneRects, ShownFiles},
    texts::view::Text,
    widget::with_measuring_pen,
};

/// Полоса над видом и сам вид места текста `rect`: полоса встаёт на отступ страницы
/// панели над текстом.
pub(super) fn parts(rect: Rect, seen: &ViewReader) -> (draw::Area, draw::Area) {
    let area = rect.area();
    let islands = seen.read::<PaneRects>(&());
    let sheet = islands.and_then(|islands| {
        islands.pages().find(|sheet| {
            let across = sheet.left <= area.left && area.left < sheet.left + sheet.width;
            across && sheet.top <= area.top && area.top <= sheet.top + sheet.height
        })
    });
    let top = sheet.map_or(area.top, |sheet| sheet.top);
    let whole = draw::Area {
        top,
        height: area.top + area.height - top,
        ..area
    };

    with_measuring_pen(seen.look(), seen.fonts(), |pen| pen.view_parts(whole))
}

/// Место вида файла `path` под полосой; нет места - вид не на экране.
pub(super) fn pane(path: &Path, seen: &ViewReader) -> Option<Rect> {
    let place = seen.place(&view_area(path.to_owned()))?;
    let rect = Some(place.1.rect).filter(|rect| !rect.is_empty())?;

    Some(Rect::from(parts(rect, seen).1)).filter(|rect| !rect.is_empty())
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
    fn new(path: &Path, sheet: &ViewerTab, seen: &ViewReader) -> ViewerHeader {
        let root = seen.read::<Project>(&()).cloned().unwrap_or_default();
        let actions = match sheet.is_playable(path) {
            true => vec![(BarButton::Player, Icon::External, t(UiText::OpenInPlayer))],
            false => Vec::new(),
        };
        let mut details = vec![folder(path, &root)];
        let mut aside = String::new();
        if let TabContent::Pdf(Some(book)) = &sheet.content {
            let count = book.pages.len();
            details.push(Phrase::Count(CountNoun::Pages, count).to_string());
            details.extend(bytes(path, seen).map(size));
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

    fn paint(&self, area: draw::Area, lit: bool, pen: &mut Pen) {
        let details: Vec<&str> = self.details.iter().map(String::as_str).collect();
        let bar = ViewBar {
            name: &self.name,
            details: &details,
            aside: &self.aside,
            actions: &self.actions,
        };
        let lit = lit.then_some(0);
        pen.part(area, |pen| {
            pen.view_bar((area.width, area.height), &bar, lit)
        });
    }

    /// Кнопка полосы под точкой `at` от угла полосы.
    fn button_at(&self, width: usize, at: (f64, f64), pen: &Pen) -> Option<usize> {
        let details: Vec<&str> = Vec::new();
        let bar = ViewBar {
            name: &self.name,
            details: &details,
            aside: "",
            actions: &self.actions,
        };
        let places = pen.bar_places(width, &bar);

        places.iter().position(|place| place.contains(at))
    }
}

impl ViewerTab {
    /// Видео открывает программа системы.
    pub(super) fn is_playable(&self, path: &Path) -> bool {
        matches!(&self.content, TabContent::Picture(shot) if shot.video.is_some())
            || ViewKind::of(path) == ViewKind::Video
    }
}

/// Размер файла `path` по отметке диска.
fn bytes(path: &Path, seen: &ViewReader) -> Option<u64> {
    seen.read::<Text>(&path.to_owned())?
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
    let notice = |error, title: UiText, detail: &str| Notice {
        sign: Icon::Film,
        error,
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
        let (error, title, detail) = match &self.listing {
            None => (false, t(UiText::ReadingContents), ""),
            Some(Err(error)) => (true, t(UiText::ArchiveUnreadable), error.as_str()),
            Some(Ok(_)) => return None,
        };

        Some(Notice {
            sign: Icon::Archive,
            error,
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
pub(super) fn active(path: &Path, seen: &ViewReader) -> bool {
    let shown = seen.read::<ShownFiles>(&());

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
        (look, seen): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let (bar, area) = parts(rect, seen);
        let active = active(path, seen);
        let lit = match seen.hovered_source(&view_area(path.to_owned())) {
            Some(InputSource::Viewer(spot)) if active => Some(spot),
            _ => None,
        };
        let pen = &mut Pen {
            out,
            look,
            fonts: seen.fonts(),
        };
        ViewerHeader::new(path, self, seen).paint(bar, lit == Some(ViewSpot::Player), pen);
        let (room, bytes) = ((area.width, area.height), bytes(path, seen));
        pen.part(area, |pen| {
            let background = pen.look.theme.background;
            pen.out
                .fill((0.0, area.width as f32), 0, area.height, background);
            match &self.content {
                TabContent::Picture(shot) => {
                    let frame = match active {
                        true => shot.frame(now).map_or(0, |(frame, _)| frame),
                        false => 0,
                    };
                    pen.image(room, shot.view(room, frame), lit);
                    pen.view_pill(&info_text(path, shot, bytes));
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
                        top: packed.sight.drawn_top(now),
                        notice: notice.as_ref(),
                    };
                    pen.archive(room, sheet, lit == Some(ViewSpot::Unpack));
                }
                TabContent::Pdf(Some(book)) => {
                    let thumb = match lit {
                        Some(ViewSpot::Thumb(page)) => Some(page),
                        _ => None,
                    };
                    let frame = frame_in(area.into(), seen);
                    book.paint((room, frame), (now, thumb), pen);
                }
                shows => {
                    if let Some(notice) = note(path, shows) {
                        pen.notice(room, &notice);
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
        seen: &ViewReader,
    ) -> HitInfo {
        // Кнопки другой панели не нажимаются и не подсвечиваются.
        if !active(path, seen) {
            return HitInfo::default();
        }
        let (bar, area) = parts(rect, seen);
        let inside = |area: draw::Area| {
            let (x, y) = (at.x - area.left as f64, at.y - area.top as f64);
            Rect::from(area).contains(at).then_some((x, y))
        };
        let spot = with_measuring_pen(seen.look(), seen.fonts(), |pen| {
            if let Some(at) = inside(bar) {
                let button = ViewerHeader::new(path, self, seen).button_at(bar.width, at, pen);
                return button.map(|_| (ViewSpot::Player, false));
            }
            let at = inside(area)?;
            let room = (area.width, area.height);
            match &self.content {
                TabContent::Picture(shot) if shot.video.is_some() => {
                    let ((x, y), radius) = pen.play_place(room);
                    let play = pepe_ui::draw::Rect {
                        left: x - radius,
                        top: (y - radius) as i32,
                        width: 2.0 * radius,
                        height: (2.0 * radius) as usize,
                    };
                    Some(match play.contains(at) {
                        true => (ViewSpot::Play, false),
                        false => (ViewSpot::Picture, false),
                    })
                }
                TabContent::Picture(shot) => {
                    let zoom = shot.view(room, 0).zoom.scale;
                    let (_, places) = pen.zoom_places(room);
                    let button = places.into_iter().find(|(_, place)| place.contains(at));
                    Some(match button {
                        Some((button, _)) => (ViewSpot::Zoom(button), zoom_off(button, zoom)),
                        None => (ViewSpot::Picture, false),
                    })
                }
                TabContent::Archive(packed) => {
                    let place = pen.unpack_place(area.width, &packed.button());
                    place
                        .contains(at)
                        .then_some((ViewSpot::Unpack, packed.unpacking))
                }
                TabContent::Pdf(Some(book)) => {
                    let frame = frame_in(area.into(), seen);
                    let page = book.thumb_at((room, frame), (at, now), pen);
                    page.map(|page| (ViewSpot::Thumb(page), false))
                }
                _ => None,
            }
        });
        let (source, cursor) = match spot {
            None | Some((_, true)) => (InputSource::Unnamed, Cursor::Default),
            Some((ViewSpot::Picture, _)) => (InputSource::Viewer(ViewSpot::Picture), Cursor::Grab),
            Some((spot, _)) => (InputSource::Viewer(spot), Cursor::Pointer),
        };

        let deaf_under_menu = matches!(spot, Some((ViewSpot::Play | ViewSpot::Player, _)));

        HitInfo {
            source,
            cursor,
            click_only_closes_menu: deaf_under_menu,
            ..HitInfo::default()
        }
    }
}
