//! Вкладки, у которых вместо текста другой вид: картинка (и кадр видео), PDF, архив. Всё,
//! что о таком виде известно, лежит в одном месте по пути файла: закрытие и переименование
//! вкладки трогают одну запись.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use super::{App, archives::ArchiveView, pdfview::PdfView};
use crate::{
    paint::Zoom,
    picture::Picture,
    semantic::Token,
    syntax::{Colors, Contracts, Heirs},
};

/// Семантические токены сервера и текст, к которому они относятся: его состояние и число строк.
pub(super) struct Tokens {
    pub(super) revision: u64,
    pub(super) lines: usize,
    pub(super) tokens: Arc<[Token]>,
}

impl Tokens {
    /// Годятся ли токены для текста `buffer`: пока ответ о новом тексте не пришёл, остаются
    /// прежние токены, если строк столько же, иначе цвета сервера мигали бы на каждую букву.
    pub(super) fn fit(&self, buffer: &pepe_core::Buffer) -> bool {
        self.revision == buffer.revision() || self.lines == buffer.line_count()
    }
}

/// Знак у метода, реализующего метод интерфейса: строка метода, файл и место метода
/// интерфейса.
#[derive(Clone)]
pub(super) struct Up {
    pub(super) line: usize,
    pub(super) file: PathBuf,
    pub(super) at: pepe_core::Cursor,
}

/// Что известно о тексте файла вкладки из подсветки, сервера и git.
#[derive(Default)]
pub(super) struct Parsed {
    /// Подсветка грамматики: токены сервера накладываются на неё при отрисовке строки.
    pub(super) plain: Option<Arc<Colors>>,
    pub(super) tokens: Option<Tokens>,
    /// Места свёртки: первая и последняя строка.
    pub(super) foldable: Arc<Vec<(usize, usize)>>,
    /// Имена интерфейсов и их методов: у них знак реализаций.
    pub(super) contracts: Arc<Contracts>,
    /// Методы классов, реализующих интерфейс.
    pub(super) heirs: Heirs,
    /// Знаки перехода к методу интерфейса.
    pub(super) ups: Vec<Up>,
    /// Строки этих знаков для отрисовки: считаются вместе с ними, а не на каждом кадре.
    pub(super) up_lines: Arc<Vec<usize>>,
    /// Готовое для предпросмотра справа (Markdown, таблица), разобранное в фоне.
    pub(super) preview: Option<crate::preview::Preview>,
    /// Номер текста, разбор которого для предпросмотра уже спрошен.
    pub(super) preview_asked: Option<u64>,
    /// Строки, изменённые от ревизии просмотра, по сведениям git.
    pub(super) changes: Arc<Vec<usize>>,
    /// Кто менял каждую строку, по сведениям git; `None` - не спрашивали.
    pub(super) blame: Option<Arc<crate::git::Blames>>,
    /// Номер последнего вопроса git о строках файла: ответы на прежние отбрасываются.
    pub(super) blame_asked: u64,
}

impl Parsed {
    /// Снимает всё, что получено разбором текста и ответами сервера о нём: цвета, токены,
    /// свёртки и знаки интерфейсов. `true` - что-то было.
    pub(super) fn forget_syntax(&mut self) -> bool {
        let had = self.plain.is_some()
            || !self.foldable.is_empty()
            || !self.contracts.is_empty()
            || !self.up_lines.is_empty();
        (self.plain, self.tokens) = (None, None);
        (self.foldable, self.contracts) = Default::default();
        (self.heirs, self.ups, self.up_lines) = Default::default();

        had
    }
}

/// Вид вкладки вместо текста.
pub(super) enum View {
    Picture(PictureView),
    /// Видео без кадра: кадр готовится (`None`) или не получен (текст ошибки).
    Frame(Option<String>),
    /// В коробке: вид PDF в разы крупнее остальных.
    Pdf(Box<PdfView>),
    Archive(ArchiveView),
}

/// Картинка во вкладке: сама картинка, масштаб (`None` - вписана целиком), начало анимации
/// и сведения о видео, если это его кадр.
pub(super) struct PictureView {
    pub(super) picture: Arc<Picture>,
    pub(super) zoom: Option<Zoom>,
    pub(super) since: Instant,
    pub(super) video: Option<String>,
}

impl PictureView {
    /// Масштаб картинки в области `room`: заданный или вписанный целиком в пределах масштаба.
    pub(super) fn zoom_in(&self, room: (usize, usize)) -> Zoom {
        let size = (self.picture.width, self.picture.height);

        self.zoom.unwrap_or(Zoom {
            scale: crate::paint::fit_zoom(size, room).clamp(super::zoom::LEAST, super::zoom::MOST),
            center: (size.0 as f64 / 2.0, size.1 as f64 / 2.0),
        })
    }

    pub(super) fn new(picture: Picture) -> Self {
        Self {
            picture: Arc::new(picture),
            zoom: None,
            since: Instant::now(),
            video: None,
        }
    }
}

/// Картинка вкладки `path` среди видов `views`: для мест, где `self` уже занят по частям.
pub(super) fn picture_of<'a>(views: &'a Views, path: &Path) -> Option<&'a PictureView> {
    views.get(path)?.as_picture()
}

pub(super) fn pdf_of<'a>(views: &'a Views, path: &Path) -> Option<&'a PdfView> {
    views.get(path)?.as_pdf()
}

/// Надпись посреди вкладки `path` без текста и без картинки: ход или отказ кадра видео.
pub(super) fn note_of<'a>(views: &'a Views, path: &Path) -> Option<&'a str> {
    match views.get(path)? {
        View::Frame(None) => Some("достаю кадр…"),
        View::Frame(Some(error)) => Some(error),
        _ => None,
    }
}

pub(super) fn archive_of<'a>(views: &'a Views, path: &Path) -> Option<&'a ArchiveView> {
    views.get(path)?.as_archive()
}

impl View {
    pub(super) fn as_picture(&self) -> Option<&PictureView> {
        match self {
            View::Picture(view) => Some(view),
            _ => None,
        }
    }

    pub(super) fn as_picture_mut(&mut self) -> Option<&mut PictureView> {
        match self {
            View::Picture(view) => Some(view),
            _ => None,
        }
    }

    pub(super) fn as_pdf(&self) -> Option<&PdfView> {
        match self {
            View::Pdf(view) => Some(view),
            _ => None,
        }
    }

    pub(super) fn as_pdf_mut(&mut self) -> Option<&mut PdfView> {
        match self {
            View::Pdf(view) => Some(view),
            _ => None,
        }
    }

    pub(super) fn as_archive(&self) -> Option<&ArchiveView> {
        match self {
            View::Archive(view) => Some(view),
            _ => None,
        }
    }

    pub(super) fn as_archive_mut(&mut self) -> Option<&mut ArchiveView> {
        match self {
            View::Archive(view) => Some(view),
            _ => None,
        }
    }
}

/// Чем файл показывается во вкладке: по расширению.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ViewKind {
    Text,
    Picture,
    Video,
    Pdf,
    Archive(crate::archive::Format),
}

impl ViewKind {
    pub(super) fn of(path: &Path) -> Self {
        if let Some(format) = crate::archive::format(path) {
            return Self::Archive(format);
        }
        match () {
            _ if crate::pdf::is_pdf(path) => Self::Pdf,
            _ if crate::video::is_video(path) => Self::Video,
            _ if crate::picture::is_picture(path) => Self::Picture,
            _ => Self::Text,
        }
    }

    /// Читает файл `path` для вкладки: текст - только у текстового вида.
    pub(super) fn read(path: &Path) -> std::io::Result<pepe_core::Buffer> {
        match Self::of(path) {
            Self::Text => pepe_core::Buffer::open(path),
            _ => Ok(pepe_core::Buffer::opaque(path)),
        }
    }

    /// Текст вкладки показан и правится: у PDF и архива на его месте страницы и список,
    /// у картинки и видео текста нет.
    pub(super) fn edits_text(self) -> bool {
        self == Self::Text
    }
}

/// Виды вкладок по пути файла.
pub(super) type Views = std::collections::HashMap<PathBuf, View>;

impl App {
    /// Картинка файла `path` декодирована. Она приходит раньше вкладки и лежит в `views`
    /// по пути; отрисовка находит её по пути показанной вкладки.
    pub(super) fn pictured(&mut self, path: PathBuf, pictured: Result<Picture, String>) {
        match pictured {
            Ok(picture) => {
                let view = PictureView::new(picture);
                self.views.insert(path, View::Picture(view));
                self.redraw();
            }
            Err(error) => self.say(format!("{}: {error}", path.display())),
        }
    }

    /// Кадр-превью и строка сведений о видео `path`. Приходит после вкладки: у закрытой
    /// за это время вкладки кадр отбрасывается.
    pub(super) fn video(&mut self, path: PathBuf, frame: Result<Picture, String>, info: String) {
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
                self.say(format!("{}: {error}", path.display()));
                self.views.insert(path, View::Frame(Some(error)));
            }
        }
    }

    pub(super) fn picture_view(&self, path: &Path) -> Option<&PictureView> {
        picture_of(&self.views, path)
    }

    pub(super) fn pdf(&self, path: &Path) -> Option<&PdfView> {
        pdf_of(&self.views, path)
    }

    pub(super) fn pdf_mut(&mut self, path: &Path) -> Option<&mut PdfView> {
        self.views.get_mut(path)?.as_pdf_mut()
    }

    pub(super) fn archive(&self, path: &Path) -> Option<&ArchiveView> {
        archive_of(&self.views, path)
    }

    /// Вид показанной вкладки для правки.
    pub(super) fn shown_view_mut(&mut self) -> Option<&mut View> {
        let path = self.tabs.get(self.active)?.buffer().path();

        self.views.get_mut(path)
    }

    pub(super) fn shown_pdf_mut(&mut self) -> Option<&mut PdfView> {
        self.shown_view_mut()?.as_pdf_mut()
    }

    pub(super) fn shown_archive_mut(&mut self) -> Option<&mut ArchiveView> {
        self.shown_view_mut()?.as_archive_mut()
    }

    pub(super) fn archive_mut(&mut self, path: &Path) -> Option<&mut ArchiveView> {
        self.views.get_mut(path)?.as_archive_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let path = std::env::temp_dir().join(format!("pepe-frame-{}.mp4", std::process::id()));
        std::fs::write(&path, "").unwrap();
        let buffer = ViewKind::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        app.show(buffer);
        assert_eq!(note_of(&app.views, &path), Some("достаю кадр…"));
        app.video(
            path.clone(),
            Err("нет ffprobe (пакет ffmpeg)".into()),
            String::new(),
        );
        assert_eq!(
            note_of(&app.views, &path),
            Some("нет ffprobe (пакет ffmpeg)")
        );
    }

    #[test]
    fn kind_of_file_by_name() {
        let kind = |name: &str| ViewKind::of(Path::new(name));
        assert_eq!(kind("a.PDF"), ViewKind::Pdf);
        assert_eq!(
            kind("a.tar.gz"),
            ViewKind::Archive(crate::archive::Format::TarGz)
        );
        assert_eq!(kind("a.mp4"), ViewKind::Video);
        assert_eq!(kind("a.png"), ViewKind::Picture);
        assert_eq!(kind("a.php"), ViewKind::Text);
        assert!(kind("a.php").edits_text() && !kind("a.zip").edits_text());
    }

    #[test]
    fn forgotten_syntax_leaves_no_signs_and_no_colors() {
        let (mut app, _events) = crate::app::tests::with_tab("forget.php", "<?php\n");
        let path = app.tabs[0].buffer().path().to_owned();
        let parsed = app.parsed.entry(path.clone()).or_default();
        parsed.plain = Some(Arc::new(vec![Arc::from([])]));
        parsed.foldable = Arc::new(vec![(0, 1)]);
        parsed.up_lines = Arc::new(vec![0]);
        parsed.changes = Arc::new(vec![1]);
        assert!(parsed.forget_syntax() && !parsed.forget_syntax());
        let decor = app.decor(&app.tabs[0]);
        assert!(decor.foldable.is_empty() && decor.contracts.is_empty() && decor.ups.is_empty());
        assert!(decor.tints.is_none() && !app.parsed[&path].changes.is_empty());
    }

    #[test]
    fn tokens_of_an_older_text_stay_while_the_line_count_holds() {
        let (mut app, _events) = crate::app::tests::with_tab("tokens.php", "<?php\n$a;\n");
        let path = app.tabs[0].buffer().path().to_owned();
        let parsed = app.parsed.entry(path).or_default();
        parsed.plain = Some(Arc::new(vec![Arc::from([]); 3]));
        let buffer = app.tabs[0].buffer();
        parsed.tokens = Some(Tokens {
            revision: buffer.revision(),
            lines: buffer.line_count(),
            tokens: Arc::from([]),
        });
        let tokens = |app: &App| app.decor(&app.tabs[0]).tokens.is_some();
        assert!(tokens(&app));
        app.tabs[0].apply(pepe_core::Command::Type("b".into()));
        assert!(tokens(&app));
        app.tabs[0].apply(pepe_core::Command::Insert("\n".into()));
        assert!(!tokens(&app));
    }
}
