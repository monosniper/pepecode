//! Виды файлов: вид вкладки по имени, вкладка видео под меню, потерянный кадр, двоичный файл без
//! вида, разбор Markdown только при показанном предпросмотре.

use std::{
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::{Buffer, DiskEntry, FileEncoding, Snapshot};
use pepe_lib::{
    infra::util::size,
    lsp::registry::ServerEntry,
    viewers::{
        archive::{ArchiveContents, Format},
        pdf::Document,
        preview::PreviewContent,
        preview_images::Images,
    },
};
use pepe_ui::{
    picture::Picture,
    text::{UiText, t},
};
use serde_json::Value;

use super::harness::{self, Harness, in_both_orders};
use crate::{
    exec::{
        input::Button,
        view::{AreaId, Point},
        work::{PendingReply, RequestId, SubscriptionId, SubscriptionSender},
    },
    preview::view::{PreviewPane, preview_area},
    system::{
        ChatEvent, ChatStart, CheckJob, CheckResults, ClipboardReadFn, ClipboardText,
        DocumentNotice, FileStamp, HighlightRequest, InstallResult, Installable, ParseResult,
        PreparedReview, ProjectMatches, ProjectQuery, Replacement, Requirement, RescuedFile,
        ReviewTarget, ServerEvent, ServerStart, System, Trash, WatchEvent, WriteError,
    },
    viewers::view::{ViewerContent, ViewerContentView, viewer_area},
};

fn viewed(h: &Harness, name: &str) -> Option<ViewerContentView> {
    h.see::<ViewerContent>(&h.path(name)).cloned()
}

fn note(h: &Harness, name: &str) -> Option<(bool, String, String)> {
    match viewed(h, name)? {
        ViewerContentView::Note {
            is_error,
            title,
            detail,
        } => Some((is_error, title, detail)),
        _ => None,
    }
}

/// Вид по имени: расширение без учёта регистра, двойное расширение архива; видео, картинка,
/// текст; набор во вкладке архива текста не правит.
#[test]
fn kind_of_the_tab_comes_from_the_name_of_the_file() {
    let files = &[
        ("a.PDF", "не PDF"),
        ("a.tar.gz", "не архив"),
        ("a.mp4", "кадр"),
        ("a.php", "<?php\n"),
        ("a.zip", "не архив"),
    ];
    in_both_orders(files, |h| {
        std::fs::write(h.path("a.png"), super::viewers::PNG).unwrap();
        h.open("a.PDF", false);
        let (error, title, _) = note(h, "a.PDF").expect("надпись PDF");
        assert!(error);
        assert_eq!(title, t(UiText::PdfUnreadable), "PDF при любом регистре");
        h.open("a.tar.gz", false);
        assert!(
            matches!(
                viewed(h, "a.tar.gz"),
                Some(ViewerContentView::Archive { .. })
            ),
            "{:?}",
            viewed(h, "a.tar.gz")
        );
        h.open("a.mp4", false);
        let video = |view| {
            matches!(
                view,
                Some(ViewerContentView::Picture { video: Some(_), .. })
            )
        };
        assert!(video(viewed(h, "a.mp4")), "{:?}", viewed(h, "a.mp4"));
        h.open("a.png", false);
        let picture = |view| matches!(view, Some(ViewerContentView::Picture { video: None, .. }));
        assert!(picture(viewed(h, "a.png")), "{:?}", viewed(h, "a.png"));
        h.open("a.php", false);
        assert_eq!(viewed(h, "a.php"), None, "текст");
        h.type_in("x");
        assert_eq!(h.text("a.php"), "x<?php\n", "текст правится");
        h.open("a.zip", false);
        assert!(matches!(
            viewed(h, "a.zip"),
            Some(ViewerContentView::Archive { .. })
        ));
        let before = h.text("a.zip");
        h.type_in("y");
        h.settle();
        assert_eq!(h.text("a.zip"), before, "архив не правится");
        assert!(!h.dirty("a.zip"));
    });
}

/// Середина подписи `text` вида файла `name`.
fn spot(h: &Harness, name: &str, text: &str) -> Point {
    h.label(&viewer_area(h.path(name)), text)
}

/// Нажатия на кнопки кадра и проигрывателя под открытым меню достаются меню: оно закрывается,
/// проигрыватель не запускается.
#[test]
fn player_under_a_menu_is_not_started() {
    in_both_orders(&[("clip.mp4", "кадр")], |h| {
        h.open("clip.mp4", false);
        let player = spot(h, "clip.mp4", t(UiText::OpenInPlayer));
        let place = h
            .exec
            .views()
            .place(&viewer_area(h.path("clip.mp4")))
            .expect("место вида")
            .1
            .rect;
        let middle = Point {
            x: place.x + place.width / 2.0,
            y: place.y + place.height / 2.0 + 15.0,
        };
        for (button, at) in [("посреди кадра", middle), ("в полосе", player)] {
            h.menu_at_caret("clip.mp4");
            assert!(h.popup(AreaId::Menu), "меню открыто");
            h.click_at(at, Button::Left);
            h.settle();
            assert!(!h.popup(AreaId::Menu), "{button}: нажатие закрыло меню");
            let played = h.played();
            assert_eq!(
                played,
                Vec::<PathBuf>::new(),
                "{button}: проигрыватель не запущен"
            );
        }
    });
}

/// Система, у которой любое обращение паникует в потоке работы.
struct PanickingSystem;

fn panic_always<T>() -> T {
    panic!("поток упал")
}

impl Trash for PanickingSystem {
    fn trash(&self, _: &Path) -> Result<Option<OsString>, String> {
        panic_always()
    }

    fn restore(&self, _: &OsStr) -> Result<(), String> {
        panic_always()
    }
}

impl System for PanickingSystem {
    fn now(&self) -> Instant {
        panic_always()
    }
    fn list_dir(&self, _: &Path) -> io::Result<Vec<DiskEntry>> {
        panic_always()
    }
    fn stamp(&self, _: &Path) -> io::Result<Option<FileStamp>> {
        panic_always()
    }
    fn read(&self, _: &Path, _: Option<FileEncoding>) -> io::Result<(Buffer, FileStamp)> {
        panic_always()
    }
    fn create(&self, _: &Path, _: &str) -> io::Result<()> {
        panic_always()
    }
    fn write(&self, _: &Snapshot, _: bool) -> Result<FileStamp, WriteError> {
        panic_always()
    }
    fn write_settings(&self, _: &Path, _: &[(String, Option<String>)]) -> Result<String, String> {
        panic_always()
    }
    fn rescue(&self, _: &Path, _: &Snapshot) {
        panic_always()
    }
    fn rescued(&self, _: &Path) -> Vec<RescuedFile> {
        panic_always()
    }
    fn forget_rescued(&self, _: &Path, _: &[RescuedFile]) {
        panic_always()
    }
    fn read_state(&self, _: &Path) -> Option<Vec<u8>> {
        panic_always()
    }
    fn write_state(&self, _: &[(PathBuf, Vec<u8>)]) {
        panic_always()
    }
    fn is_dir(&self, _: &Path) -> bool {
        panic_always()
    }
    fn home(&self) -> Option<PathBuf> {
        panic_always()
    }
    fn choose_folder(&self) -> Option<PathBuf> {
        panic_always()
    }
    fn highlight(&self, _: &HighlightRequest, _: u64) -> Result<ParseResult, String> {
        panic_always()
    }
    fn copy(&self, _: ClipboardText) {
        panic_always()
    }
    fn paste(&self) -> ClipboardReadFn {
        panic_always()
    }
    fn list_project_files(&self, _: &Path, _: &dyn Fn() -> bool) -> (Vec<PathBuf>, bool) {
        panic_always()
    }
    fn search_project(&self, _: &ProjectQuery, _: &(dyn Fn() -> bool + Sync)) -> ProjectMatches {
        panic_always()
    }
    fn has_matches(&self, _: &Path, _: &Replacement) -> bool {
        panic_always()
    }
    fn replace_in_file(&self, _: &Path, _: &Replacement) -> Result<usize, String> {
        panic_always()
    }
    fn watch(&self, _: PathBuf, _: SubscriptionSender<WatchEvent>) {
        panic_always()
    }
    fn start_server(&self, _: ServerStart, _: SubscriptionSender<ServerEvent>) {
        panic_always()
    }
    fn notify_server(&self, _: SubscriptionId, _: DocumentNotice) {
        panic_always()
    }
    fn ask_server(
        &self,
        _: SubscriptionId,
        _: &'static str,
        _: Value,
        _: PendingReply<Result<Value, String>>,
    ) {
        panic_always()
    }
    fn cancel_request(&self, _: SubscriptionId, _: RequestId) {
        panic_always()
    }
    fn create_transcript(&self, _: &Path, _: &str) -> Result<PathBuf, String> {
        panic_always()
    }
    fn start_chat(&self, _: ChatStart, _: SubscriptionSender<ChatEvent>) {
        panic_always()
    }
    fn send_to_chat(&self, _: SubscriptionId, _: &str) {
        panic_always()
    }
    fn answer_permission(&self, _: SubscriptionId, _: &str, _: Option<Value>) {
        panic_always()
    }
    fn saved_chats(&self, _: &Path) -> Vec<(PathBuf, String)> {
        panic_always()
    }
    fn find_or_install_server(&self, _: &ServerEntry) -> Result<Vec<OsString>, String> {
        panic_always()
    }
    fn check_environment(&self, _: &str, _: &[ServerEntry]) -> Vec<Requirement> {
        panic_always()
    }
    fn install(&self, _: Installable) -> InstallResult {
        panic_always()
    }
    fn open_url(&self, _: &str) -> Result<(), String> {
        panic_always()
    }
    fn run_checks(&self, _: CheckJob) -> CheckResults {
        panic_always()
    }
    fn picture(&self, _: &Path) -> Result<Picture, String> {
        panic_always()
    }
    fn video_preview(&self, _: &Path) -> Result<(Picture, String), String> {
        panic_always()
    }
    fn archive(&self, _: &Path, _: Format) -> (Result<ArchiveContents, String>, String) {
        panic_always()
    }
    fn unpack(&self, _: &Path, _: Format) -> (Result<PathBuf, String>, String) {
        panic_always()
    }
    fn open_externally(&self, _: &Path) -> Result<(), String> {
        panic_always()
    }
    fn git(&self, _: &Path, _: &[&str], _: Duration) -> Result<String, String> {
        panic_always()
    }
    fn checkout(&self, _: &Path, _: &str, _: bool) -> Result<(), String> {
        panic_always()
    }
    fn prepare_review(
        &self,
        _: Option<&Path>,
        _: &ReviewTarget,
        _: &dyn Fn(usize),
    ) -> PreparedReview {
        panic_always()
    }
    fn open_window(&self, _: &Path, _: Option<&str>, _: Option<&str>) -> Result<(), String> {
        panic_always()
    }
    fn preview(&self, _: &Path, _: &str, _: Images) -> (PreviewContent, Images) {
        panic_always()
    }
    fn pdf(&self, _: &Path) -> Result<(Document, Vec<(f32, f32)>), String> {
        panic_always()
    }
    fn page(&self, _: &Document, _: usize, _: usize) -> Option<Picture> {
        panic_always()
    }
    fn connections_report(&self, _: Option<&Path>, _: &str) -> String {
        panic_always()
    }
    fn stop_subscription(&self, _: SubscriptionId) {
        panic_always()
    }
}

/// Работы до тишины; работа с именем `lost` теряет поток, остальные идут.
fn work_losing(h: &mut Harness, lost: &str) -> usize {
    let mut fallen = 0;
    loop {
        let works = h.exec.take_works();
        let idle = works.is_empty();
        let done = works
            .into_iter()
            .map(|work| match work.name() == Some(lost) {
                true => {
                    fallen += 1;
                    work.run(&PanickingSystem)
                }
                false => work.run(&*h.system),
            });
        let done: Vec<_> = done.collect();
        h.finish(done);
        if !h.exec.receive_background() && idle {
            return fallen;
        }
    }
}

/// Поток кадра видео потерян: вкладка говорит "кадр не получен" и держит это.
#[test]
fn video_tab_keeps_the_failure_of_a_lost_frame() {
    in_both_orders(&[("a.txt", "а\n"), ("clip.mp4", "кадр")], |h| {
        h.ask_open("clip.mp4", false);
        let getting = |h: &Harness| note(h, "clip.mp4").map(|(error, title, _)| (error, title));
        assert_eq!(work_losing(h, "view"), 1, "поток кадра потерян");
        assert_eq!(getting(h), Some((true, t(UiText::FrameFailed).to_owned())));
        h.wait(1000);
        h.settle();
        assert_eq!(
            getting(h),
            Some((true, t(UiText::FrameFailed).to_owned())),
            "держится"
        );
    });
}

/// Нетекстовый файл без своего вида показан надписью "двоичный файл" с форматом и размером по
/// отметке диска.
#[test]
fn binary_file_without_its_own_view_tells_its_format_and_size() {
    // Байты не текста ни в одной кодировке.
    let font: Vec<u8> = (0..15_872)
        .map(|at| [0x00, 0xff, 0x80, 0x01][at % 4])
        .collect();
    in_both_orders(&[("a.txt", "а\n")], |h| {
        std::fs::create_dir_all(h.path("fonts")).unwrap();
        std::fs::write(h.path("fonts/a.woff2"), &font).unwrap();
        h.open("fonts/a.woff2", false);
        let all: Vec<String> = h
            .exec
            .frame()
            .flat_map(harness::lines)
            .map(|(_, text)| text)
            .collect();
        let detail = format!("WOFF2 · {}", size(15_872));
        for word in [t(UiText::BinaryFile), detail.as_str()] {
            assert!(all.iter().any(|it| it == word), "{word}: {all:?}");
        }
    });
}

/// Подсчёт взятых работ разбора предпросмотра до тишины.
fn previews(h: &mut Harness) -> usize {
    let mut count = 0;
    loop {
        let works = h.exec.take_works();
        let idle = works.is_empty();
        count += works
            .iter()
            .filter(|it| it.name() == Some("preview"))
            .count();
        let done: Vec<_> = works.into_iter().map(|work| work.run(&*h.system)).collect();
        h.finish(done);
        if !h.exec.receive_background() && idle {
            return count;
        }
    }
}

/// Спрятанный предпросмотр набор не разбирает; показанный снова - разбирает нынешний текст
/// один раз.
#[test]
fn hidden_preview_parses_nothing_and_shown_again_parses_the_text_once() {
    in_both_orders(&[("a.md", "# а\n")], |h| {
        h.open("a.md", false);
        assert!(
            h.see::<PreviewPane>(&()).is_some_and(Option::is_some),
            "предпросмотр"
        );
        h.key("Ctrl+Shift+V");
        h.settle();
        h.key("A");
        assert_eq!(previews(h), 0, "спрятан");
        h.wait(1000);
        assert_eq!(previews(h), 0);
        h.key("Ctrl+Shift+V");
        assert_eq!(previews(h), 1, "показан снова");
        let words: Vec<String> = (h.rows(&preview_area(h.path("a.md"))).into_iter())
            .map(|(_, text)| text)
            .collect();
        assert!(
            words.iter().any(|it| it == "A# а"),
            "набранный текст: {words:?}"
        );
    });
}
