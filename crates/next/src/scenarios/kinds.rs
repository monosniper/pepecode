//! Виды файлов: вид вкладки по имени, вкладка видео под меню, потерянный кадр, двоичный файл без
//! вида, разбор Markdown только при показанном предпросмотре.

use std::{
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::{Buffer, Encoding, Entry, Snapshot};
use pepe_lib::{
    infra::util::size,
    lsp::registry::Entry as Served,
    viewers::{
        archive::{Format, Listing},
        pdf::Document,
        preview::Preview,
        preview_images::Images,
    },
};
use pepe_ui::{
    picture::Picture,
    text::{Text as Label, t},
};
use serde_json::Value;

use super::harness::{self, Harness, both};
use crate::{
    exec::{
        input::Button,
        view::{AreaId, Point},
        work::{Feed, Later, RequestId, SubId},
    },
    preview::view::{Aside, preview_area},
    viewers::view::{Viewed, ViewedView, view_area},
    world::{
        Bin, ChatSignal, ChatStart, CheckResults, Clip, DiskStamp, Grep, Grepped, Installed, Job,
        Missing, Note, ParseResult, Pasting, Prepared, Request, Requirement, RescuedFile,
        ServerSignal, Start, Swap, Target, Watched, World,
    },
};

fn viewed(h: &Harness, name: &str) -> Option<ViewedView> {
    h.see::<Viewed>(&h.path(name)).cloned()
}

fn note(h: &Harness, name: &str) -> Option<(bool, String, String)> {
    match viewed(h, name)? {
        ViewedView::Note {
            error,
            title,
            detail,
        } => Some((error, title, detail)),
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
    both(files, |h| {
        std::fs::write(h.path("a.png"), super::viewers::PNG).unwrap();
        h.open("a.PDF", false);
        let (error, title, _) = note(h, "a.PDF").expect("надпись PDF");
        assert!(error);
        assert_eq!(title, t(Label::PdfUnreadable), "PDF при любом регистре");
        h.open("a.tar.gz", false);
        assert!(
            matches!(viewed(h, "a.tar.gz"), Some(ViewedView::Archive { .. })),
            "{:?}",
            viewed(h, "a.tar.gz")
        );
        h.open("a.mp4", false);
        let video = |view| matches!(view, Some(ViewedView::Picture { video: Some(_), .. }));
        assert!(video(viewed(h, "a.mp4")), "{:?}", viewed(h, "a.mp4"));
        h.open("a.png", false);
        let picture = |view| matches!(view, Some(ViewedView::Picture { video: None, .. }));
        assert!(picture(viewed(h, "a.png")), "{:?}", viewed(h, "a.png"));
        h.open("a.php", false);
        assert_eq!(viewed(h, "a.php"), None, "текст");
        h.type_in("x");
        assert_eq!(h.text("a.php"), "x<?php\n", "текст правится");
        h.open("a.zip", false);
        assert!(matches!(
            viewed(h, "a.zip"),
            Some(ViewedView::Archive { .. })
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
    h.label(&view_area(h.path(name)), text)
}

/// Нажатия на кнопки кадра и проигрывателя под открытым меню достаются меню: оно закрывается,
/// проигрыватель не запускается.
#[test]
#[ignore = "ошибка: нажатие на кнопку проигрывания кадра или проигрывателя в полосе под открытым меню закрывает меню и запускает проигрыватель"]
fn player_under_a_menu_is_not_started() {
    both(&[("clip.mp4", "кадр")], |h| {
        h.open("clip.mp4", false);
        let player = spot(h, "clip.mp4", t(Label::OpenInPlayer));
        let place = h
            .exec
            .seen()
            .place(&view_area(h.path("clip.mp4")))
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
            h.press(at, Button::Left);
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

/// Край, у которого любое обращение роняет поток работы.
struct Fallen;

fn fall<T>() -> T {
    panic!("поток упал")
}

impl Bin for Fallen {
    fn put(&self, _: &Path) -> Result<Option<OsString>, String> {
        fall()
    }

    fn back(&self, _: &OsStr) -> Result<(), String> {
        fall()
    }
}

impl World for Fallen {
    fn now(&self) -> Instant {
        fall()
    }
    fn list(&self, _: &Path) -> io::Result<Vec<Entry>> {
        fall()
    }
    fn stamp(&self, _: &Path) -> io::Result<Option<DiskStamp>> {
        fall()
    }
    fn read(&self, _: &Path, _: Option<Encoding>) -> io::Result<(Buffer, DiskStamp)> {
        fall()
    }
    fn create(&self, _: &Path, _: &str) -> io::Result<()> {
        fall()
    }
    fn write(&self, _: &Snapshot) -> io::Result<DiskStamp> {
        fall()
    }
    fn settings(&self, _: &Path, _: &[(String, Option<String>)]) -> Result<String, String> {
        fall()
    }
    fn rescue(&self, _: &Path, _: &Snapshot) {
        fall()
    }
    fn rescued(&self, _: &Path) -> Vec<RescuedFile> {
        fall()
    }
    fn forget_rescued(&self, _: &Path, _: &[RescuedFile]) {
        fall()
    }
    fn recall(&self, _: &Path) -> Option<Vec<u8>> {
        fall()
    }
    fn keep(&self, _: &[(PathBuf, Vec<u8>)]) {
        fall()
    }
    fn is_dir(&self, _: &Path) -> bool {
        fall()
    }
    fn home(&self) -> Option<PathBuf> {
        fall()
    }
    fn choose_folder(&self) -> Option<PathBuf> {
        fall()
    }
    fn highlight(&self, _: &Request, _: u64) -> Result<ParseResult, String> {
        fall()
    }
    fn copy(&self, _: Clip) {
        fall()
    }
    fn paste(&self) -> Pasting {
        fall()
    }
    fn files(&self, _: &Path, _: &dyn Fn() -> bool) -> (Vec<PathBuf>, bool) {
        fall()
    }
    fn grep(&self, _: &Grep, _: &(dyn Fn() -> bool + Sync)) -> Grepped {
        fall()
    }
    fn fits(&self, _: &Path, _: &Swap) -> bool {
        fall()
    }
    fn swap(&self, _: &Path, _: &Swap) -> Result<usize, String> {
        fall()
    }
    fn watch(&self, _: PathBuf, _: Feed<Watched>) {
        fall()
    }
    fn serve(&self, _: Start, _: Feed<ServerSignal>) {
        fall()
    }
    fn note(&self, _: SubId, _: Note) {
        fall()
    }
    fn ask(&self, _: SubId, _: &'static str, _: Value, _: Later<Result<Value, String>>) {
        fall()
    }
    fn withdraw(&self, _: SubId, _: RequestId) {
        fall()
    }
    fn script(&self, _: &Path, _: &str) -> Result<PathBuf, String> {
        fall()
    }
    fn chat(&self, _: ChatStart, _: Feed<ChatSignal>) {
        fall()
    }
    fn say(&self, _: SubId, _: &str) {
        fall()
    }
    fn permit(&self, _: SubId, _: &str, _: Option<Value>) {
        fall()
    }
    fn chats(&self, _: &Path) -> Vec<(PathBuf, String)> {
        fall()
    }
    fn provide(&self, _: &Served) -> Result<Vec<OsString>, String> {
        fall()
    }
    fn survey(&self, _: &str, _: &[Served]) -> Vec<Requirement> {
        fall()
    }
    fn install(&self, _: Missing) -> Installed {
        fall()
    }
    fn browse(&self, _: &str) -> Result<(), String> {
        fall()
    }
    fn inspect(&self, _: Job) -> CheckResults {
        fall()
    }
    fn picture(&self, _: &Path) -> Result<Picture, String> {
        fall()
    }
    fn video(&self, _: &Path) -> Result<(Picture, String), String> {
        fall()
    }
    fn archive(&self, _: &Path, _: Format) -> (Result<Listing, String>, String) {
        fall()
    }
    fn unpack(&self, _: &Path, _: Format) -> (Result<PathBuf, String>, String) {
        fall()
    }
    fn play(&self, _: &Path) -> Result<(), String> {
        fall()
    }
    fn git(&self, _: &Path, _: &[&str], _: Duration) -> Result<String, String> {
        fall()
    }
    fn checkout(&self, _: &Path, _: &str, _: bool) -> Result<(), String> {
        fall()
    }
    fn prepare(&self, _: Option<&Path>, _: &Target, _: &dyn Fn(usize)) -> Prepared {
        fall()
    }
    fn launch(&self, _: &Path, _: Option<&str>, _: Option<&str>) -> Result<(), String> {
        fall()
    }
    fn preview(&self, _: &Path, _: &str, _: Images) -> (Preview, Images) {
        fall()
    }
    fn pdf(&self, _: &Path) -> Result<(Document, Vec<(f32, f32)>), String> {
        fall()
    }
    fn page(&self, _: &Document, _: usize, _: usize) -> Option<Picture> {
        fall()
    }
    fn connections(&self, _: Option<&Path>, _: &str) -> String {
        fall()
    }
    fn stop(&self, _: SubId) {
        fall()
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
                    work.run(&Fallen)
                }
                false => work.run(&*h.world),
            });
        let done: Vec<_> = done.collect();
        h.finish(done);
        if !h.exec.arrive() && idle {
            return fallen;
        }
    }
}

/// Поток кадра видео потерян: вкладка говорит "кадр не получен" и держит это.
#[test]
fn video_tab_keeps_the_failure_of_a_lost_frame() {
    both(&[("a.txt", "а\n"), ("clip.mp4", "кадр")], |h| {
        h.ask_open("clip.mp4", false);
        let getting = |h: &Harness| note(h, "clip.mp4").map(|(error, title, _)| (error, title));
        assert_eq!(work_losing(h, "view"), 1, "поток кадра потерян");
        assert_eq!(getting(h), Some((true, t(Label::FrameFailed).to_owned())));
        h.wait(1000);
        h.settle();
        assert_eq!(
            getting(h),
            Some((true, t(Label::FrameFailed).to_owned())),
            "держится"
        );
    });
}

/// Нетекстовый файл без своего вида показан надписью "двоичный файл" с форматом и размером по
/// отметке диска.
#[test]
#[ignore = "ошибка: двоичный файл без своего вида показан пустым текстом, а не надписью \"двоичный файл\" с форматом и размером"]
fn binary_file_without_its_own_view_tells_its_format_and_size() {
    // Байты не текста ни в одной кодировке.
    let font: Vec<u8> = (0..15_872)
        .map(|at| [0x00, 0xff, 0x80, 0x01][at % 4])
        .collect();
    both(&[("a.txt", "а\n")], |h| {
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
        for word in [t(Label::BinaryFile), detail.as_str()] {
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
        let done: Vec<_> = works.into_iter().map(|work| work.run(&*h.world)).collect();
        h.finish(done);
        if !h.exec.arrive() && idle {
            return count;
        }
    }
}

/// Спрятанный предпросмотр набор не разбирает; показанный снова - разбирает нынешний текст
/// один раз.
#[test]
fn hidden_preview_parses_nothing_and_shown_again_parses_the_text_once() {
    both(&[("a.md", "# а\n")], |h| {
        h.open("a.md", false);
        assert!(
            h.see::<Aside>(&()).is_some_and(Option::is_some),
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
