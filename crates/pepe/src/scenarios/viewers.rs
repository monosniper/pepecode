//! Просмотрщики: картинка, анимация, кадр видео поддельным ffmpeg, архив, отказы, перечитывание,
//! переименование и закрытие вкладки.

use pepe_lib::{infra::util::size, keymap::key_press::press};
use pepe_ui::{
    draw::{
        Item,
        buttons::ZoomButton,
        parts::{Tone, ViewerSpot, ZoomState},
    },
    text::{UiText, t},
};

use super::harness::{Harness, in_both_orders};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon, DOUBLE_CLICK_TIME, HitSpot},
        view::{Point, PointerTarget, WorkIndicator},
    },
    requirements::msg::RequirementsMsg,
    viewers::view::{ViewerContent, ViewerContentView, viewer_area},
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
    h.set_missing_programs(names);
    h.exec.send(RequirementsMsg::Recheck);
    h.settle();
}

/// Файлы проекта с байтами, которых строкой не задать.
fn binary(h: &Harness) {
    for (name, bytes) in [("a.png", PNG), ("a.gif", GIF), ("a.zip", ZIP)] {
        std::fs::write(h.path(name), bytes).unwrap();
    }
}

fn viewed(h: &Harness, name: &str) -> Option<ViewerContentView> {
    h.see::<ViewerContent>(&h.path(name)).cloned()
}

fn picture(h: &Harness, name: &str) -> Option<((usize, usize), usize, Option<String>)> {
    match viewed(h, name)? {
        ViewerContentView::Picture {
            size,
            frames,
            video,
            ..
        } => Some((size, frames, video)),
        _ => None,
    }
}

fn zoom(h: &Harness, name: &str) -> Option<ZoomState> {
    match viewed(h, name)? {
        ViewerContentView::Picture { zoom, .. } => zoom,
        _ => None,
    }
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

/// Картинка и анимация встают видом; не картинка - надпись с причиной и отказ в строке статуса.
#[test]
fn picture_is_read_on_open_and_a_broken_one_says_why() {
    in_both_orders(FILES, |h| {
        binary(h);
        h.open("a.png", false);
        assert_eq!(picture(h, "a.png"), Some(((4, 2), 0, None)));
        h.open("a.gif", false);
        assert_eq!(picture(h, "a.gif"), Some(((2, 1), 2, None)));
        h.open("bad.png", false);
        let (error, title, _) = note(h, "bad.png").expect("надпись");
        assert!(error);
        assert_eq!(title, t(UiText::PictureUnreadable));
        let (said, tone) = h.notice().expect("отказ");
        assert!(said.starts_with(&h.path("bad.png").display().to_string()));
        assert_eq!(tone, Tone::Error);
        assert_eq!(viewed(h, "a.txt"), None, "у текста вида нет");
    });
}

/// Кадр видео даёт поддельный ffmpeg; пока он готовится - надпись о ходе и значок работы.
#[test]
fn video_frame_comes_from_ffmpeg_with_its_info() {
    in_both_orders(FILES, |h| {
        h.ask_open("clip.mp4", false);
        let finished = h.run_works();
        h.finish(finished);
        let getting = (false, t(UiText::GettingFrame).to_owned(), String::new());
        assert_eq!(note(h, "clip.mp4"), Some(getting));
        assert_eq!(
            h.indicator(),
            format!("{:?}", WorkIndicator::ReadingVideoFrame)
        );
        h.settle();
        assert_eq!(
            picture(h, "clip.mp4"),
            Some(((2, 1), 0, Some("0:01 · h264".into())))
        );
        assert_eq!(h.indicator(), "");
        h.open("broken.mp4", false);
        let (error, title, detail) = note(h, "broken.mp4").expect("надпись");
        assert_eq!((error, title), (true, t(UiText::FrameFailed).to_owned()));
        assert_eq!(detail, t(UiText::FfmpegNoFrame));
    });
}

/// Без ffmpeg кадра нет, о программе спрашивают; поставленная - кадр читается снова.
#[test]
fn video_without_ffmpeg_asks_for_it_and_reads_again_once_installed() {
    in_both_orders(FILES, |h| {
        without(h, &["ffprobe", "ffmpeg"]);
        h.open("clip.mp4", false);
        let (error, title, detail) = note(h, "clip.mp4").expect("надпись");
        assert_eq!((error, title), (true, t(UiText::FrameFailed).to_owned()));
        assert!(detail.contains("ffmpeg"), "{detail}");
        assert!(
            h.title().is_some_and(|it| it.contains("ffprobe")),
            "{:?}",
            h.title()
        );
        h.set_missing_programs(&[]);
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
    in_both_orders(FILES, |h| {
        binary(h);
        h.open("a.zip", false);
        let Some(ViewerContentView::Archive { count, button, .. }) = viewed(h, "a.zip") else {
            panic!("{:?}", viewed(h, "a.zip"));
        };
        assert_eq!(count, Some(Ok(2)));
        assert!(button.contains('a'), "{button}");
        without(h, &["7z"]);
        h.open("a.7z", false);
        let Some(ViewerContentView::Archive { count, .. }) = viewed(h, "a.7z") else {
            panic!("{:?}", viewed(h, "a.7z"));
        };
        assert_eq!(count, Some(Err(t(UiText::SevenZOnlyUnpack).into())));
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
    in_both_orders(FILES, |h| {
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

/// Вид переименованного следует за текстом, закрытый забыт; ответ закрытому отброшен.
#[test]
fn view_follows_a_rename_and_is_forgotten_with_its_tab() {
    in_both_orders(FILES, |h| {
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
        let finished = h.run_works();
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

/// Запаниковавший просмотрщик читает виды открытых заново.
#[test]
fn reset_reads_the_views_again() {
    in_both_orders(FILES, |h| {
        binary(h);
        h.open("a.png", false);
        h.panic_at(ComponentId::Viewers, ComponentCall::Handle, 0);
        h.open("a.gif", false);
        h.settle();
        h.assert_panicked();
        assert_eq!(picture(h, "a.png").map(|it| it.0), Some((4, 2)));
        assert_eq!(picture(h, "a.gif").map(|it| it.1), Some(2));
    });
}

/// Клавиши вида: `+`, `-`, `0` - масштаб картинки; Enter распаковывает архив рядом, итог - в
/// строке статуса; набор текста отклонён.
#[test]
fn keys_zoom_the_picture_and_unpack_the_archive() {
    in_both_orders(FILES, |h| {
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
            Some(t(UiText::EditNotEditable).into())
        );
        h.open("a.zip", false);
        h.key("Enter");
        h.settle();
        assert!(h.path("a").join("b/c.txt").exists(), "распаковано");
        let said = h.notice().map(|it| it.0.to_owned()).unwrap_or_default();
        assert!(said.contains('a'), "{said}");
    });
}

/// Строка статуса у картинки - её размер и действующий масштаб, у кадра видео - и сведения о
/// нём.
#[test]
fn status_tells_the_size_and_the_zoom_of_a_picture() {
    in_both_orders(FILES, |h| {
        binary(h);
        let status = |h: &Harness| {
            let rows = h.rows(&crate::status::view::STATUS_AREA);
            let size = rows.into_iter().map(|(_, text)| text);

            size.filter(|text| text.contains('x') && text.ends_with('%'))
                .collect::<Vec<_>>()
        };
        h.open("a.png", false);
        h.settle();
        assert_eq!(
            status(h),
            ["4x2 · 100%"],
            "вписанная мелкая - не крупнее себя"
        );
        h.key("Equal");
        h.settle();
        assert_eq!(status(h), ["4x2 · 125%"]);
        h.key("Equal");
        h.settle();
        assert_eq!(status(h), ["4x2 · 156%"]);
        h.exec.key(&press::pressed("0"));
        h.settle();
        assert_eq!(status(h), ["4x2 · 100%"]);
        h.open("clip.mp4", false);
        h.settle();
        let video = status(h);
        assert!(
            video.len() == 1 && video[0].starts_with("2x1 · 0:01 · h264 · "),
            "{video:?}"
        );
        h.open("a.txt", false);
        h.settle();
        assert!(status(h).is_empty(), "у текста - нет");
    });
}

/// Переименованная картинка держит масштаб.
#[test]
fn rename_keeps_the_zoom() {
    in_both_orders(FILES, |h| {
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
    let area = viewer_area(h.path(name));
    let list = h.exec.drawn(&area).next()?;

    list.items().iter().find_map(|item| match item {
        Item::ZoomedPicture { frame, .. } => Some(*frame),
        _ => None,
    })
}

/// Анимация идёт сроком, пока картинка на экране в активной панели; у скрытой вкладки и в
/// другой панели срока нет, там стоит первый кадр.
#[test]
fn animation_runs_only_on_screen() {
    in_both_orders(FILES, |h| {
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
    in_both_orders(FILES, |h| {
        binary(h);
        h.open("a.png", false);
        h.open("a.txt", true);
        let fit = spot(h, "a.png", t(UiText::Fit));
        h.exec.move_pointer(fit);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        let hovered = h
            .see::<PointerTarget>(&())
            .and_then(|hovered_spot| hovered_spot.hovered.clone());
        assert!(
            !matches!(hovered, Some((_, HitSpot::Viewer(_)))),
            "{hovered:?}"
        );
    });
}

/// Распаковка, ответ на которую пришёл после закрытия архива, не начинается.
#[test]
fn closed_archive_is_not_unpacked() {
    in_both_orders(FILES, |h| {
        h.open("a.7z", false);
        h.key("Enter");
        h.close("a.7z");
        h.settle();
        assert!(!h.path("a").exists());
    });
}

/// Подписи вида файла `name` по порядку рисования.
fn words(h: &Harness, name: &str) -> Vec<String> {
    let rows = h.rows(&viewer_area(h.path(name)));

    rows.into_iter().map(|(_, text)| text).collect()
}

/// Сколько примитивов в нарисованном виде файла `name`.
fn items(h: &Harness, name: &str) -> usize {
    let area = viewer_area(h.path(name));

    h.exec
        .drawn(&area)
        .next()
        .map_or(0, |list| list.items().len())
}

/// Середина подписи `text` вида файла `name`.
fn spot(h: &Harness, name: &str, text: &str) -> Point {
    h.label(&viewer_area(h.path(name)), text)
}

/// Вид картинки: полоса с именем, пилюля сведений, панель масштаба; под кнопкой - рука, над
/// картинкой - хватка; нажатия на кнопки масштабируют.
#[test]
fn picture_is_drawn_with_its_bar_pill_and_dock() {
    in_both_orders(FILES, |h| {
        binary(h);
        h.open("a.png", false);
        let pill = format!("4 × 2 · PNG · {}", size(PNG.len() as u64));
        let drawn = words(h, "a.png");
        for word in ["a.png", pill.as_str(), "100%", t(UiText::Fit)] {
            assert!(drawn.iter().any(|it| it == word), "{word}: {drawn:?}");
        }
        assert!(!drawn.iter().any(|it| it == t(UiText::OpenInPlayer)));
        let area = viewer_area(h.path("a.png"));
        let place = h.exec.views().place(&area).expect("место вида").1.rect;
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
        let fit = spot(h, "a.png", t(UiText::Fit));
        let quiet = items(h, "a.png");
        h.exec.move_pointer(fit);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        assert_eq!(
            items(h, "a.png"),
            quiet + 1,
            "подложка кнопки под указателем"
        );
        let hovered = h
            .see::<PointerTarget>(&())
            .and_then(|hovered_spot| hovered_spot.hovered.clone());
        let fit_source = HitSpot::Viewer(ViewerSpot::Zoom(ZoomButton::Fit));
        assert_eq!(hovered, Some((viewer_area(h.path("a.png")), fit_source)));
        h.exec.move_pointer(Point {
            x: fit.x,
            y: fit.y - 100.0,
        });
        assert_eq!(
            h.exec.cursor_icon(),
            CursorIcon::Grab,
            "над картинкой - хватка"
        );
        let percent = spot(h, "a.png", "100%");
        h.click_at(percent, Button::Left);
        let zoomed = zoom(h, "a.png").expect("масштаб задан");
        assert!(words(h, "a.png").contains(&format!("{:.0}%", zoomed.scale * 100.0)));
        h.click_at(fit, Button::Left);
        assert_eq!(zoom(h, "a.png"), None, "вписана");
    });
}

/// Кнопка масштаба картинки другой панели нажатием только выбирает панель; следующее нажатие -
/// уже кнопке.
#[test]
fn other_pane_zoom_button_press_only_picks_the_pane() {
    in_both_orders(FILES, |h| {
        binary(h);
        h.open("a.png", false);
        h.open("a.txt", true);
        let percent = spot(h, "a.png", "100%");
        h.click_at(percent, Button::Left);
        assert_eq!(h.focus(), viewer_area(h.path("a.png")), "панель выбрана");
        assert_eq!(zoom(h, "a.png"), None, "масштаб прежний");
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.click_at(percent, Button::Left);
        assert!(
            zoom(h, "a.png").is_some(),
            "кнопка активной панели нажимается"
        );
    });
}

/// Кадр видео: кнопка проигрывателя в полосе и посреди кадра отдают файл программе системы.
#[test]
fn video_frame_plays_from_its_buttons() {
    in_both_orders(FILES, |h| {
        h.open("clip.mp4", false);
        let pill = format!("2 × 1 · 0:01 · h264 · {}", size("кадр".len() as u64));
        let drawn = words(h, "clip.mp4");
        for word in ["clip.mp4", pill.as_str(), t(UiText::OpenInPlayer)] {
            assert!(drawn.iter().any(|it| it == word), "{word}: {drawn:?}");
        }
        assert!(
            !drawn.iter().any(|it| it == t(UiText::Fit)),
            "у кадра нет масштаба"
        );
        let player = spot(h, "clip.mp4", t(UiText::OpenInPlayer));
        h.exec.move_pointer(player);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(player, Button::Left);
        h.settle();
        assert_eq!(h.externally_opened(), [h.path("clip.mp4")]);
        let area = viewer_area(h.path("clip.mp4"));
        let place = h.exec.views().place(&area).expect("место вида").1.rect;
        let middle = Point {
            x: place.x + place.width / 2.0,
            y: place.y + place.height / 2.0 + 15.0,
        };
        h.exec.move_pointer(middle);
        assert_eq!(
            h.exec.cursor_icon(),
            CursorIcon::Pointer,
            "кнопка посреди кадра"
        );
        h.click_at(middle, Button::Left);
        h.settle();
        assert_eq!(h.externally_opened(), [h.path("clip.mp4")]);
    });
}

/// Архив: карточка, таблица файлов, кнопка распаковки; на время распаковки кнопка отключена.
#[test]
fn archive_is_drawn_and_unpacks_from_its_button() {
    in_both_orders(FILES, |h| {
        binary(h);
        h.open("a.zip", false);
        let Some(ViewerContentView::Archive { button, .. }) = viewed(h, "a.zip") else {
            panic!("{:?}", viewed(h, "a.zip"));
        };
        let drawn = words(h, "a.zip");
        for word in ["a.zip", "a.txt", "b/", "c.txt", button.as_str()] {
            assert!(drawn.iter().any(|it| it == word), "{word}: {drawn:?}");
        }
        let unpack = spot(h, "a.zip", &button);
        h.exec.move_pointer(unpack);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(unpack, Button::Left);
        let busy = matches!(
            viewed(h, "a.zip"),
            Some(ViewerContentView::Archive {
                unpacking: true,
                ..
            })
        );
        assert!(busy, "распаковка идёт");
        h.exec.move_pointer(Point {
            x: unpack.x + 1.0,
            y: unpack.y,
        });
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default, "отключена");
        h.settle();
        assert!(h.path("a").join("b/c.txt").exists(), "распаковано");
    });
}

/// Отказ чтения - надпись посреди вида с причиной.
#[test]
fn broken_picture_is_drawn_as_its_notice() {
    in_both_orders(FILES, |h| {
        h.open("bad.png", false);
        let drawn = words(h, "bad.png");
        assert!(
            drawn.iter().any(|it| it == t(UiText::PictureUnreadable)),
            "{drawn:?}"
        );
        assert!(drawn.iter().any(|it| it == "bad.png"), "{drawn:?}");
    });
}

/// PDF из `pages` страниц 140 на 40 пунктов с чёрным квадратом.
fn pdf(pages: usize) -> Vec<u8> {
    let content = "0 0 0 rg 0 0 20 20 re f";
    let kids: Vec<String> = (0..pages).map(|at| format!("{} 0 R", 3 + 2 * at)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {pages} >>",
            kids.join(" ")
        ),
    ];
    for at in 0..pages {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 140 40] /Contents {} 0 R >>",
            4 + 2 * at
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
    }
    let mut file = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(file.len());
        file += &format!("{} 0 obj\n{object}\nendobj\n", index + 1);
    }
    let table = file.len();
    file += &format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for offset in offsets {
        file += &format!("{offset:010} 00000 n \n");
    }
    file += &format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n",
        objects.len() + 1
    );

    file.into_bytes()
}

const PDFS: &[(&str, &str)] = &[("a.txt", "a\n"), ("bad.pdf", "не PDF")];

/// Документ из 30 страниц - `a.pdf`, из двух - `b.pdf`.
fn write_pdfs(h: &Harness) {
    std::fs::write(h.path("a.pdf"), pdf(30)).unwrap();
    std::fs::write(h.path("b.pdf"), pdf(2)).unwrap();
}

/// Опубликованное о PDF `name`: страниц, страница посередине, верх страниц и полосы.
fn pdf_position(h: &Harness, name: &str) -> Option<(Option<usize>, usize, f64, f64)> {
    match viewed(h, name)? {
        ViewerContentView::Pdf {
            pages,
            current,
            top,
            thumbnails_top: strip,
            ..
        } => Some((pages, current, top, strip)),
        _ => None,
    }
}

/// Нарисованные страницы (номер и ширина) и миниатюры PDF `name`.
fn drawn_pages(h: &Harness, name: &str) -> (Vec<(usize, usize)>, Vec<usize>) {
    match viewed(h, name) {
        Some(ViewerContentView::Pdf { drawn, thumbs, .. }) => (drawn, thumbs),
        other => panic!("{other:?}"),
    }
}

/// Место вида файла `name`.
fn view_rect(h: &Harness, name: &str) -> crate::exec::view::Rect {
    let area = viewer_area(h.path(name));

    h.exec.views().place(&area).expect("место вида").1.rect
}

/// Середина номера миниатюры `number` в нарисованном виде файла `name`: номера, кроме
/// текущего, приглушены, и `rows` их не видит.
fn thumb(h: &Harness, name: &str, number: usize) -> Point {
    let area = viewer_area(h.path(name));
    let list = h.exec.drawn(&area).next().expect("вид нарисован");
    let texts = list.texts();
    let found = texts.iter().find(|it| it.text == number.to_string());
    let found = found.unwrap_or_else(|| panic!("{number}: {texts:?}"));

    Point {
        x: f64::from(found.left + found.width / 2.0),
        y: f64::from(found.top) + 10.0,
    }
}

/// Ширины страниц и миниатюр в нарисованном виде файла `name`.
fn page_widths(h: &Harness, name: &str) -> Vec<usize> {
    let area = viewer_area(h.path(name));
    let list = h.exec.drawn(&area).next().expect("вид нарисован");

    list.items()
        .iter()
        .filter_map(|item| match item {
            Item::Page { picture, .. } => Some(picture.width),
            _ => None,
        })
        .collect()
}

/// PDF открывается с первой страницы: рисуются только видимые страницы и миниатюры; в полосе
/// над видом - число страниц и текущая, она же - в строке статуса.
#[test]
fn pdf_opens_and_draws_only_what_is_seen() {
    in_both_orders(PDFS, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        let (pages, current, _, _) = pdf_position(h, "a.pdf").unwrap();
        assert_eq!(pages, Some(30));
        assert!(current < 3, "страница посередине видимого: {current}");
        let shown = format!("стр. {} из 30", current + 1);
        let (drawn, thumbs) = drawn_pages(h, "a.pdf");
        assert!(!drawn.is_empty() && drawn.len() < 10, "{drawn:?}");
        assert!(drawn.iter().all(|(page, _)| *page < 10), "{drawn:?}");
        assert!(thumbs.contains(&0) && thumbs.len() < 30, "{thumbs:?}");
        let asked = h.pages();
        assert_eq!(asked.len(), drawn.len() + thumbs.len(), "{asked:?}");
        let words = words(h, "a.pdf");
        let pages = pepe_ui::text::Phrase::Count(pepe_ui::text::CountNoun::Pages, 30).to_string();
        for word in ["a.pdf", pages.as_str(), shown.as_str()] {
            assert!(words.iter().any(|it| it == word), "{word}: {words:?}");
        }
        thumb(h, "a.pdf", 1);
        let status = h.rows(&crate::status::view::STATUS_AREA);
        assert!(status.iter().any(|(_, text)| *text == shown), "{status:?}");
        assert!(page_widths(h, "a.pdf").len() == drawn.len() + thumbs.len());
    });
}

/// Клавиши листают страницы с плавной прокруткой: место встаёт сразу, страница посередине и видимое
/// меняются сроком, пока страницы прокручиваются; далёкие забыты.
#[test]
fn keys_scroll_pages_and_the_middle_page_follows_by_deadline() {
    in_both_orders(PDFS, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        h.pages();
        let first = pdf_position(h, "a.pdf").unwrap().1;
        for _ in 0..3 {
            h.key("PageDown");
        }
        let (_, current, top, _) = pdf_position(h, "a.pdf").unwrap();
        assert!(top > 0.0, "место встало сразу");
        assert_eq!(current, first, "страница посередине - по нарисованному");
        assert!(h.exec.sleep_until().is_some(), "доезд - сроком");
        h.wait(30);
        h.settle();
        let middle = pdf_position(h, "a.pdf").unwrap().1;
        h.wait(2000);
        h.settle();
        let last = pdf_position(h, "a.pdf").unwrap().1;
        assert!(
            first < middle && middle < last,
            "посреди доезда: {first} {middle} {last}"
        );
        h.key("End");
        h.wait(2000);
        h.settle();
        let end = pdf_position(h, "a.pdf").unwrap().1;
        assert!((27..30).contains(&end), "посередине у конца: {end}");
        assert_eq!(h.exec.sleep_until(), None, "доехали");
        let (drawn, thumbs) = drawn_pages(h, "a.pdf");
        assert!(drawn.iter().all(|(page, _)| *page >= 20), "{drawn:?}");
        assert!(drawn.iter().any(|(page, _)| *page == 29), "{drawn:?}");
        assert!(thumbs.contains(&end), "полоса подъехала: {thumbs:?}");
        assert!(pdf_position(h, "a.pdf").unwrap().3 > 0.0);
        h.key("Home");
        h.wait(2000);
        h.settle();
        assert_eq!(pdf_position(h, "a.pdf").unwrap().1, first);
        let words = words(h, "a.pdf");
        let shown = format!("стр. {} из 30", first + 1);
        assert!(words.contains(&shown), "{words:?}");
    });
}

/// Страницы, которые ушли с экрана раньше, чем их нарисовали, не рисуются.
#[test]
fn pages_scrolled_out_of_sight_are_not_drawn() {
    in_both_orders(PDFS, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        h.pages();
        h.key("End");
        h.wait(30);
        h.key("Home");
        h.wait(30);
        h.settle();
        let drawn = h.pages();
        assert!(drawn.iter().all(|(page, _)| *page < 20), "{drawn:?}");
        let (pages, thumbs) = drawn_pages(h, "a.pdf");
        assert!(pages.iter().all(|(page, _)| *page < 10), "{pages:?}");
        assert!(thumbs.iter().all(|page| *page < 20), "{thumbs:?}");
    });
}

/// Колесо листает ту часть, над которой указатель: страницы или полосу миниатюр.
#[test]
fn wheel_scrolls_the_part_under_the_pointer() {
    in_both_orders(PDFS, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        let first = pdf_position(h, "a.pdf").unwrap().1;
        let rect = view_rect(h, "a.pdf");
        let strip = Point {
            x: rect.x + rect.width - 20.0,
            y: rect.y + rect.height / 2.0,
        };
        h.wheel(strip, 3.0);
        h.wait(1000);
        h.settle();
        let (_, current, top, strip_top) = pdf_position(h, "a.pdf").unwrap();
        assert_eq!((current, top), (first, 0.0), "страницы стоят");
        assert!(strip_top > 0.0, "полоса уехала");
        let pages = Point {
            x: rect.x + 40.0,
            y: rect.y + rect.height / 2.0,
        };
        h.wheel(pages, 3.0);
        h.wait(1000);
        h.settle();
        assert!(pdf_position(h, "a.pdf").unwrap().2 > 0.0, "страницы уехали");
    });
}

/// Миниатюра: рука и подсветка под указателем, нажатие ставит страницы на её страницу сразу.
#[test]
fn thumb_press_goes_to_its_page() {
    in_both_orders(PDFS, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        let third = thumb(h, "a.pdf", 3);
        let quiet = items(h, "a.pdf");
        h.exec.move_pointer(third);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        let hovered = h
            .see::<PointerTarget>(&())
            .and_then(|hovered_spot| hovered_spot.hovered.clone());
        let thumb = HitSpot::Viewer(ViewerSpot::Thumb(2));
        assert_eq!(hovered, Some((viewer_area(h.path("a.pdf")), thumb)));
        assert_eq!(
            items(h, "a.pdf"),
            quiet,
            "кольцо ярче - то же число примитивов"
        );
        h.click_at(third, Button::Left);
        h.settle();
        let (_, current, top, _) = pdf_position(h, "a.pdf").unwrap();
        assert!(top > 0.0 && current >= 2, "{current} {top}");
        h.wait(1000);
        assert_eq!(pdf_position(h, "a.pdf").unwrap().1, current, "без доезда");
        let words = words(h, "a.pdf");
        let shown = format!("стр. {} из 30", current + 1);
        assert!(words.contains(&shown), "{words:?}");
        let rect = view_rect(h, "a.pdf");
        h.exec.move_pointer(Point {
            x: rect.x + 40.0,
            y: rect.y + 40.0,
        });
        assert_eq!(
            h.exec.cursor_icon(),
            CursorIcon::Default,
            "над страницами - стрелка"
        );
    });
}

/// Сменилась ширина страниц: страница прежней ширины не рисуется, а просится заново.
#[test]
fn page_of_the_previous_width_is_asked_again() {
    in_both_orders(PDFS, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        let (before, _) = drawn_pages(h, "a.pdf");
        let width = before[0].1;
        h.pages();
        h.resize(1000.0, 500.0);
        let drawn = page_widths(h, "a.pdf");
        assert!(!drawn.contains(&width), "прежняя ширина: {drawn:?}");
        h.settle();
        let (after, _) = drawn_pages(h, "a.pdf");
        assert!(after[0].1 > width, "{after:?}");
        assert!(h.pages().iter().any(|(_, it)| *it == after[0].1));
        assert!(page_widths(h, "a.pdf").contains(&after[0].1));
    });
}

/// Сменился размер кода: ширина страниц - по ширине символа кода, они просятся заново.
#[test]
fn code_size_asks_pages_again() {
    in_both_orders(PDFS, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        let width = drawn_pages(h, "a.pdf").0[0].1;
        h.configure(|settings| settings.code_size = Some(26.0));
        h.settle();
        let (after, _) = drawn_pages(h, "a.pdf");
        assert!(after[0].1 < width, "{after:?}");
        assert!(page_widths(h, "a.pdf").contains(&after[0].1));
    });
}

/// Не PDF - надпись с причиной и отказ в строке статуса.
#[test]
fn broken_pdf_says_why() {
    in_both_orders(PDFS, |h| {
        h.open("bad.pdf", false);
        let (error, title, _) = note(h, "bad.pdf").expect("надпись");
        assert!(error);
        assert_eq!(title, t(UiText::PdfUnreadable));
        let words = words(h, "bad.pdf");
        assert!(
            words.iter().any(|it| it == t(UiText::PdfUnreadable)),
            "{words:?}"
        );
        let (said, tone) = h.notice().expect("отказ");
        assert!(said.starts_with(&h.path("bad.pdf").display().to_string()));
        assert_eq!(tone, Tone::Error);
    });
}

/// Сменившийся на диске PDF читается заново: по слежке и по фокусу окна.
#[test]
fn changed_pdf_is_read_again() {
    in_both_orders(PDFS, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        std::fs::write(h.path("a.pdf"), pdf(5)).unwrap();
        h.watched(&["a.pdf"]);
        h.settle();
        assert_eq!(
            pdf_position(h, "a.pdf").and_then(|it| it.0),
            Some(5),
            "по слежке"
        );
        std::fs::write(h.path("a.pdf"), pdf(7)).unwrap();
        h.focus_window(false);
        h.focus_window(true);
        h.settle();
        assert_eq!(
            pdf_position(h, "a.pdf").and_then(|it| it.0),
            Some(7),
            "по фокусу"
        );
    });
}

/// Страницы прежнего документа, нарисованные после перечитывания, в новый не встают.
#[test]
fn pages_of_the_previous_document_are_dropped() {
    in_both_orders(PDFS, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        h.key("End");
        h.wait(30);
        let started = h.run_works();
        std::fs::write(h.path("a.pdf"), pdf(3)).unwrap();
        h.watched(&["a.pdf"]);
        h.settle();
        assert_eq!(pdf_position(h, "a.pdf").and_then(|it| it.0), Some(3));
        h.finish(started);
        h.settle();
        let (drawn, thumbs) = drawn_pages(h, "a.pdf");
        assert!(drawn.iter().all(|(page, _)| *page < 3), "{drawn:?}");
        assert!(thumbs.iter().all(|page| *page < 3), "{thumbs:?}");
    });
}

/// Переименованный PDF стоит на той же странице, страницы просятся под новым именем.
#[test]
fn rename_keeps_the_page() {
    in_both_orders(PDFS, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        let third = thumb(h, "a.pdf", 3);
        // Страницы у третьей спрошены, ответы придут под прежним именем.
        h.click_at(third, Button::Left);
        let before = pdf_position(h, "a.pdf").unwrap();
        h.rename("a.pdf", "c.pdf");
        h.settle();
        assert_eq!(viewed(h, "a.pdf"), None);
        let after = pdf_position(h, "c.pdf").expect("вид переехал");
        assert_eq!((after.1, after.2), (before.1, before.2));
        let (drawn, thumbs) = drawn_pages(h, "c.pdf");
        assert!(drawn.iter().any(|(page, _)| *page == after.1), "{drawn:?}");
        assert!(
            thumbs.contains(&after.1),
            "миниатюры спрошены заново: {thumbs:?}"
        );
    });
}

/// Скрытая вкладка PDF ничего не просит и срока не даёт; показанная - просит.
#[test]
fn hidden_pdf_asks_nothing() {
    in_both_orders(PDFS, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        h.open("a.txt", false);
        h.pages();
        h.wheel(Point { x: 300.0, y: 300.0 }, 3.0);
        h.settle();
        assert_eq!(h.pages(), [], "не на экране");
        std::fs::write(h.path("a.pdf"), pdf(3)).unwrap();
        h.watched(&["a.pdf"]);
        h.settle();
        assert_eq!(pdf_position(h, "a.pdf").and_then(|it| it.0), Some(3));
        assert_eq!(h.pages(), [], "перечитанный тоже");
        h.open("a.pdf", false);
        assert!(!h.pages().is_empty(), "показан - просит");
    });
}

/// В другой панели колесо листает PDF, а миниатюры не нажимаются и руки не дают.
#[test]
fn other_pane_pdf_scrolls_but_its_thumbs_are_quiet() {
    in_both_orders(PDFS, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        let first = pdf_position(h, "a.pdf").unwrap().1;
        h.open("a.txt", true);
        let third = thumb(h, "a.pdf", 3);
        h.exec.move_pointer(third);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        let rect = view_rect(h, "a.pdf");
        h.wheel(
            Point {
                x: rect.x + 40.0,
                y: rect.y + rect.height / 2.0,
            },
            3.0,
        );
        h.wait(1000);
        h.settle();
        assert!(pdf_position(h, "a.pdf").unwrap().2 > 0.0, "колесо листает");
        assert!(pdf_position(h, "a.pdf").unwrap().1 > first);
    });
}

/// Нажатие на миниатюру другой панели только выбирает панель: кнопки другой панели молчат.
#[test]
fn other_pane_thumb_press_only_picks_the_pane() {
    in_both_orders(PDFS, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        h.open("a.txt", true);
        let third = thumb(h, "a.pdf", 3);
        h.click_at(third, Button::Left);
        h.settle();
        assert_eq!(pdf_position(h, "a.pdf").unwrap().2, 0.0, "страницы стоят");
    });
}

/// Закрытый PDF забыт: страницы, ответ на которые пришёл после закрытия, отброшены.
#[test]
fn closed_pdf_drops_late_pages() {
    in_both_orders(PDFS, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        h.key("PageDown");
        let started = h.run_works();
        h.close("a.pdf");
        h.finish(started);
        h.settle();
        assert_eq!(viewed(h, "a.pdf"), None);
        h.open("b.pdf", false);
        assert_eq!(pdf_position(h, "b.pdf").and_then(|it| it.0), Some(2));
    });
}
