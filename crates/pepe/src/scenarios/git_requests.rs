//! Сценарии режима MR: окошко "Открыть MR", вкладки панели, возврат в проект.

use pepe_ui::text::{Phrase, UiText, t};

use super::{
    harness::Harness,
    vcs::{REQUEST_LINK, review_window, words},
};
use crate::{
    exec::{
        ComponentId,
        view::{AreaId, AreaKey},
    },
    files::view::{PANEL, TREE, panel_list_area},
    layout::view::WINDOW_BACKGROUND,
    panes::view::ShownFiles,
    status::view::STATUS_AREA,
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
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = review_window(FILES, CHANGED, reversed);
        h.resize(1200.0, 800.0);
        scenario(&mut h);
        h.check();
    }
}

fn shown(h: &Harness) -> Option<String> {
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
        assert_eq!(shown(h).as_deref(), Some("z.txt"), "первый из изменённых");
        h.click_label(&WINDOW_BACKGROUND, t(UiText::CloseRequest));
        h.settle();
        let home = h.state_file("дом");
        assert_eq!(h.exec.views().project(), Some(&home));
        let title = words(h, &WINDOW_BACKGROUND);
        assert!(title.contains(&t(UiText::OpenRequest).into()), "{title:?}");
        assert!(!h.visible(&LIST) && h.visible(&TREE));
    });
}

/// Дерево изменений: папки сжаты в путь и сворачиваются; файл не из запроса возвращает "Файлы".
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
        assert_eq!(names(h), ["z.txt", "app"], "папка свёрнута");
        h.click_label(&LIST, "app");
        h.settle();
        h.click_label(&LIST, "новый.txt");
        h.settle();
        assert_eq!(shown(h).as_deref(), Some("app/новый.txt"));
        assert!(h.visible(&LIST));
        h.open("прочее.txt", false);
        h.settle();
        assert!(
            !h.visible(&LIST) && h.visible(&TREE),
            "файл запрос не менял"
        );
        let status = words(h, &STATUS_AREA);
        let untouched = Phrase::UntouchedInRequest(4812).to_string();
        assert!(status.contains(&untouched), "{status:?}");
        press(h, "Ctrl+K");
        assert!(
            h.visible(&LIST),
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
        let compared = words(h, &crate::diffs::view::diff_area(path));
        assert!(compared.contains(&"1 / 2".into()), "{compared:?}");
        h.click_label(&PANEL, t(UiText::Files));
        h.settle();
        assert!(h.visible(&TREE));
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
        assert!(!h.visible(&POPUP));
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
        assert!(!h.visible(&POPUP));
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
        assert!(words(h, &POPUP).contains(&t(UiText::RequestNotFound).into()));
    });
}
