//! Сценарии просмотрщиков: картинка, анимация, кадр видео от поддельного ffmpeg, архив и PDF.
//! Проверяются показ, масштаб и прокрутка, отказы, перечитывание, переименование и закрытие
//! вкладки.

use pepe_lib::{infra::util::size, keymap::key_press::press};
use pepe_ui::{
    draw::{
        Item,
        buttons::ZoomButton,
        parts::{Tone, ViewerSpot, ZoomState},
    },
    text::{LanguageChoice, Phrase, UiLanguage, UiText, t, text_in},
};

use super::harness::{Harness, in_both_orders};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon, DOUBLE_CLICK_TIME, HitSpot},
        view::{Point, PointerTarget},
        work::WorkQueue,
    },
    requirements::msg::RequirementsMsg,
    texts::msg::{OpenParams, TextsMsg},
    viewers::view::{ViewerContent, ViewerContentView, viewer_area},
};

/// Картинка размером 4 на 2.
pub(super) const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x02, 0x08, 0x02, 0x00, 0x00, 0x00, 0xf0, 0xca, 0xea,
    0x34, 0x00, 0x00, 0x00, 0x12, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xe4, 0x12, 0x91, 0x63,
    0x80, 0x01, 0x26, 0x06, 0x24, 0x00, 0x00, 0x05, 0xda, 0x00, 0x40, 0xf9, 0xbb, 0x9d, 0x46, 0x00,
    0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// Анимация размером 2 на 1 из двух кадров: 50 и 100 мс.
const GIF: &[u8] = &[
    0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x02, 0x00, 0x01, 0x00, 0x81, 0x00, 0x00, 0xff, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x21, 0xff, 0x0b, 0x4e, 0x45, 0x54, 0x53,
    0x43, 0x41, 0x50, 0x45, 0x32, 0x2e, 0x30, 0x03, 0x01, 0x00, 0x00, 0x00, 0x21, 0xf9, 0x04, 0x04,
    0x05, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x01, 0x00, 0x00, 0x08, 0x05,
    0x00, 0x01, 0x00, 0x08, 0x08, 0x00, 0x21, 0xf9, 0x04, 0x05, 0x0a, 0x00, 0x02, 0x00, 0x2c, 0x01,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x81, 0xff, 0x00, 0x00, 0x00, 0x00, 0xff, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x08, 0x04, 0x00, 0x03, 0x04, 0x04, 0x00, 0x3b,
];

/// Архив, в котором без сжатия лежат `a.txt` и `b/c.txt`.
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

/// Проверяет окружение заново так, будто программ `names` нет.
fn recheck_without(h: &mut Harness, names: &[&str]) {
    h.set_missing_programs(names);
    h.exec.send(RequirementsMsg::Recheck);
    h.settle();
}

/// Записывает файлы проекта, содержимое которых не текст.
fn write_binary_files(h: &Harness) {
    for (name, bytes) in [("a.png", PNG), ("a.gif", GIF), ("a.zip", ZIP)] {
        std::fs::write(h.path(name), bytes).unwrap();
    }
}

fn viewer_content(h: &Harness, name: &str) -> Option<ViewerContentView> {
    h.see::<ViewerContent>(&h.path(name)).cloned()
}

fn picture_info(h: &Harness, name: &str) -> Option<((usize, usize), usize, Option<String>)> {
    match viewer_content(h, name)? {
        ViewerContentView::Picture {
            size,
            frames,
            video,
            ..
        } => Some((size, frames, video)),
        _ => None,
    }
}

fn picture_zoom(h: &Harness, name: &str) -> Option<ZoomState> {
    match viewer_content(h, name)? {
        ViewerContentView::Picture { zoom, .. } => zoom,
        _ => None,
    }
}

fn note_info(h: &Harness, name: &str) -> Option<(bool, String, String)> {
    match viewer_content(h, name)? {
        ViewerContentView::Note {
            is_error,
            title,
            detail,
        } => Some((is_error, title, detail)),
        _ => None,
    }
}

/// Картинка и анимация прочитаны при открытии. У файла, который не картинка, показана причина, и о
/// ней же говорит строка статуса.
#[test]
fn picture_is_read_on_open_and_a_broken_one_says_why() {
    in_both_orders(FILES, |h| {
        write_binary_files(h);
        h.open("a.png", false);
        assert_eq!(picture_info(h, "a.png"), Some(((4, 2), 0, None)));
        h.open("a.gif", false);
        assert_eq!(picture_info(h, "a.gif"), Some(((2, 1), 2, None)));
        h.open("bad.png", false);
        let (is_error, title, _) = note_info(h, "bad.png").expect("надпись");
        assert!(is_error);
        assert_eq!(title, t(UiText::PictureUnreadable));
        let (message, tone) = h.notice().expect("отказ");
        assert!(message.starts_with(&h.path("bad.png").display().to_string()));
        assert_eq!(tone, Tone::Error);
        assert_eq!(viewer_content(h, "a.txt"), None, "у текста вида нет");
    });
}

/// Причины, по которым файлы не читаются, говорят на языке интерфейса и после его смены, в том числе
/// во вкладках, которых не видно.
#[test]
fn failures_follow_the_language() {
    in_both_orders(FILES, |h| {
        let names = ["bad.png", "broken.mp4", "a.7z"];
        names.iter().for_each(|name| h.open(name, false));
        let failure = |h: &Harness, name: &str| match viewer_content(h, name) {
            Some(ViewerContentView::Note { detail, .. }) => detail,
            Some(ViewerContentView::Archive {
                count: Some(Err(error)),
                ..
            }) => error.to_string(),
            content => panic!("{name}: {content:?}"),
        };
        for language in [UiLanguage::Russian, UiLanguage::English] {
            h.configure(|settings| settings.ui_language = LanguageChoice::Fixed(language));
            let reasons = [
                UiText::NotPicture,
                UiText::FfmpegNoFrame,
                UiText::SevenZOnlyUnpack,
            ];
            assert_eq!(
                names.map(|name| failure(h, name)),
                reasons.map(|reason| text_in(language, reason))
            );
        }
    });
}

/// Кадр видео даёт поддельный ffmpeg. Пока он готовится, об этом сказано на месте кадра и показан
/// значок работы.
#[test]
fn video_frame_comes_from_ffmpeg_with_its_info() {
    in_both_orders(FILES, |h| {
        h.ask_open("clip.mp4", false);
        let finished_works = h.run_works();
        h.finish(finished_works);
        // ffmpeg работает долго и места среди чтений файлов не занимает.
        let works = h.exec.take_works();
        let queues: Vec<_> = works.iter().map(|work| work.queue()).collect();
        assert!(
            !queues.contains(&crate::exec::work::WorkQueue::Reads),
            "{queues:?}"
        );
        let finished_works = works.into_iter().map(|work| work.run(&*h.system)).collect();
        let progress_note = (false, t(UiText::GettingFrame).to_owned(), String::new());
        assert_eq!(note_info(h, "clip.mp4"), Some(progress_note));
        assert_eq!(h.shown_work(), Some(UiText::WorkReadingVideoFrame));
        h.finish(finished_works);
        h.settle();
        assert_eq!(
            picture_info(h, "clip.mp4"),
            Some(((2, 1), 0, Some("0:01 · h264".into())))
        );
        assert_eq!(h.shown_work(), None);
        h.open("broken.mp4", false);
        let (is_error, title, detail) = note_info(h, "broken.mp4").expect("надпись");
        assert_eq!((is_error, title), (true, t(UiText::FrameFailed).to_owned()));
        assert_eq!(detail, t(UiText::FfmpegNoFrame));
    });
}

/// Без ffmpeg кадра нет, и о программе спрашивают. После её установки кадр читается снова.
#[test]
fn video_without_ffmpeg_asks_for_it_and_reads_again_once_installed() {
    in_both_orders(FILES, |h| {
        recheck_without(h, &["ffprobe", "ffmpeg"]);
        h.open("clip.mp4", false);
        let (is_error, title, detail) = note_info(h, "clip.mp4").expect("надпись");
        assert_eq!((is_error, title), (true, t(UiText::FrameFailed).to_owned()));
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
        assert_eq!(picture_info(h, "clip.mp4").map(|it| it.0), Some((2, 1)));
    });
}

/// Для архива показаны его файлы и имя каталога для распаковки. Для формата, который умеет только
/// внешняя программа, показан отказ и задан вопрос о ней.
#[test]
fn archive_lists_its_files_and_a_7z_asks_for_its_program() {
    in_both_orders(FILES, |h| {
        write_binary_files(h);
        h.open("a.zip", false);
        let Some(ViewerContentView::Archive { count, button, .. }) = viewer_content(h, "a.zip")
        else {
            panic!("{:?}", viewer_content(h, "a.zip"));
        };
        assert_eq!(count, Some(Ok(2)));
        assert!(button.contains('a'), "{button}");
        recheck_without(h, &["7z"]);
        h.open("a.7z", false);
        let Some(ViewerContentView::Archive { count, .. }) = viewer_content(h, "a.7z") else {
            panic!("{:?}", viewer_content(h, "a.7z"));
        };
        assert_eq!(count, Some(Err(UiText::SevenZOnlyUnpack.into())));
        assert!(
            h.title().is_some_and(|it| it.contains("7z")),
            "{:?}",
            h.title()
        );
    });
}

/// Список сжатого архива долог: он не занимает места в очереди, где читаются тексты.
#[test]
fn listing_of_an_archive_does_not_hold_up_the_texts() {
    in_both_orders(FILES, |h| {
        write_binary_files(h);
        h.exec.send(TextsMsg::Open {
            path: h.path("a.zip"),
            at: None,
            params: OpenParams {
                show: true,
                ..OpenParams::default()
            },
        });
        // Сначала читается сам файл, за ним - список.
        for _ in 0..10 {
            let works = h.exec.take_works();
            if let Some(listing) = works.iter().find(|work| work.name() == Some("view")) {
                assert_eq!(listing.queue(), WorkQueue::Programs);
                return;
            }
            let finished_works = works.into_iter().map(|work| work.run(&*h.system)).collect();
            h.finish(finished_works);
        }
        panic!("список архива не спрошен");
    });
}

/// Изменённая картинка читается заново по событию слежки, а если его не было - когда окно получает
/// фокус.
#[test]
fn changed_picture_is_read_again_by_the_watch_and_on_focus() {
    in_both_orders(FILES, |h| {
        write_binary_files(h);
        h.open("a.png", false);
        std::fs::write(h.path("a.png"), GIF).unwrap();
        h.watched(&["a.png"]);
        h.settle();
        assert_eq!(
            picture_info(h, "a.png").map(|it| it.0),
            Some((2, 1)),
            "по слежке"
        );
        std::fs::write(h.path("a.png"), PNG).unwrap();
        h.return_to_window();
        h.settle();
        assert_eq!(
            picture_info(h, "a.png").map(|it| it.0),
            Some((4, 2)),
            "по фокусу"
        );
    });
}

/// После переименования содержимое просмотрщика остаётся у файла, а после закрытия забывается. Итог
/// чтения для закрытого файла отброшен.
#[test]
fn view_follows_a_rename_and_is_forgotten_with_its_tab() {
    in_both_orders(FILES, |h| {
        write_binary_files(h);
        h.open("a.png", false);
        h.rename("a.png", "b.png");
        assert_eq!(
            picture_info(h, "b.png").map(|it| it.0),
            Some((4, 2)),
            "без чтения заново"
        );
        h.settle();
        assert_eq!(viewer_content(h, "a.png"), None);
        assert_eq!(picture_info(h, "b.png").map(|it| it.0), Some((4, 2)));
        h.close("b.png");
        h.settle();
        assert_eq!(viewer_content(h, "b.png"), None);
        h.ask_open("bad.png", false);
        let finished_works = h.run_works();
        h.finish(finished_works);
        h.close("bad.png");
        h.settle();
        assert_eq!(
            (viewer_content(h, "bad.png"), h.notice()),
            (None, None),
            "ответ закрытому"
        );
    });
}

/// После паники `Viewers` содержимое открытых файлов читается заново.
#[test]
fn reset_reads_the_views_again() {
    in_both_orders(FILES, |h| {
        write_binary_files(h);
        h.open("a.png", false);
        h.panic_at(ComponentId::Viewers, ComponentCall::Handle, 0);
        h.open("a.gif", false);
        h.settle();
        h.assert_panicked();
        assert_eq!(picture_info(h, "a.png").map(|it| it.0), Some((4, 2)));
        assert_eq!(picture_info(h, "a.gif").map(|it| it.1), Some(2));
    });
}

/// Клавиши `+`, `-` и `0` меняют масштаб картинки. Enter распаковывает архив рядом с ним, и строка
/// статуса говорит об итоге. Набор текста отклонён.
#[test]
fn keys_zoom_the_picture_and_unpack_the_archive() {
    in_both_orders(FILES, |h| {
        write_binary_files(h);
        h.open("a.png", false);
        h.key("Equal");
        assert!(
            picture_zoom(h, "a.png").is_some_and(|zoom| zoom.scale > 1.0),
            "крупнее"
        );
        h.exec.key(&press::pressed("0"));
        assert_eq!(picture_zoom(h, "a.png"), None, "вписана");
        h.key("A");
        assert_eq!(
            h.notice().map(|it| it.0.to_owned()),
            Some(t(UiText::EditNotEditable).into())
        );
        h.open("a.zip", false);
        h.key("Enter");
        h.settle();
        assert!(h.path("a").join("b/c.txt").exists(), "распаковано");
        let message = h.notice().map(|it| it.0.to_owned()).unwrap_or_default();
        assert!(message.contains('a'), "{message}");
    });
}

/// В строке статуса показаны размер картинки и её нынешний масштаб, а для кадра видео ещё и
/// сведения о видео.
#[test]
fn status_tells_the_size_and_the_zoom_of_a_picture() {
    in_both_orders(FILES, |h| {
        write_binary_files(h);
        let status_texts = |h: &Harness| {
            let rows = h.rows(&crate::status::view::STATUS_AREA);
            let texts = rows.into_iter().map(|(_, text)| text);

            texts
                .filter(|text| text.contains('x') && text.ends_with('%'))
                .collect::<Vec<_>>()
        };
        h.open("a.png", false);
        h.settle();
        assert_eq!(
            status_texts(h),
            ["4x2 · 100%"],
            "вписанная мелкая - не крупнее себя"
        );
        h.key("Equal");
        h.settle();
        assert_eq!(status_texts(h), ["4x2 · 125%"]);
        h.key("Equal");
        h.settle();
        assert_eq!(status_texts(h), ["4x2 · 156%"]);
        h.exec.key(&press::pressed("0"));
        h.settle();
        assert_eq!(status_texts(h), ["4x2 · 100%"]);
        h.open("clip.mp4", false);
        h.settle();
        let video_texts = status_texts(h);
        assert!(
            video_texts.len() == 1 && video_texts[0].starts_with("2x1 · 0:01 · h264 · "),
            "{video_texts:?}"
        );
        h.open("a.txt", false);
        h.settle();
        assert!(status_texts(h).is_empty(), "у текста - нет");
    });
}

/// Масштаб картинки сохраняется при переименовании.
#[test]
fn rename_keeps_the_zoom() {
    in_both_orders(FILES, |h| {
        write_binary_files(h);
        h.open("a.png", false);
        h.key("Equal");
        let changed_zoom = picture_zoom(h, "a.png");
        assert!(changed_zoom.is_some());
        h.rename("a.png", "b.png");
        h.settle();
        assert_eq!(picture_zoom(h, "b.png"), changed_zoom);
        // Новое имя стоит по алфавиту раньше прежнего, поэтому его вид публикуется первым.
        h.rename("b.png", "0.png");
        h.settle();
        assert_eq!(picture_zoom(h, "0.png"), changed_zoom);
    });
}

/// Номер кадра анимации, который нарисован для файла `name`.
fn drawn_frame(h: &Harness, name: &str) -> Option<usize> {
    let area = viewer_area(h.path(name));
    let draw_list = h.exec.drawn(&area).next()?;

    draw_list.items().iter().find_map(|item| match item {
        Item::ZoomedPicture { frame, .. } => Some(*frame),
        _ => None,
    })
}

/// У картинки и нечитаемого файла курсора нет: пока ничего не движется, окно спит и с фокусом.
#[test]
fn tab_without_a_caret_lets_the_window_sleep() {
    in_both_orders(FILES, |h| {
        write_binary_files(h);
        std::fs::write(h.path("a.bin"), [0, 159, 146, 150]).unwrap();
        for name in ["a.png", "a.bin"] {
            h.open(name, false);
            h.wait(2000);
            assert_eq!(
                h.exec.sleep_until_except(Some(ComponentId::Session)),
                None,
                "{name}"
            );
        }
    });
}

/// Кадры анимации сменяются, только пока она видна в активной панели. В другой панели показан
/// первый кадр, а скрытая вкладка и другая панель сроков не ставят.
#[test]
fn animation_runs_only_on_screen() {
    in_both_orders(FILES, |h| {
        // Без фокуса курсор не мигает: сроки - только картинки.
        h.focus_window(false);
        write_binary_files(h);
        h.open("a.gif", false);
        assert_eq!(drawn_frame(h, "a.gif"), Some(0));
        let next_deadline = h.exec.sleep_until();
        assert!(next_deadline.is_some(), "кадр сменится сроком");
        h.wait(60);
        assert_eq!(drawn_frame(h, "a.gif"), Some(1), "второй кадр");
        h.open("a.txt", true);
        assert_eq!(h.exec.sleep_until(), None, "в другой панели срока нет");
        assert_eq!(drawn_frame(h, "a.gif"), Some(0));
        h.open("a.txt", false);
        assert_eq!(h.exec.sleep_until(), None, "у скрытой вкладки срока нет");
    });
}

/// Кнопки просмотрщика в другой панели не подсвечиваются, и указатель над ними остаётся стрелкой.
#[test]
fn other_pane_view_has_no_buttons() {
    in_both_orders(FILES, |h| {
        write_binary_files(h);
        h.open("a.png", false);
        h.open("a.txt", true);
        let fit_point = label_point(h, "a.png", t(UiText::Fit));
        h.exec.move_pointer(fit_point);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        let hovered_spot = h
            .see::<PointerTarget>(&())
            .and_then(|target| target.hovered.clone());
        assert!(
            !matches!(hovered_spot, Some((_, HitSpot::Viewer(_)))),
            "{hovered_spot:?}"
        );
    });
}

/// Архив закрыли раньше, чем началась распаковка: она не начинается.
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

/// Тексты просмотрщика файла `name` в порядке рисования.
fn viewer_texts(h: &Harness, name: &str) -> Vec<String> {
    let rows = h.rows(&viewer_area(h.path(name)));

    rows.into_iter().map(|(_, text)| text).collect()
}

/// Сколько примитивов нарисовано в просмотрщике файла `name`.
fn item_count(h: &Harness, name: &str) -> usize {
    let area = viewer_area(h.path(name));

    h.exec
        .drawn(&area)
        .next()
        .map_or(0, |list| list.items().len())
}

/// Середина текста `text` в просмотрщике файла `name`.
fn label_point(h: &Harness, name: &str, text: &str) -> Point {
    h.label(&viewer_area(h.path(name)), text)
}

/// Картинка показана с именем в верхней полосе, сведениями о файле и кнопками масштаба. Над кнопкой
/// указатель - рука, над картинкой - хватка. Нажатия на кнопки меняют масштаб.
#[test]
fn picture_is_drawn_with_its_bar_pill_and_dock() {
    in_both_orders(FILES, |h| {
        write_binary_files(h);
        h.open("a.png", false);
        let file_info = format!("4 × 2 · PNG · {}", size(PNG.len() as u64));
        let texts = viewer_texts(h, "a.png");
        for expected in ["a.png", file_info.as_str(), "100%", t(UiText::Fit)] {
            assert!(
                texts.iter().any(|it| it == expected),
                "{expected}: {texts:?}"
            );
        }
        assert!(!texts.iter().any(|it| it == t(UiText::OpenInPlayer)));
        let viewer_area_key = viewer_area(h.path("a.png"));
        let viewer_place = h
            .exec
            .views()
            .place(&viewer_area_key)
            .expect("место вида")
            .1
            .rect;
        let rows = h.rows(&viewer_area_key);
        let name_rect = rows
            .iter()
            .find(|(_, text)| text == "a.png")
            .expect("имя")
            .0;
        assert!(
            (viewer_place.y..viewer_place.y + 5.0).contains(&name_rect.y),
            "полоса - на отступе листа над текстом"
        );
        let fit_point = label_point(h, "a.png", t(UiText::Fit));
        let initial_count = item_count(h, "a.png");
        h.exec.move_pointer(fit_point);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        assert_eq!(
            item_count(h, "a.png"),
            initial_count + 1,
            "подложка кнопки под указателем"
        );
        let hovered_spot = h
            .see::<PointerTarget>(&())
            .and_then(|target| target.hovered.clone());
        let fit_spot = HitSpot::Viewer(ViewerSpot::Zoom(ZoomButton::Fit));
        assert_eq!(hovered_spot, Some((viewer_area(h.path("a.png")), fit_spot)));
        h.exec.move_pointer(Point {
            x: fit_point.x,
            y: fit_point.y - 100.0,
        });
        assert_eq!(
            h.exec.cursor_icon(),
            CursorIcon::Grab,
            "над картинкой - хватка"
        );
        let percent_point = label_point(h, "a.png", "100%");
        assert_eq!(picture_zoom(h, "a.png"), None, "до нажатия вписана");
        h.click_at(percent_point, Button::Left);
        let new_zoom = picture_zoom(h, "a.png").expect("масштаб задан");
        assert_eq!(new_zoom.scale, 1.0);
        h.click_at(fit_point, Button::Left);
        assert_eq!(picture_zoom(h, "a.png"), None, "вписана");
    });
}

/// Первое нажатие на кнопку масштаба в другой панели только выбирает эту панель, а следующее уже
/// нажимает кнопку.
#[test]
fn other_pane_zoom_button_press_only_picks_the_pane() {
    in_both_orders(FILES, |h| {
        write_binary_files(h);
        h.open("a.png", false);
        h.open("a.txt", true);
        let percent_point = label_point(h, "a.png", "100%");
        h.click_at(percent_point, Button::Left);
        assert_eq!(h.focus(), viewer_area(h.path("a.png")), "панель выбрана");
        assert_eq!(picture_zoom(h, "a.png"), None, "масштаб прежний");
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.click_at(percent_point, Button::Left);
        assert!(
            picture_zoom(h, "a.png").is_some(),
            "кнопка активной панели нажимается"
        );
    });
}

/// Кнопки проигрывателя в верхней полосе и посередине кадра открывают видео программой системы.
#[test]
fn video_frame_plays_from_its_buttons() {
    in_both_orders(FILES, |h| {
        h.open("clip.mp4", false);
        let file_info = format!("2 × 1 · 0:01 · h264 · {}", size("кадр".len() as u64));
        let texts = viewer_texts(h, "clip.mp4");
        for expected in ["clip.mp4", file_info.as_str(), t(UiText::OpenInPlayer)] {
            assert!(
                texts.iter().any(|it| it == expected),
                "{expected}: {texts:?}"
            );
        }
        assert!(
            !texts.iter().any(|it| it == t(UiText::Fit)),
            "у кадра нет масштаба"
        );
        let player_point = label_point(h, "clip.mp4", t(UiText::OpenInPlayer));
        h.exec.move_pointer(player_point);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(player_point, Button::Left);
        h.settle();
        assert_eq!(h.externally_opened(), [h.path("clip.mp4")]);
        let viewer_area_key = viewer_area(h.path("clip.mp4"));
        let viewer_place = h
            .exec
            .views()
            .place(&viewer_area_key)
            .expect("место вида")
            .1
            .rect;
        let play_point = Point {
            x: viewer_place.x + viewer_place.width / 2.0,
            y: viewer_place.y + viewer_place.height / 2.0 + 15.0,
        };
        h.exec.move_pointer(play_point);
        assert_eq!(
            h.exec.cursor_icon(),
            CursorIcon::Pointer,
            "кнопка посреди кадра"
        );
        h.click_at(play_point, Button::Left);
        h.settle();
        assert_eq!(h.externally_opened(), [h.path("clip.mp4")]);
    });
}

/// Для архива нарисованы сведения, таблица файлов и кнопка распаковки, которая не нажимается, пока
/// распаковка идёт.
#[test]
fn archive_is_drawn_and_unpacks_from_its_button() {
    in_both_orders(FILES, |h| {
        write_binary_files(h);
        h.open("a.zip", false);
        let Some(ViewerContentView::Archive { button, .. }) = viewer_content(h, "a.zip") else {
            panic!("{:?}", viewer_content(h, "a.zip"));
        };
        let texts = viewer_texts(h, "a.zip");
        for expected in ["a.zip", "a.txt", "b/", "c.txt", button.as_str()] {
            assert!(
                texts.iter().any(|it| it == expected),
                "{expected}: {texts:?}"
            );
        }
        let unpack_point = label_point(h, "a.zip", &button);
        h.exec.move_pointer(unpack_point);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(unpack_point, Button::Left);
        let is_unpacking = matches!(
            viewer_content(h, "a.zip"),
            Some(ViewerContentView::Archive {
                unpacking: true,
                ..
            })
        );
        assert!(is_unpacking, "распаковка идёт");
        h.exec.move_pointer(Point {
            x: unpack_point.x + 1.0,
            y: unpack_point.y,
        });
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default, "отключена");
        let entry_count = |h: &Harness| std::fs::read_dir(h.path("")).unwrap().count();
        let count_before = entry_count(h);
        h.click_at(unpack_point, Button::Left);
        h.settle();
        assert!(h.path("a").join("b/c.txt").exists(), "распаковано");
        assert_eq!(entry_count(h), count_before + 1, "один раз");
    });
}

/// Когда картинка не прочиталась, причина показана посередине просмотрщика.
#[test]
fn broken_picture_is_drawn_as_its_notice() {
    in_both_orders(FILES, |h| {
        h.open("bad.png", false);
        let texts = viewer_texts(h, "bad.png");
        assert!(
            texts.iter().any(|it| it == t(UiText::PictureUnreadable)),
            "{texts:?}"
        );
        assert!(texts.iter().any(|it| it == "bad.png"), "{texts:?}");
        let area = viewer_area(h.path("bad.png"));
        let place = crate::exec::place_of(&h.exec, &area).unwrap();
        let title = h.label(&area, t(UiText::PictureUnreadable));
        assert!(
            (title.x - (place.x + place.width / 2.0)).abs() < 2.0,
            "{title:?}"
        );
        let middle = place.y + place.height / 2.0;
        assert!(
            (title.y - middle).abs() < place.height / 6.0,
            "{title:?} {place:?}"
        );
    });
}

/// PDF из `pages` страниц размером 140 на 40 пунктов, на каждой чёрный квадрат.
fn pdf_bytes(page_count: usize) -> Vec<u8> {
    let content = "0 0 0 rg 0 0 20 20 re f";
    let page_refs: Vec<String> = (0..page_count)
        .map(|index| format!("{} 0 R", 3 + 2 * index))
        .collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {page_count} >>",
            page_refs.join(" ")
        ),
    ];
    for index in 0..page_count {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 140 40] /Contents {} 0 R >>",
            4 + 2 * index
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
    }
    let mut source = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(source.len());
        source += &format!("{} 0 obj\n{object}\nendobj\n", index + 1);
    }
    let table_offset = source.len();
    source += &format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for offset in offsets {
        source += &format!("{offset:010} 00000 n \n");
    }
    source += &format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table_offset}\n%%EOF\n",
        objects.len() + 1
    );

    source.into_bytes()
}

const PDF_FILES: &[(&str, &str)] = &[("a.txt", "a\n"), ("bad.pdf", "не PDF")];

/// Записывает `a.pdf` из 30 страниц и `b.pdf` из двух.
fn write_pdfs(h: &Harness) {
    std::fs::write(h.path("a.pdf"), pdf_bytes(30)).unwrap();
    std::fs::write(h.path("b.pdf"), pdf_bytes(2)).unwrap();
}

/// Положение в PDF `name`: число страниц, страница посередине экрана, верх страниц и верх полосы
/// миниатюр.
fn pdf_position(h: &Harness, name: &str) -> Option<(Option<usize>, usize, f64, f64)> {
    match viewer_content(h, name)? {
        ViewerContentView::Pdf {
            pages,
            current,
            top,
            thumbnails_top: thumbs_top,
            ..
        } => Some((pages, current, top, thumbs_top)),
        _ => None,
    }
}

/// Нарисованные страницы (номер и ширина) и номера миниатюр PDF `name`.
fn drawn_pages(h: &Harness, name: &str) -> (Vec<(usize, usize)>, Vec<usize>) {
    match viewer_content(h, name) {
        Some(ViewerContentView::Pdf {
            drawn_pages,
            thumbs,
            ..
        }) => (drawn_pages, thumbs),
        other => panic!("{other:?}"),
    }
}

/// Прямоугольник просмотрщика файла `name`.
fn viewer_place(h: &Harness, name: &str) -> crate::exec::view::Rect {
    let area = viewer_area(h.path(name));

    h.exec.views().place(&area).expect("место вида").1.rect
}

/// Точка на миниатюре страницы `number` файла `name`. Ищется по номеру под ней прямо в
/// нарисованном: номера, кроме текущего, приглушены, и `rows` их не возвращает.
fn thumb_point(h: &Harness, name: &str, number: usize) -> Point {
    let area = viewer_area(h.path(name));
    let draw_list = h.exec.drawn(&area).next().expect("вид нарисован");
    let texts = draw_list.texts();
    let number_text = texts.iter().find(|it| it.text == number.to_string());
    let number_text = number_text.unwrap_or_else(|| panic!("{number}: {texts:?}"));

    Point {
        x: f64::from(number_text.left + number_text.width / 2.0),
        y: f64::from(number_text.top) + 10.0,
    }
}

/// Ширины всех нарисованных страниц и миниатюр файла `name`.
fn page_widths(h: &Harness, name: &str) -> Vec<usize> {
    let area = viewer_area(h.path(name));
    let draw_list = h.exec.drawn(&area).next().expect("вид нарисован");

    draw_list
        .items()
        .iter()
        .filter_map(|item| match item {
            Item::Page { picture, .. } => Some(picture.width),
            _ => None,
        })
        .collect()
}

/// PDF открывается с первой страницы, и рисуются только видимые страницы и миниатюры. Число страниц
/// и текущая страница показаны в верхней полосе, а текущая - ещё и в строке статуса.
#[test]
fn pdf_opens_and_draws_only_what_is_seen() {
    in_both_orders(PDF_FILES, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        let (page_count, current, _, _) = pdf_position(h, "a.pdf").unwrap();
        assert_eq!(page_count, Some(30));
        assert!(current < 3, "страница посередине видимого: {current}");
        let current_label = format!("стр. {} из 30", current + 1);
        let (drawn_page_list, thumbs) = drawn_pages(h, "a.pdf");
        assert!(
            !drawn_page_list.is_empty() && drawn_page_list.len() < 10,
            "{drawn_page_list:?}"
        );
        assert!(
            drawn_page_list.iter().all(|(page, _)| *page < 10),
            "{drawn_page_list:?}"
        );
        assert!(thumbs.contains(&0) && thumbs.len() < 30, "{thumbs:?}");
        let requested_pages = h.pages();
        assert_eq!(
            requested_pages.len(),
            drawn_page_list.len() + thumbs.len(),
            "{requested_pages:?}"
        );
        let texts = viewer_texts(h, "a.pdf");
        let count_label =
            pepe_ui::text::Phrase::Count(pepe_ui::text::CountNoun::Pages, 30).to_string();
        for expected in ["a.pdf", count_label.as_str(), current_label.as_str()] {
            assert!(
                texts.iter().any(|it| it == expected),
                "{expected}: {texts:?}"
            );
        }
        // Миниатюра первой страницы нарисована.
        thumb_point(h, "a.pdf", 1);
        let status_rows = h.rows(&crate::status::view::STATUS_AREA);
        assert!(
            status_rows.iter().any(|(_, text)| *text == current_label),
            "{status_rows:?}"
        );
        let width_count = page_widths(h, "a.pdf").len();
        assert_eq!(width_count, drawn_page_list.len() + thumbs.len());
    });
}

/// Клавиши прокручивают страницы плавно. Новое место прокрутки известно сразу, а страница
/// посередине и видимые страницы меняются по мере движения. Далёкие страницы забыты.
#[test]
fn keys_scroll_pages_and_the_middle_page_follows_by_deadline() {
    in_both_orders(PDF_FILES, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        h.pages();
        let initial_page = pdf_position(h, "a.pdf").unwrap().1;
        for _ in 0..3 {
            h.key("PageDown");
        }
        let (_, current, top, _) = pdf_position(h, "a.pdf").unwrap();
        assert!(top > 0.0, "место встало сразу");
        assert_eq!(
            current, initial_page,
            "страница посередине - по нарисованному"
        );
        assert!(h.exec.sleep_until().is_some(), "доезд - сроком");
        h.wait(30);
        h.settle();
        let passed_page = pdf_position(h, "a.pdf").unwrap().1;
        h.wait(2000);
        h.settle();
        let final_page = pdf_position(h, "a.pdf").unwrap().1;
        assert!(
            initial_page < passed_page && passed_page < final_page,
            "посреди доезда: {initial_page} {passed_page} {final_page}"
        );
        h.key("End");
        h.wait(2000);
        h.settle();
        let end_page = pdf_position(h, "a.pdf").unwrap().1;
        assert!(
            (27..30).contains(&end_page),
            "посередине у конца: {end_page}"
        );
        assert_eq!(h.exec.sleep_until(), None, "доехали");
        let (drawn_page_list, thumbs) = drawn_pages(h, "a.pdf");
        assert!(
            drawn_page_list.iter().all(|(page, _)| *page >= 20),
            "{drawn_page_list:?}"
        );
        assert!(
            drawn_page_list.iter().any(|(page, _)| *page == 29),
            "{drawn_page_list:?}"
        );
        assert!(thumbs.contains(&end_page), "полоса подъехала: {thumbs:?}");
        assert!(pdf_position(h, "a.pdf").unwrap().3 > 0.0);
        h.key("Home");
        h.wait(2000);
        h.settle();
        assert_eq!(pdf_position(h, "a.pdf").unwrap().1, initial_page);
        let texts = viewer_texts(h, "a.pdf");
        let current_label = format!("стр. {} из 30", initial_page + 1);
        assert!(texts.contains(&current_label), "{texts:?}");
    });
}

/// Страницы, ушедшие с экрана раньше, чем до них дошла очередь, не рисуются.
#[test]
fn pages_scrolled_out_of_sight_are_not_drawn() {
    in_both_orders(PDF_FILES, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        h.pages();
        h.key("End");
        h.wait(30);
        h.key("Home");
        h.wait(30);
        h.settle();
        let rendered_pages = h.pages();
        assert!(
            rendered_pages.iter().all(|(page, _)| *page < 20),
            "{rendered_pages:?}"
        );
        let (pages, thumbs) = drawn_pages(h, "a.pdf");
        assert!(!pages.is_empty() && !thumbs.is_empty(), "страницы видны");
        assert!(pages.iter().all(|(page, _)| *page < 10), "{pages:?}");
        assert!(thumbs.iter().all(|page| *page < 20), "{thumbs:?}");
    });
}

/// Колесо прокручивает ту часть, над которой стоит указатель: страницы или полосу миниатюр.
#[test]
fn wheel_scrolls_the_part_under_the_pointer() {
    in_both_orders(PDF_FILES, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        let initial_page = pdf_position(h, "a.pdf").unwrap().1;
        let rect = viewer_place(h, "a.pdf");
        let strip_point = Point {
            x: rect.x + rect.width - 20.0,
            y: rect.y + rect.height / 2.0,
        };
        h.wheel(strip_point, 3.0);
        h.wait(1000);
        h.settle();
        let (_, current, top, thumbs_top) = pdf_position(h, "a.pdf").unwrap();
        assert_eq!((current, top), (initial_page, 0.0), "страницы стоят");
        assert!(thumbs_top > 0.0, "полоса уехала");
        let pages_point = Point {
            x: rect.x + 40.0,
            y: rect.y + rect.height / 2.0,
        };
        h.wheel(pages_point, 3.0);
        h.wait(1000);
        h.settle();
        assert!(pdf_position(h, "a.pdf").unwrap().2 > 0.0, "страницы уехали");
    });
}

/// Испорченная страница не рисуется, и на её месте об этом сказано, а не показан вечно пустой лист.
#[test]
fn page_that_is_not_drawn_says_so() {
    in_both_orders(PDF_FILES, |h| {
        write_pdfs(h);
        h.break_page(Some(0));
        h.open("a.pdf", false);
        let label = Phrase::PageNotDrawn(1).to_string();
        let drawn_texts = |h: &Harness| -> Vec<String> {
            let area = viewer_area(h.path("a.pdf"));
            let draw_list = h.exec.drawn(&area).next().expect("вид нарисован");

            (draw_list.texts().iter())
                .map(|it| it.text.to_owned())
                .collect()
        };
        assert!(drawn_texts(h).contains(&label), "{:?}", drawn_texts(h));
        h.pages();
        h.settle();
        assert!(h.pages().is_empty(), "без прокрутки не повторяется");
        // Вернувшись к странице, её рисуют снова.
        h.break_page(None);
        for keys in ["Ctrl+End", "Ctrl+Home"] {
            h.key(keys);
            h.wait(1000);
            h.settle();
        }
        assert!(!drawn_texts(h).contains(&label), "{:?}", drawn_texts(h));
    });
}

/// Миниатюра под указателем подсвечена, а указатель - рука. Нажатие сразу показывает её страницу.
#[test]
fn thumb_press_goes_to_its_page() {
    in_both_orders(PDF_FILES, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        let third_thumb = thumb_point(h, "a.pdf", 3);
        let initial_count = item_count(h, "a.pdf");
        h.exec.move_pointer(third_thumb);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        let hovered_spot = h
            .see::<PointerTarget>(&())
            .and_then(|target| target.hovered.clone());
        let expected_spot = HitSpot::Viewer(ViewerSpot::Thumb(2));
        assert_eq!(
            hovered_spot,
            Some((viewer_area(h.path("a.pdf")), expected_spot))
        );
        assert_eq!(
            item_count(h, "a.pdf"),
            initial_count,
            "кольцо ярче - то же число примитивов"
        );
        h.click_at(third_thumb, Button::Left);
        h.settle();
        let (_, current, top, _) = pdf_position(h, "a.pdf").unwrap();
        assert!(top > 0.0 && current >= 2, "{current} {top}");
        h.wait(1000);
        assert_eq!(pdf_position(h, "a.pdf").unwrap().1, current, "без доезда");
        let texts = viewer_texts(h, "a.pdf");
        let current_label = format!("стр. {} из 30", current + 1);
        assert!(texts.contains(&current_label), "{texts:?}");
        let rect = viewer_place(h, "a.pdf");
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

/// При другой ширине страниц прежние картинки не рисуются, а страницы запрашиваются заново.
#[test]
fn page_of_the_previous_width_is_asked_again() {
    in_both_orders(PDF_FILES, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        let (initial_pages, _) = drawn_pages(h, "a.pdf");
        let initial_width = initial_pages[0].1;
        h.pages();
        h.resize(1000.0, 500.0);
        let drawn_widths = page_widths(h, "a.pdf");
        assert!(
            !drawn_widths.contains(&initial_width),
            "прежняя ширина: {drawn_widths:?}"
        );
        h.settle();
        let (new_pages, _) = drawn_pages(h, "a.pdf");
        assert!(new_pages[0].1 > initial_width, "{new_pages:?}");
        assert!(h.pages().iter().any(|(_, it)| *it == new_pages[0].1));
        assert!(page_widths(h, "a.pdf").contains(&new_pages[0].1));
    });
}

/// Ширина страниц зависит от ширины символа кода, поэтому при другом размере кода они запрашиваются
/// заново.
#[test]
fn code_size_asks_pages_again() {
    in_both_orders(PDF_FILES, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        let initial_width = drawn_pages(h, "a.pdf").0[0].1;
        h.configure(|settings| settings.code_size = Some(26.0));
        h.settle();
        let (new_pages, _) = drawn_pages(h, "a.pdf");
        assert!(new_pages[0].1 < initial_width, "{new_pages:?}");
        assert!(page_widths(h, "a.pdf").contains(&new_pages[0].1));
    });
}

/// Вместо файла, который не PDF, показана причина, и о ней же говорит строка статуса.
#[test]
fn broken_pdf_says_why() {
    in_both_orders(PDF_FILES, |h| {
        h.open("bad.pdf", false);
        let (is_error, title, _) = note_info(h, "bad.pdf").expect("надпись");
        assert!(is_error);
        assert_eq!(title, t(UiText::PdfUnreadable));
        let texts = viewer_texts(h, "bad.pdf");
        assert!(
            texts.iter().any(|it| it == t(UiText::PdfUnreadable)),
            "{texts:?}"
        );
        let (message, tone) = h.notice().expect("отказ");
        assert!(message.starts_with(&h.path("bad.pdf").display().to_string()));
        assert_eq!(tone, Tone::Error);
    });
}

/// PDF, изменённый на диске, читается заново по событию слежки и когда окно получает фокус.
#[test]
fn changed_pdf_is_read_again() {
    in_both_orders(PDF_FILES, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        std::fs::write(h.path("a.pdf"), pdf_bytes(5)).unwrap();
        h.watched(&["a.pdf"]);
        h.settle();
        assert_eq!(
            pdf_position(h, "a.pdf").and_then(|it| it.0),
            Some(5),
            "по слежке"
        );
        std::fs::write(h.path("a.pdf"), pdf_bytes(7)).unwrap();
        h.return_to_window();
        h.settle();
        assert_eq!(
            pdf_position(h, "a.pdf").and_then(|it| it.0),
            Some(7),
            "по фокусу"
        );
    });
}

/// Страницы прежнего документа, готовые уже после перечитывания, в новом не показаны.
#[test]
fn pages_of_the_previous_document_are_dropped() {
    in_both_orders(PDF_FILES, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        h.key("End");
        h.wait(30);
        let finished_pages = h.run_works();
        std::fs::write(h.path("a.pdf"), pdf_bytes(3)).unwrap();
        h.watched(&["a.pdf"]);
        h.settle();
        assert_eq!(pdf_position(h, "a.pdf").and_then(|it| it.0), Some(3));
        assert!(!finished_pages.is_empty(), "страницы прежнего нарисованы");
        h.finish(finished_pages);
        h.settle();
        let (drawn_page_list, thumbs) = drawn_pages(h, "a.pdf");
        assert!(!drawn_page_list.is_empty() && !thumbs.is_empty());
        assert!(
            drawn_page_list.iter().all(|(page, _)| *page < 3),
            "{drawn_page_list:?}"
        );
        assert!(thumbs.iter().all(|page| *page < 3), "{thumbs:?}");
    });
}

/// После переименования PDF открыт на той же странице, а страницы запрашиваются под новым именем.
#[test]
fn rename_keeps_the_page() {
    in_both_orders(PDF_FILES, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        let third_thumb = thumb_point(h, "a.pdf", 3);
        // Страницы рядом с третьей уже запрошены, и ответы придут под прежним именем.
        h.click_at(third_thumb, Button::Left);
        let initial_position = pdf_position(h, "a.pdf").unwrap();
        h.rename("a.pdf", "c.pdf");
        h.settle();
        assert_eq!(viewer_content(h, "a.pdf"), None);
        let new_position = pdf_position(h, "c.pdf").expect("вид переехал");
        assert_eq!(
            (new_position.1, new_position.2),
            (initial_position.1, initial_position.2)
        );
        let (drawn_page_list, thumbs) = drawn_pages(h, "c.pdf");
        assert!(
            drawn_page_list
                .iter()
                .any(|(page, _)| *page == new_position.1),
            "{drawn_page_list:?}"
        );
        assert!(
            thumbs.contains(&new_position.1),
            "миниатюры спрошены заново: {thumbs:?}"
        );
    });
}

/// PDF в скрытой вкладке не запрашивает страниц и не ставит сроков, пока его не покажут.
#[test]
fn hidden_pdf_asks_nothing() {
    in_both_orders(PDF_FILES, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        h.open("a.txt", false);
        h.pages();
        h.wheel(Point { x: 300.0, y: 300.0 }, 3.0);
        h.settle();
        assert_eq!(h.pages(), [], "не на экране");
        std::fs::write(h.path("a.pdf"), pdf_bytes(3)).unwrap();
        h.watched(&["a.pdf"]);
        h.settle();
        assert_eq!(pdf_position(h, "a.pdf").and_then(|it| it.0), Some(3));
        assert_eq!(h.pages(), [], "перечитанный тоже");
        h.open("a.pdf", false);
        assert!(!h.pages().is_empty(), "показан - просит");
    });
}

/// В другой панели колесо прокручивает PDF, а миниатюры не нажимаются, и указатель над ними
/// остаётся стрелкой.
#[test]
fn other_pane_pdf_scrolls_but_its_thumbs_are_quiet() {
    in_both_orders(PDF_FILES, |h| {
        // В половине окна поменьше полосы миниатюр нет.
        h.resize(1300.0, 800.0);
        write_pdfs(h);
        h.open("a.pdf", false);
        let initial_page = pdf_position(h, "a.pdf").unwrap().1;
        h.open("a.txt", true);
        let third_thumb = thumb_point(h, "a.pdf", 3);
        h.exec.move_pointer(third_thumb);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        let rect = viewer_place(h, "a.pdf");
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
        assert!(pdf_position(h, "a.pdf").unwrap().1 > initial_page);
    });
}

/// В узкой панели полоса миниатюр закрыла бы страницы: её там нет, и страница видна целиком.
#[test]
fn narrow_pane_shows_the_page_without_thumbs() {
    in_both_orders(PDF_FILES, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        h.resize(500.0, 500.0);
        h.settle();
        let place = viewer_place(h, "a.pdf");
        let area = viewer_area(h.path("a.pdf"));
        let draw_list = h.exec.drawn(&area).next().expect("вид нарисован");
        let numbers = draw_list.texts().iter().filter(|it| it.text == "3").count();
        assert_eq!(numbers, 0, "{:?}", draw_list.texts());
        assert!(place.width < 300.0, "{place:?}");
    });
}

/// Нажатие на миниатюру в другой панели только выбирает эту панель.
#[test]
fn other_pane_thumb_press_only_picks_the_pane() {
    in_both_orders(PDF_FILES, |h| {
        // В половине окна поменьше полосы миниатюр нет.
        h.resize(1300.0, 800.0);
        write_pdfs(h);
        h.open("a.pdf", false);
        h.open("a.txt", true);
        let third_thumb = thumb_point(h, "a.pdf", 3);
        h.click_at(third_thumb, Button::Left);
        h.settle();
        assert_eq!(pdf_position(h, "a.pdf").unwrap().2, 0.0, "страницы стоят");
    });
}

/// Страницы, готовые уже после закрытия PDF, отброшены.
#[test]
fn closed_pdf_drops_late_pages() {
    in_both_orders(PDF_FILES, |h| {
        write_pdfs(h);
        h.open("a.pdf", false);
        h.key("PageDown");
        let finished_pages = h.run_works();
        h.close("a.pdf");
        h.finish(finished_pages);
        h.settle();
        assert_eq!(viewer_content(h, "a.pdf"), None);
        h.open("b.pdf", false);
        assert_eq!(pdf_position(h, "b.pdf").and_then(|it| it.0), Some(2));
    });
}

/// Клавиши были у просмотра, а файл стал текстом с предпросмотром: набор достаётся тексту.
#[test]
fn text_renamed_from_a_picture_takes_the_keys() {
    in_both_orders(FILES, |h| {
        std::fs::write(h.path("b.png"), "# раз\n").unwrap();
        h.open("b.png", false);
        let viewer = h.text_area("b.png");
        let place = crate::exec::place_of(&h.exec, &viewer).unwrap();
        let at = Point {
            x: place.x + place.width / 2.0,
            y: place.y + place.height / 2.0,
        };
        h.click_at(at, Button::Left);
        h.rename("b.png", "b.md");
        h.settle();
        assert_eq!(h.focus(), h.text_area("b.md"));
    });
}
