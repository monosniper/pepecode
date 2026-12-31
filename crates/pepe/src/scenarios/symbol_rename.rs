//! Переименование символа: поле на месте имени, предпросмотр мест с отметками, правка открытых
//! текстов и запись закрытых файлов, отмена во всех файлах, отказы сервера и чужие изменения.

use pepe_lib::lang::file_languages::FileRule;
use pepe_ui::{
    draw::parts::Tone,
    keys::KeyAction,
    text::{Phrase, UiText, Wording, t},
};
use serde_json::{Value, json};

use super::{
    harness::{Harness, default_capabilities, in_both_orders},
    panics::panic_at_every_point_in,
};
use crate::{
    config::view::Language,
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon},
        place_of,
        view::{AreaId, AreaKey, Point},
        work::FinishedWork,
    },
    popup::view::{Dialog, DialogView, OpenMenu},
    status::view::TOASTS_AREA,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::Caret,
        view::Text,
    },
};

const FILES: &[(&str, &str)] = &[
    ("a.rs", "fn alpha() {}\nalpha(); alpha();\n"),
    ("b.rs", "ы alpha();\n"),
    ("src/c.rs", "use alpha;\r\nalpha();\r\n"),
    ("d.txt", "alpha\n"),
];

pub(super) const FIELD: AreaKey = AreaKey {
    component: ComponentId::SymbolRename,
    area: AreaId::NameField,
};

/// Окно предпросмотра занимает всё окно редактора.
const PREVIEW: AreaKey = AreaKey {
    component: ComponentId::SymbolRename,
    area: AreaId::RenamePreview,
};

fn range(line: usize, start: usize, end: usize) -> Value {
    json!({"start": {"line": line, "character": start},
           "end": {"line": line, "character": end}})
}

/// Правки, которыми сервер меняет каждое `alpha` файлов `texts` на новое имя из вопроса.
fn edits_of(root: &str, texts: &[(&str, &str)], params: &Value) -> Value {
    let new_name = params["newName"].clone();
    let mut changes = serde_json::Map::new();
    for (name, text) in texts.iter().filter(|(name, _)| name.ends_with(".rs")) {
        let mut edits = Vec::new();
        for (line, text) in text.lines().enumerate() {
            edits.extend(text.match_indices("alpha").map(|(byte, matched_text)| {
                let start = text[..byte].encode_utf16().count();

                json!({
                    "range": range(line, start, start + matched_text.len()),
                    "newText": new_name,
                })
            }));
        }
        if !edits.is_empty() {
            changes.insert(format!("file://{root}{name}"), json!(edits));
        }
    }

    json!({"changes": changes})
}

/// Сервер с возможностью `provider` переименовывает `alpha` в файлах проекта `texts`.
fn prepare_server_with(h: &mut Harness, provider: Value, texts: &'static [(&str, &str)]) {
    let mut initialize_result = default_capabilities();
    initialize_result["result"]["capabilities"]["renameProvider"] = provider;
    h.set_initialize_result(Some(initialize_result));
    h.answers("textDocument/prepareRename", Ok(range(0, 3, 8)));
    let root = h.path("").display().to_string();
    h.answers_with("textDocument/rename", move |params| {
        edits_of(&root, texts, params)
    });
}

pub(super) fn prepare_server(h: &mut Harness) {
    prepare_server_with(h, json!({"prepareProvider": true}), FILES);
}

fn move_caret(h: &mut Harness, name: &str, at: (usize, usize)) {
    let path = h.path(name);
    h.exec.send(TextsMsg::MoveCaret {
        path,
        at: at.into(),
        cause: JumpCause::NoHistory,
    });
}

/// Открывает `a.rs` и вызывает переименование `alpha` из первой строки.
fn open_field(h: &mut Harness) {
    h.open("a.rs", false);
    move_caret(h, "a.rs", (0, 4));
    h.key("Shift+F6");
    h.settle();
}

fn is_previewed(h: &Harness) -> bool {
    place_of(&h.exec, &PREVIEW).is_some_and(|place| !place.is_empty())
}

/// Надписи предпросмотра.
fn preview_texts(h: &Harness) -> Vec<String> {
    let rows = h.rows(&PREVIEW).into_iter();

    rows.map(|(_, text)| text).collect()
}

fn assert_shown(h: &Harness, expected: &str) {
    let texts = preview_texts(h);
    assert!(
        texts.iter().any(|text| text == expected),
        "{expected}: {texts:?}"
    );
}

fn checked_label(count: usize, files: usize) -> String {
    Phrase::RenameChecked { count, files }.to_string()
}

/// Проходит переименование до конца или до того места, где его прервали.
fn rename_everywhere(h: &mut Harness) {
    open_field(h);
    if field_text(h).is_some() {
        submit(h, "beta");
    }
    if is_previewed(h) {
        h.key("Enter");
        h.settle();
    }
}

/// Набирает имя в поле, стирает его и закрывает поле.
pub(super) fn type_name(h: &mut Harness) {
    open_field(h);
    h.type_in("b");
    h.key("Backspace");
    h.key("Enter");
    h.key("Esc");
}

/// Ставит указатель на поле и закрывает поле.
pub(super) fn hover_field(h: &mut Harness) {
    open_field(h);
    let name_start = h.at(&h.text_area("a.rs"), 0, 4);
    h.exec.move_pointer(name_start);
    h.key("Esc");
}

fn field_text(h: &Harness) -> Option<String> {
    let place = place_of(&h.exec, &FIELD).filter(|place| !place.is_empty())?;
    let rows = h.rows(&FIELD).into_iter();
    // Поле рисуется поверх остатка строки, который начинается у его края.
    let mut visible_rows = rows.filter(|(rect, _)| {
        place.contains(Point {
            x: rect.x,
            y: rect.y + rect.height / 2.0,
        })
    });

    Some(
        visible_rows
            .next_back()
            .map_or(String::new(), |(_, text)| text),
    )
}

/// Ошибка под полем: она стоит на месте подсказки и рисуется последней.
fn field_error(h: &Harness) -> Option<String> {
    let texts: Vec<String> = h.rows(&FIELD).into_iter().map(|(_, text)| text).collect();
    let has_hint = texts.iter().any(|text| text == t(UiText::RenameHere));

    texts.into_iter().next_back().filter(|_| !has_hint)
}

fn dialog(h: &Harness) -> Option<&DialogView> {
    h.see::<Dialog>(&AreaId::Modal)
}

/// Набирает в поле новое имя и отправляет его.
fn submit(h: &mut Harness, name: &str) {
    h.key("Ctrl+A");
    h.type_in(name);
    h.key("Enter");
    h.settle();
}

fn disk_text(h: &Harness, name: &str) -> String {
    std::fs::read_to_string(h.path(name)).unwrap()
}

fn renamed_message(files: usize) -> String {
    Phrase::Renamed {
        files,
        undo: "Ctrl+Z".into(),
    }
    .to_string()
}

/// Открытые тексты правятся, закрытые файлы пишутся сразу, а одна отмена возвращает имя везде.
#[test]
fn rename_and_its_undo_cover_open_and_closed_files() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("b.rs", false);
        open_field(h);
        assert_eq!(h.focus(), FIELD);
        assert_eq!(field_text(h).as_deref(), Some("alpha"));
        submit(h, "beta");
        assert_eq!(field_text(h), None, "поле уступило предпросмотру");
        assert_eq!(h.focus(), PREVIEW);
        for expected in ["alpha", "beta", "a.rs", "b.rs", "c.rs", "src"] {
            assert_shown(h, expected);
        }
        assert_shown(h, &checked_label(6, 3));
        assert_eq!(h.text("a.rs"), FILES[0].1, "до согласия ничего не правится");
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "fn beta() {}\nbeta(); beta();\n");
        assert_eq!(h.text("b.rs"), "ы beta();\n");
        assert_eq!(disk_text(h, "src/c.rs"), "use beta;\r\nbeta();\r\n");
        assert_eq!(h.text("src/c.rs"), "<закрыт>");
        assert_eq!(disk_text(h, "a.rs"), FILES[0].1, "открытые не сохраняются");
        assert!(h.is_dirty("a.rs") && h.is_dirty("b.rs"));
        assert_eq!(h.notice(), Some((&*renamed_message(3), Tone::Done)));
        assert_eq!(h.focus(), h.text_area("a.rs"));
        let caret = h.see::<Caret>(&h.path("a.rs")).unwrap().position;
        assert_eq!((caret.line, caret.column), (0, 7), "за новым именем");

        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(h.text("a.rs"), FILES[0].1);
        assert_eq!(h.text("b.rs"), FILES[1].1);
        assert_eq!(disk_text(h, "src/c.rs"), FILES[2].1);
        assert!(!h.is_dirty("a.rs") && !h.is_dirty("b.rs"));
        let undone_message = Phrase::RenameUndone(3).to_string();
        assert_eq!(h.notice(), Some((&*undone_message, Tone::Done)));

        // Повтор отменённого тоже один на все файлы, из любого из них.
        h.open("b.rs", false);
        h.key("Ctrl+Shift+Z");
        h.settle();
        assert_eq!(h.text("a.rs"), "fn beta() {}\nbeta(); beta();\n");
        assert_eq!(h.text("b.rs"), "ы beta();\n");
        assert_eq!(disk_text(h, "src/c.rs"), "use beta;\r\nbeta();\r\n");
        let redone = Phrase::RenameRedone(3).to_string();
        assert_eq!(h.notice(), Some((&*redone, Tone::Done)));
        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(h.text("a.rs"), FILES[0].1);
        assert_eq!(disk_text(h, "src/c.rs"), FILES[2].1);
        h.check();
    });
}

/// Свои правки после переименования отменяются первыми, а в других текстах остаются, хотя имя в них
/// возвращается.
#[test]
fn later_edits_survive_the_undo_of_the_rename() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("b.rs", false);
        rename_everywhere(h);
        h.open("b.rs", false);
        h.key("Ctrl+Home");
        h.key("x");
        h.open("a.rs", false);
        h.key("y");
        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(h.text("a.rs"), "fn beta() {}\nbeta(); beta();\n");
        assert_eq!(h.text("b.rs"), "xы beta();\n", "отменена только буква");
        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(h.text("a.rs"), FILES[0].1);
        assert_eq!(h.text("b.rs"), "xы alpha();\n");
        assert_eq!(disk_text(h, "src/c.rs"), FILES[2].1);
        // Имя вернулось отдельной правкой: она отменяется только здесь.
        h.open("b.rs", false);
        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(h.text("b.rs"), "xы beta();\n");
        assert_eq!(h.text("a.rs"), FILES[0].1);
        h.check();
    });
}

/// Имя, которое после переименования изменили сами, не возвращается, и об этом сказано.
#[test]
fn name_edited_since_is_reported() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("b.rs", false);
        rename_everywhere(h);
        h.open("b.rs", false);
        move_caret(h, "b.rs", (0, 4));
        h.key("x");
        h.open("a.rs", false);
        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(h.text("a.rs"), FILES[0].1);
        assert_eq!(h.text("b.rs"), "ы bexta();\n");
        let (text, tone) = h.notice().unwrap();
        assert!(text.contains("b.rs"), "{text}");
        assert_eq!(tone, Tone::Error);
    });
}

/// Закрытый файл, открытый или закрытый после переименования, всё равно возвращается.
#[test]
fn files_opened_and_closed_later_are_restored_too() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("b.rs", false);
        rename_everywhere(h);
        h.open("src/c.rs", false);
        h.open("b.rs", false);
        h.key("Ctrl+S");
        h.settle();
        h.close("b.rs");
        h.settle();
        assert_eq!(disk_text(h, "b.rs"), "ы beta();\n");
        h.open("a.rs", false);
        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(h.text("a.rs"), FILES[0].1);
        assert_eq!(disk_text(h, "b.rs"), FILES[1].1);
        assert_eq!(h.text("src/c.rs"), FILES[2].1);
        h.check();
    });
}

/// Закрытый файл изменили между переименованием и отменой: о нём спрашивают, а чужое изменение
/// остаётся при любом ответе.
#[test]
fn undo_asks_about_a_file_changed_since() {
    for restores in [false, true] {
        in_both_orders(FILES, |h| {
            prepare_server(h);
            rename_everywhere(h);
            let foreign_text = "// чужое\r\nuse beta;\r\nbeta();\r\n";
            std::fs::write(h.path("src/c.rs"), foreign_text).unwrap();
            h.key("Ctrl+Z");
            h.settle();
            assert_eq!(h.text("a.rs"), FILES[0].1);
            assert_eq!(disk_text(h, "b.rs"), FILES[1].1);
            assert_eq!(
                disk_text(h, "src/c.rs"),
                foreign_text,
                "без вопроса не тронут"
            );
            let view = dialog(h).unwrap();
            assert_eq!(view.title, t(UiText::FileChangedOnDisk));
            assert_eq!(view.text, t(UiText::RestoreInChanged));
            assert_eq!(view.files[0].name, "c.rs");
            if restores {
                h.key("Right");
            }
            h.key("Enter");
            h.settle();
            assert!(dialog(h).is_none());
            let (text, tone) = h.notice().unwrap();
            if restores {
                assert_eq!(tone, Tone::Done, "{text}");
                assert_eq!(
                    disk_text(h, "src/c.rs"),
                    "// чужое\r\nuse alpha;\r\nalpha();\r\n"
                );
            } else {
                assert_eq!(tone, Tone::Error);
                assert!(text.contains("c.rs"), "{text}");
                assert_eq!(disk_text(h, "src/c.rs"), foreign_text);
            }
            h.check();
        });
    }
}

/// Мест в других файлах нет: замена идёт сразу, без окна, и отменяется как обычная правка.
#[test]
fn name_used_in_one_file_is_replaced_at_once() {
    const ONE: &[(&str, &str)] = &[("a.rs", "fn alpha() {}\nalpha();\n")];
    in_both_orders(ONE, |h| {
        prepare_server_with(h, json!({"prepareProvider": true}), ONE);
        open_field(h);
        submit(h, "beta");
        assert!(!is_previewed(h));
        assert_eq!(h.text("a.rs"), "fn beta() {}\nbeta();\n");
        let message = Phrase::Renamed {
            files: 1,
            undo: "".into(),
        }
        .to_string();
        assert_eq!(h.notice(), Some((&*message, Tone::Done)));
        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(h.text("a.rs"), ONE[0].1);
    });
}

/// "Только здесь" меняет одно место под курсором.
#[test]
fn only_the_place_at_the_caret_is_renamed() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        open_field(h);
        submit(h, "beta");
        h.click_label(&PREVIEW, t(UiText::OnlyHere));
        h.settle();
        assert!(!is_previewed(h));
        assert_eq!(h.text("a.rs"), "fn beta() {}\nalpha(); alpha();\n");
        assert_eq!(disk_text(h, "b.rs"), FILES[1].1);
        assert_eq!(disk_text(h, "src/c.rs"), FILES[2].1);
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.rs"), FILES[0].1);
    });
}

/// Отметки: пробел снимает её у места, файла и группы, щелчок по квадратику - тоже, а меняются
/// только отмеченные.
#[test]
fn only_marked_places_are_replaced() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        open_field(h);
        submit(h, "beta");
        // Выбрано место, от которого начали: оно в раскрытом файле.
        h.key("Space");
        assert_shown(h, &checked_label(5, 3));
        // Выше - файл: частичная отметка становится полной, а полная снимается.
        h.key("Up");
        h.key("Space");
        assert_shown(h, &checked_label(6, 3));
        h.key("Space");
        assert_shown(h, &checked_label(3, 2));
        h.key("Home");
        h.key("Space");
        assert_shown(h, &checked_label(6, 3));
        // Квадратик стоит слева от значка и имени файла.
        let name = h
            .rows(&PREVIEW)
            .into_iter()
            .find(|(_, text)| text == "b.rs");
        let (rect, _) = name.unwrap();
        let check = Point {
            x: rect.x - 40.0,
            y: rect.y + rect.height / 2.0,
        };
        h.exec.move_pointer(check);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(check, Button::Left);
        assert_shown(h, &checked_label(5, 2));
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "fn beta() {}\nbeta(); beta();\n");
        assert_eq!(disk_text(h, "b.rs"), FILES[1].1);
        assert_eq!(disk_text(h, "src/c.rs"), "use beta;\r\nbeta();\r\n");
        assert_eq!(h.notice(), Some((&*renamed_message(2), Tone::Done)));
    });
}

/// Изменились только закрытые файлы: нажать Ctrl+Z негде, и отменяет кнопка уведомления.
#[test]
fn rename_without_open_texts_is_undone_by_the_button() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        open_field(h);
        submit(h, "beta");
        // Отметка файла `a.rs`, единственного открытого.
        h.key("Up");
        h.key("Space");
        assert_shown(h, &checked_label(3, 2));
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), FILES[0].1);
        assert_eq!(disk_text(h, "b.rs"), "ы beta();\n");
        let message = h.rows(&TOASTS_AREA).into_iter().map(|(_, text)| text);
        let message = message.collect::<Vec<_>>().join(" ");
        assert!(!message.contains("Ctrl+Z"), "{message}");
        h.click_label(&TOASTS_AREA, t(UiText::RestoreName));
        h.settle();
        assert_eq!(disk_text(h, "b.rs"), FILES[1].1);
        assert_eq!(disk_text(h, "src/c.rs"), FILES[2].1);
    });
}

/// Без отметок заменять нечего: кнопка и Enter ничего не делают.
#[test]
fn nothing_marked_is_nothing_to_replace() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        open_field(h);
        submit(h, "beta");
        h.key("Home");
        h.key("Space");
        assert_shown(h, &checked_label(0, 0));
        h.key("Enter");
        assert!(is_previewed(h));
        let button = h.label(&PREVIEW, t(UiText::RenameEverywhere));
        h.exec.move_pointer(button);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        h.click_at(button, Button::Left);
        assert!(is_previewed(h));
        h.key("Esc");
        assert!(!is_previewed(h));
        assert_eq!(h.text("a.rs"), FILES[0].1);
    });
}

/// Файлы раскрывают стрелки и щелчок, F7 идёт по местам, а справа видно, как было и как станет.
#[test]
fn places_are_walked_and_shown_before_and_after() {
    in_both_orders(FILES, |h| {
        h.resize(1000.0, 700.0);
        prepare_server(h);
        open_field(h);
        submit(h, "beta");
        assert_shown(h, "fn alpha() {}");
        assert_shown(h, "fn beta() {}");
        let row_count = |h: &Harness| preview_texts(h).len();
        let expanded_count = row_count(h);
        h.key("Left");
        h.key("Left");
        assert!(row_count(h) < expanded_count, "файл свёрнут");
        h.key("Right");
        for (line, new_text) in [
            (1, "fn beta() {}"),
            (2, "beta(); alpha();"),
            (2, "alpha(); beta();"),
            (1, "ы beta();"),
        ] {
            h.key("F7");
            assert_shown(h, new_text);
            let place = Phrase::AtLine(line).to_string();
            let texts = preview_texts(h);
            assert!(texts.iter().any(|text| text.ends_with(&place)), "{texts:?}");
        }
        h.key("Shift+F7");
        assert_shown(h, "alpha(); beta();");
        h.click_label(&PREVIEW, "c.rs");
        assert_shown(h, "use beta;");
        h.key("Tab");
        h.key("Tab");
        h.key("Space");
        h.settle();
        assert_eq!(h.text("a.rs"), "fn beta() {}\nalpha(); alpha();\n");
    });
}

/// Места в строках и комментариях стоят отдельной группой и без отметки; подстановка в строку -
/// код. Без таких мест группы нет.
#[test]
fn places_in_strings_and_comments_wait_for_a_mark() {
    const MIXED: &[(&str, &str)] = &[
        (
            "a.rs",
            "fn alpha() {}\n// alpha\nlet a = \"alpha\";\nprintln!(\"{alpha}\");\n",
        ),
        ("b.rs", "alpha();\n"),
    ];
    in_both_orders(MIXED, |h| {
        h.resize(1000.0, 700.0);
        prepare_server_with(h, json!({"prepareProvider": true}), MIXED);
        open_field(h);
        submit(h, "beta");
        assert_shown(h, t(UiText::PlacesInCode));
        assert_shown(h, t(UiText::PlacesInText));
        assert_shown(h, &checked_label(3, 2));
        h.key("Enter");
        h.settle();
        assert_eq!(
            h.text("a.rs"),
            "fn beta() {}\n// alpha\nlet a = \"alpha\";\nprintln!(\"{beta}\");\n"
        );
        assert_eq!(disk_text(h, "b.rs"), "beta();\n");
    });
    in_both_orders(FILES, |h| {
        prepare_server(h);
        open_field(h);
        submit(h, "beta");
        assert!(is_previewed(h));
        let texts = preview_texts(h);
        assert!(!texts.contains(&t(UiText::PlacesInText).to_owned()));
    });
}

/// Код файл или текст, решает правило языка, а не расширение: в тексте места ждут отметки.
#[test]
fn language_rule_decides_whether_a_file_is_prose() {
    const CODE: &[(&str, &str)] = &[("a.rs", "fn alpha() {}\n"), ("b.rs", "alpha();\n")];
    for is_prose in [false, true] {
        in_both_orders(CODE, |h| {
            h.resize(1000.0, 700.0);
            prepare_server_with(h, json!({"prepareProvider": true}), CODE);
            if is_prose {
                h.configure(|settings| {
                    settings.file_rules = vec![FileRule::new("b.*", Language::Markdown, None)];
                });
            }
            open_field(h);
            submit(h, "beta");
            assert!(is_previewed(h));
            let has_text_group = preview_texts(h).contains(&t(UiText::PlacesInText).to_owned());
            assert_eq!(has_text_group, is_prose);
        });
    }
}

/// Пока имя набирают, остальные места своего текста рисуются с ним, а подсказка говорит, сколько
/// мест в других файлах. Сам текст не меняется, и Esc возвращает прежнее.
#[test]
fn typed_name_is_seen_in_the_whole_text() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        open_field(h);
        let texts = |h: &Harness| -> Vec<String> {
            h.rows(&FIELD).into_iter().map(|(_, text)| text).collect()
        };
        let hint = Phrase::PlacesElsewhere { count: 3, files: 2 }.to_string();
        assert!(texts(h).contains(&hint), "{:?}", texts(h));
        h.key("Ctrl+A");
        h.type_in("beta");
        let names = texts(h).iter().filter(|text| *text == "beta").count();
        assert_eq!(names, 3, "поле и два места: {:?}", texts(h));
        assert_eq!(h.notice(), Some(("alpha → beta", Tone::Plain)));
        assert_eq!(h.text("a.rs"), FILES[0].1);
        h.key("Esc");
        assert!(texts(h).is_empty());
        assert_eq!(h.notice(), None);
        assert_eq!(h.text("a.rs"), FILES[0].1);
    });
}

/// До вопроса о правках сервер узнаёт нынешние тексты всех открытых файлов.
#[test]
fn server_learns_every_open_text_before_the_edits() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("b.rs", false);
        // О наборе букв сервер узнал бы раньше: по ним спрашивают дополнение.
        h.key("Ctrl+D");
        open_field(h);
        h.take_requests("textDocument/prepareRename");
        h.take_requests("textDocument/rename");
        submit(h, "beta");
        assert_eq!(
            h.server_text("b.rs").as_deref(),
            Some("ы alpha();\nы alpha();\n")
        );
        let [request] = &h.take_requests("textDocument/rename")[..] else {
            panic!("вопрос один");
        };
        assert_eq!(request["newName"], "beta");
        assert_eq!(request["position"], json!({"line": 0, "character": 3}));
        h.key("Esc");
        h.settle();
        assert_eq!(h.text("b.rs"), "ы alpha();\nы alpha();\n");
    });
}

#[test]
fn escape_and_an_outside_press_leave_everything_as_it_was() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        open_field(h);
        h.type_in("beta");
        h.key("Esc");
        assert_eq!(field_text(h), None);
        assert_eq!(h.focus(), h.text_area("a.rs"));
        open_field(h);
        let outside = h.at(&h.text_area("a.rs"), 6, 30);
        h.click_at(outside, Button::Left);
        assert_eq!(field_text(h), None);
        // Прежнее имя закрывает поле без вопроса серверу.
        open_field(h);
        h.take_requests("textDocument/rename");
        h.key("Enter");
        h.settle();
        assert_eq!(field_text(h), None);
        assert!(h.take_requests("textDocument/rename").is_empty());
        // Отказ в предпросмотре: клавишей и кнопкой.
        for is_cancelled_by_key in [true, false] {
            open_field(h);
            submit(h, "beta");
            assert!(is_previewed(h));
            match is_cancelled_by_key {
                true => h.key("Esc"),
                false => h.click_label(&PREVIEW, t(UiText::RenameCancelButton)),
            }
            h.settle();
            assert!(!is_previewed(h));
        }
        // Имя отправлено, но ответ ещё не пришёл.
        open_field(h);
        h.key("Ctrl+A");
        h.type_in("beta");
        h.key("Enter");
        h.key("Esc");
        h.settle();
        assert!(!is_previewed(h));
        assert_eq!(h.text("a.rs"), FILES[0].1);
        assert_eq!(disk_text(h, "src/c.rs"), FILES[2].1);
        h.check();
    });
}

/// Поле стоит на имени и растёт вместе с набранным, а указатель ставит в нём курсор.
#[test]
fn field_covers_the_name_and_grows() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        open_field(h);
        let field = place_of(&h.exec, &FIELD).unwrap();
        let name_start = h.at(&h.text_area("a.rs"), 0, 3);
        assert!(field.contains(name_start), "{field:?} {name_start:?}");
        assert!((field.x - name_start.x).abs() < 12.0);
        h.type_in(&"n".repeat(40));
        let wide_field = place_of(&h.exec, &FIELD).unwrap();
        assert_eq!((wide_field.x, wide_field.y), (field.x, field.y));
        assert!(wide_field.width > field.width);
        h.type_in(&"n".repeat(200));
        let text = place_of(&h.exec, &h.text_area("a.rs")).unwrap();
        let widest_field = place_of(&h.exec, &FIELD).unwrap();
        assert!(widest_field.x + widest_field.width <= text.x + text.width);
        h.key("Ctrl+A");
        h.type_in("beta");
        let start = Point {
            x: field.x + 1.0,
            y: field.y + field.height / 2.0,
        };
        h.exec.move_pointer(start);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
        h.click_at(start, Button::Left);
        h.type_in("x");
        assert_eq!(field_text(h).as_deref(), Some("xbeta"));
        h.key("Esc");
    });
}

#[test]
fn refusals_are_told() {
    in_both_orders(FILES, |h| {
        // Язык без сервера.
        h.open("d.txt", false);
        h.key("Shift+F6");
        h.settle();
        let not_asked = Wording::from(UiText::ServerNotAsked)
            .because(UiText::NoLanguageForFile)
            .to_string();
        assert_eq!(h.notice().map(|it| it.0), Some(&*not_asked));
        assert_eq!(field_text(h), None);
        let not_renamed = |reason: UiText| {
            Wording::from(UiText::SymbolNotRenamed)
                .because(reason)
                .to_string()
        };
        prepare_server(h);
        h.answers("textDocument/prepareRename", Ok(Value::Null));
        open_field(h);
        let expected = not_renamed(UiText::NothingToRename);
        assert_eq!(h.notice(), Some((&*expected, Tone::Error)));
        assert_eq!(field_text(h), None);
        h.answers("textDocument/prepareRename", Err("сервер занят"));
        open_field(h);
        let expected = not_renamed(UiText::ServerRefused);
        assert_eq!(h.notice(), Some((&*expected, Tone::Error)));
        // Отказ на само имя виден под полем и пропадает, когда имя правят.
        h.answers("textDocument/prepareRename", Ok(range(0, 3, 8)));
        h.answers("textDocument/rename", Err("имя занято"));
        open_field(h);
        submit(h, "beta");
        assert_eq!(field_error(h).as_deref(), Some(t(UiText::ServerRefused)));
        assert_eq!(field_text(h).as_deref(), Some("beta"));
        h.type_in("2");
        assert_eq!(field_error(h), None);
        h.key("Ctrl+A");
        h.key("Backspace");
        h.key("Enter");
        assert_eq!(field_error(h).as_deref(), Some(t(UiText::NeedName)));
        // Правки, которые редактор не применит целиком, не применяются совсем.
        let uri = format!("file://{}", h.path("a.rs").display());
        let operation = json!({"documentChanges": [
            {"textDocument": {"uri": uri, "version": null},
             "edits": [{"range": range(0, 3, 8), "newText": "beta"}]},
            {"kind": "rename", "oldUri": uri, "newUri": uri},
        ]});
        h.answers("textDocument/rename", Ok(operation));
        submit(h, "beta");
        assert_eq!(field_error(h).as_deref(), Some(t(UiText::RenameMovesFiles)));
        h.answers("textDocument/rename", Ok(json!({"changes": {}})));
        submit(h, "gamma");
        assert_eq!(field_error(h).as_deref(), Some(t(UiText::NothingToRename)));
        // Файл из правок не прочитать.
        let missing_file_edits = json!({"changes": {"file:///no/x.rs":
            [{"range": range(0, 0, 1), "newText": "b"}]}});
        h.answers("textDocument/rename", Ok(missing_file_edits));
        submit(h, "delta");
        assert!(field_error(h).unwrap().contains("x.rs"));
        assert!(!is_previewed(h));
        assert_eq!(h.text("a.rs"), FILES[0].1);
        h.key("Esc");
    });
}

/// Закрытый файл нельзя записать: не переименовано ничего, и об этом сказано до правок.
#[test]
fn read_only_file_stops_the_whole_rename() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        pepe_lib::platform::set_mode(&h.path("src/c.rs"), 0o400).unwrap();
        open_field(h);
        submit(h, "beta");
        let error = field_error(h).unwrap();
        assert!(
            error.contains("c.rs") && error.contains(t(UiText::ReadOnlyFile)),
            "{error}"
        );
        assert!(!is_previewed(h));
        for (name, text) in FILES {
            assert_eq!(disk_text(h, name), *text);
        }
        assert_eq!(h.text("a.rs"), FILES[0].1);
        h.key("Esc");
        pepe_lib::platform::set_mode(&h.path("src/c.rs"), 0o600).unwrap();
        rename_everywhere(h);
        assert_eq!(disk_text(h, "src/c.rs"), "use beta;\r\nbeta();\r\n");
    });
}

/// Сервер правит файл, который не читается как текст: не переименовано ничего, файл цел, открыт он
/// или нет.
#[test]
fn file_that_is_not_text_stops_the_whole_rename() {
    const BINARY: &[u8] = b"alpha\x01\xff\n";
    const TEXTS: &[(&str, &str)] = &[("a.rs", "fn alpha() {}\n"), ("e.rs", "alpha\n")];
    for is_open in [false, true] {
        in_both_orders(TEXTS, |h| {
            prepare_server_with(h, json!({"prepareProvider": true}), TEXTS);
            std::fs::write(h.path("e.rs"), BINARY).unwrap();
            if is_open {
                h.open("e.rs", true);
            }
            open_field(h);
            submit(h, "beta");
            let error = field_error(h).unwrap();
            assert!(
                error.contains("e.rs") && error.contains(t(UiText::BinaryFile)),
                "{error}"
            );
            assert!(dialog(h).is_none());
            assert_eq!(h.text("a.rs"), "fn alpha() {}\n");
            assert_eq!(std::fs::read(h.path("e.rs")).unwrap(), BINARY);
            h.key("Esc");
        });
    }
}

#[test]
fn server_without_rename_says_so() {
    in_both_orders(FILES, |h| {
        open_field(h);
        let expected = Wording::from(UiText::SymbolNotRenamed)
            .because(UiText::ServerCannotRename)
            .to_string();
        assert_eq!(h.notice(), Some((&*expected, Tone::Error)));
        assert_eq!(field_text(h), None);
    });
}

/// Сервер без `prepareRename` о месте не спрашивают: переименовывается слово у курсора.
#[test]
fn word_at_the_caret_is_taken_without_the_preparation() {
    in_both_orders(FILES, |h| {
        prepare_server_with(h, json!(true), FILES);
        h.open("a.rs", false);
        move_caret(h, "a.rs", (1, 5));
        h.key("Shift+F6");
        h.settle();
        assert_eq!(field_text(h).as_deref(), Some("alpha"));
        assert!(h.take_requests("textDocument/prepareRename").is_empty());
        h.key("Esc");
        move_caret(h, "a.rs", (0, 11));
        h.key("Shift+F6");
        h.settle();
        assert_eq!(field_text(h), None, "слова здесь нет");
    });
}

/// Закрытый файл изменили, пока было открыто окошко: о записи поверх спрашивают.
#[test]
fn foreign_change_of_a_closed_file_is_asked_about() {
    for overwrites in [false, true] {
        in_both_orders(FILES, |h| {
            prepare_server(h);
            open_field(h);
            submit(h, "beta");
            std::fs::write(h.path("src/c.rs"), "чужое alpha\n").unwrap();
            h.key("Enter");
            h.settle();
            assert_eq!(h.text("a.rs"), "fn beta() {}\nbeta(); beta();\n");
            assert_eq!(disk_text(h, "b.rs"), "ы beta();\n");
            let view = dialog(h).unwrap();
            assert_eq!(view.title, t(UiText::FileChangedOnDisk));
            assert_eq!(view.files.len(), 1);
            assert_eq!(disk_text(h, "src/c.rs"), "чужое alpha\n");
            if overwrites {
                h.key("Right");
            }
            h.key("Enter");
            h.settle();
            assert!(dialog(h).is_none());
            let (text, tone) = h.notice().unwrap();
            if overwrites {
                assert_eq!((text, tone), (&*renamed_message(3), Tone::Done));
                assert_eq!(disk_text(h, "src/c.rs"), "use beta;\r\nbeta();\r\n");
            } else {
                assert!(text.starts_with(&renamed_message(2)), "{text}");
                assert!(text.contains("c.rs"), "{text}");
                assert_eq!(tone, Tone::Error);
                assert_eq!(disk_text(h, "src/c.rs"), "чужое alpha\n");
            }
            h.check();
        });
    }
}

/// Закрытый файл удалили, пока был открыт предпросмотр: заново он не создаётся.
#[test]
fn file_deleted_meanwhile_is_not_made_again() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        open_field(h);
        submit(h, "beta");
        std::fs::remove_file(h.path("src/c.rs")).unwrap();
        h.key("Enter");
        h.settle();
        assert!(dialog(h).is_none(), "спрашивать не о чем");
        assert!(!h.path("src/c.rs").exists());
        let (text, tone) = h.notice().unwrap();
        assert!(text.contains("уже нет"), "{text}");
        assert_eq!(tone, Tone::Error);
        assert_eq!(disk_text(h, "b.rs"), "ы beta();\n");
    });
}

/// Согласились записать поверх чужой версии, а файл сменился ещё раз: о новой спрашивают снова.
#[test]
fn another_foreign_change_is_asked_about_again() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        open_field(h);
        submit(h, "beta");
        std::fs::write(h.path("src/c.rs"), "чужое alpha\n").unwrap();
        h.key("Enter");
        h.settle();
        std::fs::write(h.path("src/c.rs"), "другое чужое\n").unwrap();
        h.key("Right");
        h.key("Enter");
        h.settle();
        assert_eq!(disk_text(h, "src/c.rs"), "другое чужое\n");
        assert_eq!(dialog(h).unwrap().title, t(UiText::FileChangedOnDisk));
        h.key("Right");
        h.key("Enter");
        h.settle();
        assert_eq!(disk_text(h, "src/c.rs"), "use beta;\r\nbeta();\r\n");
    });
}

/// Файл не записать: остальные записаны, а о нём сказано.
#[test]
fn file_that_is_not_written_is_named() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        open_field(h);
        submit(h, "beta");
        h.no_writes(true);
        h.key("Enter");
        h.settle();
        let (text, tone) = h.notice().unwrap();
        assert!(text.contains("b.rs") && text.contains("c.rs"), "{text}");
        assert_eq!(tone, Tone::Error);
        assert_eq!(h.text("a.rs"), "fn beta() {}\nbeta(); beta();\n");
        h.no_writes(false);
    });
}

/// Другой открытый текст сменился, пока сервер считал правки: их места уже не те.
#[test]
fn text_edited_before_the_answer_stops_the_whole_rename() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        h.open("b.rs", false);
        open_field(h);
        h.key("Ctrl+A");
        h.type_in("beta");
        h.key("Enter");
        let path = h.path("b.rs");
        let revision = h.see::<Text>(&path).unwrap().revision();
        let start = pepe_core::TextPosition { line: 0, column: 0 };
        h.exec.send(TextsMsg::Edit {
            path,
            revision,
            command: pepe_core::Command::Replace(vec![(start, start, "новое ".into())]),
            reveal: false,
        });
        h.settle();
        assert!(!is_previewed(h));
        let expected = t(UiText::FilesChangedMeanwhile);
        assert_eq!(field_error(h).as_deref(), Some(expected));
        assert_eq!(h.text("b.rs"), "новое ы alpha();\n");
    });
}

/// Открытый текст сменился, пока было открыто окошко: не правится ничего.
#[test]
fn text_reloaded_meanwhile_stops_the_whole_rename() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        open_field(h);
        submit(h, "beta");
        h.change_on_disk("a.rs", "// новое\nfn alpha() {}\n");
        assert_eq!(h.text("a.rs"), "// новое\nfn alpha() {}\n");
        h.key("Enter");
        h.settle();
        let expected = Wording::from(UiText::SymbolNotRenamed)
            .because(UiText::FilesChangedMeanwhile)
            .to_string();
        assert_eq!(h.notice(), Some((&*expected, Tone::Error)));
        assert_eq!(h.text("a.rs"), "// новое\nfn alpha() {}\n");
        assert_eq!(disk_text(h, "src/c.rs"), FILES[2].1);
        // Поле тоже не переживает смену текста под собой.
        open_field(h);
        assert!(field_text(h).is_some());
        h.change_on_disk("a.rs", FILES[0].1);
        assert_eq!(field_text(h), None);
        h.check();
    });
}

#[test]
fn menu_of_a_text_with_a_server_offers_the_rename() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        let offers_rename = |h: &mut Harness, name: &str| {
            h.open(name, false);
            let point = h.at(&h.text_area(name), 0, 4);
            h.click_at(point, Button::Right);
            let items = h.see::<OpenMenu>(&()).unwrap().items.to_vec();

            items
                .iter()
                .position(|item| item.text == KeyAction::CodeRename.name())
        };
        assert_eq!(offers_rename(h, "d.txt"), None);
        h.key("Esc");
        let row = offers_rename(h, "a.rs").unwrap();
        for _ in 0..row {
            h.key("Down");
        }
        h.key("Enter");
        h.settle();
        assert_eq!(field_text(h).as_deref(), Some("alpha"));
        let caret = h.see::<Caret>(&h.path("a.rs")).unwrap().position;
        assert_eq!((caret.line, caret.column), (0, 4));
        h.key("Esc");
    });
}

const LONG_LIST_NAMES: [&str; 30] = [
    "a.rs", "f01.rs", "f02.rs", "f03.rs", "f04.rs", "f05.rs", "f06.rs", "f07.rs", "f08.rs",
    "f09.rs", "f10.rs", "f11.rs", "f12.rs", "f13.rs", "f14.rs", "f15.rs", "f16.rs", "f17.rs",
    "f18.rs", "f19.rs", "f20.rs", "f21.rs", "f22.rs", "f23.rs", "f24.rs", "f25.rs", "f26.rs",
    "f27.rs", "f28.rs", "f29.rs",
];
static LONG_LIST: [(&str, &str); 30] = {
    let mut texts = [("", "fn alpha() {}\n"); 30];
    let mut index = 0;
    while index < LONG_LIST_NAMES.len() {
        texts[index].0 = LONG_LIST_NAMES[index];
        index += 1;
    }

    texts
};

/// Директория файла в предпросмотре видна, даже если её имя - один символ.
#[test]
fn folder_of_one_letter_is_shown() {
    const FILES: [(&str, &str); 2] = [("a.rs", "fn alpha() {}\n"), ("d/b.rs", "fn alpha() {}\n")];
    in_both_orders(&FILES, |h| {
        prepare_server_with(h, json!({"prepareProvider": true}), &FILES);
        open_field(h);
        submit(h, "beta");
        assert_shown(h, "b.rs");
        assert_shown(h, "d");
    });
}

/// Длинный список файлов в предпросмотре листают колесо и клавиши.
#[test]
fn long_preview_scrolls() {
    in_both_orders(&LONG_LIST, |h| {
        h.resize(900.0, 500.0);
        prepare_server_with(h, json!({"prepareProvider": true}), &LONG_LIST);
        open_field(h);
        submit(h, "beta");
        let is_shown = |h: &Harness, name: &str| preview_texts(h).iter().any(|it| it == name);
        assert!(is_shown(h, "f01.rs") && !is_shown(h, "f29.rs"));
        let on_list = h.label(&PREVIEW, "f05.rs");
        h.wheel(on_list, 3.0);
        h.wait(500);
        assert!(!is_shown(h, "f01.rs"));
        h.key("End");
        h.settle();
        assert!(is_shown(h, "f29.rs"));
        h.key("Home");
        h.settle();
        assert!(is_shown(h, "f01.rs") && !is_shown(h, "f29.rs"));
        h.key("PageDown");
        h.key("PageDown");
        h.settle();
        assert!(!is_shown(h, "f01.rs"));
        h.key("Esc");
    });
}

/// Длинный список изменённых файлов в вопросе листают колесо и клавиши, а окошко остаётся в окне.
#[test]
fn long_question_about_changed_files_scrolls() {
    in_both_orders(&LONG_LIST, |h| {
        h.resize(900.0, 700.0);
        prepare_server_with(h, json!({"prepareProvider": true}), &LONG_LIST);
        open_field(h);
        submit(h, "beta");
        for name in &LONG_LIST_NAMES[1..] {
            std::fs::write(h.path(name), "чужое\n").unwrap();
        }
        h.key("Enter");
        h.settle();
        let scroll_top = |h: &Harness| dialog(h).unwrap().scroll_top;
        assert_eq!(scroll_top(h), 0.0);
        let modal = AreaKey {
            component: ComponentId::Popup,
            area: AreaId::Modal,
        };
        let place = place_of(&h.exec, &modal).unwrap();
        assert!(
            place.x >= 0.0 && place.x + place.width <= 900.0,
            "{place:?}"
        );
        assert!(
            place.y >= 0.0 && place.y + place.height < 700.0,
            "{place:?}"
        );
        let on_list = h.label(&modal, "f05.rs");
        h.wheel(on_list, 1.0);
        let step = scroll_top(h);
        assert!(step > 0.0);
        h.key("PageDown");
        let page = scroll_top(h) - step;
        assert!(page > step);
        h.key("End");
        let end = scroll_top(h);
        h.key("Down");
        assert_eq!(scroll_top(h), end);
        assert!(h.rows(&modal).iter().any(|(_, text)| text == "f29.rs"));
        h.key("Up");
        assert!(0.0 < scroll_top(h) && scroll_top(h) < end);
        h.key("Home");
        assert_eq!(scroll_top(h), 0.0);
        h.key("Esc");
    });
}

/// Паника в любой точке переименования: редактор цел, а правки каждого файла сделаны целиком или не
/// сделаны.
#[test]
fn rename_is_survived_wherever_it_panics() {
    let undo = |h: &mut Harness| {
        rename_everywhere(h);
        h.key("Ctrl+Z");
        h.settle();
    };
    let open_preview = |h: &mut Harness| {
        prepare_server(h);
        open_field(h);
        submit(h, "beta");
    };
    let accept = |h: &mut Harness| {
        h.key("Enter");
        h.settle();
    };
    assert_files_are_whole_after_a_panic(ComponentCall::Handle, prepare_server, rename_everywhere);
    assert_files_are_whole_after_a_panic(ComponentCall::Handle, prepare_server, undo);
    assert_files_are_whole_after_a_panic(ComponentCall::Input, open_preview, accept);
}

fn assert_files_are_whole_after_a_panic(
    call: ComponentCall,
    setup: fn(&mut Harness),
    act: fn(&mut Harness),
) {
    let old = [FILES[0].1, FILES[1].1, FILES[2].1];
    let new = old.map(|text| text.replace("alpha", "beta"));
    let panic_count = panic_at_every_point_in(
        FILES,
        (ComponentId::SymbolRename, call),
        (setup, act),
        |h, panic_name| {
            h.settle();
            for _ in 0..3 {
                h.key("Esc");
            }
            h.settle();
            h.check();
            let texts = [
                h.text("a.rs"),
                disk_text(h, "b.rs"),
                disk_text(h, "src/c.rs"),
            ];
            for ((text, old), new) in texts.iter().zip(old).zip(&new) {
                assert!(text == old || text == new, "{panic_name}: {text}");
            }
        },
    );
    assert!(panic_count > 0);
}

/// Исполняет работы по кругу, пока не наступит `is_done`; итоги последнего круга ещё не доставлены.
fn works_until(h: &mut Harness, is_done: impl Fn(&Harness) -> bool) -> Vec<FinishedWork> {
    for _ in 0..20 {
        let finished_works = h.run_works();
        if is_done(h) {
            return finished_works;
        }
        h.finish(finished_works);
    }
    panic!("не дождались");
}

/// Второе переименование подтвердили, пока пишутся файлы первого: каждое отменяется целиком.
#[test]
fn rename_confirmed_during_the_writes_of_another_keeps_both_undoable() {
    let files = [FILES, &[("z.rs", "omega\n")]].concat();
    in_both_orders(&files, |h| {
        prepare_server(h);
        open_field(h);
        submit(h, "beta");
        h.key("Enter");
        let first_writes = works_until(h, |h| disk_text(h, "b.rs") == "ы beta();\n");
        let root = h.path("").display().to_string();
        h.answers("textDocument/prepareRename", Ok(range(1, 0, 4)));
        let edits = json!({"changes": {
            format!("file://{root}a.rs"): [{"range": range(1, 0, 4), "newText": "psi"}],
            format!("file://{root}z.rs"): [{"range": range(0, 0, 5), "newText": "psi"}],
        }});
        h.answers("textDocument/rename", Ok(edits));
        move_caret(h, "a.rs", (1, 1));
        h.key("Shift+F6");
        h.settle();
        submit(h, "psi");
        h.key("Enter");
        h.settle();
        h.finish(first_writes);
        h.settle();
        assert_eq!(h.text("a.rs"), "fn beta() {}\npsi(); beta();\n");
        assert_eq!(disk_text(h, "z.rs"), "psi\n");
        h.focus_text_below("a.rs");
        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(disk_text(h, "z.rs"), "omega\n");
        assert_eq!(disk_text(h, "b.rs"), "ы beta();\n", "первое в силе");
        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(h.text("a.rs"), FILES[0].1);
        assert_eq!(disk_text(h, "b.rs"), FILES[1].1);
        assert_eq!(disk_text(h, "src/c.rs"), FILES[2].1);
        h.check();
    });
}

/// Согласились записать поверх чужой версии, а файл тем временем удалили: заново он не создаётся.
#[test]
fn file_deleted_under_the_question_is_not_made_again() {
    in_both_orders(FILES, |h| {
        prepare_server(h);
        open_field(h);
        submit(h, "beta");
        std::fs::write(h.path("src/c.rs"), "чужое alpha\n").unwrap();
        h.key("Enter");
        h.settle();
        assert_eq!(dialog(h).unwrap().title, t(UiText::FileChangedOnDisk));
        std::fs::remove_file(h.path("src/c.rs")).unwrap();
        h.key("Right");
        h.key("Enter");
        h.settle();
        assert!(dialog(h).is_none());
        assert!(!h.path("src/c.rs").exists());
        assert_eq!(h.notice().unwrap().1, Tone::Error);
    });
}
