//! Форматирование: пункт меню, весь файл и выделенное, программа и сервер языка, одна отмена, место
//! курсора, уведомления, форматирование при сохранении.

use pepe_core::TextPosition;
use pepe_lib::{
    format::{FormatError, FormatSource, ProjectCode},
    infra::failure::Failure,
};
use pepe_ui::{
    draw::parts::Tone,
    text::{Phrase, UiText, Wording, shown, t},
};
use serde_json::{Value, json};

use super::{
    harness::{FormatterReply, Harness, MAX_WORK_ROUNDS, default_capabilities, in_both_orders},
    panics::panic_at_every_point_in,
};
use crate::{
    config::view::Language,
    disk::view::PendingWrite,
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon},
        view::{AreaId, AreaKey},
    },
    formatting::view::SERVER_SAVE_LIMIT,
    popup::view::OpenMenu,
    settings_screen::view::SettingsState,
    system::ServerEvent,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Caret, Text},
    },
};

const FILES: &[(&str, &str)] = &[
    ("a.rs", "fn a(){\nlet кот=1;\n}\n\nfn b(){}\n"),
    ("b.sql", "select 1\n"),
    ("c.js", "a( 1 )\nb( 2 )\n"),
    ("d.txt", "текст\n"),
    ("c.py", "a( 1 )\nb( 2 )\n"),
];

/// Текст файла `name` из `FILES`.
fn original(name: &str) -> &'static str {
    let file = FILES.iter().find(|(it, _)| *it == name);

    file.expect("файл обстановки").1
}
const FORMATTED: &str = "fn a() {\n    let кот = 1;\n}\n\nfn b() {}\n";

const MODAL: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};
const TOAST: AreaKey = AreaKey {
    component: ComponentId::Status,
    area: AreaId::Toasts,
};

fn move_caret(h: &mut Harness, name: &str, at: (usize, usize)) {
    let path = h.path(name);
    h.exec.send(TextsMsg::MoveCaret {
        path,
        at: at.into(),
        cause: JumpCause::NoHistory,
    });
}

pub(super) fn format_shown(h: &mut Harness) {
    h.key("Ctrl+Alt+L");
    h.settle();
}

fn toast(h: &Harness) -> Vec<String> {
    let rows = h.rows(&TOAST).into_iter();

    rows.map(|(_, text)| text).collect()
}

fn place(line: usize, column: usize) -> TextPosition {
    TextPosition { line, column }
}

fn formatted(source: &str, lines: usize) -> String {
    Phrase::Formatted {
        source: shown(source),
        lines,
    }
    .to_string()
}

fn caret(h: &Harness, name: &str) -> (TextPosition, Option<(TextPosition, TextPosition)>) {
    let caret = h.see::<Caret>(&h.path(name)).unwrap();

    (caret.position, caret.selection)
}

/// Подпись и вторая строка пункта форматирования в меню текста `name`, вызванном у места `at`.
fn menu_item(h: &mut Harness, name: &str, at: (usize, usize)) -> (String, String) {
    let at = h.code(name, at);
    h.click_at(at, Button::Right);
    h.settle();
    let menu = h.see::<OpenMenu>(&()).expect("меню открыто");
    let titles = [t(UiText::FormatFile), t(UiText::FormatSelection)];
    let item = menu.items.iter().find(|item| titles.contains(&&*item.text));
    let item = item.expect("пункт есть");
    let words = (item.text.clone(), item.detail.clone());
    h.key("Esc");
    h.settle();

    words
}

fn syntax_error() -> FormatError {
    FormatError {
        failure: Failure::new(Phrase::ExitCode(1), "нет скобки"),
        line: Some(1),
        output: "error: нет скобки\n --> <stdin>:2:1".into(),
    }
}

/// Приветствие сервера, который форматирует весь файл, а при `ranges` - и его часть.
fn formatting_capabilities(ranges: bool) -> Value {
    let mut initialize_result = default_capabilities();
    let capabilities = &mut initialize_result["result"]["capabilities"];
    capabilities["documentFormattingProvider"] = json!(true);
    capabilities["documentRangeFormattingProvider"] = json!(ranges);

    initialize_result
}

/// Сервер с возможностями `formatting_capabilities`.
fn prepare_server(h: &mut Harness, ranges: bool) {
    h.set_initialize_result(Some(formatting_capabilities(ranges)));
    let answer = json!([
        {"range": range((0, 0), (1, 0)), "newText": "a(1);\n"},
    ]);
    h.answers("textDocument/formatting", Ok(answer.clone()));
    h.answers("textDocument/rangeFormatting", Ok(answer));
}

fn range(start: (usize, usize), end: (usize, usize)) -> Value {
    json!({"start": {"line": start.0, "character": start.1},
           "end": {"line": end.0, "character": end.1}})
}

/// Программа правит текст одной записью отмены: курсор остаётся у своего слова, а Ctrl+Z
/// возвращает прежний текст.
#[test]
fn program_formats_the_file_as_one_undo_step() {
    in_both_orders(FILES, |h| {
        h.formatter_replies(FormatterReply::Text(FORMATTED.into()));
        h.open("a.rs", false);
        move_caret(h, "a.rs", (1, 6));
        format_shown(h);
        assert_eq!(h.text("a.rs"), FORMATTED);
        assert_eq!(caret(h, "a.rs"), (place(1, 10), None), "у того же слова");
        let message = formatted("rustfmt", 3);
        assert_eq!(h.notice(), Some((&*message, Tone::Done)));
        assert_eq!(toast(h), [""; 0]);
        let jobs = h.format_jobs();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].source, FormatSource::parse("rustfmt"));
        assert_eq!(jobs[0].lines, None);
        assert_eq!(jobs[0].text.text(), original("a.rs"));
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.rs"), original("a.rs"));
        assert_eq!(caret(h, "a.rs"), (place(1, 6), None));
        assert!(!h.is_dirty("a.rs"));
    });
}

/// Выделение остаётся на тех же словах.
#[test]
fn selection_stays_on_its_words() {
    in_both_orders(FILES, |h| {
        h.formatter_replies(FormatterReply::Text(FORMATTED.into()));
        h.open("a.rs", false);
        move_caret(h, "a.rs", (1, 4));
        h.key("Shift+Right");
        h.key("Shift+Right");
        h.key("Shift+Right");
        format_shown(h);
        assert_eq!(
            caret(h, "a.rs").1,
            Some((place(1, 8), place(1, 11))),
            "выделено то же слово"
        );
    });
}

/// Программа лежит в проекте: сначала спрашивают, можно ли её запускать. Ответ помнится, а Esc ничего
/// не решает.
#[test]
fn program_of_the_project_is_run_only_with_a_permission() {
    for (button, is_allowed) in [
        (UiText::ProjectProgramAllow, true),
        (UiText::ProjectProgramRefuse, false),
    ] {
        in_both_orders(FILES, |h| {
            h.formatter_replies(FormatterReply::Text(FORMATTED.into()));
            h.set_project_code(ProjectCode::Program(h.path("bin/rustfmt")));
            h.open("a.rs", false);
            format_shown(h);
            assert!(h.format_jobs().is_empty(), "ещё не разрешено");
            h.key("Esc");
            h.settle();
            assert_eq!(h.text("a.rs"), original("a.rs"));
            format_shown(h);
            h.click_label(&MODAL, t(button));
            h.settle();
            assert_eq!(h.text("a.rs"), FORMATTED);
            h.key("Ctrl+Z");
            format_shown(h);
            assert_eq!(h.text("a.rs"), FORMATTED, "второй раз не спрашивают");
            let jobs = h.format_jobs();
            let permissions = jobs.iter().map(|job| job.runs_project_programs);
            assert_eq!(permissions.collect::<Vec<_>>(), [is_allowed; 2]);
        });
    }
}

/// Настройки программы - код проекта: после отказа она не запускается, а команда спрашивает снова,
/// иначе отказ было бы не отменить. Сохранение не спрашивает.
#[test]
fn settings_that_are_code_are_run_only_with_a_permission() {
    in_both_orders(FILES, |h| {
        h.formatter_replies(FormatterReply::Text(FORMATTED.into()));
        h.set_project_code(ProjectCode::Settings(h.path(".prettierrc.js")));
        h.open("a.rs", false);
        format_shown(h);
        let title = t(UiText::ProjectSettingsTitle);
        assert!(h.rows(&MODAL).iter().any(|(_, text)| text == title));
        h.click_label(&MODAL, t(UiText::ProjectProgramRefuse));
        h.settle();
        assert!(h.format_jobs().is_empty());
        assert_eq!(h.text("a.rs"), original("a.rs"));
        let refusal = t(UiText::ProjectSettingsNotAllowed);
        assert!(h.notice().unwrap().0.contains(refusal));
        format_on_save(h);
        h.key(" ");
        h.key("Ctrl+S");
        h.settle();
        assert!(!h.is_visible(&MODAL), "сохранение не спрашивает");
        assert_eq!(h.on_disk("a.rs"), format!(" {}", original("a.rs")));
        assert!(h.notice().unwrap().0.contains(refusal));
        format_shown(h);
        h.click_label(&MODAL, t(UiText::ProjectProgramAllow));
        h.settle();
        assert_eq!(h.text("a.rs"), FORMATTED);
        h.key("Ctrl+Z");
        format_shown(h);
        assert_eq!(h.text("a.rs"), FORMATTED, "второй раз не спрашивают");
    });
}

/// Запись файла разрешения не ждёт: он записан как есть, а после ответа - отформатированным.
#[test]
fn save_does_not_wait_for_the_permission() {
    in_both_orders(FILES, |h| {
        h.formatter_replies(FormatterReply::Text(FORMATTED.into()));
        h.set_project_code(ProjectCode::Program(h.path("bin/rustfmt")));
        format_on_save(h);
        h.open("a.rs", false);
        h.key(" ");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), format!(" {}", original("a.rs")));
        h.click_label(&MODAL, t(UiText::ProjectProgramAllow));
        h.settle();
        assert_eq!(h.on_disk("a.rs"), FORMATTED);
        assert!(!h.is_dirty("a.rs"));
    });
}

/// Разрешение даётся одному каталогу: файлу вне проекта, который ждал его вместе с файлом проекта,
/// его не хватает, и о нём спрашивают отдельно.
#[test]
fn permission_is_asked_for_every_directory() {
    for allows_first in [true, false] {
        in_both_orders(FILES, |h| {
            let outside = h.state_file("чужое/o.rs");
            std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
            std::fs::write(&outside, original("a.rs")).unwrap();
            let outside = outside.to_str().unwrap();
            h.formatter_replies(FormatterReply::Text(FORMATTED.into()));
            h.set_project_code(ProjectCode::Settings(h.path(".prettierrc.js")));
            format_on_save(h);
            for name in ["a.rs", outside] {
                h.open(name, false);
                h.key(" ");
            }
            // Оба файла записываются, пока вопроса ещё нет.
            h.key("Ctrl+S");
            h.ask_open("a.rs", false);
            h.key("Ctrl+S");
            h.settle();
            assert!(h.format_jobs().is_empty(), "ещё не разрешено");
            let formatted_names = |h: &Harness| -> Vec<&str> {
                let is_formatted = |name: &&str| h.text(name) == FORMATTED;

                ["a.rs", outside].into_iter().filter(is_formatted).collect()
            };
            let button = match allows_first {
                true => UiText::ProjectProgramAllow,
                false => UiText::ProjectProgramRefuse,
            };
            h.click_label(&MODAL, t(button));
            h.settle();
            let first_names = formatted_names(h);
            assert_eq!(first_names.len(), usize::from(allows_first));
            assert!(h.is_visible(&MODAL), "о втором каталоге спрашивают");
            h.click_label(&MODAL, t(UiText::ProjectProgramAllow));
            h.settle();
            assert_eq!(formatted_names(h).len(), 1 + first_names.len());
            assert!(!h.is_visible(&MODAL));
        });
    }
}

/// Уже отформатированный текст не меняется, и отменять нечего.
#[test]
fn formatted_text_stays_untouched() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        format_shown(h);
        assert!(!h.is_dirty("a.rs"));
        let message = formatted("rustfmt", 0);
        assert_eq!(h.notice(), Some((&*message, Tone::Done)));
    });
}

/// Выделенные строки получает программа, которая умеет форматировать часть; остальным достаётся
/// файл целиком, и меню об этом говорит.
#[test]
fn selected_lines_go_to_a_program_that_formats_a_part() {
    in_both_orders(FILES, |h| {
        let prettier = Some(FormatSource::parse("prettier"));
        h.configure(|settings| settings.formats[Language::Javascript.module()].source = prettier);
        h.open("c.js", false);
        let file_lines = Phrase::FormatLines(3);
        assert_eq!(
            menu_item(h, "c.js", (0, 0)),
            (
                t(UiText::FormatFile).into(),
                format!("{file_lines} · prettier")
            )
        );
        h.key("Shift+Down");
        assert_eq!(
            menu_item(h, "c.js", (0, 0)),
            (
                t(UiText::FormatSelection).into(),
                format!("{} · prettier", Phrase::FormatLines(1))
            )
        );
        format_shown(h);
        assert_eq!(h.format_jobs()[0].lines, Some(0..1));

        h.open("a.rs", false);
        h.key("Shift+Down");
        assert_eq!(
            menu_item(h, "a.rs", (0, 0)).1,
            Phrase::WholeFile("rustfmt".into()).to_string()
        );
        format_shown(h);
        assert_eq!(h.format_jobs()[1].lines, None);
    });
}

/// Сервер языка получает отступы и строки выделения, а его правки тоже одна отмена.
#[test]
fn server_formats_the_file_and_the_selection() {
    in_both_orders(FILES, |h| {
        prepare_server(h, true);
        h.open("c.py", false);
        h.settle();
        format_shown(h);
        assert_eq!(h.text("c.py"), "a(1);\nb( 2 )\n");
        let requests = h.take_requests("textDocument/formatting");
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0]["options"]["insertSpaces"], json!(true));
        h.key("Ctrl+Z");
        assert_eq!(h.text("c.py"), original("c.py"));
        h.key("Ctrl+Home");
        h.key("Shift+Down");
        format_shown(h);
        let requests = h.take_requests("textDocument/rangeFormatting");
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0]["range"], range((0, 0), (0, 6)));
        assert_eq!(h.text("c.py"), "a(1);\nb( 2 )\n");
        assert!(h.format_jobs().is_empty());
    });
}

/// Сервер не форматирует часть файла: выделенное форматируется вместе со всем файлом.
#[test]
fn server_without_ranges_formats_the_whole_file() {
    in_both_orders(FILES, |h| {
        prepare_server(h, false);
        h.open("c.py", false);
        h.settle();
        h.key("Shift+Down");
        format_shown(h);
        assert_eq!(h.take_requests("textDocument/rangeFormatting").len(), 0);
        assert_eq!(h.take_requests("textDocument/formatting").len(), 1);
    });
}

/// О том, что часть файла сервер не форматирует, стало известно, когда вопрос уже ждал запуска.
#[test]
fn server_without_ranges_is_found_out_after_the_question() {
    in_both_orders(FILES, |h| {
        prepare_server(h, false);
        h.set_initialize_result(None);
        h.open("c.py", false);
        h.settle();
        h.key("Shift+Down");
        format_shown(h);
        h.signal(|| ServerEvent::from_initialize(&mut formatting_capabilities(false)));
        h.settle();
        assert_eq!(h.take_requests("textDocument/rangeFormatting").len(), 0);
        assert_eq!(h.take_requests("textDocument/formatting").len(), 1);
        assert_eq!(h.text("c.py"), "a(1);\nb( 2 )\n");
    });
}

/// Нечем форматировать: уведомление ведёт в настройки этого языка и ждёт, пока его не закроют, а
/// повтор показывает его снова.
#[test]
fn nothing_to_format_with_leads_to_the_settings() {
    in_both_orders(FILES, |h| {
        h.open("b.sql", false);
        let off = Some(FormatSource::Off);
        h.configure(|settings| settings.formats[Language::Sql.module()].source = off);
        assert_eq!(menu_item(h, "b.sql", (0, 0)).1, t(UiText::NoFormat));
        format_shown(h);
        let title = Phrase::NothingFormats("SQL".into()).to_string();
        assert!(toast(h).contains(&title), "{:?}", toast(h));
        assert_eq!(h.text("b.sql"), FILES[1].1);
        h.wait(60_000);
        assert!(toast(h).contains(&title), "ждёт решения");
        h.close_toast();
        assert_eq!(toast(h), [""; 0]);

        format_shown(h);
        let button = Phrase::SetUpFormatting("SQL".into()).to_string();
        let point = h.label(&TOAST, &button);
        h.exec.move_pointer(point);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(point, Button::Left);
        h.settle();
        assert_eq!(toast(h), [""; 0]);
        assert_eq!(h.see::<SettingsState>(&()).unwrap().selected.0, 2);
    });
}

/// У файла без языка настраивать нечего: причину говорит строка состояния.
#[test]
fn file_without_a_language_is_reported_in_the_status_bar() {
    in_both_orders(FILES, |h| {
        h.open("d.txt", false);
        format_shown(h);
        assert_eq!(toast(h), [""; 0]);
        let reason = Phrase::NothingFormats("d.txt".into()).to_string();
        let (text, tone) = h.notice().expect("сказано почему");
        assert!(text.starts_with(&reason) && tone == Tone::Warning, "{text}");
    });
}

/// Ошибка программы: текст не тронут, кнопки ведут к строке и показывают вывод, а само уведомление
/// не закрывается.
#[test]
fn program_error_names_the_line_and_shows_the_output() {
    in_both_orders(FILES, |h| {
        h.formatter_replies(FormatterReply::Fails(syntax_error()));
        h.open("a.rs", false);
        format_shown(h);
        assert_eq!(h.text("a.rs"), original("a.rs"));
        assert!(!h.is_dirty("a.rs"));
        let title = Phrase::NotFormatted("rustfmt".into()).to_string();
        assert!(toast(h).contains(&title), "{:?}", toast(h));
        h.wait(60_000);
        assert!(toast(h).contains(&title), "ошибка ждёт решения");
        h.click_label(&TOAST, t(UiText::ProgramOutput));
        h.settle();
        let output = AreaKey {
            component: ComponentId::Status,
            area: AreaId::Output,
        };
        let row_texts: Vec<String> = h.rows(&output).into_iter().map(|(_, text)| text).collect();
        assert!(
            row_texts.iter().any(|line| line.contains("<stdin>:2:1")),
            "{row_texts:?}"
        );
        h.key("Esc");
        h.settle();
        h.click_label(&TOAST, &Phrase::ToLine(2).to_string());
        h.settle();
        assert_eq!(caret(h, "a.rs").0, place(1, 0));
        assert_eq!(h.focus(), h.text_area("a.rs"));
        assert_eq!(toast(h), [""; 0]);
    });
}

/// Пока программа работает, текст правят: её итог уже не к месту.
#[test]
fn edits_made_meanwhile_win() {
    in_both_orders(FILES, |h| {
        h.formatter_replies(FormatterReply::Text(FORMATTED.into()));
        h.open("a.rs", false);
        h.key("Ctrl+Alt+L");
        let finished_works = h.run_works();
        h.key("x");
        h.finish(finished_works);
        h.settle();
        assert_eq!(h.text("a.rs"), format!("x{}", original("a.rs")));
        let message = Wording::from(UiText::NotFormatted)
            .because(UiText::TextChangedMeanwhile)
            .to_string();
        assert_eq!(h.notice(), Some((&*message, Tone::Error)));
    });
}

fn format_on_save(h: &mut Harness) {
    h.configure(|settings| settings.formats[Language::Rust.module()].on_save = true);
}

/// При сохранении на диск идёт отформатированный текст; без этой настройки - как есть.
#[test]
fn save_formats_first_when_asked_to() {
    in_both_orders(FILES, |h| {
        h.formatter_replies(FormatterReply::Text(FORMATTED.into()));
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), format!("x{}", original("a.rs")));
        assert!(h.format_jobs().is_empty());

        format_on_save(h);
        h.key("y");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), FORMATTED);
        assert_eq!(h.text("a.rs"), FORMATTED);
        assert!(!h.is_dirty("a.rs"));
        assert_eq!(h.format_jobs().len(), 1);
    });
}

/// Форматировать не вышло - файл всё равно записан, а строка статуса говорит почему.
#[test]
fn save_goes_on_when_formatting_fails() {
    for reply in [
        FormatterReply::Fails(syntax_error()),
        FormatterReply::Panics,
    ] {
        in_both_orders(FILES, |h| {
            h.formatter_replies(reply.clone());
            format_on_save(h);
            h.open("a.rs", false);
            h.key("x");
            h.key("Ctrl+S");
            h.settle();
            assert_eq!(h.on_disk("a.rs"), format!("x{}", original("a.rs")));
            assert!(!h.is_dirty("a.rs"));
            assert_eq!(toast(h), [""; 0]);
            let (text, tone) = h.notice().expect("сказано почему");
            assert_eq!(tone, Tone::Error);
            let start = t(UiText::SavedNotFormatted);
            assert!(text.starts_with(start), "{text}");
        });
    }
}

/// Закрытие вкладки и выход с сохранением дожидаются форматирования.
#[test]
fn closing_with_a_save_waits_for_the_formatting() {
    for quits in [false, true] {
        in_both_orders(FILES, |h| {
            h.formatter_replies(FormatterReply::Text(FORMATTED.into()));
            format_on_save(h);
            h.open("a.rs", false);
            h.key("x");
            if quits {
                h.quit();
            } else {
                h.key("Ctrl+W");
            }
            h.key("Enter");
            h.settle();
            assert_eq!(h.on_disk("a.rs"), FORMATTED);
            assert_eq!(h.format_jobs().len(), 1);
            match quits {
                true => assert!(h.exec.should_close(), "окно закрыто"),
                false => assert!(h.see::<Text>(&h.path("a.rs")).is_none(), "вкладка закрыта"),
            }
        });
    }
}

/// Запись остановила перемена на диске, а поверх неё файл записан уже отформатированным: причина
/// прошлой неудачи к этой записи не относится.
#[test]
fn old_failure_is_not_repeated_after_a_good_save() {
    in_both_orders(FILES, |h| {
        format_on_save(h);
        h.formatter_replies(FormatterReply::Fails(syntax_error()));
        h.open("a.rs", false);
        h.key("x");
        h.rewrite("a.rs", "чужое\n");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.questions(), 1, "вопрос о перемене");
        h.formatter_replies(FormatterReply::Text(FORMATTED.into()));
        h.key("Left");
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!(h.on_disk("a.rs"), FORMATTED);
        assert_ne!(h.notice().map(|(_, tone)| tone), Some(Tone::Error));
    });
}

/// Паника в любом обращении не теряет запись файла.
#[test]
fn panic_never_loses_the_save() {
    for call in [ComponentCall::Handle, ComponentCall::OnEvent] {
        let act = |h: &mut Harness| {
            h.key("Ctrl+S");
            h.settle();
        };
        let setup = |h: &mut Harness| {
            h.formatter_replies(FormatterReply::Text(FORMATTED.into()));
            format_on_save(h);
            h.open("a.rs", false);
            h.key("x");
        };
        let count = panic_at_every_point_in(
            FILES,
            (ComponentId::Formatting, call),
            (setup, act),
            |h, place| {
                // Запись дошла до диска, а если нет, текст всё ещё помечен изменённым.
                let edited = format!("x{}", original("a.rs"));
                let text = h.text("a.rs");
                assert!([&edited, FORMATTED].contains(&&*text), "{place}: {text}");
                let is_saved = h.on_disk("a.rs") == text;
                assert!(is_saved || h.is_dirty("a.rs"), "{place}");
                h.key("Ctrl+S");
                h.settle();
                assert!(!h.is_dirty("a.rs"), "{place}");
                assert_eq!(h.on_disk("a.rs"), h.text("a.rs"), "{place}");
            },
        );
        assert!(count > 0);
    }
}

/// Открывает уведомление, что форматировать нечем.
pub(super) fn show_toast(h: &mut Harness) {
    h.open("a.rs", false);
    let off = Some(FormatSource::Off);
    h.configure(|settings| settings.formats[Language::Rust.module()].source = off);
    format_shown(h);
}

/// Нажимает в уведомлении кнопку настройки форматирования языка `language`.
pub(super) fn set_up_from_the_toast(h: &mut Harness, language: &str) {
    h.click_label(
        &TOAST,
        &Phrase::SetUpFormatting(shown(language)).to_string(),
    );
    h.settle();
}

/// Сохраняет правку файла, который форматирует сервер, а сервер молчит.
pub(super) fn save_with_silent_server(h: &mut Harness) {
    prepare_server(h, true);
    h.set_initialize_result(None);
    h.configure(|settings| {
        let format = &mut settings.formats[Language::Rust.module()];
        (format.source, format.on_save) = (Some(FormatSource::Server), true);
    });
    h.open("a.rs", false);
    h.key("x");
    h.key("Ctrl+S");
    h.settle();
}

pub(super) fn wait_for_the_save(h: &mut Harness) {
    h.advance_and_wake(SERVER_SAVE_LIMIT);
    h.settle();
}

/// Сервер языка не отвечает: запись ждёт его недолго, а потом файл пишется как есть, и сказано
/// почему.
#[test]
fn save_does_not_wait_forever_for_the_server() {
    in_both_orders(FILES, |h| {
        save_with_silent_server(h);
        assert_eq!(
            h.on_disk("a.rs"),
            original("a.rs"),
            "сервер ещё может ответить"
        );
        wait_for_the_save(h);
        assert_eq!(h.on_disk("a.rs"), format!("x{}", original("a.rs")));
        assert!(!h.is_dirty("a.rs"));
        let (text, tone) = h.notice().expect("сказано почему");
        assert_eq!(tone, Tone::Error);
        let start = t(UiText::SavedNotFormatted);
        assert!(text.starts_with(start), "{text}");
    });
}

/// Файл переименовали, пока он форматируется перед записью: набранное записано под новым именем.
#[test]
fn renamed_file_is_saved_though_its_formatting_is_lost() {
    in_both_orders(FILES, |h| {
        h.formatter_replies(FormatterReply::Text(FORMATTED.into()));
        format_on_save(h);
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        let formatted_text = h.run_works();
        assert_eq!(h.format_jobs().len(), 1);
        h.rename("a.rs", "z.rs");
        h.finish(formatted_text);
        h.settle();
        assert_eq!(h.on_disk("z.rs"), format!("x{}", original("a.rs")));
        assert!(!h.is_dirty("z.rs"));
        assert!(!h.path("a.rs").exists());
        let reason = t(UiText::FileMovedMeanwhile);
        assert!(h.notice().unwrap().0.contains(reason), "{:?}", h.notice());
    });
}

/// То же по команде: о потерянном форматировании сказано.
#[test]
fn renamed_file_tells_that_the_asked_formatting_is_lost() {
    in_both_orders(FILES, |h| {
        h.formatter_replies(FormatterReply::Text(FORMATTED.into()));
        h.open("a.rs", false);
        h.key("Ctrl+Alt+L");
        let formatted_text = h.run_works();
        assert_eq!(h.format_jobs().len(), 1);
        h.rename("a.rs", "z.rs");
        h.finish(formatted_text);
        h.settle();
        assert_eq!(h.text("z.rs"), original("a.rs"));
        let reason = t(UiText::FileMovedMeanwhile);
        assert!(h.notice().unwrap().0.contains(reason), "{:?}", h.notice());
    });
}

/// Форматирование отказало, пока шла прежняя запись файла: пояснение ждёт своей записи.
#[test]
fn note_about_the_formatting_waits_for_its_own_write() {
    in_both_orders(FILES, |h| {
        h.formatter_replies(FormatterReply::Text(FORMATTED.into()));
        format_on_save(h);
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+S");
        let is_writing = |h: &Harness| h.see::<PendingWrite>(&h.path("a.rs")).is_some();
        for _ in 0..MAX_WORK_ROUNDS {
            if is_writing(h) {
                break;
            }
            let finished_works = h.run_works();
            h.finish(finished_works);
        }
        assert!(is_writing(h), "запись не началась");
        let first_write = h.run_works();
        h.formatter_replies(FormatterReply::Fails(syntax_error()));
        h.key("y");
        h.key("Ctrl+S");
        let formatting = h.run_works();
        h.finish(formatting);
        h.finish(first_write);
        assert!(is_writing(h), "вторая запись ещё идёт");
        let is_told = |h: &Harness| {
            (h.notice()).is_some_and(|(text, tone)| {
                tone == Tone::Error && text.starts_with(t(UiText::SavedNotFormatted))
            })
        };
        assert!(!is_told(h));
        h.settle();
        assert!(!h.is_dirty("a.rs"));
        assert!(is_told(h));
    });
}
