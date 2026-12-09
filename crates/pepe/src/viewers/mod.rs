//! Вкладки, у которых вместо текста другой вид: картинка (и кадр видео), PDF, архив. Всё,
//! что о таком виде известно, лежит в одном месте по пути файла: закрытие и переименование
//! вкладки трогают одну запись.

pub(crate) mod archive;
pub(crate) mod archive_viewer;
pub(crate) mod pdf;
pub(crate) mod pdf_viewer;
pub(crate) mod picture;
pub(crate) mod picture_viewer;
pub(crate) mod preview;
pub(crate) mod video;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use crate::text::{Counted, Phrase, Text, t};
use crate::{
    app::App,
    viewers::{archive_viewer::ArchiveView, pdf_viewer::PdfView},
};
use crate::{
    paint::{self, BarButton, Icon, Notice, Zoom},
    viewers::picture::Picture,
};

/// Вид вкладки вместо текста.
pub(crate) enum View {
    Picture(PictureView),
    /// Видео без кадра: кадр готовится (`None`) или не получен (текст ошибки).
    Frame(Option<String>),
    /// Картинка или PDF не прочитались: текст ошибки.
    Broken(String),
    /// В коробке: вид PDF в разы крупнее остальных.
    Pdf(Box<PdfView>),
    Archive(ArchiveView),
}

/// Картинка во вкладке: сама картинка, масштаб (`None` - вписана целиком), начало анимации
/// и сведения о видео, если это его кадр.
pub(crate) struct PictureView {
    pub(crate) picture: Arc<Picture>,
    pub(crate) zoom: Option<Zoom>,
    pub(crate) since: Instant,
    pub(crate) video: Option<String>,
}

impl PictureView {
    /// Масштаб картинки в области `room`: заданный или вписанный целиком в пределах масштаба.
    pub(crate) fn zoom_in(&self, room: (usize, usize)) -> Zoom {
        zoom_in(&self.picture, self.zoom, room)
    }

    pub(crate) fn new(picture: Picture) -> Self {
        Self {
            picture: Arc::new(picture),
            zoom: None,
            since: Instant::now(),
            video: None,
        }
    }
}

/// Масштаб картинки `picture` в области `room`: заданный `zoom` или вписанный целиком в
/// пределах масштаба.
pub(crate) fn zoom_in(picture: &Picture, zoom: Option<Zoom>, room: (usize, usize)) -> Zoom {
    let size = (picture.width, picture.height);

    zoom.unwrap_or(Zoom {
        scale: crate::paint::fit_zoom(size, room).clamp(Zoom::LEAST, Zoom::MOST),
        center: (size.0 as f64 / 2.0, size.1 as f64 / 2.0),
    })
}

/// Картинка вкладки `path` среди видов `views`: для мест, где `self` уже занят по частям.
pub(crate) fn picture_of<'a>(views: &'a Views, path: &Path) -> Option<&'a PictureView> {
    views.get(path)?.as_picture()
}

pub(crate) fn pdf_of<'a>(views: &'a Views, path: &Path) -> Option<&'a PdfView> {
    views.get(path)?.as_pdf()
}

/// Надпись посреди вкладки `path` без текста и без картинки: ход или отказ кадра видео,
/// отказ картинки или PDF.
pub(crate) fn note_of(views: &Views, path: &Path) -> Option<Notice> {
    let notice = |sign, error, title: &str, detail: &str| Notice {
        sign,
        error,
        title: title.to_owned(),
        detail: detail.to_owned(),
    };

    match views.get(path)? {
        View::Frame(None) => Some(notice(Icon::Film, false, t(Text::GettingFrame), "")),
        View::Frame(Some(error)) => Some(notice(Icon::Film, true, t(Text::FrameFailed), error)),
        View::Broken(error) => {
            let title = match ViewKind::of(path) {
                ViewKind::Pdf => t(Text::PdfUnreadable),
                _ => t(Text::PictureUnreadable),
            };
            Some(notice(Icon::Film, true, title, error))
        }
        _ => None,
    }
}

/// Подписи полосы над просмотром.
pub(crate) struct BarTexts {
    pub(crate) name: String,
    pub(crate) facts: Vec<String>,
    pub(crate) aside: String,
    pub(crate) actions: Vec<(BarButton, Icon, &'static str)>,
}

/// Расширение файла `path` прописными: "PNG".
fn format_of(path: &Path) -> String {
    (path.extension())
        .map(|extension| extension.to_string_lossy().to_uppercase())
        .unwrap_or_default()
}

pub(crate) fn archive_of<'a>(views: &'a Views, path: &Path) -> Option<&'a ArchiveView> {
    views.get(path)?.as_archive()
}

impl View {
    pub(crate) fn as_picture(&self) -> Option<&PictureView> {
        match self {
            View::Picture(view) => Some(view),
            _ => None,
        }
    }

    pub(crate) fn as_picture_mut(&mut self) -> Option<&mut PictureView> {
        match self {
            View::Picture(view) => Some(view),
            _ => None,
        }
    }

    pub(crate) fn as_pdf(&self) -> Option<&PdfView> {
        match self {
            View::Pdf(view) => Some(view),
            _ => None,
        }
    }

    pub(crate) fn as_pdf_mut(&mut self) -> Option<&mut PdfView> {
        match self {
            View::Pdf(view) => Some(view),
            _ => None,
        }
    }

    pub(crate) fn as_archive(&self) -> Option<&ArchiveView> {
        match self {
            View::Archive(view) => Some(view),
            _ => None,
        }
    }

    pub(crate) fn as_archive_mut(&mut self) -> Option<&mut ArchiveView> {
        match self {
            View::Archive(view) => Some(view),
            _ => None,
        }
    }
}

/// Чем файл показывается во вкладке: по расширению.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ViewKind {
    Text,
    Picture,
    Video,
    Pdf,
    Archive(crate::viewers::archive::Format),
}

impl ViewKind {
    pub(crate) fn of(path: &Path) -> Self {
        if let Some(format) = crate::viewers::archive::format(path) {
            return Self::Archive(format);
        }
        match () {
            _ if crate::viewers::pdf::is_pdf(path) => Self::Pdf,
            _ if crate::viewers::video::is_video(path) => Self::Video,
            _ if crate::viewers::picture::is_picture(path) => Self::Picture,
            _ => Self::Text,
        }
    }

    /// Читает файл `path` для вкладки: текст - только у текстового вида.
    pub(crate) fn read(path: &Path) -> std::io::Result<pepe_core::Buffer> {
        crate::infra::util::regular(path, crate::infra::util::WHOLE)?;
        match Self::of(path) {
            Self::Text => pepe_core::Buffer::open(path),
            _ => Ok(pepe_core::Buffer::opaque(path)),
        }
    }

    /// Текст вкладки показан и правится: у PDF и архива на его месте страницы и список,
    /// у картинки и видео текста нет.
    pub(crate) fn edits_text(self) -> bool {
        self == Self::Text
    }
}

/// Виды вкладок по пути файла.
pub(crate) type Views = std::collections::HashMap<PathBuf, View>;

impl App {
    /// Картинка файла `path` декодирована. Она приходит раньше вкладки и лежит в `views`
    /// по пути; отрисовка находит её по пути показанной вкладки.
    pub(crate) fn pictured(&mut self, path: PathBuf, pictured: Result<Picture, String>) {
        match pictured {
            Ok(picture) => {
                let view = PictureView::new(picture);
                self.views.insert(path, View::Picture(view));
                self.redraw();
            }
            Err(error) => {
                self.fail(format!("{}: {error}", path.display()));
                self.views.insert(path, View::Broken(error));
            }
        }
    }

    /// Кадр-превью и строка сведений о видео `path`. Приходит после вкладки: у закрытой
    /// за это время вкладки кадр отбрасывается.
    pub(crate) fn video(&mut self, path: PathBuf, frame: Result<Picture, String>, info: String) {
        if self.tab_of(&path).is_none() {
            return;
        }
        match frame {
            Ok(frame) => {
                let mut view = PictureView::new(frame);
                view.video = Some(info);
                self.views.insert(path, View::Picture(view));
                self.redraw();
            }
            Err(error) => {
                self.fail(format!("{}: {error}", path.display()));
                self.views.insert(path, View::Frame(Some(error)));
            }
        }
    }

    /// Показан файл не с текстом: над ним полоса просмотра.
    pub(crate) fn viewing(&self) -> bool {
        let opaque = self
            .shown_tab()
            .is_some_and(|editor| !editor.buffer().is_supported());

        opaque && !self.grepping()
    }

    /// Размер файла `path` на диске по отметке, прочитанной при открытии.
    fn bytes_of(&self, path: &Path) -> Option<String> {
        let (_, bytes) = self.file_ops.stamps.get(path)?;

        Some(crate::infra::util::size(*bytes))
    }

    /// Надпись посреди вкладки `path` без текста: ход и отказы вида, у нетекстового файла -
    /// его формат и размер.
    pub(crate) fn notice_of(&self, path: &Path) -> Option<Notice> {
        if let Some(notice) = note_of(&self.views, path) {
            return Some(notice);
        }
        if ViewKind::of(path) != ViewKind::Text {
            return None;
        }
        let facts = [format_of(path), self.bytes_of(path).unwrap_or_default()];
        let facts: Vec<_> = facts.into_iter().filter(|fact| !fact.is_empty()).collect();
        let name = path.file_name().unwrap_or_default().to_string_lossy();

        Some(Notice {
            sign: paint::file_icon(&name),
            error: false,
            title: t(Text::BinaryFile).into(),
            detail: facts.join(" · "),
        })
    }

    /// Пилюля сведений о картинке или кадре видео `path`: размер, формат, кадры, объём.
    pub(crate) fn pill_of(&self, path: &Path) -> Option<String> {
        let view = self.picture_view(path)?;
        let picture = &view.picture;
        let mut facts = vec![format!("{} × {}", picture.width, picture.height)];
        match &view.video {
            Some(info) => facts.push(info.clone()),
            None => facts.push(format_of(path)),
        }
        let frames = picture.frames.len();
        if frames > 1 {
            facts.push(Phrase::Count(Counted::Frames, frames).to_string());
        }
        facts.extend(self.bytes_of(path));
        facts.retain(|fact| !fact.is_empty());

        Some(facts.join(" · "))
    }

    /// Подписи полосы над просмотром файла `path`: имя, папка, у PDF - число страниц,
    /// объём и текущая страница, у видео - кнопка внешнего плеера.
    pub(crate) fn bar_texts(&self, path: &Path) -> BarTexts {
        let name = crate::infra::util::name(path);
        let folder = crate::infra::util::folder(path, self.tree.root());
        let mut facts = vec![folder];
        let mut aside = String::new();
        if let Some(view) = self.pdf(path) {
            let count = view.document.pages.len();
            facts.push(Phrase::Count(Counted::Pages, count).to_string());
            facts.extend(self.bytes_of(path));
            aside = Phrase::PageOf {
                page: view.current + 1,
                pages: count,
            }
            .to_string();
        }
        let actions = match self.playable(path) {
            true => vec![(BarButton::Player, Icon::External, t(Text::OpenInPlayer))],
            false => Vec::new(),
        };

        BarTexts {
            name,
            facts,
            aside,
            actions,
        }
    }

    /// Нажатие на кнопку полосы над просмотром: у видео - внешний плеер. `true` - нажатие
    /// досталось кнопке.
    pub(crate) fn bar_click(&mut self) -> bool {
        self.mouse.hot == paint::Target::Bar(BarButton::Player) && self.play_shown()
    }

    /// Файл `path` - видео: его открывает внешний плеер.
    fn playable(&self, path: &Path) -> bool {
        (self.picture_view(path)).is_some_and(|view| view.video.is_some())
            || ViewKind::of(path) == ViewKind::Video
    }

    /// Открывает видео показанной вкладки внешним плеером: кнопка на кадре и кнопка полосы.
    /// Под меню и вопросом о файле не срабатывает. `true` - плеер запускается.
    pub(crate) fn play_shown(&mut self) -> bool {
        if self.menu.is_some() || self.question().is_some() {
            return false;
        }
        let Some(path) = self.shown_path().filter(|path| self.playable(path)) else {
            return false;
        };
        if let Err(error) = crate::platform::open(path.as_os_str()) {
            self.fail(error);
        }

        true
    }

    pub(crate) fn picture_view(&self, path: &Path) -> Option<&PictureView> {
        picture_of(&self.views, path)
    }

    pub(crate) fn pdf(&self, path: &Path) -> Option<&PdfView> {
        pdf_of(&self.views, path)
    }

    pub(crate) fn pdf_mut(&mut self, path: &Path) -> Option<&mut PdfView> {
        self.views.get_mut(path)?.as_pdf_mut()
    }

    pub(crate) fn archive(&self, path: &Path) -> Option<&ArchiveView> {
        archive_of(&self.views, path)
    }

    /// Вид показанной вкладки для правки.
    pub(crate) fn shown_view_mut(&mut self) -> Option<&mut View> {
        self.view_mut(self.active)
    }

    /// Вид вкладки `tab` для правки.
    pub(crate) fn view_mut(&mut self, tab: usize) -> Option<&mut View> {
        let path = self.tabs.get(tab)?.buffer().path();

        self.views.get_mut(path)
    }

    pub(crate) fn shown_pdf_mut(&mut self) -> Option<&mut PdfView> {
        self.shown_view_mut()?.as_pdf_mut()
    }

    pub(crate) fn archive_mut(&mut self, path: &Path) -> Option<&mut ArchiveView> {
        self.views.get_mut(path)?.as_archive_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_buttons_share_one_check() {
        use crate::chrome::menu::{Kind, Menu};
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        // Не видео: ни одна кнопка не запускает плеер.
        assert!(!app.play_shown());
        let (mut app, _events) = crate::app::tests::with_tab("a.mp4", "a");
        // Нажатие на кнопку под открытым меню достаётся меню: оно закрывается.
        app.menu = Some(Menu::new((0.0, 0.0), Vec::new(), Kind::Tab(0)));
        app.mouse.hot = paint::Target::Play;
        assert!(!app.picture_press());
        app.mouse.hot = paint::Target::Bar(BarButton::Player);
        assert!(!app.bar_click());
    }

    #[test]
    fn video_frame_of_a_closed_tab_is_dropped() {
        let (mut app, _events) = crate::app::tests::with_tab("clip.mp4", "");
        let frame = || {
            let pixels = vec![0];
            Ok(Picture {
                width: 1,
                height: 1,
                pixels,
                frames: Vec::new(),
            })
        };
        let open = app.tabs[0].buffer().path().to_owned();
        app.video(PathBuf::from("/closed.mp4"), frame(), String::new());
        assert!(app.views.is_empty());
        app.video(open.clone(), frame(), "1 с".into());
        assert_eq!(
            app.picture_view(&open).unwrap().video.as_deref(),
            Some("1 с")
        );
    }

    #[test]
    fn video_tab_waits_for_its_frame_and_keeps_the_failure() {
        let (mut app, _events) = crate::app::tests::headless();
        let dir = crate::infra::util::TempDir::new("frame");
        let path = dir.join("frame.mp4");
        std::fs::write(&path, "").unwrap();
        let buffer = ViewKind::read(&path).unwrap();
        app.show(buffer);
        let title = |app: &App| note_of(&app.views, &path).map(|notice| notice.title);
        assert_eq!(title(&app).as_deref(), Some("достаю кадр…"));
        app.video(
            path.clone(),
            Err("нет ffprobe (пакет ffmpeg)".into()),
            String::new(),
        );
        let failed = note_of(&app.views, &path).unwrap();
        assert!(failed.error && failed.title == "кадр не получен");
        assert_eq!(failed.detail, "нет ffprobe (пакет ffmpeg)");
        // Нетекстовый файл без вида - формат и размер по отметке диска.
        let font = PathBuf::from("/fonts/a.woff2");
        app.file_ops.stamps.insert(font.clone(), (None, 15_872));
        let binary = app.notice_of(&font).unwrap();
        assert_eq!(
            (binary.title.as_str(), binary.detail.as_str()),
            ("двоичный файл", "WOFF2 · 15.5 КБ")
        );
    }

    #[test]
    fn kind_of_file_by_name() {
        let kind = |name: &str| ViewKind::of(Path::new(name));
        assert_eq!(kind("a.PDF"), ViewKind::Pdf);
        assert_eq!(
            kind("a.tar.gz"),
            ViewKind::Archive(crate::viewers::archive::Format::TarGz)
        );
        assert_eq!(kind("a.mp4"), ViewKind::Video);
        assert_eq!(kind("a.png"), ViewKind::Picture);
        assert_eq!(kind("a.php"), ViewKind::Text);
        assert!(kind("a.php").edits_text() && !kind("a.zip").edits_text());
    }
}
