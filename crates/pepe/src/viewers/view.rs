//! Чтение просмотрщиков для кадра: рамка PDF в области вкладки, надпись, пилюля и полоса вида,
//! предпросмотр справа.

use std::path::Path;

use crate::{
    infra::util::{folder, name, size},
    paint::{self, Area, BarButton, Icon, Notice, Zoom},
    text::{CountNoun, Phrase, Text, t},
    viewers::{
        BarTexts, PictureView, View, ViewKind, Viewers,
        archive_viewer::ArchiveView,
        format_of,
        pdf_viewer::{Frame, PAGE_GAP, PdfView, STRIP, THUMB, THUMB_GAP, WIDEST},
    },
};
use pepe_lib::viewers::preview::Preview;

/// Рамка PDF в области вкладки `area` при масштабе `scale` и ширине знака кода `cell`.
pub(crate) fn pdf_frame(area: Area, scale: f32, cell: f32) -> Frame {
    let line = paint::line_height(scale);
    let (thumb, column) = ((THUMB * scale) as usize, (STRIP * scale) as usize);
    let pad = column.saturating_sub(thumb) / 2;
    let strip = area.width.saturating_sub(column);
    let width = (strip as f32 - 4.0 * cell).clamp(100.0, WIDEST) as usize;

    Frame {
        left: strip.saturating_sub(width) / 2,
        width,
        gap: (PAGE_GAP * scale) as usize,
        thumb_gap: (THUMB_GAP * scale) as usize,
        view: area.height,
        line,
        strip,
        thumb,
        pad,
    }
}

/// Надпись посреди вкладки `path` без текста: ход и отказы вида, у нетекстового файла - его
/// формат и размер `bytes` по отметке диска.
pub(crate) fn notice(viewers: &Viewers, path: &Path, bytes: Option<u64>) -> Option<Notice> {
    if let Some(notice) = viewers.note(path) {
        return Some(notice);
    }
    if ViewKind::of(path) != ViewKind::Text {
        return None;
    }
    let facts = [format_of(path), bytes.map(size).unwrap_or_default()];
    let facts: Vec<_> = facts.into_iter().filter(|fact| !fact.is_empty()).collect();
    let name = path.file_name().unwrap_or_default().to_string_lossy();

    Some(Notice {
        sign: paint::file_icon(&name),
        error: false,
        title: t(Text::BinaryFile).into(),
        detail: facts.join(" · "),
    })
}

/// Пилюля сведений о картинке или кадре видео `path`: размер, формат, кадры, объём `bytes`.
pub(crate) fn info_pill(viewers: &Viewers, path: &Path, bytes: Option<u64>) -> Option<String> {
    let view = viewers.picture(path)?;
    let picture = &view.picture;
    let mut facts = vec![format!("{} × {}", picture.width, picture.height)];
    match &view.video {
        Some(info) => facts.push(info.clone()),
        None => facts.push(format_of(path)),
    }
    let frames = picture.frames.len();
    if frames > 1 {
        facts.push(Phrase::Count(CountNoun::Frames, frames).to_string());
    }
    facts.extend(bytes.map(size));
    facts.retain(|fact| !fact.is_empty());

    Some(facts.join(" · "))
}

/// Подписи полосы над просмотром файла `path` проекта `root`: имя, папка, у PDF - число
/// страниц, объём `bytes` и текущая страница, у видео - кнопка внешнего плеера.
pub(crate) fn bar_texts(
    viewers: &Viewers,
    path: &Path,
    root: &Path,
    bytes: Option<u64>,
) -> BarTexts {
    let mut facts = vec![folder(path, root)];
    let mut aside = String::new();
    if let Some(view) = viewers.pdf(path) {
        let count = view.document.pages.len();
        facts.push(Phrase::Count(CountNoun::Pages, count).to_string());
        facts.extend(bytes.map(size));
        aside = Phrase::PageOf {
            page: view.current + 1,
            pages: count,
        }
        .to_string();
    }
    let actions = match viewers.playable(path) {
        true => vec![(BarButton::Player, Icon::External, t(Text::OpenInPlayer))],
        false => Vec::new(),
    };

    BarTexts {
        name: name(path),
        details: facts,
        aside,
        actions,
    }
}

/// Предпросмотр текста файла: готовое, номер текста, разбор которого спрошен, масштаб картинки
/// SVG (`None` - вписана целиком).
#[derive(Debug, Default)]
pub(crate) struct Previewed {
    pub(crate) preview: Option<Preview>,
    pub(crate) asked: Option<u64>,
    pub(crate) zoom: Option<Zoom>,
}

/// Справа от текста `path` - предпросмотр Markdown.
pub(crate) fn markdown_shown(viewers: &Viewers, path: &Path) -> bool {
    let known = viewers.previewed_of(path);

    matches!(
        known.and_then(|known| known.preview.as_ref()),
        Some(Preview::Markdown(_))
    )
}

impl Viewers {
    pub(crate) fn view(&self, path: &Path) -> Option<&View> {
        self.views.get(path)
    }

    pub(crate) fn picture(&self, path: &Path) -> Option<&PictureView> {
        self.views.get(path)?.as_picture()
    }

    pub(crate) fn pdf(&self, path: &Path) -> Option<&PdfView> {
        self.views.get(path)?.as_pdf()
    }

    pub(crate) fn archive(&self, path: &Path) -> Option<&ArchiveView> {
        self.views.get(path)?.as_archive()
    }
}
