//! Поздние итоги работ: после паники компонента или потока и после закрытия файла пришедший итог
//! ничего не открывает и ничего не портит.

use super::harness::in_both_orders;
use crate::{
    exec::{ComponentCall, ComponentId, view::WorkIndicator},
    file_ops::view::NameField,
    requirements::msg::RequirementsMsg,
    texts::msg::TextsMsg,
    viewers::view::ViewerContent,
};

const FILES: &[(&str, &str)] = &[("a.txt", "а"), ("b.txt", "б\nв\n")];

/// Поток чтения запаниковал: файл не открывается, вкладки нет, а сообщение называет файл.
#[test]
fn panicked_reading_opens_nothing() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.open("упадёт.txt", false);
        assert_eq!(h.text("упадёт.txt"), "<закрыт>");
        assert_eq!(h.tabs(), "!*a.txt|");
        let path = h.path("упадёт.txt").display().to_string();
        let (text, _) = h.notice().expect("поток чтения упал");
        assert!(text.contains(&path), "{text}");
        assert_eq!(h.indicator(), "");
        h.check();
        h.open("b.txt", false);
        assert_eq!(h.text("b.txt"), "б\nв\n");
    });
}

/// Текст закрыт, пока его файл проверялся на диске: итог проверки отбрасывается.
#[test]
fn check_of_a_closed_text_is_dropped() {
    for has_edits in [false, true] {
        in_both_orders(FILES, |h| {
            h.open("a.txt", false);
            if has_edits {
                h.key("x");
            }
            h.rewrite("a.txt", "чужое");
            h.watched(&["a.txt"]);
            while h.exec.receive_background() {}
            let check_results = h.run_works();
            assert!(!check_results.is_empty(), "сверка идёт");
            if has_edits {
                let paths = vec![h.path("a.txt")];
                h.exec.send(TextsMsg::CloseDiscarding { paths });
            } else {
                h.key("Ctrl+W");
            }
            h.settle();
            assert_eq!(h.text("a.txt"), "<закрыт>");
            h.finish(check_results);
            h.settle();
            assert_eq!(h.text("a.txt"), "<закрыт>", "правки {has_edits}");
            assert_eq!((h.questions(), h.title()), (0, None), "правки {has_edits}");
            assert_eq!(h.tabs(), "!|");
            assert_eq!(h.notice(), None);
            h.check();
            h.open("a.txt", false);
            assert_eq!(h.text("a.txt"), "чужое");
        });
    }
}

/// `FileOps` запаниковал на Enter в поле имени: поле закрылось, работа не началась, файл на месте,
/// и поле можно открыть снова.
#[test]
fn panic_on_the_typed_name_closes_the_field_and_starts_nothing() {
    in_both_orders(FILES, |h| {
        h.choose("a.txt");
        h.key("Shift+F6");
        assert!(h.see::<NameField>(&()).is_some(), "поле имени");
        h.type_in("z");
        h.panic_at(ComponentId::FileOps, ComponentCall::Input, 0);
        h.key("Enter");
        h.assert_panicked();
        assert!(h.see::<NameField>(&()).is_none(), "поле закрыто");
        assert!(h.run_works().is_empty(), "ничего не начато");
        h.settle();
        assert!(h.path("a.txt").exists() && !h.path("z.txt").exists());
        assert_eq!(h.tree(), ["a.txt*", "b.txt"]);
        h.check();
        h.choose("a.txt");
        h.key("Shift+F6");
        assert!(h.see::<NameField>(&()).is_some(), "поле снова");
        h.key("Esc");
    });
}

/// Пока файл читался, `Texts` запаниковал на открытии другого: прочитанное отбрасывается, значок
/// работы исчезает, и файл открывается заново как обычно.
#[test]
fn reading_finished_after_texts_panicked_is_dropped() {
    in_both_orders(FILES, |h| {
        h.ask_open("b.txt", false);
        let finished_works = h.run_works();
        assert_eq!(h.indicator(), format!("{:?}", WorkIndicator::Opening));
        h.panic_at(ComponentId::Texts, ComponentCall::Handle, 0);
        h.ask_open("a.txt", false);
        h.assert_panicked();
        h.finish(finished_works);
        h.settle();
        assert_eq!(
            (h.text("a.txt"), h.text("b.txt")),
            ("<закрыт>".into(), "<закрыт>".into())
        );
        assert_eq!(h.tabs(), "!|");
        assert_eq!(h.indicator(), "");
        h.check();
        h.open("b.txt", false);
        assert_eq!(h.text("b.txt"), "б\nв\n");
    });
}

/// `Texts` запаниковал на закрытии вкладки: оба текста и их вкладки остаются, редактор работает.
#[test]
fn panic_on_closing_keeps_the_texts_and_their_tabs() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.open("b.txt", false);
        h.panic_at(ComponentId::Texts, ComponentCall::Handle, 0);
        h.key("Ctrl+W");
        h.assert_panicked();
        h.settle();
        assert_eq!(
            (h.text("a.txt"), h.text("b.txt")),
            ("а".into(), "б\nв\n".into())
        );
        assert_eq!(h.tabs(), "!a.txt *b.txt|");
        h.check();
        h.key("x");
        assert_eq!(h.text("b.txt"), "xб\nв\n");
        h.key("Ctrl+Z");
        h.key("Ctrl+W");
        h.settle();
        assert_eq!(h.tabs(), "!*a.txt|");
    });
}

const VIDEO_FILES: &[(&str, &str)] = &[("a.txt", "a\n"), ("clip.mp4", "кадр")];

/// Видео закрыто, пока готовился его кадр: значок работы исчезает вместе с вкладкой. Готовый кадр
/// или отказ без ffmpeg не показывают ни картинки, ни сообщения, ни вопроса о программе.
#[test]
fn frame_of_a_closed_video_is_dropped() {
    for is_ffmpeg_missing in [false, true] {
        in_both_orders(VIDEO_FILES, |h| {
            h.open("a.txt", false);
            if is_ffmpeg_missing {
                h.set_missing_programs(&["ffprobe", "ffmpeg"]);
                h.exec.send(RequirementsMsg::Recheck);
                h.settle();
            }
            h.ask_open("clip.mp4", false);
            let read_results = h.run_works();
            h.finish(read_results);
            assert_eq!(
                h.indicator(),
                format!("{:?}", WorkIndicator::ReadingVideoFrame)
            );
            let frame_results = h.run_works();
            assert!(!frame_results.is_empty(), "кадр готовится");
            h.close("clip.mp4");
            h.settle();
            assert_eq!(h.indicator(), "", "без ffmpeg {is_ffmpeg_missing}");
            h.finish(frame_results);
            h.settle();
            let path = h.path("clip.mp4");
            assert!(
                h.see::<ViewerContent>(&path).is_none(),
                "без ffmpeg {is_ffmpeg_missing}"
            );
            assert_eq!(h.text("clip.mp4"), "<закрыт>");
            assert_eq!(h.notice(), None, "без ffmpeg {is_ffmpeg_missing}");
            assert_eq!(h.title(), None, "без ffmpeg {is_ffmpeg_missing}");
            assert_eq!(h.indicator(), "");
            assert_eq!(h.tabs(), "!*a.txt|");
        });
    }
}
