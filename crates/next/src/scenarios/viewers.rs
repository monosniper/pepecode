//! Просмотрщики: картинка, анимация, кадр видео подложным ffmpeg, архив, отказы, перечитывание,
//! переименование и закрытие вкладки.

use pepe_lib::{infra::util::size, keymap::pressed::press};
use pepe_ui::{
    draw::{Item, pen::ViewSpot},
    paint::{Tone, Zoom, ZoomButton},
    text::{Text as Label, t},
};

use super::harness::{Harness, both};
use crate::{
    exec::{
        At, Part,
        input::{Button, Cursor, Source},
        view::{Hot, Point, Sign},
    },
    need::msg::NeedMsg,
    viewers::view::{Viewed, ViewedView, view_area},
};

/// Картинка 4 на 2.
pub(super) const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x02, 0x08, 0x02, 0x00, 0x00, 0x00, 0xf0, 0xca, 0xea,
    0x34, 0x00, 0x00, 0x00, 0x12, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xe4, 0x12, 0x91, 0x63,
    0x80, 0x01, 0x26, 0x06, 0x24, 0x00, 0x00, 0x05, 0xda, 0x00, 0x40, 0xf9, 0xbb, 0x9d, 0x46, 0x00,
    0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// Анимация 2 на 1: два кадра, 50 и 100 мс.
const GIF: &[u8] = &[
    0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x02, 0x00, 0x01, 0x00, 0x81, 0x00, 0x00, 0xff, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x21, 0xff, 0x0b, 0x4e, 0x45, 0x54, 0x53,
    0x43, 0x41, 0x50, 0x45, 0x32, 0x2e, 0x30, 0x03, 0x01, 0x00, 0x00, 0x00, 0x21, 0xf9, 0x04, 0x04,
    0x05, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x01, 0x00, 0x00, 0x08, 0x05,
    0x00, 0x01, 0x00, 0x08, 0x08, 0x00, 0x21, 0xf9, 0x04, 0x05, 0x0a, 0x00, 0x02, 0x00, 0x2c, 0x01,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x81, 0xff, 0x00, 0x00, 0x00, 0x00, 0xff, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x08, 0x04, 0x00, 0x03, 0x04, 0x04, 0x00, 0x3b,
];

/// Архив: `a.txt` и `b/c.txt` без сжатия.
const ZIP: &[u8] = &[
    0x50, 0x4b, 0x03, 0x04, 0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x21, 0x00, 0x43, 0xbe,
    0xb7, 0xe8, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x61, 0x2e,
    0x74, 0x78, 0x74, 0x61, 0x50, 0x4b, 0x03, 0x04, 0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x21, 0x00, 0x79, 0x1a, 0xb2, 0xdb, 0x02, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x07, 0x00,
    0x00, 0x00, 0x62, 0x2f, 0x63, 0x2e, 0x74, 0x78, 0x74, 0x63, 0x63, 0x50, 0x4b, 0x01, 0x02, 0x14,
    0x03, 0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x21, 0x00, 0x43, 0xbe, 0xb7, 0xe8, 0x01,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x80, 0x01, 0x00, 0x00, 0x00, 0x00, 0x61, 0x2e, 0x74, 0x78, 0x74, 0x50, 0x4b,
    0x01, 0x02, 0x14, 0x03, 0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x21, 0x00, 0x79, 0x1a,
    0xb2, 0xdb, 0x02, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x01, 0x24, 0x00, 0x00, 0x00, 0x62, 0x2f, 0x63, 0x2e,
    0x74, 0x78, 0x74, 0x50, 0x4b, 0x05, 0x06, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02, 0x00, 0x68,
    0x00, 0x00, 0x00, 0x4b, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const FILES: &[(&str, &str)] = &[
    ("a.txt", "a\n"),
    ("bad.png", "не картинка"),
    ("clip.mp4", "кадр"),
    ("broken.mp4", "битое"),
    ("a.7z", "7z"),
];

/// Окружение проверено снова: этих программ нет.
fn without(h: &mut Harness, names: &[&str]) {
    h.absent(names);
    h.exec.send(NeedMsg::Recheck);
    h.settle();
}

/// Файлы проекта с байтами, которых строкой не задать.
fn binary(h: &Harness) {
    for (name, bytes) in [("a.png", PNG), ("a.gif", GIF), ("a.zip", ZIP)] {
        std::fs::write(h.path(name), bytes).unwrap();
    }
}

fn viewed(h: &Harness, name: &str) -> Option<ViewedView> {
    h.see::<Viewed>(&h.path(name)).cloned()
}

fn picture(h: &Harness, name: &str) -> Option<((usize, usize), usize, Option<String>)> {
    match viewed(h, name)? {
        ViewedView::Picture {
            size,
            frames,
            video,
            ..
        } => Some((size, frames, video)),
        _ => None,
    }
}

fn zoom(h: &Harness, name: &str) -> Option<Zoom> {
    match viewed(h, name)? {
        ViewedView::Picture { zoom, .. } => zoom,
        _ => None,
    }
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

/// Картинка и анимация встают видом; не картинка - надпись с причиной и отказ в строке статуса.
#[test]
fn picture_is_read_on_open_and_a_broken_one_says_why() {
    both(FILES, |h| {
        binary(h);
        h.open("a.png", false);
        assert_eq!(picture(h, "a.png"), Some(((4, 2), 0, None)));
        h.open("a.gif", false);
        assert_eq!(picture(h, "a.gif"), Some(((2, 1), 2, None)));
        h.open("bad.png", false);
        let (error, title, _) = note(h, "bad.png").expect("надпись");
        assert!(error);
        assert_eq!(title, t(Label::PictureUnreadable));
        let (said, tone) = h.notice().expect("отказ");
        assert!(said.starts_with(&h.path("bad.png").display().to_string()));
        assert_eq!(tone, Tone::Error);
        assert_eq!(viewed(h, "a.txt"), None, "у текста вида нет");
    });
}

/// Кадр видео даёт подложный ffmpeg; пока он готовится - надпись о ходе и знак работы.
#[test]
fn video_frame_comes_from_ffmpeg_with_its_info() {
    both(FILES, |h| {
        h.ask_open("clip.mp4", false);
        let finished = h.start();
        h.finish(finished);
        let getting = (false, t(Label::GettingFrame).to_owned(), String::new());
        assert_eq!(note(h, "clip.mp4"), Some(getting));
        assert_eq!(h.sign(), format!("{:?}", Sign::ReadingVideoFrame));
        h.settle();
        assert_eq!(
            picture(h, "clip.mp4"),
            Some(((2, 1), 0, Some("0:01 · h264".into())))
        );
        assert_eq!(h.sign(), "");
        h.open("broken.mp4", false);
        let (error, title, detail) = note(h, "broken.mp4").expect("надпись");
        assert_eq!((error, title), (true, t(Label::FrameFailed).to_owned()));
        assert_eq!(detail, t(Label::FfmpegNoFrame));
    });
}

/// Без ffmpeg кадра нет, о программе спрашивают; поставленная - кадр читается снова.
#[test]
fn video_without_ffmpeg_asks_for_it_and_reads_again_once_installed() {
    both(FILES, |h| {
        without(h, &["ffprobe", "ffmpeg"]);
        h.open("clip.mp4", false);
        let (error, title, detail) = note(h, "clip.mp4").expect("надпись");
        assert_eq!((error, title), (true, t(Label::FrameFailed).to_owned()));
        assert!(detail.contains("ffmpeg"), "{detail}");
        assert!(
            h.title().is_some_and(|it| it.contains("ffprobe")),
            "{:?}",
            h.title()
        );
        h.absent(&[]);
        h.key("Enter");
        h.settle();
        assert_eq!(h.title(), None);
        assert_eq!(picture(h, "clip.mp4").map(|it| it.0), Some((2, 1)));
    });
}

/// Архив: содержимое и имя места распаковки; формат, который читает только программа, -
/// отказ и вопрос о ней.
#[test]
fn archive_lists_its_files_and_a_7z_asks_for_its_program() {
    both(FILES, |h| {
        binary(h);
        h.open("a.zip", false);
        let Some(ViewedView::Archive { count, button, .. }) = viewed(h, "a.zip") else {
            panic!("{:?}", viewed(h, "a.zip"));
        };
        assert_eq!(count, Some(Ok(2)));
        assert!(button.contains('a'), "{button}");
        without(h, &["7z"]);
        h.open("a.7z", false);
        let Some(ViewedView::Archive { count, .. }) = viewed(h, "a.7z") else {
            panic!("{:?}", viewed(h, "a.7z"));
        };
        assert_eq!(count, Some(Err(t(Label::SevenZOnlyUnpack).into())));
        assert!(
            h.title().is_some_and(|it| it.contains("7z")),
            "{:?}",
            h.title()
        );
    });
}

/// Сменившаяся картинка читается заново: по слежке и, без её события, по фокусу окна.
#[test]
fn changed_picture_is_read_again_by_the_watch_and_on_focus() {
    both(FILES, |h| {
        binary(h);
        h.open("a.png", false);
        std::fs::write(h.path("a.png"), GIF).unwrap();
        h.watched(&["a.png"]);
        h.settle();
        assert_eq!(
            picture(h, "a.png").map(|it| it.0),
            Some((2, 1)),
            "по слежке"
        );
        std::fs::write(h.path("a.png"), PNG).unwrap();
        h.focus_window(false);
        h.focus_window(true);
        h.settle();
        assert_eq!(
            picture(h, "a.png").map(|it| it.0),
            Some((4, 2)),
            "по фокусу"
        );
    });
}

/// Переименованный едет за текстом, закрытый забыт; ответ закрытому отброшен.
#[test]
fn view_follows_a_rename_and_is_forgotten_with_its_tab() {
    both(FILES, |h| {
        binary(h);
        h.open("a.png", false);
        h.rename("a.png", "b.png");
        assert_eq!(
            picture(h, "b.png").map(|it| it.0),
            Some((4, 2)),
            "без чтения заново"
        );
        h.settle();
        assert_eq!(viewed(h, "a.png"), None);
        assert_eq!(picture(h, "b.png").map(|it| it.0), Some((4, 2)));
        h.close("b.png");
        h.settle();
        assert_eq!(viewed(h, "b.png"), None);
        h.ask_open("bad.png", false);
        let finished = h.start();
        h.finish(finished);
        h.close("bad.png");
        h.settle();
        assert_eq!(
            (viewed(h, "bad.png"), h.notice()),
            (None, None),
            "ответ закрытому"
        );
    });
}

/// Упавший просмотрщик читает виды открытых заново.
#[test]
fn reset_reads_the_views_again() {
    both(FILES, |h| {
        binary(h);
        h.open("a.png", false);
        h.panic_at(Part::Viewers, At::Handle, 0);
        h.open("a.gif", false);
        h.settle();
        h.assert_fell();
        assert_eq!(picture(h, "a.png").map(|it| it.0), Some((4, 2)));
        assert_eq!(picture(h, "a.gif").map(|it| it.1), Some(2));
    });
}

/// Клавиши вида: `+`, `-`, `0` - масштаб картинки; Enter распаковывает архив рядом, итог - в
/// строке статуса; набор текста отклонён, как в main.
#[test]
fn keys_zoom_the_picture_and_unpack_the_archive() {
    both(FILES, |h| {
        binary(h);
        h.open("a.png", false);
        h.key("Equal");
        assert!(
            zoom(h, "a.png").is_some_and(|zoom| zoom.scale > 1.0),
            "крупнее"
        );
        h.exec.key(&press::pressed("0"));
        assert_eq!(zoom(h, "a.png"), None, "вписана");
        h.key("A");
        assert_eq!(
            h.notice().map(|it| it.0.to_owned()),
            Some(t(Label::EditNotEditable).into())
        );
        h.open("a.zip", false);
        h.key("Enter");
        h.settle();
        assert!(h.path("a").join("b/c.txt").exists(), "распаковано");
        let said = h.notice().map(|it| it.0.to_owned()).unwrap_or_default();
        assert!(said.contains('a'), "{said}");
    });
}

/// Переименованная картинка держит масштаб.
#[test]
fn rename_keeps_the_zoom() {
    both(FILES, |h| {
        binary(h);
        h.open("a.png", false);
        h.key("Equal");
        let zoomed = zoom(h, "a.png");
        assert!(zoomed.is_some());
        h.rename("a.png", "b.png");
        h.settle();
        assert_eq!(zoom(h, "b.png"), zoomed);
        // Новое имя раньше прежнего: о нём говорят первым.
        h.rename("b.png", "0.png");
        h.settle();
        assert_eq!(zoom(h, "0.png"), zoomed);
    });
}

/// Кадр анимации в нарисованном виде файла `name`.
fn drawn_frame(h: &Harness, name: &str) -> Option<usize> {
    let area = view_area(h.path(name));
    let list = h.exec.drawn(&area).next()?;

    list.items().iter().find_map(|item| match item {
        Item::Zoomed { frame, .. } => Some(*frame),
        _ => None,
    })
}

/// Анимация идёт сроком, пока картинка на экране в активной панели; у скрытой вкладки и в
/// другой панели срока нет, там стоит первый кадр.
#[test]
fn animation_runs_only_on_screen() {
    both(FILES, |h| {
        binary(h);
        h.open("a.gif", false);
        assert_eq!(drawn_frame(h, "a.gif"), Some(0));
        let soon = h.exec.sleep_until();
        assert!(soon.is_some(), "кадр сменится сроком");
        h.wait(60);
        assert_eq!(drawn_frame(h, "a.gif"), Some(1), "второй кадр");
        h.open("a.txt", true);
        assert_eq!(h.exec.sleep_until(), None, "в другой панели срока нет");
        assert_eq!(drawn_frame(h, "a.gif"), Some(0));
        h.open("a.txt", false);
        assert_eq!(h.exec.sleep_until(), None, "у скрытой вкладки срока нет");
    });
}

/// Кнопки вида другой панели не подсвечиваются и руки не дают.
#[test]
fn other_pane_view_has_no_buttons() {
    both(FILES, |h| {
        binary(h);
        h.open("a.png", false);
        h.open("a.txt", true);
        let fit = spot(h, "a.png", t(Label::Fit));
        h.exec.pointer(fit);
        assert_eq!(h.exec.cursor(), Cursor::Default);
        let hot = h.see::<Hot>(&()).and_then(|hot| hot.over.clone());
        assert!(!matches!(hot, Some((_, Source::View(_)))), "{hot:?}");
    });
}

/// Распаковка, ответ на которую пришёл после закрытия архива, не начинается.
#[test]
fn closed_archive_is_not_unpacked() {
    both(FILES, |h| {
        h.open("a.7z", false);
        h.key("Enter");
        h.close("a.7z");
        h.settle();
        assert!(!h.path("a").exists());
    });
}

/// Подписи вида файла `name` по порядку рисования.
fn words(h: &Harness, name: &str) -> Vec<String> {
    let rows = h.rows(&view_area(h.path(name)));

    rows.into_iter().map(|(_, text)| text).collect()
}

/// Сколько примитивов в нарисованном виде файла `name`.
fn items(h: &Harness, name: &str) -> usize {
    let area = view_area(h.path(name));

    h.exec
        .drawn(&area)
        .next()
        .map_or(0, |list| list.items().len())
}

/// Середина подписи `text` вида файла `name`.
fn spot(h: &Harness, name: &str, text: &str) -> Point {
    h.label(&view_area(h.path(name)), text)
}

/// Вид картинки: полоса с именем, пилюля сведений, панель масштаба; под кнопкой - рука, над
/// картинкой - хватка; нажатия на кнопки масштабируют.
#[test]
fn picture_is_drawn_with_its_bar_pill_and_dock() {
    both(FILES, |h| {
        binary(h);
        h.open("a.png", false);
        let pill = format!("4 × 2 · PNG · {}", size(PNG.len() as u64));
        let drawn = words(h, "a.png");
        for word in ["a.png", pill.as_str(), "100%", t(Label::Fit)] {
            assert!(drawn.iter().any(|it| it == word), "{word}: {drawn:?}");
        }
        assert!(!drawn.iter().any(|it| it == t(Label::OpenInPlayer)));
        let area = view_area(h.path("a.png"));
        let place = h.exec.seen().place(&area).expect("место вида").1.rect;
        let rows = h.rows(&area);
        let name = rows
            .iter()
            .find(|(_, text)| text == "a.png")
            .expect("имя")
            .0;
        assert!(
            name.y < place.y + 5.0,
            "полоса - на отступе листа над текстом"
        );
        let fit = spot(h, "a.png", t(Label::Fit));
        let quiet = items(h, "a.png");
        h.exec.pointer(fit);
        assert_eq!(h.exec.cursor(), Cursor::Pointer);
        assert_eq!(
            items(h, "a.png"),
            quiet + 1,
            "подложка кнопки под указателем"
        );
        let hot = h.see::<Hot>(&()).and_then(|hot| hot.over.clone());
        let fit_source = Source::View(ViewSpot::Zoom(ZoomButton::Fit));
        assert_eq!(hot, Some((view_area(h.path("a.png")), fit_source)));
        h.exec.pointer(Point {
            x: fit.x,
            y: fit.y - 100.0,
        });
        assert_eq!(h.exec.cursor(), Cursor::Grab, "над картинкой - хватка");
        let percent = spot(h, "a.png", "100%");
        h.press(percent, Button::Left);
        let zoomed = zoom(h, "a.png").expect("масштаб задан");
        assert!(words(h, "a.png").contains(&format!("{:.0}%", zoomed.scale * 100.0)));
        h.press(fit, Button::Left);
        assert_eq!(zoom(h, "a.png"), None, "вписана");
    });
}

/// Кадр видео: кнопка проигрывателя в полосе и посреди кадра отдают файл программе системы.
#[test]
fn video_frame_plays_from_its_buttons() {
    both(FILES, |h| {
        h.open("clip.mp4", false);
        let pill = format!("2 × 1 · 0:01 · h264 · {}", size("кадр".len() as u64));
        let drawn = words(h, "clip.mp4");
        for word in ["clip.mp4", pill.as_str(), t(Label::OpenInPlayer)] {
            assert!(drawn.iter().any(|it| it == word), "{word}: {drawn:?}");
        }
        assert!(
            !drawn.iter().any(|it| it == t(Label::Fit)),
            "у кадра нет масштаба"
        );
        let player = spot(h, "clip.mp4", t(Label::OpenInPlayer));
        h.exec.pointer(player);
        assert_eq!(h.exec.cursor(), Cursor::Pointer);
        h.press(player, Button::Left);
        h.settle();
        assert_eq!(h.played(), [h.path("clip.mp4")]);
        let area = view_area(h.path("clip.mp4"));
        let place = h.exec.seen().place(&area).expect("место вида").1.rect;
        let middle = Point {
            x: place.x + place.width / 2.0,
            y: place.y + place.height / 2.0 + 15.0,
        };
        h.exec.pointer(middle);
        assert_eq!(h.exec.cursor(), Cursor::Pointer, "кнопка посреди кадра");
        h.press(middle, Button::Left);
        h.settle();
        assert_eq!(h.played(), [h.path("clip.mp4")]);
    });
}

/// Архив: карточка, таблица файлов, кнопка распаковки; на время распаковки кнопка отключена.
#[test]
fn archive_is_drawn_and_unpacks_from_its_button() {
    both(FILES, |h| {
        binary(h);
        h.open("a.zip", false);
        let Some(ViewedView::Archive { button, .. }) = viewed(h, "a.zip") else {
            panic!("{:?}", viewed(h, "a.zip"));
        };
        let drawn = words(h, "a.zip");
        for word in ["a.zip", "a.txt", "b/", "c.txt", button.as_str()] {
            assert!(drawn.iter().any(|it| it == word), "{word}: {drawn:?}");
        }
        let unpack = spot(h, "a.zip", &button);
        h.exec.pointer(unpack);
        assert_eq!(h.exec.cursor(), Cursor::Pointer);
        h.press(unpack, Button::Left);
        let busy = matches!(
            viewed(h, "a.zip"),
            Some(ViewedView::Archive {
                unpacking: true,
                ..
            })
        );
        assert!(busy, "распаковка идёт");
        h.exec.pointer(Point {
            x: unpack.x + 1.0,
            y: unpack.y,
        });
        assert_eq!(h.exec.cursor(), Cursor::Default, "отключена");
        h.settle();
        assert!(h.path("a").join("b/c.txt").exists(), "распаковано");
    });
}

/// Отказ чтения - надпись посреди вида с причиной.
#[test]
fn broken_picture_is_drawn_as_its_notice() {
    both(FILES, |h| {
        h.open("bad.png", false);
        let drawn = words(h, "bad.png");
        assert!(
            drawn.iter().any(|it| it == t(Label::PictureUnreadable)),
            "{drawn:?}"
        );
        assert!(drawn.iter().any(|it| it == "bad.png"), "{drawn:?}");
    });
}
