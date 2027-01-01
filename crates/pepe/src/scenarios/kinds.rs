//! Вкладки разных видов файлов: вид по имени, видео под открытым меню, потерянный кадр видео,
//! двоичный файл без своего вида, разбор Markdown только для показанного предпросмотра.

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use crate::system::{GitArgs, GitOutput};

use pepe_core::{Buffer, DiskEntry, EditHistory, FileEncoding, Snapshot};
use pepe_lib::{
    config::settings::SettingsWrite,
    infra::{failure::Failure, util::size},
    lsp::registry::ServerEntry,
    search::{files::ProjectFiles, scope::SearchScope},
    updates::{Description, SignedDescription, UpdateError, Version},
    vcs::path::RepoPath,
    viewers::{
        archive::{ArchiveContents, Format},
        pdf::Document,
        preview::PreviewContent,
        preview_images::Images,
    },
};
use pepe_ui::{
    markdown::Block,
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
        CheckJob, CheckResults, ClipboardReadFn, ClipboardText, DocumentNotice, FileStamp,
        FormatError, FormatJob, GrammarFault, HighlightRequest, InfoRefusal, InstallResult,
        Installable, MergeRequest, ParseResult, PreparedRequest, ProjectCode, ProjectMatches,
        ProjectQuery, Replacement, RequestHead, RequestInfo, Requirement, RescuedFiles, ReviewCopy,
        SaveDialog, ServerEvent, ServerStart, System, Trash, UnpackedArchive, WatchEvent,
        WriteError,
    },
    viewers::view::{ViewerContent, ViewerContentView, viewer_area},
};

fn viewer_content(h: &Harness, name: &str) -> Option<ViewerContentView> {
    h.see::<ViewerContent>(&h.path(name)).cloned()
}

fn message(h: &Harness, name: &str) -> Option<(bool, String, String)> {
    match viewer_content(h, name)? {
        ViewerContentView::Note {
            is_error,
            title,
            detail,
        } => Some((is_error, title, detail)),
        _ => None,
    }
}

/// Вид вкладки зависит от расширения файла, без учёта регистра и с двойными расширениями архивов.
/// Набор во вкладке архива ничего не правит.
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
        let (is_error, title, _) = message(h, "a.PDF").expect("надпись PDF");
        assert!(is_error);
        assert_eq!(title, t(UiText::PdfUnreadable), "PDF при любом регистре");
        h.open("a.tar.gz", false);
        assert!(
            matches!(
                viewer_content(h, "a.tar.gz"),
                Some(ViewerContentView::Archive { .. })
            ),
            "{:?}",
            viewer_content(h, "a.tar.gz")
        );
        h.open("a.mp4", false);
        let is_video = |content| {
            matches!(
                content,
                Some(ViewerContentView::Picture { video: Some(_), .. })
            )
        };
        assert!(
            is_video(viewer_content(h, "a.mp4")),
            "{:?}",
            viewer_content(h, "a.mp4")
        );
        h.open("a.png", false);
        let is_picture = |content| {
            matches!(
                content,
                Some(ViewerContentView::Picture { video: None, .. })
            )
        };
        assert!(
            is_picture(viewer_content(h, "a.png")),
            "{:?}",
            viewer_content(h, "a.png")
        );
        h.open("a.php", false);
        assert_eq!(viewer_content(h, "a.php"), None, "текст");
        h.type_in("x");
        assert_eq!(h.text("a.php"), "x<?php\n", "текст правится");
        h.open("a.zip", false);
        assert!(matches!(
            viewer_content(h, "a.zip"),
            Some(ViewerContentView::Archive { .. })
        ));
        let old_text = h.text("a.zip");
        h.type_in("y");
        h.settle();
        assert_eq!(h.text("a.zip"), old_text, "архив не правится");
        assert!(!h.is_dirty("a.zip"));
    });
}

/// Середина подписи `text` во вкладке файла `name`.
fn label_center(h: &Harness, name: &str, text: &str) -> Point {
    h.label(&viewer_area(h.path(name)), text)
}

/// Если открыто меню, нажатие на кадр или на кнопку проигрывателя закрывает меню, а проигрыватель
/// не запускает.
#[test]
fn player_under_a_menu_is_not_started() {
    in_both_orders(&[("clip.mp4", "кадр")], |h| {
        h.open("clip.mp4", false);
        let player = label_center(h, "clip.mp4", t(UiText::OpenInPlayer));
        let rect = h
            .exec
            .views()
            .place(&viewer_area(h.path("clip.mp4")))
            .expect("место вида")
            .1
            .rect;
        let middle = Point {
            x: rect.x + rect.width / 2.0,
            y: rect.y + rect.height / 2.0 + 15.0,
        };
        for (place_name, at) in [("посреди кадра", middle), ("в полосе", player)]
        {
            h.menu_at_caret("clip.mp4");
            assert!(h.popup(AreaId::Menu), "меню открыто");
            h.click_at(at, Button::Left);
            h.settle();
            assert!(!h.popup(AreaId::Menu), "{place_name}: нажатие закрыло меню");
            let opened_files = h.externally_opened();
            assert_eq!(
                opened_files,
                Vec::<PathBuf>::new(),
                "{place_name}: проигрыватель не запущен"
            );
        }
    });
}

/// Система, которая паникует при любом обращении: так теряется поток работы.
struct PanickingSystem;

fn panic_always<T>() -> T {
    panic!("поток упал")
}

impl Trash for PanickingSystem {
    fn discard(&self, _: &Path) -> Result<(), Failure> {
        panic_always()
    }

    fn labels(&self, _: &[PathBuf]) -> Vec<Option<OsString>> {
        panic_always()
    }

    fn restorer(&self) -> pepe_lib::files::Restorer<'_> {
        panic_always()
    }
}

impl System for PanickingSystem {
    fn changelog(&self) -> &'static str {
        panic_always()
    }
    fn ui_language(&self) -> pepe_ui::text::UiLanguage {
        panic_always()
    }
    fn local_time(&self) -> Option<pepe_lib::updates::local_time::LocalTime> {
        panic_always()
    }
    fn journal(&self) -> Option<PathBuf> {
        panic_always()
    }
    fn write_markdown_page(&self, _: &str, _: &str) -> Result<PathBuf, Failure> {
        panic_always()
    }
    fn update_setup(&self) -> crate::system::UpdateSetup {
        panic_always()
    }
    fn linked_version(&self) -> Option<Version> {
        panic_always()
    }
    fn fetch_description(&self) -> Result<SignedDescription, UpdateError> {
        panic_always()
    }
    fn open_description(&self, _: &SignedDescription) -> Result<Description, UpdateError> {
        panic_always()
    }
    fn download_update(
        &self,
        _: &Description,
        _: &dyn Fn(usize),
        _: &dyn Fn() -> bool,
    ) -> Result<PathBuf, UpdateError> {
        panic_always()
    }
    fn install_update(&self, _: &Version, _: &Path) -> Result<(), UpdateError> {
        panic_always()
    }
    fn now(&self) -> Instant {
        panic_always()
    }
    fn app_version(&self) -> pepe_lib::updates::app_version::AppVersion {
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
    fn editorconfig(&self, _: &Path) -> pepe_core::IndentationLayer {
        panic_always()
    }
    fn is_read_only(&self, _: &Path) -> bool {
        panic_always()
    }
    fn create(&self, _: &Path, _: &str) -> io::Result<()> {
        panic_always()
    }
    fn write(
        &self,
        _: &Snapshot,
        _: bool,
        _: Option<Option<FileStamp>>,
    ) -> Result<FileStamp, WriteError> {
        panic_always()
    }
    fn read_settings(&self, _: &Path) -> io::Result<String> {
        panic_always()
    }
    fn write_settings(&self, _: &SettingsWrite) -> Result<String, Failure> {
        panic_always()
    }
    fn rescue(&self, _: &Path, _: &Snapshot, _: Option<&EditHistory>) -> bool {
        panic_always()
    }
    fn forget_own_rescued(&self, _: &Path, _: u64) {
        panic_always()
    }
    fn rescued_files(&self, _: &Path) -> RescuedFiles {
        panic_always()
    }
    fn forget_rescued(&self, _: &[PathBuf]) {
        panic_always()
    }
    fn read_state(&self, _: &Path) -> Result<Option<Vec<u8>>, Failure> {
        panic_always()
    }
    fn write_state(&self, _: &[(PathBuf, Vec<u8>)]) -> bool {
        panic_always()
    }
    fn update_state(&self, _: &Path, _: &dyn Fn(&[u8]) -> Vec<u8>) -> bool {
        panic_always()
    }
    fn is_dir(&self, _: &Path) -> bool {
        panic_always()
    }
    fn home(&self) -> Option<PathBuf> {
        panic_always()
    }
    fn choose_folder(&self) -> Result<Option<PathBuf>, Failure> {
        panic_always()
    }
    fn choose_save_path(&self, _: &SaveDialog) -> Result<Option<PathBuf>, Failure> {
        panic_always()
    }
    fn choose_program(&self, _: &str) -> Result<Option<PathBuf>, Failure> {
        panic_always()
    }
    fn lfs_pointers(&self, _: &Path) -> Vec<PathBuf> {
        panic_always()
    }
    fn highlight(&self, _: &HighlightRequest, _: u64, _: bool) -> Result<ParseResult, Failure> {
        panic_always()
    }
    fn copy(&self, _: ClipboardText) {
        panic_always()
    }
    fn paste(&self) -> ClipboardReadFn {
        panic_always()
    }
    fn list_project_files(
        &self,
        _: &Path,
        _: &SearchScope,
        _: &dyn Fn() -> bool,
    ) -> Result<ProjectFiles, Failure> {
        panic_always()
    }
    fn search_project(&self, _: &ProjectQuery, _: &(dyn Fn() -> bool + Sync)) -> ProjectMatches {
        panic_always()
    }
    fn has_matches(&self, _: &Path, _: &Replacement) -> bool {
        panic_always()
    }
    fn replace_in_file(&self, _: &Path, _: &Replacement) -> Result<usize, Failure> {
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
        _: PendingReply<Result<Value, Failure>>,
    ) {
        panic_always()
    }
    fn cancel_request(&self, _: SubscriptionId, _: RequestId) {
        panic_always()
    }
    fn find_or_install_server(
        &self,
        _: &ServerEntry,
        _: &Path,
        _: &dyn Fn() -> bool,
    ) -> Result<Vec<OsString>, Failure> {
        panic_always()
    }
    fn check_environment(&self, _: &str, _: &[ServerEntry]) -> Vec<Requirement> {
        panic_always()
    }
    fn grammar_faults(&self) -> Vec<GrammarFault> {
        panic_always()
    }
    fn restore_grammars(&self) -> Result<(), Failure> {
        panic_always()
    }
    fn install(&self, _: Installable) -> InstallResult {
        panic_always()
    }
    fn open_url(&self, _: &str) -> Result<(), Failure> {
        panic_always()
    }
    fn format(&self, _: &FormatJob) -> Result<String, FormatError> {
        panic_always()
    }
    fn project_code(&self, _: &FormatJob) -> Option<ProjectCode> {
        panic_always()
    }
    fn run_checks(&self, _: CheckJob, _: &dyn Fn() -> bool) -> CheckResults {
        panic_always()
    }
    fn picture(&self, _: &Path) -> Result<Picture, Failure> {
        panic_always()
    }
    fn video_preview(&self, _: &Path) -> Result<(Picture, String), Failure> {
        panic_always()
    }
    fn archive(
        &self,
        _: &Path,
        _: Format,
        _: &dyn Fn() -> bool,
    ) -> (Result<ArchiveContents, Failure>, String) {
        panic_always()
    }
    fn unpack(&self, _: &Path, _: Format) -> (Result<UnpackedArchive, Failure>, String) {
        panic_always()
    }
    fn open_externally(&self, _: &Path) -> Result<(), Failure> {
        panic_always()
    }
    fn git(&self, _: &Path, _: &GitArgs, _: Duration) -> Result<GitOutput, Failure> {
        panic_always()
    }
    fn git_refusal(&self) -> Option<Failure> {
        panic_always()
    }
    fn git_for_user(
        &self,
        _: &Path,
        _: &GitArgs,
        _: &crate::system::Observer,
    ) -> Result<crate::system::UserResult, Failure> {
        panic_always()
    }
    fn git_object(
        &self,
        _: &Path,
        _: &crate::system::ObjectRef,
    ) -> Result<crate::system::Object, Failure> {
        panic_always()
    }
    fn working_tree(&self, _: &Path, _: &Path) -> Result<String, Failure> {
        panic_always()
    }
    fn release_index(&self, _: &Path, _: &Path) -> Result<(), Failure> {
        panic_always()
    }
    fn make_point(
        &self,
        _: &Path,
        _: &Path,
        _: &str,
        _: &crate::system::Observer,
    ) -> Result<Option<crate::system::SavedPoint>, Failure> {
        panic_always()
    }
    fn line_counts(&self, _: &Path, _: &[RepoPath]) -> Vec<usize> {
        panic_always()
    }
    fn checkout(&self, _: &Path, _: &str, _: Option<&str>) -> Result<(), Failure> {
        panic_always()
    }
    fn request_info(
        &self,
        _: &MergeRequest,
        _: &str,
        _: &dyn Fn(),
    ) -> Result<Option<RequestInfo>, InfoRefusal> {
        panic_always()
    }
    fn is_request_closed(&self, _: &MergeRequest, _: &str) -> Result<Option<bool>, InfoRefusal> {
        panic_always()
    }
    fn request_head(
        &self,
        _: Option<&Path>,
        _: &MergeRequest,
        _: &str,
    ) -> Result<RequestHead, InfoRefusal> {
        panic_always()
    }
    fn prepare_request(
        &self,
        _: Option<&Path>,
        _: &MergeRequest,
        _: Option<RequestInfo>,
    ) -> Result<PreparedRequest, Failure> {
        panic_always()
    }
    fn refresh_request(
        &self,
        _: (&Path, &Path),
        _: &MergeRequest,
        _: Option<RequestInfo>,
        _: &ReviewCopy,
    ) -> Result<PreparedRequest, Failure> {
        panic_always()
    }
    fn check_dependencies(
        &self,
        _: &ReviewCopy,
        _: &PreparedRequest,
        _: &Path,
    ) -> Result<(), Failure> {
        panic_always()
    }
    fn lay_out_request(
        &self,
        _: &PreparedRequest,
        _: &Path,
        _: Option<Arc<ReviewCopy>>,
    ) -> Result<Arc<ReviewCopy>, Failure> {
        panic_always()
    }
    fn open_window(&self, _: &Path) -> Result<(), Failure> {
        panic_always()
    }
    fn preview(&self, _: &Path, _: &str, _: Images) -> (PreviewContent, Images) {
        panic_always()
    }
    fn markdown_page(&self, _: &Path) -> Result<Arc<Vec<Block>>, Failure> {
        panic_always()
    }
    fn pdf(&self, _: &Path) -> Result<(Document, Vec<(f32, f32)>), Failure> {
        panic_always()
    }
    fn page(&self, _: &Document, _: usize, _: usize) -> Option<Picture> {
        panic_always()
    }
    fn github_status(&self) -> crate::system::GithubStatus {
        panic_always()
    }
    fn gitlab_status(&self, _: &str, _: bool) -> crate::system::GitlabStatus {
        panic_always()
    }
    fn save_token(&self, _: &str, _: &str) -> Result<(), Failure> {
        panic_always()
    }
    fn stop_subscription(&self, _: SubscriptionId) {
        panic_always()
    }
}

/// Доводит работы до конца, но работа `lost_work` теряет поток. Возвращает, сколько раз это
/// случилось.
fn work_losing_thread(h: &mut Harness, lost_work: &str) -> usize {
    let mut lost_count = 0;
    h.work_with(|system, work| match work.name() == Some(lost_work) {
        true => {
            lost_count += 1;
            work.run(&PanickingSystem)
        }
        false => work.run(system),
    });

    lost_count
}

/// Если поток кадра видео потерян, вкладка сообщает "кадр не получен" и больше ничего не ждёт.
#[test]
fn video_tab_keeps_the_failure_of_a_lost_frame() {
    in_both_orders(&[("a.txt", "а\n"), ("clip.mp4", "кадр")], |h| {
        h.ask_open("clip.mp4", false);
        let shown_message =
            |h: &Harness| message(h, "clip.mp4").map(|(is_error, title, _)| (is_error, title));
        assert_eq!(work_losing_thread(h, "view"), 1, "поток кадра потерян");
        assert_eq!(
            shown_message(h),
            Some((true, t(UiText::FrameFailed).to_owned()))
        );
        for _ in 0..3 {
            h.wait(1000);
            assert_eq!(work_losing_thread(h, "view"), 0, "кадра больше не просят");
        }
        assert_eq!(
            shown_message(h),
            Some((true, t(UiText::FrameFailed).to_owned())),
            "держится"
        );
    });
}

/// Вместо двоичного файла без своего вида показана надпись с форматом и размером.
#[test]
fn binary_file_without_its_own_view_tells_its_format_and_size() {
    // В такой последовательности байт нет текста ни в одной кодировке.
    let bytes: Vec<u8> = (0..15_872)
        .map(|index| [0x00, 0xff, 0x80, 0x01][index % 4])
        .collect();
    in_both_orders(&[("a.txt", "а\n")], |h| {
        std::fs::create_dir_all(h.path("fonts")).unwrap();
        std::fs::write(h.path("fonts/a.woff2"), &bytes).unwrap();
        h.open("fonts/a.woff2", false);
        let texts: Vec<String> = h
            .exec
            .frame()
            .flat_map(harness::lines)
            .map(|(_, text)| text)
            .collect();
        let detail = format!("WOFF2 · {}", size(15_872));
        for expected in [t(UiText::BinaryFile), detail.as_str()] {
            assert!(
                texts.iter().any(|it| it == expected),
                "{expected}: {texts:?}"
            );
        }
    });
}

/// Исполняет работы до конца и возвращает, сколько из них разбирали предпросмотр.
fn count_preview_works(h: &mut Harness) -> usize {
    let mut count = 0;
    h.work_with(|system, work| {
        count += usize::from(work.name() == Some("preview"));
        work.run(system)
    });

    count
}

/// Скрытый предпросмотр не разбирает набранное. Когда его показывают снова, он один раз разбирает
/// нынешний текст.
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
        assert_eq!(count_preview_works(h), 0, "спрятан");
        h.wait(1000);
        assert_eq!(count_preview_works(h), 0);
        h.key("Ctrl+Shift+V");
        assert_eq!(count_preview_works(h), 1, "показан снова");
        let texts: Vec<String> = (h.rows(&preview_area(h.path("a.md"))).into_iter())
            .map(|(_, text)| text)
            .collect();
        assert!(
            texts.iter().any(|it| it == "A# а"),
            "набранный текст: {texts:?}"
        );
    });
}
