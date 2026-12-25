//! Сценарии точек: поставить, смотреть изменения с неё, принять, откатить; точка перед
//! разрушительным действием.

use std::process::Command;

use pepe_ui::{
    draw::parts::ChangesSpot,
    text::{UiText, t},
};

use super::{
    harness::Harness,
    vcs::{both_repo, git, words},
};
use crate::{
    exec::{
        ComponentId,
        input::{Button, HitSpot},
        place_of,
        view::{AreaId, AreaKey, Point, PointerTarget},
    },
    files::view::panel_list_area,
    vcs::{msg::VcsMsg, view::STATUS_DELAY},
};

const TAB: AreaKey = panel_list_area(ComponentId::Changes);
const MODAL: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};
const MENU: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Menu,
};

const FILES: &[(&str, &str)] = &[("a.txt", "а\n"), ("b.txt", "б\n"), ("c.txt", "в\n")];

fn output(h: &Harness, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(h.path(""))
        .output()
        .unwrap();

    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

/// Чем подписаны точки, новые первыми.
fn reasons(h: &Harness) -> Vec<String> {
    let format = "--format=%(contents:subject)";
    let output = output(h, &["for-each-ref", "--sort=-refname", format, "refs/pepe"]);

    output.lines().map(str::to_owned).collect()
}

fn refresh(h: &mut Harness) {
    h.return_to_window();
    h.advance_and_wake(STATUS_DELAY);
    h.settle();
}

fn press(h: &mut Harness, name: &str) {
    h.key(name);
    h.settle();
}

fn write(h: &Harness, name: &str, text: &str) {
    std::fs::write(h.path(name), text).unwrap();
}

fn read(h: &Harness, name: &str) -> Option<String> {
    std::fs::read_to_string(h.path(name)).ok()
}

/// Нажимает кнопку `spot` под списком.
fn click(h: &mut Harness, spot: ChangesSpot) {
    let place = place_of(&h.exec, &TAB).expect("вкладка открыта");
    for bottom_distance in (4..180).step_by(6) {
        for left in (14..place.width as i32).step_by(10) {
            let at = Point {
                x: place.x + f64::from(left),
                y: place.y + place.height - f64::from(bottom_distance),
            };
            h.exec.move_pointer(at);
            let hovered = h.see::<PointerTarget>(&()).unwrap().hovered.as_ref();
            if hovered.is_some_and(|(_, it)| *it == HitSpot::Changes(spot)) {
                h.click_at(at, Button::Left);
                h.settle();
                return;
            }
        }
    }
    panic!("кнопки {spot:?} нет: {:?}", words(h, &TAB));
}

/// Правка до точки, точка и правки после неё: файл изменён, удалён и создан.
fn both_after_a_point(scenario: impl Fn(&mut Harness)) {
    both_repo(FILES, |h| {
        h.resize(900.0, 700.0);
        write(h, "a.txt", "до точки\n");
        write(h, "ранний.txt", "р\n");
        refresh(h);
        press(h, "Ctrl+K");
        click(h, ChangesSpot::MakePoint);
        assert_eq!(h.notice().unwrap().0, t(UiText::PointMade));
        write(h, "a.txt", "после\n");
        write(h, "поздний.txt", "п\n");
        std::fs::remove_file(h.path("c.txt")).unwrap();
        refresh(h);
        click(h, ChangesSpot::Source);
        press(h, "Down");
        press(h, "Enter");
        scenario(h);
    });
}

#[test]
fn changes_are_shown_since_the_point() {
    both_after_a_point(|h| {
        let texts = words(h, &TAB);
        for name in ["a.txt", "поздний.txt", "c.txt", t(UiText::GroupSincePoint)] {
            assert!(texts.contains(&name.into()), "{name}: {texts:?}");
        }
        assert!(!texts.contains(&"ранний.txt".into()), "он был до точки");
        assert!(texts.iter().any(|it| it.starts_with("С точки ")));
        assert!(!texts.contains(&t(UiText::CommitMessage).into()));
        // Индекс, ветки и stash точка не трогает.
        assert_eq!(output(h, &["diff", "--cached", "--name-only"]), "");
        assert_eq!(output(h, &["stash", "list"]), "");
        assert_eq!(output(h, &["branch", "--format=%(refname:short)"]), "trunk");
        h.click_label(&TAB, "a.txt");
        h.settle();
        let page = crate::diffs::view::diff_area(
            h.see::<crate::panes::view::ShownFiles>(&())
                .unwrap()
                .active()
                .unwrap()
                .clone(),
        );
        let page_words = words(h, &page);
        assert!(page_words.contains(&"до точки".into()), "{page_words:?}");
        assert!(page_words.contains(&"после".into()));
        click(h, ChangesSpot::Source);
        press(h, "Enter");
        assert!(
            words(h, &TAB).contains(&"ранний.txt".into()),
            "снова с коммита"
        );
    });
}

#[test]
fn everything_since_the_point_is_reverted() {
    both_after_a_point(|h| {
        git(h, &["add", "a.txt"]);
        let index = output(h, &["ls-files", "-s"]);
        click(h, ChangesSpot::RevertAll);
        assert!(h.is_visible(&MODAL));
        press(h, "Enter");
        assert_eq!(read(h, "a.txt").unwrap(), "после\n", "Enter - отказ");
        click(h, ChangesSpot::RevertAll);
        h.click_label(&MODAL, t(UiText::RevertAll));
        h.settle();
        assert_eq!(read(h, "a.txt").unwrap(), "до точки\n");
        assert_eq!(read(h, "c.txt").unwrap(), "в\n");
        assert_eq!(read(h, "поздний.txt"), None);
        assert_eq!(read(h, "ранний.txt").unwrap(), "р\n");
        assert_eq!(output(h, &["ls-files", "-s"]), index, "индекс прежний");
        assert_eq!(reasons(h).len(), 2);
        assert_eq!(reasons(h)[0], t(UiText::BeforeRevertAll));
        // Откаченное не пропало: оно в новой точке.
        let last = [
            "for-each-ref",
            "--sort=-refname",
            "--count=1",
            "--format=%(objectname)",
            "refs/pepe",
        ];
        let last = output(h, &last);
        assert_eq!(output(h, &["show", &format!("{last}:a.txt")]), "после");
    });
}

#[test]
fn accepted_changes_are_counted_from_a_new_point() {
    both_after_a_point(|h| {
        click(h, ChangesSpot::AcceptAll);
        assert_eq!(h.notice().unwrap().0, t(UiText::ChangesAccepted));
        assert!(!words(h, &TAB).contains(&"поздний.txt".into()));
        assert_eq!(read(h, "a.txt").unwrap(), "после\n");
        write(h, "b.txt", "ещё\n");
        refresh(h);
        let texts = words(h, &TAB);
        assert!(texts.contains(&"b.txt".into()) && !texts.contains(&"a.txt".into()));
    });
}

/// Перед откатом файла точка ставится сама.
#[test]
fn reverted_file_stays_in_a_point() {
    both_repo(FILES, |h| {
        h.resize(900.0, 700.0);
        write(h, "a.txt", "правка\n");
        refresh(h);
        press(h, "Ctrl+K");
        let row = h.label(&TAB, "a.txt");
        h.click_at(row, Button::Right);
        h.settle();
        let label = pepe_ui::keys::KeyAction::GitRevertFile.name();
        h.click_label(&MENU, label);
        h.settle();
        h.click_label(&MODAL, t(UiText::RevertFileButton));
        h.settle();
        assert_eq!(read(h, "a.txt").unwrap(), "а\n");
        let reasons = reasons(h);
        assert!(reasons[0].contains("a.txt"), "{reasons:?}");
        assert_eq!(h.notice().unwrap().0, t(UiText::FileReverted));
    });
}

/// Перед прерыванием слияния тоже: решённые конфликты можно вернуть.
#[test]
fn aborted_merge_stays_in_a_point() {
    both_repo(FILES, |h| {
        git(h, &["checkout", "-q", "-b", "их"]);
        write(h, "a.txt", "их\n");
        git(h, &["commit", "-q", "-am", "их"]);
        git(h, &["checkout", "-q", "trunk"]);
        write(h, "a.txt", "свои\n");
        git(h, &["commit", "-q", "-am", "свои"]);
        let merge = Command::new("git")
            .args(["-c", "user.name=Мария Котова", "-c", "user.email=m@k"])
            .args(["merge", "-q", "их"])
            .current_dir(h.path(""))
            .output();
        assert!(!merge.unwrap().status.success());
        write(h, "a.txt", "решено\n");
        refresh(h);
        h.exec.send(VcsMsg::AskAbort);
        h.settle();
        h.click_label(&MODAL, t(UiText::AbortMerge));
        h.settle();
        assert_eq!(read(h, "a.txt").unwrap(), "свои\n");
        assert_eq!(reasons(h), [t(UiText::BeforeAbort)]);
    });
}
