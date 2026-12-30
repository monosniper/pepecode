//! Рисование просмотрщика и места его кнопок: полоса над содержимым, картинка с масштабом или
//! кнопкой проигрывания, надписи, страницы PDF с миниатюрами, архив.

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
        parts::{
            ArchiveView, ImageView, LfsLayout, Notice, Painter, ViewerBar, ViewerSpot,
            is_zoom_disabled,
        },
    },
    text::{CountNoun, Phrase, UiText, shown, t},
};

use super::{
    ArchiveTab, PictureTab, TabContent, ViewerTab, lfs, pdf::frame_in, unreadable,
    view::viewer_area,
};
use crate::{
    exec::{
        ViewReader,
        input::{CursorIcon, HitInfo, HitSpot},
        view::{Point, Project, Rect},
    },
    panes::view::{ShownFiles, page_rect},
    texts::view::Text,
    widget::with_measuring_pen,
};

/// Подпись файла, который хранится в Git LFS.
const LFS: &str = "LFS";

/// Делит место текста `rect` на полосу просмотрщика и содержимое.
pub(super) fn parts(rect: Rect, views: &ViewReader) -> (draw::PixelRect, draw::PixelRect) {
    let full_rect = page_rect(rect, views);

    with_measuring_pen(views.style(), views.fonts(), |painter| {
        painter.viewer_parts(full_rect)
    })
}

/// Место содержимого файла `path` под полосой; `None` - его нет на экране.
pub(super) fn content_rect(path: &Path, views: &ViewReader) -> Option<Rect> {
    let place = views.place(&viewer_area(path.to_owned()))?;
    let rect = Some(place.1.rect).filter(|rect| !rect.is_empty())?;

    Some(Rect::from(parts(rect, views).1)).filter(|rect| !rect.is_empty())
}

/// Что написано на полосе просмотрщика.
struct ViewerHeader {
    name: String,
    details: Vec<String>,
    aside: String,
    actions: Vec<(BarButton, Icon, &'static str)>,
}

impl ViewerHeader {
    /// На полосе всегда имя и директория файла. У PDF к ним добавляются число страниц, размер файла и
    /// текущая страница, а у видео - кнопка плеера.
    fn new(path: &Path, tab: &ViewerTab, views: &ViewReader) -> ViewerHeader {
        let root = views.read::<Project>(&()).cloned().unwrap_or_default();
        let actions = match tab.is_playable(path) {
            true => vec![(BarButton::Player, Icon::External, t(UiText::OpenInPlayer))],
            false => Vec::new(),
        };
        let mut details = vec![folder(path, &root)];
        let mut aside = String::new();
        if let TabContent::Lfs(_) = &tab.content {
            details.extend([LFS.to_owned(), lfs::state(path, views).label().to_owned()]);
            aside = t(UiText::ViewOnly).into();
        }
        if let TabContent::Pdf(Some(pdf_tab)) = &tab.content {
            let count = pdf_tab.pages.len();
            details.push(Phrase::Count(CountNoun::Pages, count).to_string());
            details.extend(bytes(path, views).map(size));
            aside = Phrase::PageOf {
                page: pdf_tab.current + 1,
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

    fn paint(&self, rect: draw::PixelRect, is_hovered: bool, painter: &mut Painter) {
        let details: Vec<&str> = self.details.iter().map(String::as_str).collect();
        let bar = ViewerBar {
            name: &self.name,
            details: &details,
            aside: &self.aside,
            actions: &self.actions,
        };
        let hovered_spot = is_hovered.then_some(0);
        painter.part(rect, |painter| {
            painter.view_bar((rect.width, rect.height), &bar, hovered_spot)
        });
    }

    /// Номер кнопки полосы под точкой `at` от её угла.
    fn button_at(&self, width: usize, at: (f64, f64), painter: &Painter) -> Option<usize> {
        let details: Vec<&str> = Vec::new();
        let bar = ViewerBar {
            name: &self.name,
            details: &details,
            aside: "",
            actions: &self.actions,
        };
        let button_rects = painter.bar_button_rects(width, &bar);

        button_rects.iter().position(|rect| rect.contains(at))
    }
}

impl ViewerTab {
    /// Можно ли открыть файл проигрывателем: это видео.
    pub(super) fn is_playable(&self, path: &Path) -> bool {
        matches!(&self.content, TabContent::Picture(picture_tab) if picture_tab.video.is_some())
            || ContentKind::of(path) == ContentKind::Video
    }
}

/// Размер файла `path` в байтах.
fn bytes(path: &Path, views: &ViewReader) -> Option<u64> {
    views
        .read::<Text>(&path.to_owned())?
        .disk
        .map(|stamp| stamp.len)
}

/// Сведения о картинке или кадре видео: размер, формат, число кадров, размер файла.
fn info_text(path: &Path, picture_tab: &PictureTab, bytes: Option<u64>) -> String {
    let picture = &picture_tab.picture;
    let mut facts = vec![format!("{} × {}", picture.width, picture.height)];
    match &picture_tab.video {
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

/// Надпись посреди вкладки файла `path`, если содержимое не прочиталось или ещё готовится.
fn note(path: &Path, content: &TabContent) -> Option<Notice> {
    let notice = |is_error, title: UiText, detail: &str| Notice {
        icon: Icon::Film,
        is_error,
        title: t(title).into(),
        detail: detail.into(),
    };

    match content {
        TabContent::Frame(None) => Some(notice(false, UiText::GettingFrame, "")),
        TabContent::Frame(Some(error)) => {
            Some(notice(true, UiText::FrameFailed, &error.full_text()))
        }
        TabContent::Broken(error) => Some(notice(true, unreadable(path), &error.full_text())),
        _ => None,
    }
}

impl ArchiveTab {
    /// Сведения об архиве: формат, размер файла `bytes`, число файлов в нём и размер после
    /// распаковки.
    fn summary(&self, bytes: Option<u64>) -> String {
        let mut facts = vec![self.format.name().to_owned()];
        facts.extend(bytes.map(size));
        if let Some(Ok(listing)) = &self.listing {
            facts.push(Phrase::Count(CountNoun::Files, listing.count).to_string());
            facts.push(Phrase::AfterUnpack(shown(size(listing.size))).to_string());
        }

        facts.join(" · ")
    }

    /// Надпись вместо списка файлов: он ещё читается или не прочитался.
    fn notice(&self) -> Option<Notice> {
        let (is_error, title, detail) = match &self.listing {
            None => (false, t(UiText::ReadingContents), String::new()),
            Some(Err(error)) => (true, t(UiText::ArchiveUnreadable), error.full_text()),
            Some(Ok(_)) => return None,
        };

        Some(Notice {
            icon: Icon::Archive,
            is_error,
            title: title.into(),
            detail,
        })
    }
}

impl PictureTab {
    /// Кадр `frame` картинки в месте размером `size`.
    fn view(&self, size: (usize, usize), frame: usize) -> ImageView<'_> {
        ImageView {
            picture: &self.picture,
            zoom: zoom_in(&self.picture, self.zoom, size),
            frame,
            video: self.video.is_some(),
        }
    }
}

/// Показан ли файл `path` в активной панели: анимация идёт только в ней.
pub(super) fn is_active(path: &Path, views: &ViewReader) -> bool {
    let shown_files = views.read::<ShownFiles>(&());

    shown_files
        .and_then(|shown_files| shown_files.active())
        .is_some_and(|it| it.as_path() == path)
}

impl ViewerTab {
    /// Рисует просмотрщик на месте текста `rect`: полосу и содержимое под ней.
    pub(super) fn paint(
        &self,
        path: &Path,
        (rect, now): (Rect, Instant),
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        if let TabContent::MarkdownPage(Some(page_tab)) = &self.content {
            return page_tab.paint(path, now, (style, views), out);
        }
        let (bar, area) = parts(rect, views);
        let is_active = is_active(path, views);
        let hovered = match views.hovered_spot(&viewer_area(path.to_owned())) {
            Some(HitSpot::Viewer(spot)) if is_active => Some(spot),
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
        let (size, bytes) = ((area.width, area.height), bytes(path, views));
        painter.part(area, |painter| {
            let background = painter.style.theme.background;
            painter
                .out
                .fill((0.0, area.width as f32), 0, area.height, background);
            match &self.content {
                TabContent::Picture(picture_tab) => {
                    let frame = match is_active {
                        true => picture_tab.frame(now).map_or(0, |(frame, _)| frame),
                        false => 0,
                    };
                    painter.image(size, picture_tab.view(size, frame), hovered);
                    painter.view_pill(&info_text(path, picture_tab, bytes), area.width);
                }
                TabContent::Archive(archive_tab) => {
                    let name = name(path);
                    let (summary, button) = (archive_tab.summary(bytes), archive_tab.button());
                    let notice = archive_tab.notice();
                    let entries = match &archive_tab.listing {
                        Some(Ok(listing)) => &listing.entries[..],
                        _ => &[],
                    };
                    let archive_view = ArchiveView {
                        name: &name,
                        summary: &summary,
                        button: &button,
                        busy: archive_tab.unpacking,
                        entries,
                        top: archive_tab.list_scroll.drawn_top(now),
                        notice: notice.as_ref(),
                    };
                    painter.archive(size, archive_view, hovered == Some(ViewerSpot::Unpack));
                }
                TabContent::Pdf(Some(pdf_tab)) => {
                    let hovered_page = match hovered {
                        Some(ViewerSpot::Thumb(page)) => Some(page),
                        _ => None,
                    };
                    let frame = frame_in(area.into(), views);
                    pdf_tab.paint((size, frame), (now, hovered_page), painter);
                }
                TabContent::Lfs(pointer) => {
                    let hovered_button = match hovered {
                        Some(ViewerSpot::Lfs(button)) => Some(button),
                        _ => None,
                    };
                    lfs::with_view(path, pointer, views, |view| {
                        LfsLayout::new(painter, size, view).paint(painter, view, hovered_button);
                    });
                }
                content => {
                    if let Some(notice) = note(path, content) {
                        painter.notice(size, &notice);
                    }
                }
            }
        });
    }

    /// Что под точкой `at` просмотрщика на месте текста `rect`: кнопка, миниатюра PDF или сама
    /// картинка.
    pub(super) fn hit_info(
        &self,
        path: &Path,
        (rect, at, now): (Rect, Point, Instant),
        views: &ViewReader,
    ) -> HitInfo {
        // В неактивной панели кнопки не нажимаются и не подсвечиваются.
        if !is_active(path, views) {
            return HitInfo::default();
        }
        if let TabContent::MarkdownPage(Some(page_tab)) = &self.content {
            return page_tab.hit_info(path, (at, now), views);
        }
        let (bar, area) = parts(rect, views);
        let inside = |rect: draw::PixelRect| {
            let (x, y) = (at.x - rect.left as f64, at.y - rect.top as f64);
            Rect::from(rect).contains(at).then_some((x, y))
        };
        let viewer_spot = with_measuring_pen(views.style(), views.fonts(), |painter| {
            if let Some(at) = inside(bar) {
                let button = ViewerHeader::new(path, self, views).button_at(bar.width, at, painter);
                return button.map(|_| (ViewerSpot::Player, false));
            }
            let at = inside(area)?;
            let size = (area.width, area.height);
            match &self.content {
                TabContent::Picture(picture_tab) if picture_tab.video.is_some() => {
                    let ((x, y), radius) = painter.play_button_circle(size);
                    // Углы квадрата вокруг круга тоже нажимают кнопку: попасть в неё проще.
                    let play_button = pepe_ui::draw::Rect {
                        left: x - radius,
                        top: (y - radius) as i32,
                        width: 2.0 * radius,
                        height: (2.0 * radius) as usize,
                    };
                    Some(match play_button.contains(at) {
                        true => (ViewerSpot::Play, false),
                        false => (ViewerSpot::Picture, false),
                    })
                }
                TabContent::Picture(picture_tab) => {
                    let zoom = picture_tab.view(size, 0).zoom.scale;
                    let (_, button_rects) = painter.zoom_button_rects(size);
                    let button = button_rects
                        .into_iter()
                        .find(|(_, button_rect)| button_rect.contains(at));
                    Some(match button {
                        Some((button, _)) => {
                            (ViewerSpot::Zoom(button), is_zoom_disabled(button, zoom))
                        }
                        None => (ViewerSpot::Picture, false),
                    })
                }
                TabContent::Archive(archive_tab) => {
                    let button_rect = painter.unpack_button_rect(area.width, &archive_tab.button());
                    button_rect
                        .contains(at)
                        .then_some((ViewerSpot::Unpack, archive_tab.unpacking))
                }
                TabContent::Lfs(pointer) => lfs::with_view(path, pointer, views, |view| {
                    let button = LfsLayout::new(painter, size, view).under(view, at)?;

                    Some((ViewerSpot::Lfs(button), false))
                }),
                TabContent::Pdf(Some(pdf_tab)) => {
                    let frame = frame_in(area.into(), views);
                    let page = pdf_tab.thumb_at((size, frame), (at, now), painter);
                    page.map(|page| (ViewerSpot::Thumb(page), false))
                }
                _ => None,
            }
        });
        let (spot, cursor_icon) = match viewer_spot {
            None | Some((_, true)) => (HitSpot::Unnamed, CursorIcon::Default),
            Some((ViewerSpot::Picture, _)) => {
                (HitSpot::Viewer(ViewerSpot::Picture), CursorIcon::Grab)
            }
            Some((viewer_spot, _)) => (HitSpot::Viewer(viewer_spot), CursorIcon::Pointer),
        };

        let click_only_closes_menu = matches!(
            viewer_spot,
            Some((ViewerSpot::Play | ViewerSpot::Player, _))
        );

        HitInfo {
            spot,
            cursor_icon,
            click_only_closes_menu,
            ..HitInfo::default()
        }
    }
}
