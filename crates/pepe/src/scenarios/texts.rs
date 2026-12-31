//! Сценарии текста: буфер обмена, перенос строк, меню, переходы, кодировка, открытие, правка
//! несколькими курсорами.

use pepe_core::{FileEncoding, TextPosition};
use pepe_ui::{
    draw::parts::Tone,
    keys::KeyAction,
    text::{UiText, Wording, t},
};

use super::{
    harness::{ClipboardFailure, Harness, in_both_orders},
    rules::cp1251,
};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::Button,
        view::{AreaId, Point},
    },
    popup::view::OpenMenu,
    search::view::Prompt,
    texts::{
        msg::{JumpCause, JumpTarget, OpenParams, TextsMsg},
        view::{Caret, Text, Viewport},
    },
};

const FILES: &[(&str, &str)] = &[("a.txt", "один\nдва\nтри\nчетыре")];

/// Курсоры текста `name` в виде "строка:столбец", а у выделения - место курсора и начало выделения.
pub(super) fn carets_text(h: &Harness, name: &str) -> String {
    let format_position = |it: TextPosition| format!("{}:{}", it.line, it.column);
    let ranges = &h.see::<Caret>(&h.path(name)).unwrap().carets;
    let formatted = ranges.iter().map(|range| match range.has_selection() {
        false => format_position(range.position),
        true => format!(
            "{}-{}",
            format_position(range.position),
            format_position(range.anchor)
        ),
    });

    formatted.collect::<Vec<_>>().join(" ")
}

fn notice_text(h: &Harness) -> Option<String> {
    h.notice().map(|(text, _)| text.to_owned())
}

fn move_caret(h: &mut Harness, name: &str, target: impl Into<JumpTarget>) {
    let (path, target, cause) = (h.path(name), target.into(), JumpCause::NoHistory);
    h.exec.send(TextsMsg::MoveCaret {
        path,
        at: target,
        cause,
    });
}

/// Удаляет с диска файл, в тексте которого есть правки: появляется вопрос, и текст больше не
/// правится.
pub(super) fn delete_on_disk(h: &mut Harness, name: &str) {
    std::fs::remove_file(h.path(name)).unwrap();
    h.watched(&[name]);
    h.work();
    assert_eq!(h.questions(), 1);
}

#[test]
fn copy_waits_for_the_paste_in_progress() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.copy_from_outside("чужое");
        h.key("Ctrl+A");
        h.key("Ctrl+V");
        h.key("Ctrl+C");
        assert_eq!(notice_text(h), None);
        assert_eq!(h.copied_text().as_deref(), Some("один\nдва\nтри\nчетыре"));
        h.work();
        assert_eq!(h.text("a.txt"), "чужое", "прочитано прежнее");

        // Вырезание тоже ждёт вставки, но она просилась на другое место и отброшена.
        h.key("Ctrl+V");
        h.key("Ctrl+A");
        h.key("Ctrl+X");
        assert_eq!(h.text("a.txt"), "");
        h.work();
        assert_eq!(
            (h.text("a.txt"), h.copied_text()),
            ("".into(), Some("чужое".into()))
        );
        assert_eq!(notice_text(h).as_deref(), Some(t(UiText::PasteDropped)));
    });
}

#[test]
fn two_pastes_in_a_row_both_land() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.copy_from_outside("раз");
        h.key("Ctrl+V");
        h.key("Ctrl+V");
        h.copy_from_outside("два ");
        h.key("Ctrl+V");
        h.work();
        assert_eq!(h.text("a.txt"), "разраздва один\nдва\nтри\nчетыре");
        h.key("Ctrl+Z");
        assert_eq!(
            h.text("a.txt"),
            "разразодин\nдва\nтри\nчетыре",
            "своя отмена"
        );
    });
}

#[test]
fn clipboard_error_is_reported_as_it_is() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let assert_error = |h: &Harness, reason: UiText| {
            let message = Wording::from(UiText::Clipboard).because(reason);
            assert_eq!(h.notice(), Some((&*message.to_string(), Tone::Error)));
        };
        h.break_clipboard(ClipboardFailure::Error("дисплей закрыт"));
        h.key("Ctrl+V");
        h.work();
        assert_error(h, UiText::SystemError);
        h.key("Ctrl+F");
        h.key("Ctrl+V");
        h.work();
        assert_error(h, UiText::SystemError);
        h.key("Esc");
        h.break_clipboard(ClipboardFailure::Panic);
        h.key("Ctrl+V");
        h.work();
        assert_error(h, UiText::ClipboardStopped);
        assert_eq!(h.text("a.txt"), FILES[0].1);
    });
}

#[test]
fn empty_clipboard_pastes_nothing_and_says_nothing() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+V");
        h.work();
        assert_eq!((h.text("a.txt"), notice_text(h)), (FILES[0].1.into(), None));
        assert!(!h.is_dirty("a.txt"));
    });
}

/// Скопирована строка без выделения, а затем то же самое, но выделенное: вставляется последняя
/// копия, то есть обычный текст.
#[test]
fn copied_selection_like_the_copied_line_pastes_as_text() {
    in_both_orders(&[("a.txt", "ab\ncd\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+C");
        // После копирования строка выделена, поэтому второй раз копируется выделенное.
        h.key("Ctrl+C");
        h.click(&h.text_area("a.txt"), 1, 1);
        h.key("Ctrl+V");
        h.work();
        assert_eq!(h.text("a.txt"), "ab\ncabd\n");
    });
}

/// Нажатие правой кнопки сохраняет все курсоры.
#[test]
fn menu_keeps_several_carets() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Alt+Down");
        let initial_carets = carets_text(h, "a.txt");
        assert!(initial_carets.contains(' '), "{initial_carets}");
        let point = h.at(&h.text_area("a.txt"), 3, 2);
        h.click_at(point, Button::Right);
        assert!(h.popup(AreaId::Menu));
        assert_eq!(carets_text(h, "a.txt"), initial_carets);
    });
}

/// Пока о файле есть вопрос, меню его текста не открывается, даже если панель без фокуса.
#[test]
fn no_menu_under_a_disk_question() {
    in_both_orders(&[("a.txt", "раз\n"), ("b.txt", "два\n")], |h| {
        h.open("a.txt", false);
        h.key("x");
        h.open("b.txt", true);
        h.change_on_disk("a.txt", "чужое\n");
        assert_eq!(h.questions(), 1);
        let point = h.at(&h.text_area("a.txt"), 0, 1);
        h.click_at(point, Button::Right);
        assert!(!h.popup(AreaId::Menu));
    });
}

/// Паника `Texts` отменяет вставку, которая ждала чтения буфера.
#[test]
fn paste_asked_before_a_panic_is_forgotten() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.copy_from_outside("чужое");
        h.key("Ctrl+V");
        h.exec.panic_component(ComponentId::Texts);
        h.settle();
        assert_eq!(h.text("a.txt"), FILES[0].1);
        h.click(&h.text_area("a.txt"), 2, 0);
        h.key("Ctrl+V");
        h.work();
        assert_eq!(h.text("a.txt"), "один\nдва\nчужоетри\nчетыре");
    });
}

#[test]
fn lines_of_every_caret_are_cut_and_pasted_back_one_per_caret() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let text_area = h.text_area("a.txt");
        let point = h.at(&text_area, 2, 0);
        h.hold("Alt");
        h.click_at(point, Button::Left);
        h.hold("");
        assert_eq!(carets_text(h, "a.txt"), "0:0 2:0");
        h.key("Ctrl+X");
        assert_eq!(h.text("a.txt"), "два\nчетыре");
        assert_eq!(h.copied_text().as_deref(), Some("один\nтри\n"));
        h.key("Ctrl+V");
        h.work();
        assert_eq!(h.text("a.txt"), FILES[0].1);
    });
}

#[test]
fn copied_line_is_selected_and_pasted_above_until_another_copy() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        move_caret(h, "a.txt", (1, 2));
        h.key("Ctrl+C");
        assert_eq!(h.copied_text().as_deref(), Some("два\n"));
        assert_eq!(carets_text(h, "a.txt"), "1:3-1:0");
        // Вставка поверх выделенного вставляет строку как обычный текст.
        h.key("Ctrl+V");
        h.work();
        assert_eq!(h.text("a.txt"), "один\nдва\n\nтри\nчетыре");
        h.key("Ctrl+Z");
        move_caret(h, "a.txt", (2, 1));
        h.key("Ctrl+V");
        h.work();
        assert_eq!(h.text("a.txt"), "один\nдва\nдва\nтри\nчетыре");
        assert_eq!(carets_text(h, "a.txt"), "3:1", "курсор у своего текста");

        // Текст, скопированный не в редакторе, не вставляется целыми строками.
        h.copy_from_outside("чужое\n");
        h.key("Ctrl+V");
        h.work();
        assert_eq!(h.text("a.txt"), "один\nдва\nдва\nтчужое\nри\nчетыре");
        h.key("Ctrl+Z");

        // Копирование сохраняет выделение при нескольких курсорах, а самих строк в этом случае не
        // выделяет.
        h.key("Ctrl+Alt+Up");
        h.key("Ctrl+C");
        assert_eq!(h.copied_text().as_deref(), Some("два\nтри\n"));
        assert_eq!(carets_text(h, "a.txt"), "3:1 2:1");
    });
}

#[test]
fn paste_after_the_place_changed_is_dropped() {
    type Interruption = (&'static str, fn(&mut Harness));
    let interruptions: [Interruption; 4] = [
        ("набрано", |h| h.key("x")),
        ("курсор ушёл", |h| h.key("Right")),
        ("показан другой файл", |h| {
            h.open("b.txt", false)
        }),
        ("файл закрыт", |h| h.key("Ctrl+W")),
    ];
    for (reason, interrupt) in interruptions {
        in_both_orders(&[("a.txt", "раз\n"), ("b.txt", "два\n")], |h| {
            h.open("a.txt", false);
            h.copy_from_outside("P");
            h.key("Ctrl+V");
            // Буфер ещё читается, а место вставки уже изменилось.
            let finished_works = h.run_works();
            interrupt(h);
            h.finish(finished_works);
            h.work();
            assert_eq!(
                notice_text(h).as_deref(),
                Some(t(UiText::PasteDropped)),
                "{reason}"
            );
            for name in ["a.txt", "b.txt"] {
                let text = h.see::<Text>(&h.path(name));
                assert!(
                    text.is_none_or(|text| !text.snapshot.text().contains('P')),
                    "{reason}"
                );
            }
        });
    }
}

#[test]
fn text_under_a_question_is_copied_but_not_cut_and_not_pasted_into() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.copy_from_outside("P");
        h.key("x");
        h.key("Ctrl+V");
        let finished_works = h.run_works();
        delete_on_disk(h, "a.txt");
        h.finish(finished_works);
        assert_eq!(notice_text(h).as_deref(), Some(t(UiText::PasteDropped)));
        let initial_text = h.text("a.txt");
        h.key("Ctrl+V");
        assert_eq!(notice_text(h).as_deref(), Some(t(UiText::PasteNotEditable)));
        h.key("Ctrl+X");
        assert_eq!(notice_text(h).as_deref(), Some(t(UiText::CutNotEditable)));
        assert_eq!(h.copied_text().as_deref(), Some("P"));
        h.key("Ctrl+C");
        assert_eq!(h.copied_text().as_deref(), Some("xодин\n"));
        h.work();
        assert_eq!(h.text("a.txt"), initial_text);
    });
}

#[test]
fn panicked_paste_keeps_the_text_and_the_next_one_lands() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.copy_from_outside("P");
        h.key("Ctrl+V");
        h.key("Ctrl+V");
        h.panic_at(ComponentId::Texts, ComponentCall::Handle, 0);
        h.work();
        h.assert_panicked();
        assert_eq!(h.text("a.txt"), FILES[0].1, "обе забыты");
        h.key("Ctrl+V");
        h.work();
        assert_eq!(h.text("a.txt"), "Pодин\nдва\nтри\nчетыре");
    });
}

#[test]
fn input_line_copies_cuts_and_takes_only_its_own_paste() {
    in_both_orders(FILES, |h| {
        let prompt_text = |h: &Harness| h.see::<Prompt>(&()).map(|prompt| prompt.text.clone());
        h.open("a.txt", false);
        h.key("Ctrl+F");
        for key in ["a", "b"] {
            h.key(key);
        }
        h.key("Ctrl+C");
        assert_eq!(h.copied_text(), None, "не выделено");
        h.key("Ctrl+A");
        h.key("Ctrl+C");
        h.key("End");
        h.key("Ctrl+V");
        h.work();
        assert_eq!(prompt_text(h).as_deref(), Some("abab"));
        h.key("Ctrl+A");
        h.key("Ctrl+X");
        assert_eq!(
            (prompt_text(h), h.copied_text()),
            (Some("".into()), Some("abab".into()))
        );

        h.key("Ctrl+V");
        let finished_works = h.run_works();
        h.key("Esc");
        h.key("Ctrl+F");
        h.finish(finished_works);
        assert_eq!(
            prompt_text(h).as_deref(),
            Some(""),
            "просила закрытая строка"
        );
        assert_eq!(h.text("a.txt"), FILES[0].1);
    });
}

/// Сколько рядов занимает первая строка текста `name`.
fn first_line_rows(h: &Harness, name: &str) -> usize {
    let rows = &h.see::<Viewport>(&h.path(name)).unwrap().rows;

    rows.iter().filter(|row| row.line == 0).count()
}

#[test]
fn wrap_is_switched_for_the_text_and_goes_by_its_place() {
    let long_line = "слово ".repeat(60);
    in_both_orders(
        &[
            ("a.txt", &long_line),
            ("b.txt", &long_line),
            ("c.txt", &long_line),
        ],
        |h| {
            h.open("a.txt", false);
            h.open("b.txt", true);
            assert_eq!(
                (first_line_rows(h, "a.txt"), first_line_rows(h, "b.txt")),
                (1, 1)
            );
            h.key("Alt+Z");
            assert_eq!(
                first_line_rows(h, "a.txt"),
                1,
                "перенос только у показанного"
            );
            let half_width_rows = first_line_rows(h, "b.txt");
            assert!(half_width_rows > 1);
            // Alt+Z с Ctrl или Shift перенос не переключает.
            h.key("Ctrl+Alt+Z");
            h.key("Alt+Shift+Z");
            assert_eq!(first_line_rows(h, "b.txt"), half_width_rows);

            // Единственная панель вдвое шире двух, поэтому рядов меньше.
            h.close("a.txt");
            let full_width_rows = first_line_rows(h, "b.txt");
            assert!(
                full_width_rows < half_width_rows,
                "{full_width_rows} {half_width_rows}"
            );

            // Настройка действует на тексты, у которых перенос не переключали.
            h.configure(|settings| settings.wrap = true);
            h.open("c.txt", false);
            assert!(first_line_rows(h, "c.txt") > 1 && h.is_wrapped());
            h.key("Alt+Z");
            assert_eq!(first_line_rows(h, "c.txt"), 1);
            h.configure(|settings| settings.wrap = false);
            h.open("b.txt", false);
            assert_eq!(first_line_rows(h, "b.txt"), full_width_rows);
        },
    );
}

#[test]
fn switched_wrap_outlives_the_tab_the_rename_and_a_panic() {
    let long_line = "слово ".repeat(60);
    in_both_orders(&[("a.txt", &long_line), ("b.txt", &long_line)], |h| {
        h.open("a.txt", false);
        h.key("Alt+Z");
        h.close("a.txt");
        h.open("b.txt", false);
        assert!(!h.is_wrapped());
        h.open("a.txt", false);
        assert!(h.is_wrapped() && first_line_rows(h, "a.txt") > 1);
        h.rename("a.txt", "c.txt");
        assert!(h.is_wrapped() && first_line_rows(h, "c.txt") > 1);

        h.close("c.txt");
        h.panic_at(ComponentId::Texts, ComponentCall::Handle, 0);
        h.key("Alt+Z");
        h.assert_panicked();
        assert!(!h.is_wrapped(), "переключение упало");
        h.open("c.txt", false);
        assert!(h.is_wrapped(), "память о закрытом цела");
    });
}

/// Тексты пунктов открытого меню.
pub(super) fn menu_texts(h: &Harness) -> Vec<String> {
    let menu = h.see::<OpenMenu>(&());

    menu.map_or(Vec::new(), |menu| {
        menu.items.iter().map(|item| item.text.clone()).collect()
    })
}

/// `formatted` - подпись пункта форматирования: она зависит от выделения.
fn menu_labels(actions: &[(KeyAction, bool)], formatted: UiText) -> Vec<String> {
    let label_of = |&(action, is_on): &(KeyAction, bool)| match action {
        KeyAction::CodeFormat => t(formatted).to_owned(),
        _ => pepe_lib::popup::menu_label(action, is_on).0.to_owned(),
    };

    actions.iter().map(label_of).collect()
}

#[test]
fn menu_of_the_text_goes_by_its_state() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        let point = h.at(&h.text_area("a.txt"), 2, 1);
        h.click_at(point, Button::Right);
        assert_eq!(carets_text(h, "a.txt"), "2:1", "курсор под указателем");
        let common_items = [
            (KeyAction::GitBlame, false),
            (KeyAction::EditPaste, false),
            (KeyAction::CodeFormat, false),
            (KeyAction::EditMoveLineUp, false),
            (KeyAction::EditMoveLineDown, false),
            (KeyAction::CaretSelectNext, false),
            (KeyAction::CaretSelectEvery, false),
        ];
        let with_common_items = |extra: &[(KeyAction, bool)]| [&common_items[..], extra].concat();
        assert_eq!(
            menu_texts(h),
            menu_labels(
                &with_common_items(&[(KeyAction::ViewWrap, false)]),
                UiText::FormatFile
            )
        );
        // Нажатие мимо меню закрывает его и другого не открывает.
        h.click_at(h.at(&h.text_area("a.txt"), 0, 0), Button::Right);
        assert!(!h.popup(AreaId::Menu));

        h.key("Alt+Z");
        h.click_at(point, Button::Right);
        assert_eq!(
            menu_texts(h),
            menu_labels(
                &with_common_items(&[(KeyAction::ViewWrap, true)]),
                UiText::FormatFile
            )
        );
        let wrap_label = menu_texts(h).pop().unwrap();
        h.click_label(&menu_area(), &wrap_label);
        assert!(!h.is_wrapped(), "пункт выключил");

        // Нажатие правой кнопки сохраняет выделенное и все курсоры.
        h.key("Ctrl+Alt+Up");
        h.key("Shift+End");
        let initial_carets = carets_text(h, "a.txt");
        h.click_at(
            Point {
                y: point.y + 20.0,
                ..point
            },
            Button::Right,
        );
        assert_eq!(carets_text(h, "a.txt"), initial_carets);
        let mut expected_items = with_common_items(&[
            (KeyAction::CaretSingle, false),
            (KeyAction::ViewWrap, false),
        ]);
        expected_items.insert(1, (KeyAction::EditCut, false));
        expected_items.insert(2, (KeyAction::EditCopy, false));
        assert_eq!(
            menu_texts(h),
            menu_labels(&expected_items, UiText::FormatSelection)
        );
        h.click_label(
            &menu_area(),
            pepe_lib::popup::menu_label(KeyAction::EditCut, false).0,
        );
        assert_eq!(h.copied_text().as_deref(), Some("ва\nри"));
        assert_eq!(h.text("a.txt"), "один\nд\nт\nчетыре");
    });
}

pub(super) fn menu_area() -> crate::exec::view::AreaKey {
    crate::exec::view::AreaKey::new(ComponentId::Popup, AreaId::Menu)
}

#[test]
fn menu_is_not_offered_under_a_question_and_at_a_file_without_text() {
    in_both_orders(&[("a.txt", "раз\n"), ("b.bin", "")], |h| {
        std::fs::write(h.path("b.bin"), [0x00, 0xff, 0xfe, b'a']).unwrap();
        h.open("b.bin", false);
        assert!(!h.see::<Text>(&h.path("b.bin")).unwrap().is_supported);
        let point = h.at(&h.text_area("b.bin"), 0, 1);
        h.click_at(point, Button::Right);
        assert!(!h.popup(AreaId::Menu));
        // Файл, который не текст, нельзя изменить ни набором, ни вставкой.
        h.copy_from_outside("P");
        h.key("x");
        h.key("Ctrl+V");
        h.work();
        assert!(!h.is_dirty("b.bin"));

        h.open("a.txt", false);
        h.key("x");
        delete_on_disk(h, "a.txt");
        h.click_at(point, Button::Right);
        assert!(!h.popup(AreaId::Menu));
    });
}

#[test]
fn right_press_at_a_fold_sign_opens_the_menu_and_folds_nothing() {
    in_both_orders(&[("a.rs", "fn a() {\n    b();\n}\n")], |h| {
        h.open("a.rs", false);
        h.settle();
        let text_area = h.text_area("a.rs");
        let gutter = h.see::<Viewport>(&h.path("a.rs")).unwrap().grid.gutter;
        let line_start = h.at(&text_area, 0, 0);
        let mut points = (0..gutter as usize).map(|left| Point {
            x: line_start.x - f64::from(gutter) + left as f64,
            ..line_start
        });
        let is_hovered = |h: &mut Harness, point| {
            h.exec.move_pointer(point);
            h.exec.cursor_icon() == crate::exec::input::CursorIcon::Pointer
        };
        let marker = points.find(|point| is_hovered(h, *point)).expect("знак");
        h.click_at(marker, Button::Right);
        assert!(h.popup(AreaId::Menu));
        assert_eq!(h.see::<Viewport>(&h.path("a.rs")).unwrap().rows.len(), 4);
    });
}

#[test]
fn right_press_in_the_other_pane_brings_the_keys_and_the_menu_there() {
    in_both_orders(&[("a.txt", "раз\n"), ("b.txt", "два\n")], |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        let point = h.at(&h.text_area("a.txt"), 0, 2);
        h.click_at(point, Button::Right);
        assert_eq!(carets_text(h, "a.txt"), "0:2");
        assert!(h.popup(AreaId::Menu));
        h.key("Esc");
        assert_eq!(h.focus(), h.text_area("a.txt"));
    });
}

/// Верхний ряд, видимый в области текста.
fn top_row(h: &Harness, name: &str) -> f64 {
    h.see::<Viewport>(&h.path(name)).unwrap().top
}

#[test]
fn jump_puts_the_line_in_the_middle_and_a_found_one_only_when_it_is_hardly_seen() {
    let lines: String = (0..200).map(|line| format!("строка {line}\n")).collect();
    in_both_orders(&[("a.txt", &lines), ("b.txt", &lines)], |h| {
        h.open("a.txt", false);
        let row_count = h.see::<Viewport>(&h.path("a.txt")).unwrap().rows.len();
        move_caret(h, "a.txt", (100, 2));
        let initial_top = top_row(h, "a.txt");
        assert!(
            (initial_top + row_count as f64 / 2.0 - 100.0).abs() <= 1.0,
            "{initial_top} {row_count}"
        );
        // И видимую строку переход ставит в середину.
        move_caret(h, "a.txt", (102, 0));
        assert_eq!(top_row(h, "a.txt"), initial_top + 2.0);

        let match_target = |line| JumpTarget {
            center: false,
            ..(line, 0).into()
        };
        move_caret(h, "a.txt", match_target(103));
        assert_eq!(top_row(h, "a.txt"), initial_top + 2.0, "видна с запасом");
        move_caret(h, "a.txt", match_target(initial_top as usize + 3));
        assert!(top_row(h, "a.txt") < initial_top, "у края - в середину");

        // Переход был раньше показа вкладки: нужная строка видна сразу при показе.
        h.open("b.txt", false);
        move_caret(h, "a.txt", (150, 0));
        h.open("a.txt", false);
        let new_top = top_row(h, "a.txt");
        assert!(
            (new_top + row_count as f64 / 2.0 - 150.0).abs() <= 1.0,
            "{new_top} {row_count}"
        );
    });
}

#[test]
fn jump_selects_to_the_end_and_counts_in_the_units_of_the_server() {
    in_both_orders(&[("a.txt", "раз\n🙂🙂два\n")], |h| {
        let path = h.path("a.txt");
        let target = JumpTarget {
            end: Some(TextPosition { line: 1, column: 7 }),
            utf16: true,
            ..(1, 4).into()
        };
        let params = OpenParams {
            show: true,
            ..OpenParams::default()
        };
        let target_option = Some(target);
        h.exec.send(TextsMsg::Open {
            path,
            at: target_option,
            params,
        });
        h.settle();
        assert_eq!(carets_text(h, "a.txt"), "1:5-1:2");
        let utf16 = false;
        move_caret(h, "a.txt", JumpTarget { utf16, ..target });
        assert_eq!(
            carets_text(h, "a.txt"),
            "1:5-1:4",
            "в символах; за концом - конец"
        );
    });
}

#[test]
fn encoding_change_is_not_an_edit() {
    in_both_orders(&[("a.rs", "// Привет\n")], |h| {
        h.open("a.rs", false);
        h.settle();
        h.key("x");
        h.settle();
        h.take_notices();
        h.parsed();
        let path = h.path("a.rs");
        let initial_text = h.see::<Text>(&path).unwrap().clone();
        let encoding = FileEncoding::named("windows-1251").unwrap();
        h.exec.send(TextsMsg::SetEncoding { path, encoding });
        h.settle();
        assert_eq!(
            (h.take_notices(), h.parsed()),
            (vec![], vec![]),
            "текст тот же"
        );
        let new_text = h.see::<Text>(&h.path("a.rs")).unwrap();
        assert_eq!(new_text.revision(), initial_text.revision());
        assert_eq!(new_text.snapshot.encoding(), encoding);
        h.key("Ctrl+S");
        h.settle();
        assert!(!h.is_dirty("a.rs"));
        let saved = std::fs::read(h.path("a.rs")).unwrap();
        assert_eq!(saved, cp1251("x// Привет\n"));

        // Смена одной только кодировки тоже считается несохранённой правкой.
        let (path, encoding) = (h.path("a.rs"), FileEncoding::UTF8);
        h.exec.send(TextsMsg::SetEncoding { path, encoding });
        assert!(h.is_dirty("a.rs"));
        h.key("Ctrl+S");
        h.settle();
        assert!(!h.is_dirty("a.rs"));
    });
}

#[test]
fn file_changed_while_it_was_read_is_read_again() {
    in_both_orders(FILES, |h| {
        h.ask_open("a.txt", false);
        let finished_works = h.run_works();
        h.rewrite("a.txt", "другое длиннее прежнего текста\n");
        h.finish(finished_works);
        assert_eq!(h.text("a.txt"), FILES[0].1);
        h.watched(&["a.txt"]);
        h.settle();
        assert_eq!(h.text("a.txt"), "другое длиннее прежнего текста\n");
        assert!(!h.is_dirty("a.txt"));
    });
}

#[test]
fn every_edit_key_acts_at_every_caret() {
    let text = "аа бб\nвв гг\n";
    let cases: &[(&str, &str, &str)] = &[
        ("Backspace", "а бб\nв гг\n", "0:1 1:1"),
        ("Delete", "аабб\nввгг\n", "0:2 1:2"),
        ("Ctrl+Backspace", " бб\n гг\n", "0:0 1:0"),
        ("Enter", "аа\n бб\nвв\n гг\n", "1:0 3:0"),
        ("Tab", "аа     бб\nвв     гг\n", "0:6 1:6"),
        ("Ctrl+D", "аа бб\nаа бб\nвв гг\nвв гг\n", "1:2 3:2"),
        ("Shift+Left", "аа бб\nвв гг\n", "0:1-0:2 1:1-1:2"),
        ("End", "аа бб\nвв гг\n", "0:5 1:5"),
        ("Esc", "аа бб\nвв гг\n", "1:2"),
        ("Alt+Shift+J", "аа бб\nвв гг\n", "0:2"),
        ("x", "ааx бб\nввx гг\n", "0:3 1:3"),
    ];
    for &(key, expected_text, expected_carets) in cases {
        in_both_orders(&[("a.txt", text)], |h| {
            h.open("a.txt", false);
            move_caret(h, "a.txt", (0, 2));
            h.key("Ctrl+Alt+Down");
            h.key(key);
            assert_eq!(
                (&*h.text("a.txt"), &*carets_text(h, "a.txt")),
                (expected_text, expected_carets),
                "{key}"
            );
            h.key("Ctrl+Z");
            assert_eq!(h.text("a.txt"), text, "{key}: одним шагом");
        });
    }
}

/// Паника застала файл, который ещё читали: он всё равно открывается.
#[test]
fn file_being_opened_survives_a_panic_of_the_texts() {
    in_both_orders(&[("a.rs", "alpha\n")], |h| {
        h.ask_open("a.rs", false);
        h.exec.panic_component(ComponentId::Texts);
        h.settle();
        assert_eq!(h.text("a.rs"), "alpha\n");
    });
}
