//! Текст: буфер обмена, перенос строк, меню, переходы, кодировка, открытие.

use pepe_core::{FileEncoding, TextPosition};
use pepe_ui::{
    draw::parts::Tone,
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

use super::harness::{Harness, in_both_orders};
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

const ONE: &[(&str, &str)] = &[("a.txt", "один\nдва\nтри\nчетыре")];

/// Курсоры текста `name`: "строка:символ", выделение - от и до.
fn carets(h: &Harness, name: &str) -> String {
    let at = |it: TextPosition| format!("{}:{}", it.line, it.column);
    let carets = &h.see::<Caret>(&h.path(name)).unwrap().carets;
    let carets = carets.iter().map(|range| match range.has_selection() {
        false => at(range.position),
        true => format!("{}-{}", at(range.position), at(range.anchor)),
    });

    carets.collect::<Vec<_>>().join(" ")
}

fn notice(h: &Harness) -> Option<String> {
    h.notice().map(|(text, _)| text.to_owned())
}

fn go(h: &mut Harness, name: &str, at: impl Into<JumpTarget>) {
    let (path, at, cause) = (h.path(name), at.into(), JumpCause::NoHistory);
    h.exec.send(TextsMsg::MoveCaret { path, at, cause });
}

/// Файл удалён с диска при правках: стоит вопрос, текст не правится.
fn question(h: &mut Harness, name: &str) {
    std::fs::remove_file(h.path(name)).unwrap();
    h.watched(&[name]);
    h.work();
    assert_eq!(h.questions(), 1);
}

#[test]
fn copy_waits_for_the_paste_in_progress() {
    in_both_orders(ONE, |h| {
        h.open("a.txt", false);
        h.copy_from_outside("чужое");
        h.key("Ctrl+A");
        h.key("Ctrl+V");
        h.key("Ctrl+C");
        assert_eq!(notice(h), None);
        assert_eq!(h.copied().as_deref(), Some("один\nдва\nтри\nчетыре"));
        h.work();
        assert_eq!(h.text("a.txt"), "чужое", "прочитано прежнее");

        // Вырезание не отказывает тоже, а вставка просилась в другое место.
        h.key("Ctrl+V");
        h.key("Ctrl+A");
        h.key("Ctrl+X");
        assert_eq!(h.text("a.txt"), "");
        h.work();
        assert_eq!(
            (h.text("a.txt"), h.copied()),
            ("".into(), Some("чужое".into()))
        );
        assert_eq!(notice(h).as_deref(), Some(t(UiText::PasteDropped)));
    });
}

#[test]
fn two_pastes_in_a_row_both_land() {
    in_both_orders(ONE, |h| {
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
    in_both_orders(ONE, |h| {
        h.open("a.txt", false);
        let told = |h: &Harness, error: &str| {
            let error = Phrase::Clipboard(&error).to_string();
            assert_eq!(h.notice(), Some((&*error, Tone::Error)));
        };
        h.break_clipboard("дисплей закрыт");
        h.key("Ctrl+V");
        h.work();
        told(h, "дисплей закрыт");
        h.key("Ctrl+F");
        h.key("Ctrl+V");
        h.work();
        told(h, "дисплей закрыт");
        h.key("Esc");
        h.break_clipboard("");
        h.key("Ctrl+V");
        h.work();
        told(h, t(UiText::ClipboardStopped));
        assert_eq!(h.text("a.txt"), ONE[0].1);
    });
}

#[test]
fn empty_clipboard_pastes_nothing_and_says_nothing() {
    in_both_orders(ONE, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+V");
        h.work();
        assert_eq!((h.text("a.txt"), notice(h)), (ONE[0].1.into(), None));
        assert!(!h.dirty("a.txt"));
    });
}

/// Строка, скопированная без выделения, и то же выделенное следом: вставка - по последней копии.
#[test]
fn copied_selection_like_the_copied_line_pastes_as_text() {
    in_both_orders(&[("a.txt", "ab\ncd\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+C");
        // Скопированная строка выделена: копия её же - выделенного.
        h.key("Ctrl+C");
        h.click(&h.text_area("a.txt"), 1, 1);
        h.key("Ctrl+V");
        h.work();
        assert_eq!(h.text("a.txt"), "ab\ncabd\n");
    });
}

/// Правая кнопка при нескольких курсорах их не сводит.
#[test]
fn menu_keeps_several_carets() {
    in_both_orders(ONE, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Alt+Down");
        let before = carets(h, "a.txt");
        assert!(before.contains(' '), "{before}");
        let at = h.at(&h.text_area("a.txt"), 3, 2);
        h.click_at(at, Button::Right);
        assert!(h.popup(AreaId::Menu));
        assert_eq!(carets(h, "a.txt"), before);
    });
}

/// Под вопросом о диске меню текста не открывается, и из панели без фокуса.
#[test]
fn no_menu_under_a_disk_question() {
    in_both_orders(&[("a.txt", "раз\n"), ("b.txt", "два\n")], |h| {
        h.open("a.txt", false);
        h.key("x");
        h.open("b.txt", true);
        h.change_on_disk("a.txt", "чужое\n");
        assert_eq!(h.questions(), 1);
        let at = h.at(&h.text_area("a.txt"), 0, 1);
        h.click_at(at, Button::Right);
        assert!(!h.popup(AreaId::Menu));
    });
}

/// Вставка, которую ждали до паники `Texts`, после неё места не занимает.
#[test]
fn paste_asked_before_a_panic_is_forgotten() {
    in_both_orders(ONE, |h| {
        h.open("a.txt", false);
        h.copy_from_outside("чужое");
        h.key("Ctrl+V");
        h.exec.panic_component(ComponentId::Texts);
        h.settle();
        assert_eq!(h.text("a.txt"), ONE[0].1);
        h.click(&h.text_area("a.txt"), 2, 0);
        h.key("Ctrl+V");
        h.work();
        assert_eq!(h.text("a.txt"), "один\nдва\nчужоетри\nчетыре");
    });
}

#[test]
fn lines_of_every_caret_are_cut_and_pasted_back_one_per_caret() {
    in_both_orders(ONE, |h| {
        h.open("a.txt", false);
        let area = h.text_area("a.txt");
        let at = h.at(&area, 2, 0);
        h.hold("Alt");
        h.click_at(at, Button::Left);
        h.hold("");
        assert_eq!(carets(h, "a.txt"), "0:0 2:0");
        h.key("Ctrl+X");
        assert_eq!(h.text("a.txt"), "два\nчетыре");
        assert_eq!(h.copied().as_deref(), Some("один\nтри\n"));
        h.key("Ctrl+V");
        h.work();
        assert_eq!(h.text("a.txt"), ONE[0].1);
    });
}

#[test]
fn copied_line_is_selected_and_pasted_above_until_another_copy() {
    in_both_orders(ONE, |h| {
        h.open("a.txt", false);
        go(h, "a.txt", (1, 2));
        h.key("Ctrl+C");
        assert_eq!(h.copied().as_deref(), Some("два\n"));
        assert_eq!(carets(h, "a.txt"), "1:3-1:0");
        // Поверх выделенного - как обычный текст.
        h.key("Ctrl+V");
        h.work();
        assert_eq!(h.text("a.txt"), "один\nдва\n\nтри\nчетыре");
        h.key("Ctrl+Z");
        go(h, "a.txt", (2, 1));
        h.key("Ctrl+V");
        h.work();
        assert_eq!(h.text("a.txt"), "один\nдва\nдва\nтри\nчетыре");
        assert_eq!(carets(h, "a.txt"), "3:1", "курсор у своего текста");

        // Чужой текст целыми строками не вставляется.
        h.copy_from_outside("чужое\n");
        h.key("Ctrl+V");
        h.work();
        assert_eq!(h.text("a.txt"), "один\nдва\nдва\nтчужое\nри\nчетыре");
        h.key("Ctrl+Z");

        // Выделенное при нескольких курсорах остаётся, строки у нескольких не выделяются.
        h.key("Ctrl+Alt+Up");
        h.key("Ctrl+C");
        assert_eq!(h.copied().as_deref(), Some("два\nтри\n"));
        assert_eq!(carets(h, "a.txt"), "3:1 2:1");
    });
}

#[test]
fn paste_after_the_place_changed_is_dropped() {
    type Leave = (&'static str, fn(&mut Harness));
    let leaves: [Leave; 4] = [
        ("набрано", |h| h.key("x")),
        ("курсор ушёл", |h| h.key("Right")),
        ("показан другой файл", |h| {
            h.open("b.txt", false)
        }),
        ("файл закрыт", |h| h.key("Ctrl+W")),
    ];
    for (why, leave) in leaves {
        in_both_orders(&[("a.txt", "раз\n"), ("b.txt", "два\n")], |h| {
            h.open("a.txt", false);
            h.copy_from_outside("P");
            h.key("Ctrl+V");
            // Чтение буфера не кончилось, а место другое.
            let finished = h.run_works();
            leave(h);
            h.finish(finished);
            h.work();
            assert_eq!(notice(h).as_deref(), Some(t(UiText::PasteDropped)), "{why}");
            for name in ["a.txt", "b.txt"] {
                let text = h.see::<Text>(&h.path(name));
                assert!(
                    text.is_none_or(|text| !text.snapshot.text().contains('P')),
                    "{why}"
                );
            }
        });
    }
}

#[test]
fn text_under_a_question_is_copied_but_not_cut_and_not_pasted_into() {
    in_both_orders(ONE, |h| {
        h.open("a.txt", false);
        h.copy_from_outside("P");
        h.key("x");
        h.key("Ctrl+V");
        let finished = h.run_works();
        question(h, "a.txt");
        h.finish(finished);
        assert_eq!(notice(h).as_deref(), Some(t(UiText::PasteDropped)));
        let text = h.text("a.txt");
        h.key("Ctrl+V");
        assert_eq!(notice(h).as_deref(), Some(t(UiText::PasteNotEditable)));
        h.key("Ctrl+X");
        assert_eq!(notice(h).as_deref(), Some(t(UiText::CutNotEditable)));
        assert_eq!(h.copied().as_deref(), Some("P"));
        h.key("Ctrl+C");
        assert_eq!(h.copied().as_deref(), Some("xодин\n"));
        h.work();
        assert_eq!(h.text("a.txt"), text);
    });
}

#[test]
fn panicked_paste_keeps_the_text_and_the_next_one_lands() {
    in_both_orders(ONE, |h| {
        h.open("a.txt", false);
        h.copy_from_outside("P");
        h.key("Ctrl+V");
        h.key("Ctrl+V");
        h.panic_at(ComponentId::Texts, ComponentCall::Handle, 0);
        h.work();
        h.assert_panicked();
        assert_eq!(h.text("a.txt"), ONE[0].1, "обе забыты");
        h.key("Ctrl+V");
        h.work();
        assert_eq!(h.text("a.txt"), "Pодин\nдва\nтри\nчетыре");
    });
}

#[test]
fn input_line_copies_cuts_and_takes_only_its_own_paste() {
    in_both_orders(ONE, |h| {
        let line = |h: &Harness| h.see::<Prompt>(&()).map(|line| line.text.clone());
        h.open("a.txt", false);
        h.key("Ctrl+F");
        for key in ["a", "b"] {
            h.key(key);
        }
        h.key("Ctrl+C");
        assert_eq!(h.copied(), None, "не выделено");
        h.key("Ctrl+A");
        h.key("Ctrl+C");
        h.key("End");
        h.key("Ctrl+V");
        h.work();
        assert_eq!(line(h).as_deref(), Some("abab"));
        h.key("Ctrl+A");
        h.key("Ctrl+X");
        assert_eq!(
            (line(h), h.copied()),
            (Some("".into()), Some("abab".into()))
        );

        h.key("Ctrl+V");
        let finished = h.run_works();
        h.key("Esc");
        h.key("Ctrl+F");
        h.finish(finished);
        assert_eq!(line(h).as_deref(), Some(""), "просила закрытая строка");
        assert_eq!(h.text("a.txt"), ONE[0].1);
    });
}

/// На сколько рядов разложена первая строка `name`.
fn pieces(h: &Harness, name: &str) -> usize {
    let rows = &h.see::<Viewport>(&h.path(name)).unwrap().rows;

    rows.iter().filter(|row| row.line == 0).count()
}

#[test]
fn wrap_is_switched_for_the_text_and_goes_by_its_place() {
    let long = "слово ".repeat(60);
    in_both_orders(
        &[("a.txt", &long), ("b.txt", &long), ("c.txt", &long)],
        |h| {
            h.open("a.txt", false);
            h.open("b.txt", true);
            assert_eq!((pieces(h, "a.txt"), pieces(h, "b.txt")), (1, 1));
            h.key("Alt+Z");
            assert_eq!(pieces(h, "a.txt"), 1, "перенос только у показанного");
            let half = pieces(h, "b.txt");
            assert!(half > 1);
            // С Ctrl и с Shift перенос не переключается.
            h.key("Ctrl+Alt+Z");
            h.key("Alt+Shift+Z");
            assert_eq!(pieces(h, "b.txt"), half);

            // Одна панель вдвое шире двух: рядов меньше.
            h.close("a.txt");
            let whole = pieces(h, "b.txt");
            assert!(whole < half, "{whole} {half}");

            // Настройка - для тех, у кого не переключали.
            h.configure(|settings| settings.wrap = true);
            h.open("c.txt", false);
            assert!(pieces(h, "c.txt") > 1 && h.wrapped());
            h.key("Alt+Z");
            assert_eq!(pieces(h, "c.txt"), 1);
            h.configure(|settings| settings.wrap = false);
            h.open("b.txt", false);
            assert_eq!(pieces(h, "b.txt"), whole);
        },
    );
}

#[test]
fn switched_wrap_outlives_the_tab_the_rename_and_a_panic() {
    let long = "слово ".repeat(60);
    in_both_orders(&[("a.txt", &long), ("b.txt", &long)], |h| {
        h.open("a.txt", false);
        h.key("Alt+Z");
        h.close("a.txt");
        h.open("b.txt", false);
        assert!(!h.wrapped());
        h.open("a.txt", false);
        assert!(h.wrapped() && pieces(h, "a.txt") > 1);
        h.rename("a.txt", "c.txt");
        assert!(h.wrapped() && pieces(h, "c.txt") > 1);

        h.close("c.txt");
        h.panic_at(ComponentId::Texts, ComponentCall::Handle, 0);
        h.key("Alt+Z");
        h.assert_panicked();
        assert!(!h.wrapped(), "переключение упало");
        h.open("c.txt", false);
        assert!(h.wrapped(), "память о закрытом цела");
    });
}

/// Пункты меню без подписей сочетаний.
fn items(h: &Harness) -> Vec<String> {
    let menu = h.see::<OpenMenu>(&());

    menu.map_or(Vec::new(), |menu| {
        menu.items.iter().map(|item| item.text.clone()).collect()
    })
}

fn labels(acts: &[(KeyAction, bool)]) -> Vec<String> {
    let label = |&(act, on): &(KeyAction, bool)| pepe_lib::popup::menu_label(act, on).0.to_owned();

    acts.iter().map(label).collect()
}

#[test]
fn menu_of_the_text_goes_by_its_state() {
    in_both_orders(ONE, |h| {
        h.open("a.txt", false);
        let at = h.at(&h.text_area("a.txt"), 2, 1);
        h.click_at(at, Button::Right);
        assert_eq!(carets(h, "a.txt"), "2:1", "курсор под указателем");
        let usual = [
            (KeyAction::GitBlame, false),
            (KeyAction::EditPaste, false),
            (KeyAction::CaretSelectNext, false),
            (KeyAction::CaretSelectEvery, false),
        ];
        let all = |extra: &[(KeyAction, bool)]| [&usual[..], extra].concat();
        assert_eq!(items(h), labels(&all(&[(KeyAction::ViewWrap, false)])));
        // Нажатие в текст мимо меню закрывает его и другого не открывает.
        h.click_at(h.at(&h.text_area("a.txt"), 0, 0), Button::Right);
        assert!(!h.popup(AreaId::Menu));

        h.key("Alt+Z");
        h.click_at(at, Button::Right);
        assert_eq!(items(h), labels(&all(&[(KeyAction::ViewWrap, true)])));
        let wrap = items(h).pop().unwrap();
        h.click_label(&menu_area(), &wrap);
        assert!(!h.wrapped(), "пункт выключил");

        // Выделенное и несколько курсоров нажатие не трогает.
        h.key("Ctrl+Alt+Up");
        h.key("Shift+End");
        let before = carets(h, "a.txt");
        h.click_at(
            Point {
                y: at.y + 20.0,
                ..at
            },
            Button::Right,
        );
        assert_eq!(carets(h, "a.txt"), before);
        let mut full = all(&[
            (KeyAction::CaretSingle, false),
            (KeyAction::ViewWrap, false),
        ]);
        full.insert(1, (KeyAction::EditCut, false));
        full.insert(2, (KeyAction::EditCopy, false));
        assert_eq!(items(h), labels(&full));
        h.click_label(
            &menu_area(),
            pepe_lib::popup::menu_label(KeyAction::EditCut, false).0,
        );
        assert_eq!(h.copied().as_deref(), Some("ва\nри"));
        assert_eq!(h.text("a.txt"), "один\nд\nт\nчетыре");
    });
}

fn menu_area() -> crate::exec::view::AreaKey {
    crate::exec::view::AreaKey::new(ComponentId::Popup, AreaId::Menu)
}

#[test]
fn menu_is_not_offered_under_a_question_and_at_a_file_without_text() {
    in_both_orders(&[("a.txt", "раз\n"), ("b.bin", "")], |h| {
        std::fs::write(h.path("b.bin"), [0x00, 0xff, 0xfe, b'a']).unwrap();
        h.open("b.bin", false);
        assert!(!h.see::<Text>(&h.path("b.bin")).unwrap().supported);
        let at = h.at(&h.text_area("b.bin"), 0, 1);
        h.click_at(at, Button::Right);
        assert!(!h.popup(AreaId::Menu));
        // Нетекст не правится, чем бы ни правили.
        h.copy_from_outside("P");
        h.key("x");
        h.key("Ctrl+V");
        h.work();
        assert!(!h.dirty("b.bin"));

        h.open("a.txt", false);
        h.key("x");
        question(h, "a.txt");
        h.click_at(at, Button::Right);
        assert!(!h.popup(AreaId::Menu));
    });
}

#[test]
fn right_press_at_a_fold_sign_opens_the_menu_and_folds_nothing() {
    in_both_orders(&[("a.rs", "fn a() {\n    b();\n}\n")], |h| {
        h.open("a.rs", false);
        h.settle();
        let text = h.text_area("a.rs");
        let gutter = h.see::<Viewport>(&h.path("a.rs")).unwrap().grid.gutter;
        let at = h.at(&text, 0, 0);
        let sign = (0..gutter as usize).map(|left| Point {
            x: at.x - f64::from(gutter) + left as f64,
            ..at
        });
        let over = |h: &mut Harness, at| {
            h.exec.move_pointer(at);
            h.exec.cursor_icon() == crate::exec::input::CursorIcon::Pointer
        };
        let sign = sign.into_iter().find(|at| over(h, *at)).expect("знак");
        h.click_at(sign, Button::Right);
        assert!(h.popup(AreaId::Menu));
        assert_eq!(h.see::<Viewport>(&h.path("a.rs")).unwrap().rows.len(), 4);
    });
}

#[test]
fn right_press_in_the_other_pane_brings_the_keys_and_the_menu_there() {
    in_both_orders(&[("a.txt", "раз\n"), ("b.txt", "два\n")], |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        let at = h.at(&h.text_area("a.txt"), 0, 2);
        h.click_at(at, Button::Right);
        assert_eq!(carets(h, "a.txt"), "0:2");
        h.key("Esc");
        assert_eq!(h.focus(), h.text_area("a.txt"));
    });
}

/// Верхний ряд области.
fn top_of(h: &Harness, name: &str) -> f64 {
    h.see::<Viewport>(&h.path(name)).unwrap().top
}

#[test]
fn jump_puts_the_line_in_the_middle_and_a_found_one_only_when_it_is_hardly_seen() {
    let lines: String = (0..200).map(|line| format!("строка {line}\n")).collect();
    in_both_orders(&[("a.txt", &lines), ("b.txt", &lines)], |h| {
        h.open("a.txt", false);
        let page = h.see::<Viewport>(&h.path("a.txt")).unwrap().rows.len();
        go(h, "a.txt", (100, 2));
        let top = top_of(h, "a.txt");
        assert!(
            (top + page as f64 / 2.0 - 100.0).abs() <= 1.0,
            "{top} {page}"
        );
        // Видимая строка - тоже в середину.
        go(h, "a.txt", (102, 0));
        assert_eq!(top_of(h, "a.txt"), top + 2.0);

        let found = |line| JumpTarget {
            center: false,
            ..(line, 0).into()
        };
        go(h, "a.txt", found(103));
        assert_eq!(top_of(h, "a.txt"), top + 2.0, "видна с запасом");
        go(h, "a.txt", found(top as usize + 3));
        assert!(top_of(h, "a.txt") < top, "у края - в середину");

        // Вкладка показана позже перехода: место встаёт с показом.
        h.open("b.txt", false);
        go(h, "a.txt", (150, 0));
        h.open("a.txt", false);
        let top = top_of(h, "a.txt");
        assert!(
            (top + page as f64 / 2.0 - 150.0).abs() <= 1.0,
            "{top} {page}"
        );
    });
}

#[test]
fn jump_selects_to_the_end_and_counts_in_the_units_of_the_server() {
    in_both_orders(&[("a.txt", "раз\n🙂🙂два\n")], |h| {
        let path = h.path("a.txt");
        let aim = JumpTarget {
            end: Some(TextPosition { line: 1, column: 7 }),
            utf16: true,
            ..(1, 4).into()
        };
        let how = OpenParams {
            show: true,
            ..OpenParams::default()
        };
        let at = Some(aim);
        h.exec.send(TextsMsg::Open { path, at, how });
        h.settle();
        assert_eq!(carets(h, "a.txt"), "1:5-1:2");
        let utf16 = false;
        go(h, "a.txt", JumpTarget { utf16, ..aim });
        assert_eq!(
            carets(h, "a.txt"),
            "1:5-1:4",
            "в символах; за концом - конец"
        );
    });
}

#[test]
fn encoding_change_is_not_an_edit() {
    in_both_orders(&[("a.rs", "fn a() {}\n"), ("b.rs", "")], |h| {
        h.open("a.rs", false);
        h.settle();
        h.key("x");
        h.settle();
        h.take_notices();
        h.parsed();
        let path = h.path("a.rs");
        let before = h.see::<Text>(&path).unwrap().clone();
        let encoding = FileEncoding::named("windows-1251").unwrap();
        let path = path.clone();
        h.exec.send(TextsMsg::SetEncoding { path, encoding });
        h.settle();
        assert_eq!(
            (h.take_notices(), h.parsed()),
            (vec![], vec![]),
            "текст тот же"
        );
        let after = h.see::<Text>(&h.path("a.rs")).unwrap();
        assert_eq!(after.revision(), before.revision());
        assert_eq!(after.snapshot.encoding(), encoding);
        h.key("Ctrl+S");
        h.settle();
        assert!(!h.dirty("a.rs"));

        // Одна кодировка - тоже несохранённая правка.
        let (path, encoding) = (h.path("a.rs"), FileEncoding::UTF8);
        h.exec.send(TextsMsg::SetEncoding { path, encoding });
        assert!(h.dirty("a.rs"));
        h.key("Ctrl+S");
        h.settle();
        assert!(!h.dirty("a.rs"));
    });
}

#[test]
fn file_changed_while_it_was_read_is_read_again() {
    in_both_orders(ONE, |h| {
        h.ask_open("a.txt", false);
        let finished = h.run_works();
        h.rewrite("a.txt", "другое длиннее прежнего текста\n");
        h.finish(finished);
        assert_eq!(h.text("a.txt"), ONE[0].1);
        h.watched(&["a.txt"]);
        h.settle();
        assert_eq!(h.text("a.txt"), "другое длиннее прежнего текста\n");
        assert!(!h.dirty("a.txt"));
    });
}

#[test]
fn every_edit_key_acts_at_every_caret() {
    let text = "аа бб\nвв гг\n";
    let steps: &[(&str, &str, &str)] = &[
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
    for &(key, then, at) in steps {
        in_both_orders(&[("a.txt", text)], |h| {
            h.open("a.txt", false);
            go(h, "a.txt", (0, 2));
            h.key("Ctrl+Alt+Down");
            h.key(key);
            assert_eq!(
                (&*h.text("a.txt"), &*carets(h, "a.txt")),
                (then, at),
                "{key}"
            );
            h.key("Ctrl+Z");
            assert_eq!(h.text("a.txt"), text, "{key}: одним шагом");
        });
    }
}
