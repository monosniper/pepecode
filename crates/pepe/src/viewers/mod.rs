//! Вкладки, у которых вместо текста другой вид: картинка (и кадр видео), PDF, архив, и
//! предпросмотр справа от текста (Markdown, таблица, SVG). Всё, что о виде известно, лежит в
//! одном месте по пути файла: закрытие и переименование вкладки трогают одну запись.

pub(crate) mod archive;
pub(crate) mod archive_viewer;
pub(crate) mod msg;
pub(crate) mod pdf;
pub(crate) mod pdf_viewer;
pub(crate) mod picture;
pub(crate) mod picture_viewer;
pub(crate) mod preview;
pub(crate) mod preview_images;
#[cfg(test)]
mod preview_selection;
mod state;
pub(crate) mod video;
pub(crate) mod view;

pub(crate) use state::Viewers;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use crate::viewers::{archive_viewer::ArchiveView, pdf_viewer::PdfView};
use crate::{
    paint::{BarButton, Icon, Zoom},
    viewers::picture::Picture,
};

/// Вид вкладки вместо текста.
#[derive(Debug)]
pub(crate) enum View {
    Picture(PictureView),
    /// Картинка читается.
    Reading,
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
#[derive(Debug)]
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

/// Подписи полосы над просмотром.
pub(crate) struct BarTexts {
    pub(crate) name: String,
    pub(crate) details: Vec<String>,
    pub(crate) aside: String,
    pub(crate) actions: Vec<(BarButton, Icon, &'static str)>,
}

/// Расширение файла `path` прописными: "PNG".
pub(crate) fn format_of(path: &Path) -> String {
    (path.extension())
        .map(|extension| extension.to_string_lossy().to_uppercase())
        .unwrap_or_default()
}

impl View {
    pub(crate) fn as_picture(&self) -> Option<&PictureView> {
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

    pub(in crate::viewers) fn as_pdf_mut(&mut self) -> Option<&mut PdfView> {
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

    pub(in crate::viewers) fn as_archive_mut(&mut self) -> Option<&mut ArchiveView> {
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
    Archive(crate::viewers::msg::Format),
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

    /// Читает файл `path` для вкладки: текст - только у текстового вида, в кодировке `wanted`,
    /// если байты в ней читаются (`Buffer::open_in`).
    pub(crate) fn read(
        path: &Path,
        wanted: Option<pepe_core::Encoding>,
    ) -> std::io::Result<pepe_core::Buffer> {
        crate::infra::util::regular(path, crate::infra::util::WHOLE)?;
        match Self::of(path) {
            Self::Text => pepe_core::Buffer::open_in(path, wanted),
            _ => Ok(pepe_core::Buffer::opaque(path)),
        }
    }

    /// Текст вкладки показан и правится: у PDF и архива на его месте страницы и список,
    /// у картинки и видео текста нет.
    pub(crate) fn edits_text(self) -> bool {
        self == Self::Text
    }
}

impl Viewers {
    /// Картинка файла `path` прочитана; вида нет (вкладка закрыта) - отброшена. Ошибка - текст
    /// для строки статуса.
    pub(in crate::viewers) fn picture_decoded(
        &mut self,
        path: PathBuf,
        pictured: Result<Picture, String>,
    ) -> Option<String> {
        if !self.views.contains_key(&path) {
            return None;
        }
        let (view, failure) = match pictured {
            Ok(picture) => (View::Picture(PictureView::new(picture)), None),
            Err(error) => (
                View::Broken(error.clone()),
                Some(format!("{}: {error}", path.display())),
            ),
        };
        self.views.insert(path, view);

        failure
    }

    /// Кадр-превью и строка сведений о видео `path`; вида нет (вкладка закрыта) - отброшен.
    /// Ошибка - текст для строки статуса.
    pub(in crate::viewers) fn video(
        &mut self,
        path: PathBuf,
        frame: Result<Picture, String>,
        info: String,
    ) -> Option<String> {
        if !self.views.contains_key(&path) {
            return None;
        }
        let (view, failure) = match frame {
            Ok(frame) => {
                let mut view = PictureView::new(frame);
                view.video = Some(info);
                (View::Picture(view), None)
            }
            Err(error) => {
                let failure = format!("{}: {error}", path.display());
                (View::Frame(Some(error)), Some(failure))
            }
        };
        self.views.insert(path, view);

        failure
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint;

    #[test]
    fn player_under_a_menu_is_not_started() {
        use crate::chrome::popup::menu::{Kind, Menu};
        use pepe_ui::keys::{Act, Context};
        let (mut app, _events) = crate::app::tests::with_tab("a.mp4", "a");
        // Нажатие на кнопку под открытым меню достаётся меню: оно закрывается.
        let kind = Kind::Acts {
            acts: vec![Act::EditCopy],
            context: Context::Editor,
        };
        crate::app::tests::open_list(&mut app, Menu::new((0.0, 0.0), Vec::new(), kind));
        for target in [paint::Target::Play, paint::Target::Bar(BarButton::Player)] {
            app.parts.mouse.set_hot(target);
            assert!(!app.view_press());
        }
    }

    #[test]
    fn video_tab_waits_for_its_frame_and_keeps_the_failure() {
        use crate::app::harness::{Harness, Part, Scene, scenario};
        use crate::editor::texts::msg::{How, TextsMsg};
        let steps = |h: &mut Harness| {
            let path = h.path("clip.mp4");
            let how = How::default();
            let open = TextsMsg::Open {
                path: path.clone(),
                at: None,
                how,
            };
            h.send(Part::Files, open);
            h.run(Part::Texts, "открытие файла");
            let note = |h: &Harness| h.view::<Viewers>().note(&path).map(|n| (n.error, n.title));
            assert_eq!(note(h), Some((false, "достаю кадр…".into())));
            h.lose(Part::Viewers, "кадр видео");
            assert_eq!(note(h), Some((true, "кадр не получен".into())));
        };
        let scene = |s: Scene| s.project(&[("a.txt", "а"), ("clip.mp4", "")]).open("a.txt");
        scenario!(Viewers, scene: scene, steps: steps).copies_agree();
        // Нетекстовый файл без вида - формат и размер по отметке диска.
        let font = Path::new("/fonts/a.woff2");
        let binary = view::notice(&Viewers::default(), font, Some(15_872)).unwrap();
        assert_eq!(
            (binary.title.as_str(), binary.detail.as_str()),
            ("двоичный файл", "WOFF2 · 15.5 КБ")
        );
    }

    #[test]
    fn reset_after_panic_forgets_the_views_and_reads_them_again() {
        use crate::app::harness::{Harness, Part, Scene, Step, scenario};
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Viewers, Step::Msg("Act"));
            h.key("Enter");
            let read = |job: &crate::app::harness::Job| job.part == Part::Viewers;
            assert!(h.jobs().iter().any(read), "вид архива не читается заново");
            h.run_all();
        };
        let scene = |s: Scene| s.project(&[("a.7z", "")]).open("a.7z");
        scenario!(Viewers, scene: scene, steps: fall).copies_agree();
    }

    #[test]
    fn shown_markdown_is_parsed_by_its_own_thread_and_a_late_parse_is_dropped() {
        use crate::app::harness::{Harness, Part, Scene, scenario};
        use crate::editor::texts::msg::TextsMsg;
        const PARSE: &str = "предпросмотр";
        let steps = |h: &mut Harness| {
            let path = h.path("a.md");
            let parsing = |h: &Harness| {
                let parse =
                    |job: &crate::app::harness::Job| job.part == Part::Viewers && job.name == PARSE;
                h.jobs().iter().filter(|job| parse(job)).count()
            };
            assert!(view::markdown_shown(h.view::<Viewers>(), &path));
            // Предпросмотр выключен: правка не разбирается; включён - разбор нового текста.
            h.key("Ctrl+Shift+V");
            h.key("A");
            assert_eq!(parsing(h), 0);
            h.key("Ctrl+Shift+V");
            assert_eq!(parsing(h), 1);
            // Разбор, пришедший после закрытия вкладки, отброшен.
            let held = h.hold(Part::Viewers, PARSE);
            h.send(Part::Guard, TextsMsg::Drop(vec![path]));
            h.late_reply(held);
        };
        let scene = |s: Scene| s.project(&[("a.md", "# а")]).open("a.md");
        scenario!(Viewers, scene: scene, steps: steps).copies_agree();
    }

    #[test]
    fn picture_changed_without_a_watch_event_is_read_again_on_focus() {
        use crate::app::harness::{Harness, Part, Scene, scenario};
        let steps = |h: &mut Harness| {
            std::fs::write(h.path("a.png"), "другие байты").unwrap();
            h.focus();
            h.run(Part::Disk, "сверка с диском");
            let read = |job: &crate::app::harness::Job| {
                job.part == Part::Viewers && job.name == "чтение картинки"
            };
            assert!(
                h.jobs().iter().any(read),
                "изменённая картинка не читается заново"
            );
        };
        let scene = |s: Scene| s.project(&[("a.png", "не картинка")]).open("a.png");
        scenario!(Viewers, scene: scene, steps: steps);
    }

    #[test]
    fn kind_of_file_by_name() {
        let kind = |name: &str| ViewKind::of(Path::new(name));
        assert_eq!(kind("a.PDF"), ViewKind::Pdf);
        assert_eq!(
            kind("a.tar.gz"),
            ViewKind::Archive(crate::viewers::msg::Format::TarGz)
        );
        assert_eq!(kind("a.mp4"), ViewKind::Video);
        assert_eq!(kind("a.png"), ViewKind::Picture);
        assert_eq!(kind("a.php"), ViewKind::Text);
        assert!(kind("a.php").edits_text() && !kind("a.zip").edits_text());
    }
}
