//! Сценарии полосы изменений у текста: с чем сравнивается текст, окошко изменения, F7 и откат.

use pepe_core::diff::ChangeKind;
use pepe_ui::{
    draw::{
        code::{FOLD, GIT, TEXT_PAD},
        parts::ChangeCardSpot,
    },
    text::{UiText, t},
};

use super::{
    harness::Harness,
    vcs::{both_repo, git, words},
};
use crate::{
    exec::{
        ComponentId,
        input::{Button, CursorIcon, HitSpot, TooltipText},
        place_of,
        view::{AreaId, AreaKey, Point, PointerTarget, Tooltip},
    },
    texts::view::{Caret, Decorations, Viewport},
    vcs::view::STATUS_DELAY,
};

const CARD: AreaKey = AreaKey {
    component: ComponentId::Changes,
    area: AreaId::ChangeCard,
};

const FILES: &[(&str, &str)] = &[
    ("a.txt", "один\nдва\nтри\nчетыре\nпять\nшесть\nсемь\n"),
    ("b.txt", "б\n"),
];
/// Изменена вторая строка, удалена четвёртая, добавлена последняя.
const EDITED: &str = "один\nдва слова\nтри\nпять\nшесть\nсемь\nвосемь\n";

fn refresh(h: &mut Harness) {
    h.return_to_window();
    h.advance_and_wake(STATUS_DELAY);
    h.settle();
}

fn press(h: &mut Harness, name: &str) {
    h.key(name);
    h.settle();
}

fn open_edited(h: &mut Harness) {
    std::fs::write(h.path("a.txt"), EDITED).unwrap();
    h.open("a.txt", false);
    refresh(h);
}

/// Виды изменений и их строки в нынешнем тексте.
fn changes(h: &Harness) -> Vec<(ChangeKind, std::ops::Range<usize>)> {
    let decorations = h.see::<Decorations>(&(ComponentId::Changes, h.path("a.txt")));
    let changes = decorations
        .into_iter()
        .flat_map(|it| it.line_changes.iter());

    changes
        .map(|change| (change.kind(), change.new.clone()))
        .collect()
}

/// Точка на полосе у строки `line`.
fn strip_point(h: &Harness, line: usize) -> Point {
    let mut point = h.code("a.txt", (line, 0));
    let grid = h.see::<Viewport>(&h.path("a.txt")).unwrap().grid;
    let place = place_of(&h.exec, &h.text_area("a.txt")).unwrap();
    point.x = place.x + f64::from(grid.gutter - TEXT_PAD - FOLD - GIT / 2.0);

    point
}

fn click_strip(h: &mut Harness, line: usize) {
    h.click_at(strip_point(h, line), Button::Left);
    h.settle();
}

fn hovered(h: &Harness) -> Option<HitSpot> {
    let target = h.see::<PointerTarget>(&())?;

    target.hovered.as_ref().map(|(_, spot)| *spot)
}

/// Точка кнопки окошка.
fn button(h: &mut Harness, spot: ChangeCardSpot) -> Point {
    let place = place_of(&h.exec, &CARD).expect("окошко открыто");
    for step in 1..place.width as i32 {
        let at = Point {
            x: place.x + place.width - f64::from(step),
            y: place.y + 14.0,
        };
        h.exec.move_pointer(at);
        if hovered(h) == Some(HitSpot::ChangeCard(spot)) {
            return at;
        }
    }
    panic!("кнопки {spot:?} нет");
}

fn click_button(h: &mut Harness, spot: ChangeCardSpot) {
    let at = button(h, spot);
    h.click_at(at, Button::Left);
    h.settle();
}

fn caret_line(h: &Harness) -> usize {
    h.see::<Caret>(&h.path("a.txt")).unwrap().position.line
}

#[test]
fn strip_shows_what_changed_since_the_commit() {
    both_repo(FILES, |h| {
        open_edited(h);
        assert_eq!(
            changes(h),
            [
                (ChangeKind::Modified, 1..2),
                (ChangeKind::Deleted, 3..3),
                (ChangeKind::Added, 6..7)
            ]
        );
        h.open("b.txt", false);
        assert!(h.changed_lines("b.txt").is_empty());
        git(h, &["commit", "-q", "-am", "второй"]);
        refresh(h);
        assert!(changes(h).is_empty(), "всё записано в коммит");
    });
}

/// Отметки едут вместе с текстом сразу, а новые появляются, как только текст сравнён; git для этого
/// не спрашивают.
#[test]
fn strip_follows_the_typing_without_git() {
    both_repo(FILES, |h| {
        open_edited(h);
        h.git(|git| git.failing = "cat-file");
        h.key("Ctrl+Home");
        h.key("Enter");
        assert_eq!(h.changed_lines("a.txt"), [2, 7], "ещё не сравнили");
        h.settle();
        assert_eq!(h.changed_lines("a.txt"), [0, 2, 7]);
        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(h.changed_lines("a.txt"), [1, 6]);
        assert_eq!(h.notice(), None);
    });
}

/// Новый файл отмечен, только когда его добавили в индекс; переименованный сравнивается с прежним.
#[test]
fn new_and_renamed_files_are_compared_with_what_git_knows() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("новый.txt"), "1\n2\n").unwrap();
        h.open("новый.txt", false);
        refresh(h);
        assert!(h.changed_lines("новый.txt").is_empty());
        git(h, &["add", "новый.txt"]);
        refresh(h);
        assert_eq!(h.changed_lines("новый.txt"), [0, 1]);
        git(h, &["mv", "a.txt", "в.txt"]);
        std::fs::write(h.path("в.txt"), "один\nдва\nтри\nчетыре\nпять\nшесть\n7\n").unwrap();
        h.open("в.txt", false);
        refresh(h);
        assert_eq!(h.changed_lines("в.txt"), [6]);
    });
}

#[test]
fn click_on_the_strip_opens_the_old_text() {
    both_repo(FILES, |h| {
        h.resize(1200.0, 700.0);
        open_edited(h);
        h.exec.move_pointer(strip_point(h, 1));
        assert_eq!(hovered(h), Some(HitSpot::LineChange(0)));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        click_strip(h, 1);
        let texts = words(h, &CARD);
        assert_eq!(
            texts,
            [
                "Изменение 1 из 3",
                "· строка 2 · была 1 строка, стало 1",
                t(UiText::RevertChange),
                t(UiText::ComparisonTab),
                "−",
                "два"
            ]
        );
        assert_eq!(h.focus(), h.text_area("a.txt"), "клавиши у текста");
        press(h, "Esc");
        assert!(!h.is_visible(&CARD));
        // Удалённое отмечено у строки перед ним.
        click_strip(h, 2);
        assert!(words(h, &CARD).contains(&"четыре".into()));
        h.click(&h.text_area("a.txt"), 0, 1);
        h.settle();
        assert!(!h.is_visible(&CARD), "щелчок мимо");
        assert_eq!(caret_line(h), 0, "и достаётся тексту");
    });
}

#[test]
fn f7_walks_the_changes_and_shows_them() {
    both_repo(FILES, |h| {
        open_edited(h);
        for (key, line, title) in [
            ("F7", 1, "Изменение 1 из 3"),
            ("F7", 2, "Изменение 2 из 3"),
            ("F7", 6, "Изменение 3 из 3"),
            ("F7", 1, "Изменение 1 из 3"),
            ("Shift+F7", 6, "Изменение 3 из 3"),
        ] {
            press(h, key);
            assert_eq!(caret_line(h), line, "{key}");
            assert_eq!(words(h, &CARD)[0], title);
        }
        click_button(h, ChangeCardSpot::Previous);
        assert_eq!(words(h, &CARD)[0], "Изменение 2 из 3");
        button(h, ChangeCardSpot::Next);
        let tooltip = h.see::<Tooltip>(&()).unwrap().as_ref().unwrap();
        assert!(matches!(
            &tooltip.text,
            TooltipText::Button { name, .. } if *name == t(UiText::NextChange)
        ));
        click_button(h, ChangeCardSpot::Next);
        assert_eq!(words(h, &CARD)[0], "Изменение 3 из 3");
        h.open("b.txt", false);
        h.settle();
        assert!(!h.is_visible(&CARD), "окошко уходит вместе с текстом");
        press(h, "F7");
        assert_eq!(h.notice().unwrap().0, t(UiText::NoChangedLines));
    });
}

/// Каждый вид изменения откатывается обычной правкой: Ctrl+Z возвращает его.
#[test]
fn revert_gives_the_old_lines_back() {
    both_repo(FILES, |h| {
        open_edited(h);
        for (line, expected) in [
            (1, "один\nдва\nтри\nпять\nшесть\nсемь\nвосемь\n"),
            (
                2,
                "один\nдва слова\nтри\nчетыре\nпять\nшесть\nсемь\nвосемь\n",
            ),
            (6, "один\nдва слова\nтри\nпять\nшесть\nсемь\n"),
        ] {
            click_strip(h, line);
            click_button(h, ChangeCardSpot::Revert);
            assert_eq!(h.text("a.txt"), expected);
            assert!(!h.is_visible(&CARD));
            assert_eq!(changes(h).len(), 2);
            assert!(h.is_dirty("a.txt"));
            press(h, "Ctrl+Z");
            assert_eq!(h.text("a.txt"), EDITED);
            assert_eq!(changes(h).len(), 3);
        }
    });
}

/// Окошко держится за своё изменение, пока текст правят, и закрывается, когда изменения не стало.
#[test]
fn card_stays_with_its_change() {
    both_repo(FILES, |h| {
        open_edited(h);
        press(h, "F7");
        press(h, "End");
        press(h, "x");
        assert_eq!(words(h, &CARD)[0], "Изменение 1 из 3");
        for _ in 0.." словаx".chars().count() {
            press(h, "Backspace");
        }
        assert_eq!(h.text("a.txt").lines().nth(1), Some("два"));
        assert!(!h.is_visible(&CARD), "строка снова прежняя");
        assert_eq!(changes(h).len(), 2);
    });
}

#[test]
fn long_old_text_is_scrolled() {
    let old: String = (0..40).map(|line| format!("старая {line}\n")).collect();
    both_repo(&[("a.txt", &old)], |h| {
        std::fs::write(h.path("a.txt"), "новая\n").unwrap();
        h.open("a.txt", false);
        refresh(h);
        press(h, "F7");
        assert!(!words(h, &CARD).contains(&"старая 39".into()));
        let place = place_of(&h.exec, &CARD).unwrap();
        let inside = Point {
            x: place.x + 20.0,
            y: place.y + place.height / 2.0,
        };
        h.exec.move_pointer(inside);
        h.wheel(inside, 30.0);
        h.wait(1000);
        assert!(words(h, &CARD).contains(&"старая 39".into()));
        assert_eq!(h.see::<Viewport>(&h.path("a.txt")).unwrap().top, 0.0);
    });
}

/// Под окошком строки раздвигаются: оно ничего не закрывает, а курсор его перешагивает.
#[test]
fn card_pushes_the_lines_apart() {
    both_repo(FILES, |h| {
        open_edited(h);
        let line_top = |h: &Harness, line| h.code("a.txt", (line, 0)).y;
        let old_tops = [1, 2].map(|line| line_top(h, line));
        press(h, "F7");
        let place = place_of(&h.exec, &CARD).unwrap();
        assert_eq!(line_top(h, 1), old_tops[0]);
        assert!(
            line_top(h, 2) > place.y + place.height,
            "строка ниже окошка"
        );
        assert!(place.y > old_tops[0]);
        press(h, "Down");
        assert_eq!(caret_line(h), 2);
        press(h, "Up");
        assert_eq!(caret_line(h), 1);
        press(h, "Esc");
        assert_eq!(line_top(h, 2), old_tops[1], "строки снова рядом");
    });
}

/// Изменение у нижнего края экрана: текст прокручивается, чтобы окошко было видно.
#[test]
fn card_at_the_bottom_is_scrolled_into_view() {
    let old: String = (0..80).map(|line| format!("строка {line}\n")).collect();
    both_repo(&[("a.txt", &old)], |h| {
        std::fs::write(h.path("a.txt"), old.replace("строка 40\n", "другая\n")).unwrap();
        h.open("a.txt", false);
        refresh(h);
        let area = place_of(&h.exec, &h.text_area("a.txt")).unwrap();
        let row_count = (area.height / h.exec.views().style().line() as f64) as usize;
        let at = Point {
            x: area.x + 300.0,
            y: area.y + 30.0,
        };
        // Изменённая строка - предпоследняя на экране.
        h.exec.send(crate::texts::msg::TextsMsg::MoveCaret {
            path: h.path("a.txt"),
            at: (40, 0).into(),
            cause: crate::texts::msg::JumpCause::Jump,
        });
        h.settle();
        let top = h.see::<Viewport>(&h.path("a.txt")).unwrap().top;
        let target_top = (40 + 2 - row_count) as f64;
        h.wheel(at, ((target_top - top) / 3.0) as f32);
        h.wait(1000);
        click_strip(h, 40);
        h.wait(1000);
        let place = place_of(&h.exec, &CARD).unwrap();
        assert!(place.height >= 60.0, "видно целиком: {place:?}");
        assert!(place.y + place.height <= area.y + area.height);
    });
}

/// Сбой не теряет отметок.
#[test]
fn strip_survives_a_panic() {
    both_repo(FILES, |h| {
        open_edited(h);
        press(h, "F7");
        h.exec.panic_component(ComponentId::Changes);
        h.settle();
        assert!(!h.is_visible(&CARD));
        assert_eq!(h.changed_lines("a.txt"), [1, 6]);
        press(h, "F7");
        assert!(h.is_visible(&CARD));
    });
}
