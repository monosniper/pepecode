//! Сценарии режима MR: окошко "Открыть MR", вкладки панели, возврат в проект.

use pepe_lib::vcs::merge_requests::{PreparedRequest, RECENT_FILE, RequestInfo};
use pepe_ui::text::{Phrase, UiText, t};

use super::{
    harness::Harness,
    vcs::{REQUEST_LINK, review_window, words},
};
use crate::{
    exec::{
        ComponentId,
        view::{AreaId, AreaKey, WorkIndicator, WorkIndicators},
    },
    files::view::{PANEL, TREE, panel_list_area},
    layout::view::WINDOW_BACKGROUND,
    panes::view::ShownFiles,
    status::view::STATUS_AREA,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::Caret,
    },
};

const POPUP: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::Requests,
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

fn press(h: &mut Harness, name: &str) {
    h.key(name);
    h.settle();
}

fn both_requests(scenario: impl Fn(&mut Harness)) {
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
        let refusal = Phrase::NoRecentRequest(&"99").to_string();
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
        h.git(|git| git.prepared = Some(Err(refusal.into())));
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
        h.git(|git| git.prepared = Some(Err("fatal: couldn't find remote ref refs/x".into())));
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
        let folded = Phrase::UnchangedLines { value: 16 }.to_string();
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
        let folded = Phrase::UnchangedLines { value: 16 }.to_string();
        assert!(!texts.contains(&folded), "{texts:?}");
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
fn paste_new_link(h: &mut Harness, info: Result<Option<RequestInfo>, String>) {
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

/// Один круг работ: начатое ими ждёт следующего.
fn work_once(h: &mut Harness) {
    let finished_works = h.run_works();
    h.finish(finished_works);
    while h.exec.receive_background() {}
}

fn is_downloaded(h: &Harness) -> bool {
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
    let indicators = h.see::<WorkIndicators>(&()).unwrap();

    indicators
        .iter()
        .any(|(it, _)| *it == WorkIndicator::PreparingReview)
}

/// Без токена строка сразу называет запрос номером, и конец скачивания его не меняет.
#[test]
fn request_without_token_is_named_by_number() {
    both_requests(|h| {
        paste_new_link(h, Ok(None));
        assert_eq!(numbers_in_popup(h), 2, "номер и название");
        h.settle();
        assert!(is_downloaded(h));
        assert_eq!(numbers_in_popup(h), 2);
    });
}

/// С токеном название от GitLab видно раньше, чем запрос скачан, а ход скачивания не виден.
#[test]
fn title_comes_before_the_download() {
    both_requests(|h| {
        let info = RequestInfo {
            title: "Кэш сессий".into(),
            ..RequestInfo::default()
        };
        paste_new_link(h, Ok(Some(info)));
        work_once(h);
        assert!(!is_downloaded(h));
        let texts = words(h, &POPUP);
        assert!(texts.contains(&"Кэш сессий".into()), "{texts:?}");
        assert!(!is_download_shown(h));
        h.settle();
        assert!(is_downloaded(h));
        assert!(words(h, &POPUP).contains(&"Кэш сессий".into()));
    });
}

/// Enter до конца скачивания показывает его ход, а скачанный запрос открывается сам.
#[test]
fn request_opens_when_it_is_downloaded() {
    both_requests(|h| {
        paste_new_link(h, Ok(None));
        assert!(!is_download_shown(h));
        h.key("Enter");
        assert!(is_download_shown(h));
        work_once(h);
        assert!(!is_downloaded(h));
        assert!(is_download_shown(h), "скачивание после сведений GitLab");
        assert!(h.is_visible(&POPUP));
        h.settle();
        assert!(h.see::<crate::vcs::view::OpenedRequest>(&()).is_some());
        assert!(!h.is_visible(&POPUP));
        assert!(!is_download_shown(h));
    });
}

/// Отказ GitLab не мешает скачиванию: строка остаётся с номером.
#[test]
fn refused_info_leaves_the_number() {
    both_requests(|h| {
        paste_new_link(h, Err("curl: (6) Could not resolve host".into()));
        work_once(h);
        assert_eq!(numbers_in_popup(h), 2);
        h.settle();
        assert!(is_downloaded(h));
        assert_eq!(numbers_in_popup(h), 2);
        let texts = words(h, &POPUP);
        assert!(!texts.iter().any(|it| it.contains("curl")), "{texts:?}");
    });
}
