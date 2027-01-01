//! Сценарии режима MR: окошко "Открыть MR", вкладки панели, возврат в проект.

use pepe_core::{Command, TextPosition};
use pepe_lib::vcs::merge_requests::{InfoRefusal, PreparedRequest, RECENT_FILE, RequestInfo};
use pepe_ui::{
    draw::{Item, parts::Tone},
    text::{Phrase, UiText, t},
};

use super::{
    harness::Harness,
    probes::{ObserverLog, ObserverProbeMsg},
    vcs::{REQUEST_LINK, git, git_failure, head, press, review_window, spinner_turns, words},
};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon, KeyAction},
        panic_injection, place_of,
        view::{AreaId, AreaKey, Point},
    },
    file_ops::msg::FileOpsMsg,
    files::view::{PANEL, TREE, panel_list_area},
    layout::view::WINDOW_BACKGROUND,
    panes::view::ShownFiles,
    popup::view::OpenMenu,
    status::{
        msg::{Origin, StatusMsg},
        view::{NOTICE_LIFETIME, SPINNER_INTERVAL, STATUS_AREA, TOASTS_AREA},
    },
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Caret, Text, Viewport},
    },
};

const POPUP: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::Requests,
};
const QUESTION: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};
const LIST: AreaKey = panel_list_area(ComponentId::Vcs);

const FILES: &[(&str, &str)] = &[
    ("app/a.txt", "1\n2\n3\n4\n"),
    ("app/лишний.txt", "л\n"),
    ("z.txt", "z\n"),
    ("прочее.txt", "п\n"),
];
const CHANGED: &[(&str, &str)] = &[
    ("app/a.txt", "1\nдва\n3\nчетыре\n"),
    ("app/новый.txt", "н\n"),
    ("z.txt", "зет\n"),
];

fn both_requests(mut scenario: impl FnMut(&mut Harness)) {
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = review_window(FILES, CHANGED, is_order_reversed);
        h.resize(1200.0, 800.0);
        scenario(&mut h);
        h.check();
    }
}

fn shown_name(h: &Harness) -> Option<String> {
    let path = h.see::<ShownFiles>(&())?.active()?.clone();

    Some(path.strip_prefix(h.path("")).ok()?.to_str()?.to_owned())
}

#[test]
fn opened_request_takes_the_place_of_the_project() {
    both_requests(|h| {
        let title = words(h, &WINDOW_BACKGROUND);
        for text in ["дом", "!4812", "Отзыв токенов", "ветка → trunk"] {
            assert!(title.contains(&text.into()), "{text}: {title:?}");
        }
        assert!(title.contains(&t(UiText::CloseRequest).into()));
        let panel = words(h, &PANEL);
        assert!(
            panel.contains(&t(UiText::RequestChanges).into()),
            "{panel:?}"
        );
        assert!(panel.contains(&t(UiText::RequestCommits).into()));
        let status = words(h, &STATUS_AREA);
        assert!(
            status.contains(&Phrase::RequestInStatus(4812).to_string()),
            "{status:?}"
        );
        assert_eq!(
            shown_name(h).as_deref(),
            Some("z.txt"),
            "первый из изменённых"
        );
        h.click_label(&WINDOW_BACKGROUND, t(UiText::CloseRequest));
        h.settle();
        let home = h.state_file("дом");
        assert_eq!(h.exec.views().project(), Some(&home));
        let title = words(h, &WINDOW_BACKGROUND);
        assert!(title.contains(&t(UiText::OpenRequest).into()), "{title:?}");
        assert!(!h.is_visible(&LIST) && h.is_visible(&TREE));
    });
}

/// Удалённая строка длиннее строк нового текста прокручивается вбок до конца.
#[test]
fn text_rolls_sideways_to_the_end_of_a_removed_line() {
    let long_line = format!("{}\n", "ш".repeat(400));
    for is_order_reversed in [false, true] {
        let mut h = review_window(
            &[("a.txt", &long_line)],
            &[("a.txt", "1\n")],
            is_order_reversed,
        );
        let place = place_of(&h.exec, &h.text_area("a.txt")).unwrap();
        let inside = Point {
            x: place.x + 200.0,
            y: place.y + 10.0,
        };
        h.wheel_sideways(inside, 1000.0);
        h.wait(1000);
        let viewport = h.see::<Viewport>(&h.path("a.txt")).unwrap();
        let columns =
            (place.width - f64::from(viewport.grid.gutter)) / f64::from(viewport.grid.cell);
        assert!(
            (viewport.left - (401.0 - columns)).abs() < 0.1,
            "{}",
            viewport.left
        );
    }
}

/// Дерево изменений: директории сжаты в путь и сворачиваются; файл не из запроса возвращает "Файлы".
#[test]
fn changed_files_stand_in_folders() {
    both_requests(|h| {
        let names = |h: &Harness| -> Vec<String> {
            let texts = words(h, &LIST).into_iter();

            texts.filter(|text| text.len() > 2).collect()
        };
        assert_eq!(names(h), ["z.txt", "app", "a.txt", "новый.txt"]);
        for text in ["+2", "-2", "A"] {
            assert!(words(h, &LIST).contains(&text.into()), "{text}");
        }
        h.click_label(&LIST, "app");
        h.settle();
        assert_eq!(names(h), ["z.txt", "app"], "директория свёрнута");
        h.click_label(&LIST, "app");
        h.settle();
        h.click_label(&LIST, "новый.txt");
        h.settle();
        assert_eq!(shown_name(h).as_deref(), Some("app/новый.txt"));
        assert!(h.is_visible(&LIST));
        h.open("прочее.txt", false);
        h.settle();
        assert!(
            !h.is_visible(&LIST) && h.is_visible(&TREE),
            "файл запрос не менял"
        );
        let status = words(h, &STATUS_AREA);
        let untouched_note = Phrase::UntouchedInRequest(4812).to_string();
        assert!(status.contains(&untouched_note), "{status:?}");
        press(h, "Ctrl+K");
        assert!(
            h.is_visible(&LIST),
            "изменения запроса вместо изменений проекта"
        );
    });
}

/// Фильтр над файлами запроса - обычное поле: указатель ставит в нём курсор и выделяет набранное.
#[test]
fn filter_of_the_files_takes_the_pointer() {
    let names: Vec<String> = (0..60).map(|number| format!("f{number:02}.txt")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (&**name, "а\n")).collect();
    let changed: Vec<(&str, &str)> = names.iter().map(|name| (&**name, "б\n")).collect();
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = review_window(&files, &changed, is_order_reversed);
        h.resize(1200.0, 800.0);
        h.click_label(&PANEL, t(UiText::RequestChanges));
        h.settle();
        let hint = h.label(&LIST, t(UiText::FilterByPath));
        h.exec.move_pointer(hint);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
        h.click_at(hint, Button::Left);
        h.type_in("9.txt");
        h.settle();
        let has = |h: &Harness, text: &str| words(h, &LIST).contains(&text.to_owned());
        assert!(has(&h, "9.txt") && has(&h, "f19.txt") && !has(&h, "f11.txt"));
        // Щелчок ставит курсор в начало набранного.
        let typed = h.exec.views().place(&LIST).unwrap().1.rect;
        let start = Point {
            x: typed.x + 30.0,
            y: hint.y,
        };
        h.wait(1000);
        h.click_at(start, Button::Left);
        h.type_in("1");
        h.settle();
        assert!(
            has(&h, "19.txt") && !has(&h, "f29.txt"),
            "{:?}",
            words(&h, &LIST)
        );
        // Протяжка до конца выделяет всё, и набор его заменяет.
        let end = Point {
            x: typed.x + typed.width - 30.0,
            ..start
        };
        h.exec.press(start, Button::Left);
        h.exec.move_pointer(end);
        h.exec.release(end, Button::Left);
        h.type_in("f05");
        h.settle();
        assert!(
            has(&h, "f05.txt") && !has(&h, "f19.txt"),
            "{:?}",
            words(&h, &LIST)
        );
        h.check();
    }
}

#[test]
fn commit_of_the_request_shows_its_changes() {
    both_requests(|h| {
        h.click_label(&PANEL, t(UiText::RequestCommits));
        h.settle();
        let texts = words(h, &LIST);
        assert!(texts.contains(&"ветка".into()), "{texts:?}");
        h.click_label(&LIST, "ветка");
        h.settle();
        let path = h.see::<ShownFiles>(&()).unwrap().active().unwrap().clone();
        let page_words = words(h, &crate::diffs::view::diff_area(path));
        assert!(page_words.contains(&"1 / 2".into()), "{page_words:?}");
        h.click_label(&PANEL, t(UiText::Files));
        h.settle();
        assert!(h.is_visible(&TREE));
    });
}

/// У списка коммитов без клавиш выбранная строка бледнее, как у списка файлов.
#[test]
fn chosen_commit_tells_whether_the_list_has_the_keys() {
    both_requests(|h| {
        h.click_label(&PANEL, t(UiText::RequestCommits));
        h.settle();
        let backdrops = |h: &Harness| -> Vec<u32> {
            let lists: Vec<_> = h.exec.drawn(&LIST).collect();
            let color = |item: &Item| match item {
                Item::Round { color, .. } => Some(*color),
                _ => None,
            };

            (lists.iter().flat_map(|list| list.items()))
                .filter_map(color)
                .collect()
        };
        assert_eq!(h.focus(), LIST);
        let with_keys = backdrops(h);
        h.open("z.txt", false);
        h.settle();
        assert_ne!(backdrops(h), with_keys);
    });
}

#[test]
fn recent_requests_are_found_by_number() {
    both_requests(|h| {
        h.click_label(&WINDOW_BACKGROUND, t(UiText::CloseRequest));
        h.settle();
        let calls = h.git(|git| std::mem::take(&mut git.calls));
        assert!(calls.iter().any(|it| it == "prepare 4812"));
        press(h, "Ctrl+Shift+M");
        let texts = words(h, &POPUP);
        assert!(texts.contains(&"Отзыв токенов".into()), "{texts:?}");
        assert!(texts.contains(&REQUEST_LINK.into()));
        h.type_in("99");
        h.settle();
        let refusal = Phrase::NoRecentRequest("99".into()).to_string();
        assert!(
            words(h, &POPUP).contains(&refusal),
            "{:?}",
            words(h, &POPUP)
        );
        press(h, "Ctrl+A");
        h.type_in("48");
        press(h, "Enter");
        assert_eq!(
            h.exec.views().project(),
            Some(&h.path("")),
            "открыт из кэша"
        );
        press(h, "Ctrl+Shift+M");
        press(h, "Esc");
        assert!(!h.is_visible(&POPUP));
    });
}

/// Пока выбранный запрос ищется в кэше, окошко закрыли: открывать его уже не надо.
#[test]
fn request_chosen_before_closing_is_not_opened() {
    both_requests(|h| {
        h.click_label(&WINDOW_BACKGROUND, t(UiText::CloseRequest));
        h.settle();
        press(h, "Ctrl+Shift+M");
        h.key("Enter");
        let found_in_cache = h.run_works();
        h.key("Esc");
        h.finish(found_in_cache);
        h.settle();
        assert_eq!(opened_number(h), None);
        press(h, "Ctrl+Shift+M");
        h.key("Enter");
        let found_in_cache = h.run_works();
        h.type_in("4");
        h.finish(found_in_cache);
        h.settle();
        assert_eq!(opened_number(h), None, "набрали другое");
    });
}

/// Пока выбранный недавний запрос ищется в кэше, открыли скачанный: недавний его не вытесняет.
#[test]
fn downloaded_request_is_not_replaced_by_the_one_chosen_before() {
    both_requests(|h| {
        paste_new_link(h, Ok(None));
        h.settle();
        h.key("Down");
        h.key("Enter");
        let found_in_cache = h.run_works();
        h.key("Up");
        h.key("Enter");
        h.finish(found_in_cache);
        h.settle();
        assert_eq!(opened_number(h), Some(9999));
    });
}

/// Выбрали один запрос, передумали и выбрали другой, пока первый ещё готовится: открывается
/// выбранный последним - и новый после недавнего, и недавний после нового.
#[test]
fn last_chosen_request_is_opened() {
    both_requests(|h| {
        paste_new_link(h, Ok(None));
        work_once(h);
        h.key("Down");
        h.key("Enter");
        let found_in_cache = h.run_works();
        h.key("Up");
        h.key("Enter");
        h.finish(found_in_cache);
        h.settle();
        assert_eq!(opened_number(h), Some(9999));
    });
    both_requests(|h| {
        paste_new_link(h, Ok(None));
        h.key("Enter");
        let downloaded = h.run_works();
        h.key("Down");
        h.key("Enter");
        h.finish(downloaded);
        h.settle();
        assert_eq!(opened_number(h), Some(4812));
    });
}

/// Прочитанное из буфера для поиска в закрытой панели новой панели не достаётся.
#[test]
fn text_pasted_for_a_closed_panel_is_dropped() {
    both_requests(|h| {
        let shown_words = words(h, &LIST);
        assert!(!shown_words.is_empty());
        let clip = crate::system::ClipboardText {
            text: "нет такого".into(),
            whole_lines: false,
        };
        h.exec
            .send(crate::vcs::msg::VcsMsg::FilterPasted(0, Ok(Some(clip))));
        h.settle();
        assert_eq!(words(h, &LIST), shown_words);
    });
}

/// Запрос, который тем временем открыли в другом окне, остаётся среди недавних.
#[test]
fn requests_of_another_window_stay_recent() {
    both_requests(|h| {
        let file = h.state_file(RECENT_FILE);
        let foreign = "https://git.x/a/b/-/merge_requests/7\t7\tЧужой\tи\tтрунк\tb\t/w\n";
        let own = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, format!("{foreign}{own}")).unwrap();
        press(h, "Ctrl+Shift+M");
        h.type_in("48");
        h.settle();
        press(h, "Enter");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with(REQUEST_LINK), "{text}");
        assert!(text.contains("merge_requests/7"), "{text}");
    });
}

/// F7 привёл к удалённому файлу, который показывает "Сравнение": файл, открытый потом, остаётся на
/// своём месте.
#[test]
fn file_opened_after_a_deleted_one_is_not_moved() {
    let old = long_text();
    let new = old
        .replace("строка 20\n", "линия 20\n")
        .replace("строка 40\n", "линия 40\n");
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let files = &[("a.txt", &*old), ("b.txt", "б\n"), ("c.txt", "в\n")];
        let changed = &[("a.txt", &*new), ("c.txt", "г\n")];
        let mut h =
            super::vcs::review_window_without(files, changed, &["b.txt"], is_order_reversed);
        let h = &mut h;
        h.resize(1200.0, 800.0);
        h.settle();
        h.exec.send(TextsMsg::MoveCaret {
            path: h.path("a.txt"),
            at: (20, 1).into(),
            cause: JumpCause::Jump,
        });
        h.open("c.txt", false);
        h.settle();
        press(h, "Shift+F7");
        assert_ne!(shown_name(h).as_deref(), Some("c.txt"), "удалённый");
        h.open("a.txt", false);
        h.settle();
        assert_eq!(caret_line(h, "a.txt"), 20);
    }
}

/// Открытый запрос открывают снова из недавних: пока git перечитывает его, в панели прежние файлы.
#[test]
fn reopened_request_keeps_its_files_until_it_is_read() {
    both_requests(|h| {
        let files = words(h, &LIST);
        assert!(files.contains(&"новый.txt".into()), "{files:?}");
        press(h, "Ctrl+Shift+M");
        h.type_in("48");
        h.settle();
        h.key("Enter");
        work_once(h);
        assert!(!h.is_visible(&POPUP));
        assert_eq!(words(h, &LIST), files);
        h.settle();
        assert_eq!(words(h, &LIST), files);
    });
}

/// Отказ сервера виден в самом окошке, набранное остаётся.
#[test]
fn refused_download_is_explained() {
    both_requests(|h| {
        h.click_label(&WINDOW_BACKGROUND, t(UiText::CloseRequest));
        h.settle();
        let refusal = "git fetch: git@h: Permission denied (publickey).";
        h.git(|git| git.prepared = Some(Err(git_failure(refusal))));
        press(h, "Ctrl+Shift+M");
        h.type_in("https://git.example.ru/billing/invoices/-/merge_requests/311");
        h.settle();
        let texts = words(h, &POPUP);
        assert!(texts.contains(&t(UiText::NoSshAccess).into()), "{texts:?}");
        assert!(texts.iter().any(|it| it.ends_with("merge_requests/311")));
        h.click_label(&POPUP, t(UiText::SectionConnections));
        h.settle();
        assert!(!h.is_visible(&POPUP));
        assert!(
            h.see::<crate::exec::view::Area>(&AreaKey {
                component: ComponentId::SettingsScreen,
                area: AreaId::Settings,
            })
            .is_some()
        );
        press(h, "Esc");
        h.git(|git| {
            git.prepared = Some(Err(git_failure("fatal: couldn't find remote ref refs/x")))
        });
        press(h, "Ctrl+Shift+M");
        h.type_in("https://git.example.ru/core/app/-/merge_requests/9999");
        h.settle();
        let texts = words(h, &POPUP);
        assert!(texts.contains(&t(UiText::RequestNotFound).into()));
        assert!(!texts.contains(&"Отзыв токенов".into()), "{texts:?}");
        h.git(|git| git.calls.clear());
        press(h, "Enter");
        assert_eq!(
            h.git(|git| git.calls.clone()),
            ["info 9999", "prepare 9999"]
        );
        assert!(h.see::<crate::vcs::view::OpenedRequest>(&()).is_none());
    });
}

/// Строки "строка 0" ... "строка 59".
fn long_text() -> String {
    (0..60).map(|line| format!("строка {line}\n")).collect()
}

fn both_long(scenario: impl Fn(&mut Harness)) {
    let old = long_text();
    let new = old
        .replace("строка 20\n", "линия 20\n")
        .replace("строка 40\nстрока 41\n", "");
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let files = &[("a.txt", &*old), ("b.txt", "б\n")];
        let mut h = review_window(
            files,
            &[("a.txt", &new), ("b.txt", "в\n")],
            is_order_reversed,
        );
        h.resize(1200.0, 800.0);
        h.settle();
        scenario(&mut h);
        h.check();
    }
}

fn code(h: &Harness) -> Vec<String> {
    words(h, &h.text_area("a.txt"))
}

fn caret_line(h: &Harness, name: &str) -> usize {
    h.see::<Caret>(&h.path(name)).unwrap().position.line
}

/// Удалённые строки стоят в тексте без нового номера, а неизменённое свёрнуто, пока не щёлкнут.
#[test]
fn diff_is_shown_right_in_the_text() {
    both_long(|h| {
        let texts = code(h);
        for text in [
            "строка 20",
            "линия 20",
            "строка 40",
            "строка 41",
            "строка 0",
        ] {
            assert!(texts.contains(&text.into()), "{text}: {texts:?}");
        }
        assert!(!texts.contains(&"строка 10".into()));
        let folded = Phrase::UnchangedLines(16).to_string();
        assert!(texts.contains(&folded), "{texts:?}");
        assert_eq!(caret_line(h, "a.txt"), 20, "первое изменение");
        let area = h.text_area("a.txt");
        h.click_label(&area, &folded);
        h.settle();
        assert!(code(h).contains(&"строка 10".into()), "{:?}", code(h));
        assert!(!code(h).contains(&folded));
        // Курсор идёт мимо удалённых строк.
        press(h, "F7");
        assert_eq!(caret_line(h, "a.txt"), 39, "строка перед удалёнными");
        press(h, "Down");
        assert_eq!(caret_line(h, "a.txt"), 40);
        press(h, "Up");
        assert_eq!(caret_line(h, "a.txt"), 39);
    });
}

/// F7 с последнего изменения ведёт в следующий файл, Shift+F7 с первого - на последнее в прошлом.
#[test]
fn f7_goes_through_the_files_of_the_request() {
    both_long(|h| {
        let header = AreaKey {
            component: ComponentId::Changes,
            area: AreaId::DiffHeader(h.path("a.txt")),
        };
        assert!(
            words(h, &header).contains(&"1 / 2".into()),
            "{:?}",
            words(h, &header)
        );
        press(h, "F7");
        assert!(
            words(h, &header).contains(&"2 / 2".into()),
            "{:?}",
            words(h, &header)
        );
        press(h, "F7");
        assert_eq!(shown_name(h).as_deref(), Some("b.txt"));
        press(h, "Shift+F7");
        assert_eq!(
            (shown_name(h).as_deref(), caret_line(h, "a.txt")),
            (Some("a.txt"), 39)
        );
        press(h, "Shift+F7");
        assert_eq!(caret_line(h, "a.txt"), 20);
    });
}

/// Переход к строке в свёрнутом разворачивает её.
#[test]
fn hidden_line_unfolds_when_it_is_visited() {
    both_long(|h| {
        h.exec.send(TextsMsg::MoveCaret {
            path: h.path("a.txt"),
            at: (10, 0).into(),
            cause: JumpCause::Jump,
        });
        h.settle();
        assert_eq!(caret_line(h, "a.txt"), 10);
        let texts = code(h);
        assert!(texts.contains(&"строка 10".into()), "{texts:?}");
        let folded = Phrase::UnchangedLines(16).to_string();
        assert!(!texts.contains(&folded), "{texts:?}");
    });
}

/// Подписи свёрнутых неизменённых строк в тексте a.txt, сверху вниз.
fn folded(h: &Harness) -> Vec<String> {
    let is_label = |text: &String| text.ends_with("без изменений");

    code(h).into_iter().filter(is_label).collect()
}

/// Правит a.txt в обход запрета, как команда другого компонента: заменяет в строке `line` символы
/// до `end` на `text`.
fn edit_line(h: &mut Harness, (line, end): (usize, usize), text: &str) {
    let path = h.path("a.txt");
    let revision = h.see::<Text>(&path).unwrap().revision();
    let at = |column| TextPosition { line, column };
    h.exec.send(TextsMsg::EditTogether {
        path,
        revision,
        command: Command::Replace(vec![(at(0), at(end), text.into())]),
        group: 0,
    });
}

/// Правка и её отмена не раскрывают неизменённых строк: пересчитан только кусок рядом с ней, а
/// раскрытое пользователем остаётся раскрытым.
#[test]
fn edits_leave_the_unchanged_lines_folded() {
    both_long(|h| {
        let labels = |counts: &[usize]| -> Vec<String> {
            let label = |count: &usize| Phrase::UnchangedLines(*count).to_string();

            counts.iter().map(label).collect()
        };
        h.resize(1200.0, 2000.0);
        assert_eq!(folded(h), labels(&[16, 13, 16]));
        let area = h.text_area("a.txt");
        h.click_label(&area, &labels(&[13])[0]);
        h.settle();
        assert_eq!(folded(h), labels(&[16, 16]));
        for (line, end, text, counts) in [
            // Строка рядом с изменением: свёртки целы и до нового сравнения.
            (22, 0, "x", [16, 16]),
            (22, 1, "", [16, 16]),
            // Новая строка сдвигает всё, что ниже.
            (21, 0, "новая\n", [16, 16]),
            // Посреди раскрытого: обе половины остаются раскрытыми.
            (30, 0, "x", [16, 16]),
            (30, 1, "", [16, 16]),
            // Последняя видимая строка над свёрнутым.
            (0, 1, "С", [13, 16]),
            (0, 1, "с", [16, 16]),
        ] {
            edit_line(h, (line, end), text);
            assert_eq!(folded(h).len(), 2, "{line} {text}: {:?}", folded(h));
            h.settle();
            assert_eq!(folded(h), labels(&counts), "{line} {text}");
            assert!(code(h).contains(&"строка 30".into()), "{line} {text}");
        }
    });
}

/// Файл запроса сменился на диске: свёрнутое остаётся свёрнутым, раскрытое - раскрытым.
#[test]
fn reread_file_keeps_its_folds() {
    both_long(|h| {
        h.resize(1200.0, 2000.0);
        let area = h.text_area("a.txt");
        h.click_label(&area, &Phrase::UnchangedLines(13).to_string());
        h.settle();
        let new = h.text("a.txt").replace("строка 50\n", "линия 50\n");
        h.change_on_disk("a.txt", &new);
        h.settle();
        assert!(code(h).contains(&"линия 50".into()), "{:?}", code(h));
        assert!(code(h).contains(&"строка 30".into()));
        assert_eq!(folded(h)[0], Phrase::UnchangedLines(16).to_string());
        assert!(!code(h).contains(&"строка 10".into()));
    });
}

fn refusals(h: &Harness) -> Vec<UiText> {
    h.see::<ObserverLog>(&())
        .map_or(Vec::new(), |log| log.refused.clone())
}

/// Файл запроса только читают: ни одна правка не проходит, а причина сказана один раз.
#[test]
fn files_of_the_request_are_not_edited() {
    both_requests(|h| {
        h.open("app/a.txt", false);
        h.settle();
        let text = h.text("app/a.txt");
        let refusal = t(UiText::RequestReadOnly);
        h.type_in("правка");
        assert_eq!(h.notice(), Some((refusal, Tone::Plain)));
        assert_eq!(refusals(h), [UiText::RequestReadOnly], "не на каждую букву");
        assert_eq!(h.text("app/a.txt"), text);
        h.key("Ctrl+C");
        for keys in [
            "Enter",
            "Backspace",
            "Delete",
            "Tab",
            "Shift+Tab",
            "Ctrl+V",
            "Ctrl+X",
            "Ctrl+D",
            "Alt+Down",
            "Ctrl+Z",
            "Ctrl+Shift+Z",
            "Ctrl+Alt+L",
            "Shift+F6",
        ] {
            h.key("Right");
            h.advance_and_wake(NOTICE_LIFETIME);
            assert_eq!(h.notice(), None, "{keys}");
            press(h, keys);
            assert_eq!(h.notice(), Some((refusal, Tone::Plain)), "{keys}");
            assert_eq!(h.text("app/a.txt"), text, "{keys}");
        }
        assert!(!h.is_dirty("app/a.txt"));
        h.advance_and_wake(NOTICE_LIFETIME);
        h.compose("ё", 1);
        h.commit("ё");
        assert_eq!(h.text("app/a.txt"), text, "IME");
        assert_eq!(h.notice(), Some((refusal, Tone::Plain)));
    });
}

/// Убирает прежний отказ править запрос.
fn forget_refusal(h: &mut Harness) {
    let origin = Origin::new(ComponentId::Status, UiText::RequestReadOnly);
    h.exec.send(StatusMsg::Withdraw(origin));
}

/// Курсор, выделение, копирование и поиск в файле запроса работают, а в меню нет правок.
#[test]
fn files_of_the_request_are_read_as_usual() {
    both_requests(|h| {
        h.open("app/a.txt", false);
        h.settle();
        h.key("Ctrl+Home");
        h.key("Down");
        h.key("Shift+End");
        press(h, "Ctrl+C");
        assert_eq!(h.copied_text().as_deref(), Some("два"));
        press(h, "Ctrl+F");
        press(h, "Ctrl+A");
        h.type_in("четыре");
        h.settle();
        press(h, "Enter");
        assert_eq!(h.notice(), None);
        assert_eq!(caret_line(h, "app/a.txt"), 3);
        press(h, "Esc");
        h.click_at(h.code("app/a.txt", (3, 1)), Button::Right);
        h.settle();
        let menu = h.see::<OpenMenu>(&()).unwrap();
        let texts = menu.texts();
        let has = |action: KeyAction| texts.contains(&action.name());
        assert!(has(KeyAction::GitFileHistory), "{texts:?}");
        for edit in [KeyAction::EditPaste, KeyAction::EditMoveLineUp] {
            assert!(!has(edit), "{texts:?}");
        }
    });
}

/// Замена и действия с файлами в дереве копию просмотра тоже не меняют.
#[test]
fn request_is_not_changed_from_the_panels() {
    both_requests(|h| {
        let refusal = Some((t(UiText::RequestReadOnly), Tone::Plain));
        h.open("app/a.txt", false);
        h.settle();
        let text = h.text("app/a.txt");
        let line = AreaKey {
            component: ComponentId::Search,
            area: AreaId::InputLine,
        };
        press(h, "Ctrl+R");
        h.type_in("ноль");
        h.key("Tab");
        h.type_in("два");
        h.settle();
        h.click_label(&line, t(UiText::ReplaceAll));
        h.settle();
        assert_eq!(h.notice(), refusal);
        press(h, "Esc");
        press(h, "Esc");
        press(h, "Ctrl+Shift+R");
        h.type_in("ноль");
        h.key("Shift+Tab");
        h.type_in("зет");
        h.wait(1000);
        h.settle();
        h.click_label(&line, t(UiText::ReplaceAll));
        h.settle();
        assert_eq!(h.notice(), refusal);
        assert_eq!(h.on_disk("z.txt"), "зет\n");
        assert_eq!(h.text("app/a.txt"), text);
        press(h, "Esc");
        forget_refusal(h);
        let path = h.path("z.txt");
        for msg in [
            FileOpsMsg::Rename {
                path: path.clone(),
                is_dir: false,
            },
            FileOpsMsg::CreateFolder { base: h.path("") },
            FileOpsMsg::Trash(vec![(path.clone(), false)]),
            FileOpsMsg::Transfer {
                paths: vec![path],
                dir: h.path("app"),
                copy: true,
            },
            FileOpsMsg::Paste { dir: h.path("app") },
        ] {
            let shown_msg = format!("{msg:?}");
            forget_refusal(h);
            h.exec.send(msg);
            h.settle();
            assert_eq!(h.notice(), refusal, "{shown_msg}");
        }
        let tabs = h.tabs();
        h.exec.send(TextsMsg::New {
            folder: Some(h.path("app")),
        });
        h.settle();
        assert_eq!(h.tabs(), tabs);
        // Безымянная вкладка к запросу не относится.
        press(h, "Ctrl+N");
        assert_ne!(h.tabs(), tabs);
        forget_refusal(h);
        h.type_in("заметка");
        assert_eq!(h.notice(), None);
        // Записать её можно, но не в файлы запроса; окно открывается на своём проекте.
        h.answer_save_dialog(Ok(Some(h.path("z.txt"))));
        press(h, "Ctrl+S");
        assert_eq!(h.notice(), refusal);
        assert_eq!(h.on_disk("z.txt"), "зет\n");
        let folder = h.save_dialogs().pop().and_then(|(folder, _)| folder);
        assert_eq!(folder, Some(h.state_file("дом")));
    });
}

/// Файл, который запрос не менял, открыт как обычно.
#[test]
fn untouched_file_has_no_diff() {
    both_requests(|h| {
        h.open("прочее.txt", false);
        h.settle();
        assert!(!h.is_visible(&AreaKey {
            component: ComponentId::Changes,
            area: AreaId::DiffHeader(h.path("прочее.txt")),
        }));
        press(h, "F7");
        assert_eq!(
            shown_name(h).as_deref(),
            Some("z.txt"),
            "F7 ведёт к изменённым"
        );
    });
}

/// Запрос открывается и из проекта без git: он скачивается в кэш. Без проекта окошка нет.
#[test]
fn request_is_asked_for_in_any_project() {
    let mut h = Harness::new(&[("a.txt", "а\n")], false);
    press(&mut h, "Ctrl+Shift+M");
    assert!(h.is_visible(&POPUP));
    h.type_in("слово");
    h.settle();
    let texts = words(&h, &POPUP);
    assert!(
        texts.contains(&t(UiText::PasteRequestLink).into()),
        "{texts:?}"
    );
    press(&mut h, "Esc");
    h.exec.set_project(std::path::PathBuf::new());
    h.settle();
    press(&mut h, "Ctrl+Shift+M");
    assert!(!h.is_visible(&POPUP));
}

/// Enter с любыми модификаторами открывает выбранный запрос.
#[test]
fn enter_with_all_modifiers_opens_the_request() {
    both_requests(|h| {
        h.click_label(&WINDOW_BACKGROUND, t(UiText::CloseRequest));
        h.settle();
        press(h, "Ctrl+Shift+M");
        press(h, "Ctrl+Alt+Shift+Super+Enter");
        assert!(h.see::<crate::vcs::view::OpenedRequest>(&()).is_some());
        assert!(!h.is_visible(&POPUP));
    });
}

const NEW_LINK: &str = "https://git.example.ru/core/app/-/merge_requests/9999";

/// Закрывает открытый запрос и вставляет ссылку на новый; GitLab отвечает о нём `info`.
fn paste_new_link(h: &mut Harness, info: Result<Option<RequestInfo>, InfoRefusal>) {
    h.click_label(&WINDOW_BACKGROUND, t(UiText::CloseRequest));
    h.settle();
    h.git(|git| {
        let prepared = git.prepared.clone().unwrap().map(|it| PreparedRequest {
            link: NEW_LINK.into(),
            number: 9999,
            ..it
        });
        (git.prepared, git.info) = (Some(prepared), info);
        git.calls.clear();
    });
    press(h, "Ctrl+Shift+M");
    h.type_in(NEW_LINK);
}

const OTHER_LINK: &str = "https://git.example.ru/core/app/-/merge_requests/77";

/// Кладёт в репозиторий ещё один запрос от того же предка, что и открытый: он меняет `прочее.txt`.
fn add_other_request(h: &mut Harness) {
    let opened = h.git(|git| git.prepared.clone()).unwrap().unwrap();
    git(h, &["checkout", "-q", "--detach", &opened.base]);
    std::fs::write(h.path("прочее.txt"), "другое\n").unwrap();
    git(h, &["add", "-A"]);
    git(h, &["commit", "-q", "-m", "другой"]);
    let other = PreparedRequest {
        link: OTHER_LINK.into(),
        number: 77,
        head: head(h),
        ..opened.clone()
    };
    git(h, &["checkout", "-q", "--detach", &opened.head]);
    h.settle();
    h.git(|git| (git.prepared, git.info) = (Some(Ok(other)), Ok(None)));
}

fn open_other_request(h: &mut Harness) {
    press(h, "Ctrl+Shift+M");
    h.type_in(OTHER_LINK);
    h.settle();
    press(h, "Enter");
}

fn modified(h: &Harness, name: &str) -> std::time::SystemTime {
    std::fs::metadata(h.path(name)).unwrap().modified().unwrap()
}

fn opened_number(h: &Harness) -> Option<u64> {
    Some(h.see::<crate::vcs::view::OpenedRequest>(&())?.number)
}

/// Следующий запрос встаёт на место открытого в той же копии: вкладки прежнего закрыты, а файлы,
/// одинаковые в обоих, не переписаны.
#[test]
fn next_request_replaces_the_opened_one() {
    both_requests(|h| {
        add_other_request(h);
        let untouched = modified(h, "app/лишний.txt");
        h.open("app/a.txt", false);
        h.settle();
        open_other_request(h);
        assert_eq!(opened_number(h), Some(77));
        assert_eq!(h.exec.views().project(), Some(&h.path("")));
        assert_eq!(shown_name(h).as_deref(), Some("прочее.txt"));
        assert_eq!(h.text("прочее.txt"), "другое\n");
        assert!(
            h.see::<crate::texts::view::Text>(&h.path("app/a.txt"))
                .is_none()
        );
        let files = words(h, &LIST);
        assert!(files.contains(&"прочее.txt".into()), "{files:?}");
        assert!(!files.contains(&"новый.txt".into()), "{files:?}");
        assert!(!h.path("app/новый.txt").exists());
        assert_eq!(modified(h, "app/лишний.txt"), untouched, "не переписан");
    });
}

/// О правках в безымянной вкладке спрашивают до того, как сменятся файлы запроса.
#[test]
fn edits_of_the_opened_request_are_asked_about() {
    both_requests(|h| {
        add_other_request(h);
        press(h, "Ctrl+N");
        h.type_in("правка");
        let tabs = h.tabs();
        open_other_request(h);
        assert_eq!(opened_number(h), Some(4812));
        press(h, "Esc");
        assert_eq!(opened_number(h), Some(4812));
        assert_eq!(h.tabs(), tabs);
        assert!(!h.git(|git| git.calls.contains(&"lay out 77".to_owned())));
        open_other_request(h);
        h.click_label(&QUESTION, t(UiText::DontSave));
        h.settle();
        assert_eq!(opened_number(h), Some(77));
        assert_eq!(h.text("прочее.txt"), "другое\n");
        assert!(!h.is_visible(&QUESTION));
    });
}

/// Паника в любом месте замены запроса: файлы копии уже от следующего, поэтому открыт он целиком.
#[test]
fn panic_while_replacing_the_request_does_not_mix_the_two() {
    let mut checkpoint = 0;
    let mut has_panicked = true;
    while has_panicked {
        has_panicked = false;
        assert!(checkpoint < 100, "замена не кончается");
        both_requests(|h| {
            add_other_request(h);
            press(h, "Ctrl+Shift+M");
            h.type_in(OTHER_LINK);
            h.settle();
            h.key("Enter");
            let mut laid_out = None;
            while laid_out.is_none() {
                for work in h.exec.take_works() {
                    let is_laid_out = work.name() == Some("laid out request");
                    let finished_work = work.run(&*h.system);
                    match is_laid_out {
                        true => laid_out = Some(finished_work),
                        false => h.exec.work_finished(finished_work),
                    }
                }
                h.receive_all();
            }
            h.panic_at(ComponentId::Vcs, ComponentCall::Handle, checkpoint);
            h.finish(laid_out.into_iter().collect());
            has_panicked |= panic_injection::pending().is_none();
            panic_injection::inject(None);
            h.settle();
            assert_eq!(opened_number(h), Some(77), "{checkpoint}");
            assert_eq!(shown_name(h).as_deref(), Some("прочее.txt"), "{checkpoint}");
            let files = words(h, &LIST);
            assert!(
                files.contains(&"прочее.txt".into()),
                "{checkpoint}: {files:?}"
            );
            assert!(
                !files.contains(&"новый.txt".into()),
                "{checkpoint}: {files:?}"
            );
        });
        checkpoint += 1;
    }
    assert!(checkpoint > 5, "{checkpoint}");
}

/// Копию просмотра не переключить: открытый запрос остаётся, а причина видна в уведомлении.
#[test]
fn refusal_to_switch_the_copy_is_explained() {
    both_requests(|h| {
        add_other_request(h);
        let refusal = Phrase::EditedReview {
            worktree: "/копия".into(),
        };
        h.git(|git| git.review = Err(refusal.clone().into()));
        open_other_request(h);
        assert_eq!(opened_number(h), Some(4812));
        let texts = words(h, &TOASTS_AREA);
        assert!(
            texts.contains(&t(UiText::RequestNotOpened).into()),
            "{texts:?}"
        );
        h.click_label(&TOASTS_AREA, t(UiText::Copy));
        h.settle();
        assert_eq!(h.copied_text().as_deref(), Some("git -C /копия stash -u"));
        assert!(h.is_visible(&TOASTS_AREA));
        let review = Ok(h.path(""));
        h.git(|git| git.review = review);
        open_other_request(h);
        assert_eq!(opened_number(h), Some(77));
        assert!(!h.is_visible(&TOASTS_AREA));
    });
}

/// Один круг работ: начатое ими ждёт следующего.
fn work_once(h: &mut Harness) {
    let finished_works = h.run_works();
    h.finish(finished_works);
    h.receive_all();
}

fn is_download_started(h: &Harness) -> bool {
    h.git(|git| git.calls.contains(&"prepare 9999".to_owned()))
}

/// Сколько раз окошко показывает номер нового запроса; "Загрузка…" в нём нет.
fn numbers_in_popup(h: &Harness) -> usize {
    let texts = words(h, &POPUP);
    assert!(
        !texts.contains(&t(UiText::LoadingShort).into()),
        "{texts:?}"
    );

    texts.iter().filter(|it| *it == "!9999").count()
}

fn is_download_shown(h: &Harness) -> bool {
    h.query_works().contains(&UiText::WorkViewing)
}

/// Место подписи `text` в окошке.
fn place_in_popup(h: &Harness, text: &str) -> (f64, f64) {
    let rows = h.rows(&POPUP);
    let row = rows.iter().find(|(_, label)| label == text);
    let (rect, _) = row.unwrap_or_else(|| panic!("{text}: {rows:?}"));

    (rect.x, rect.y)
}

fn info(title: &str, target: &str) -> RequestInfo {
    RequestInfo {
        title: title.into(),
        target: target.into(),
        ..RequestInfo::default()
    }
}

/// Без токена строка сразу называет запрос номером, кольца нет, и конец скачивания её не меняет.
#[test]
fn request_without_token_is_named_by_number() {
    both_requests(|h| {
        paste_new_link(h, Ok(None));
        assert_eq!(numbers_in_popup(h), 1);
        let finished_works = h.run_works();
        h.receive_all();
        assert!(spinner_turns(h, &POPUP).is_empty(), "GitLab не спрошен");
        h.finish(finished_works);
        assert!(spinner_turns(h, &POPUP).is_empty());
        h.settle();
        assert!(is_download_started(h));
        assert_eq!(numbers_in_popup(h), 1);
    });
}

/// С токеном, пока название загружается, справа в строке вращается кольцо, а работы в строке
/// состояния нет. Название приходит раньше, чем запрос скачан; номер и ссылка стоят на месте.
#[test]
fn title_is_loaded_in_the_row() {
    both_requests(|h| {
        paste_new_link(h, Ok(Some(info("Кэш сессий", "trunk"))));
        let link_place = |h: &Harness| {
            let rows = h.rows(&POPUP);
            let mut links = rows.iter().filter(|(_, text)| text.starts_with("https://"));

            let (rect, _) = links.next_back().expect("ссылка в окошке");

            (rect.x, rect.y)
        };
        let old_places = (place_in_popup(h, "!9999"), link_place(h));
        let finished_works = h.run_works();
        h.receive_all();
        let turns = spinner_turns(h, &POPUP);
        assert_eq!(turns.len(), 1, "{turns:?}");
        let group = place_in_popup(h, t(UiText::RecentRequests));
        assert!(old_places.0.1 < group.1, "новый запрос - над недавними");
        assert!(group.1 < place_in_popup(h, "Отзыв токенов").1);
        assert_eq!(h.shown_work(), None, "в строке состояния работы нет");
        assert_eq!((place_in_popup(h, "!9999"), link_place(h)), old_places);
        h.advance_and_wake(SPINNER_INTERVAL);
        assert_ne!(spinner_turns(h, &POPUP), turns, "кольцо вращается");
        h.finish(finished_works);
        h.receive_all();
        assert!(!is_download_started(h));
        assert!(spinner_turns(h, &POPUP).is_empty());
        let title_place = place_in_popup(h, "Кэш сессий");
        assert!(title_place.0 > old_places.0.0, "после номера");
        assert_eq!((place_in_popup(h, "!9999"), link_place(h)), old_places);
        assert!(!is_download_shown(h));
        h.settle();
        assert!(is_download_started(h));
        assert!(words(h, &POPUP).contains(&"Кэш сессий".into()));
    });
}

/// Enter до конца скачивания показывает его ход, а скачанный запрос открывается сам.
#[test]
fn request_opens_when_it_is_downloaded() {
    both_requests(|h| {
        paste_new_link(h, Ok(None));
        work_once(h);
        assert!(!is_download_shown(h));
        h.key("Enter");
        assert!(is_download_shown(h));
        assert!(h.is_visible(&POPUP));
        h.settle();
        assert_eq!(opened_number(h), Some(9999));
        assert!(!h.is_visible(&POPUP));
        assert!(!is_download_shown(h));
    });
}

/// Enter не ждёт названия: запрос скачивается сразу, и один раз. Ответ GitLab, который пришёл
/// раньше конца скачивания, не пропадает.
#[test]
fn enter_does_not_wait_for_the_title() {
    both_requests(|h| {
        paste_new_link(h, Ok(Some(info("Кэш сессий", "trunk"))));
        let title_works = h.run_works();
        h.receive_all();
        h.key("Enter");
        assert!(is_download_shown(h));
        let downloads = h.run_works();
        assert!(is_download_started(h));
        h.finish(title_works);
        h.receive_all();
        assert!(words(h, &POPUP).contains(&"Кэш сессий".into()));
        h.finish(downloads);
        h.receive_all();
        assert!(!h.is_visible(&POPUP));
        let prepared = h.git(|git| git.calls.iter().filter(|it| *it == "prepare 9999").count());
        assert_eq!(prepared, 1);
        h.settle();
        assert_eq!(opened_number(h), Some(9999));
        assert!(words(h, &WINDOW_BACKGROUND).contains(&"Кэш сессий".into()));
    });
}

/// Запрос скачан без сведений GitLab, а идёт он не в основную ветку: изменения считаются заново.
#[test]
fn late_target_branch_downloads_the_request_again() {
    both_requests(|h| {
        paste_new_link(h, Ok(Some(info("Кэш сессий", "релиз"))));
        let title_works = h.run_works();
        h.receive_all();
        h.key("Enter");
        let downloads = h.run_works();
        h.finish(title_works);
        h.receive_all();
        h.finish(downloads);
        h.receive_all();
        assert_eq!(opened_number(h), None);
        assert!(is_download_shown(h));
        h.settle();
        assert_eq!(opened_number(h), Some(9999));
        let title = words(h, &WINDOW_BACKGROUND);
        assert!(title.contains(&"→ релиз".into()), "{title:?}");
    });
}

/// Отказ GitLab назван справа в той же строке, без уведомления, и скачиванию не мешает.
#[test]
fn refused_title_is_explained_in_the_row() {
    let refusals = [
        (InfoRefusal::NoAccess, UiText::RequestNoAccess),
        (InfoRefusal::NoConnection, UiText::NetworkUnavailable),
        (
            InfoRefusal::Other(Phrase::HttpStatus(500).into()),
            UiText::RequestTitleUnknown,
        ),
    ];
    for (refusal, text) in refusals {
        both_requests(|h| {
            paste_new_link(h, Err(refusal.clone()));
            work_once(h);
            assert!(!is_download_started(h));
            for _ in 0..2 {
                let texts = words(h, &POPUP);
                assert!(texts.contains(&t(text).into()), "{texts:?}");
                let status = Phrase::HttpStatus(500).to_string();
                assert!(!texts.iter().any(|it| it.contains(&status)), "{texts:?}");
                assert_eq!(numbers_in_popup(h), 1);
                assert!(spinner_turns(h, &POPUP).is_empty());
                assert!(!h.is_visible(&TOASTS_AREA));
                assert_eq!(h.notice(), None);
                h.settle();
            }
            assert!(is_download_started(h));
            press(h, "Enter");
            assert_eq!(opened_number(h), Some(9999));
        });
    }
}

/// Сети нет ни у GitLab, ни у git: строка остаётся с тихой подписью, пока не нажмут Enter.
#[test]
fn failed_download_is_not_told_twice() {
    both_requests(|h| {
        paste_new_link(h, Err(InfoRefusal::NoConnection));
        h.git(|git| git.prepared = Some(Err(git_failure("ssh: Could not resolve hostname h"))));
        h.settle();
        let no_connection = t(UiText::NoServerConnection);
        let texts = words(h, &POPUP);
        assert!(texts.contains(&t(UiText::NetworkUnavailable).into()));
        assert!(!texts.contains(&no_connection.into()), "{texts:?}");
        h.git(|git| git.calls.clear());
        press(h, "Enter");
        assert_eq!(h.git(|git| git.calls.clone()), ["prepare 9999"]);
        let texts = words(h, &POPUP);
        assert!(texts.contains(&no_connection.into()), "{texts:?}");
        assert!(texts.iter().any(|it| it.ends_with("merge_requests/9999")));
    });
}

/// Пока GitLab отвечает о новой ссылке, выбран недавний запрос: поздний ответ его не вытесняет.
#[test]
fn late_title_does_not_replace_the_chosen_request() {
    both_requests(|h| {
        let recent = h.git(|git| git.prepared.clone());
        paste_new_link(h, Ok(Some(info("Кэш сессий", "trunk"))));
        let title_works = h.run_works();
        h.receive_all();
        h.git(|git| (git.failing, git.prepared) = (Some("cat-file"), recent));
        h.key("Down");
        h.key("Enter");
        work_once(h);
        h.git(|git| git.failing = None);
        h.finish(title_works);
        h.receive_all();
        h.settle();
        assert_eq!(opened_number(h), Some(4812));
        assert!(!is_download_started(h));
    });
}

/// Недавнего запроса в кэше уже нет: Enter скачивает его снова, помня название.
#[test]
fn forgotten_recent_request_is_downloaded_again() {
    both_requests(|h| {
        h.click_label(&WINDOW_BACKGROUND, t(UiText::CloseRequest));
        h.settle();
        press(h, "Ctrl+Shift+M");
        h.git(|git| (git.failing, git.calls) = (Some("cat-file"), Vec::new()));
        h.key("Enter");
        work_once(h);
        assert!(is_download_shown(h));
        assert!(words(h, &POPUP).contains(&"Отзыв токенов".into()));
        h.git(|git| git.failing = None);
        h.settle();
        assert_eq!(opened_number(h), Some(4812));
    });
}

/// Открытый запрос стоит перед сообщением и ходом работы: они появляются и пропадают, а он на месте.
#[test]
fn number_of_the_request_stands_before_the_work() {
    both_requests(|h| {
        let left_of = |h: &Harness, text: &str| {
            let texts = h.exec.drawn(&STATUS_AREA).next().unwrap().texts();
            let found = texts.iter().find(|it| it.text == text);

            found.map(|it| it.left).unwrap_or_else(|| panic!("{text}"))
        };
        let request = Phrase::RequestInStatus(4812).to_string();
        let place = left_of(h, &request);
        h.tell(Tone::Plain, "сказано");
        h.exec
            .send(ObserverProbeMsg::StartWork(UiText::WorkSearching, "работа"));
        assert_eq!(left_of(h, &request), place);
        assert!(place < left_of(h, "сказано"));
        assert!(left_of(h, "сказано") < left_of(h, t(UiText::WorkSearching)));
        h.exec.send(ObserverProbeMsg::CancelWork("работа"));
    });
}
