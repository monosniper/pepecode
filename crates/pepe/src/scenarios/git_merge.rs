//! Сценарии окна "Слияние": три колонки, решение конфликтов, живой результат, запись решённого и
//! отмена.

use pepe_core::merge_result::MergeSide;
use pepe_ui::{
    draw::{LineFill, parts::MergeSpot},
    text::{UiText, t},
};

use super::{
    harness::Harness,
    vcs::{both_repo, git, git_output, git_refused, press, refresh, words},
};
use crate::{
    diffs::msg::DiffsMsg,
    exec::{
        ComponentId,
        input::{Button, HitSpot},
        place_of,
        view::{AreaId, AreaKey, Point, PointerTarget},
    },
    files::view::panel_list_area,
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Caret, Decorations},
    },
};

pub(super) const MERGE: AreaKey = AreaKey {
    component: ComponentId::Diffs,
    area: AreaId::Merge,
};
const CHANGES: AreaKey = panel_list_area(ComponentId::Changes);
const MODAL: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};

const BASE: &str = "один\nдва\nтри\nчетыре\nпять\nшесть\nсемь\nвосемь\nдевять\n";
/// Своё: изменены вторая и шестая строки. Их: вторая, шестая и последняя.
const OURS: &str = "один\nдва свои\nтри\nчетыре\nпять\nшесть свои\nсемь\nвосемь\nдевять\n";
const THEIRS: &str = "один\nдва их\nтри\nчетыре\nпять\nшесть их\nещё их\nсемь\nвосемь\nдевять их\n";
const MERGED: &str = "один\nдва\nтри\nчетыре\nпять\nшесть\nсемь\nвосемь\nдевять их\n";

/// Начинает слияние ветки "их", где в файлах `files` (имя, своё, их) есть конфликты.
fn begin_merge(h: &mut Harness, files: &[(&str, Option<&str>, Option<&str>)]) {
    let write = |h: &Harness, name: &str, text: Option<&str>| match text {
        Some(text) => std::fs::write(h.path(name), text).unwrap(),
        None => std::fs::remove_file(h.path(name)).unwrap(),
    };
    git(h, &["checkout", "-q", "-b", "их"]);
    for (name, _, theirs) in files {
        write(h, name, *theirs);
    }
    git(h, &["commit", "-q", "-am", "их правки"]);
    git(h, &["checkout", "-q", "trunk"]);
    for (name, ours, _) in files {
        write(h, name, *ours);
    }
    git(h, &["commit", "-q", "-am", "свои правки"]);
    // Слияние с конфликтом кончается отказом.
    git_refused(h, &["merge", "-q", "их"]);
    h.resize(1300.0, 800.0);
    refresh(h);
}

fn both_merging(scenario: impl Fn(&mut Harness)) {
    both_repo(&[("a.txt", BASE), ("b.txt", "б\n")], |h| {
        begin_merge(
            h,
            &[
                ("a.txt", Some(OURS), Some(THEIRS)),
                ("b.txt", Some("б свой\n"), Some("б их\n")),
            ],
        );
        h.exec.send(DiffsMsg::Merge(None));
        h.settle();
        scenario(h);
    });
}

fn has(h: &Harness, text: &str) -> bool {
    words(h, &MERGE).iter().any(|word| word == text)
}

fn hovered(h: &Harness) -> Option<MergeSpot> {
    match h.see::<PointerTarget>(&())?.hovered.as_ref()?.1 {
        HitSpot::Merge(spot) => Some(spot),
        _ => None,
    }
}

pub(super) fn click(h: &mut Harness, spot: MergeSpot) {
    press_spot(h, spot);
    h.settle();
}

/// Нажимает место окна, но не ждёт того, что от этого началось.
fn press_spot(h: &mut Harness, spot: MergeSpot) {
    let place = place_of(&h.exec, &MERGE).expect("окно открыто");
    let (width, height) = (place.width as i32, place.height as i32);
    // Кнопки конфликтов стоят у краёв крайних колонок, остальные - в шапке и подвале.
    let (columns, rows) = match spot {
        MergeSpot::Take(MergeSide::Ours, _) | MergeSpot::Refuse(MergeSide::Ours, _) => {
            (width / 3 - 50..width / 3 + 10, 100..height - 60)
        }
        MergeSpot::Take(..) | MergeSpot::Refuse(..) => {
            (width * 2 / 3 - 10..width * 2 / 3 + 50, 100..height - 60)
        }
        MergeSpot::Abort | MergeSpot::Done => (4..width, height - 40..height - 20),
        _ => (4..width, 4..90),
    };
    for down in rows.step_by(12) {
        for left in columns.clone().step_by(8) {
            let at = Point {
                x: place.x + f64::from(left),
                y: place.y + f64::from(down),
            };
            h.exec.move_pointer(at);
            if hovered(h) == Some(spot) {
                return h.click_at(at, Button::Left);
            }
        }
    }
    panic!("места {spot:?} нет: {:?}", words(h, &MERGE));
}

fn fills(h: &Harness, name: &str) -> Vec<(std::ops::Range<usize>, LineFill)> {
    let decorations = h.see::<Decorations>(&(ComponentId::Diffs, h.path(name)));

    decorations.map_or(Vec::new(), |it| it.line_fills.to_vec())
}

#[test]
fn undisputed_changes_are_applied_and_conflicts_wait() {
    both_merging(|h| {
        assert_eq!(h.text("a.txt"), MERGED, "отметок git в результате нет");
        assert_eq!(
            fills(h, "a.txt"),
            [
                (1..2, LineFill::Conflict),
                (5..6, LineFill::Conflict),
                (8..9, LineFill::Added)
            ]
        );
        for text in [
            "два свои",
            "два их",
            "ещё их",
            "Конфликт 1 / 2",
            "их → trunk",
        ] {
            assert!(has(h, text), "{text}: {:?}", words(h, &MERGE));
        }
        assert!(has(h, "3 конфликта в 2 файлах"));
        assert_eq!(h.focus(), h.text_area("a.txt"), "клавиши у результата");
        // Все три колонки стоят вровень, хотя строк в них не поровну.
        for (line, side_text) in [(5, "шесть их"), (7, "восемь")] {
            let (result, side) = (h.code("a.txt", (line, 0)), h.label(&MERGE, side_text));
            assert!((result.y - side.y).abs() < 10.0, "{side_text}");
        }
    });
}

#[test]
fn each_conflict_is_solved_by_its_own_buttons() {
    both_merging(|h| {
        // Куски: без изменений, конфликт, без изменений, конфликт.
        click(h, MergeSpot::Take(MergeSide::Ours, 1));
        assert!(h.text("a.txt").starts_with("один\nдва свои\nтри\n"));
        assert_eq!(fills(h, "a.txt")[0], (1..2, LineFill::Ours));
        assert!(has(h, "1 из 2 решено"));
        click(h, MergeSpot::Take(MergeSide::Theirs, 3));
        assert!(h.text("a.txt").contains("пять\nшесть их\nещё их\nсемь\n"));
        assert_eq!(fills(h, "a.txt")[1], (5..7, LineFill::Added));
        // Отмена возвращает конфликт.
        press(h, "Ctrl+Z");
        assert!(has(h, "1 из 2 решено"));
        // Отказ от обеих сторон оставляет прежнее.
        click(h, MergeSpot::Refuse(MergeSide::Ours, 3));
        assert!(has(h, "1 из 2 решено"));
        click(h, MergeSpot::Refuse(MergeSide::Theirs, 3));
        assert!(!has(h, "1 из 2 решено"));
        assert!(h.text("a.txt").contains("пять\nшесть\nсемь\n"));
    });
}

/// Отметки git, вставленные в результат руками, остаются правкой: решённое не пропадает.
#[test]
fn pasted_marks_do_not_reset_the_result() {
    both_merging(|h| {
        press(h, "End");
        h.copy_from_outside(" руками\n<<<<<<< a\n=======\n>>>>>>> b");
        press(h, "Ctrl+V");
        let text = h.text("a.txt");
        assert!(
            text.contains("два руками\n<<<<<<< a\n=======\n>>>>>>> b\n"),
            "{text}"
        );
    });
}

/// Строки, похожие на отметки, бывают и содержимым файла: конфликт в нём решается как обычно.
#[test]
fn file_with_its_own_marks_is_merged() {
    const MARKS: &str = "<<<<<<< пример\n>>>>>>> пример\n";
    both_repo(&[("a.txt", &format!("{MARKS}раз\n"))], |h| {
        let (ours, theirs) = (format!("{MARKS}свой\n"), format!("{MARKS}их\n"));
        begin_merge(h, &[("a.txt", Some(&ours), Some(&theirs))]);
        h.exec.send(DiffsMsg::Merge(None));
        h.settle();
        assert_eq!(h.text("a.txt"), format!("{MARKS}раз\n"));
        assert!(has(h, "Конфликт 1 / 1"), "{:?}", words(h, &MERGE));
        click(h, MergeSpot::TakeAll(MergeSide::Ours));
        h.settle();
        assert_eq!(h.text("a.txt"), ours);
        assert!(has(h, "1 из 1 решено"));
    });
}

/// Результат - обычный редактор: набранное на месте конфликта решает его.
#[test]
fn result_is_edited_by_hand() {
    both_merging(|h| {
        let caret = |h: &Harness| h.see::<Caret>(&h.path("a.txt")).unwrap().position.line;
        assert_eq!(caret(h), 1, "курсор на первом конфликте");
        press(h, "End");
        h.type_in(" своими руками");
        h.settle();
        assert!(h.text("a.txt").contains("два своими руками\n"));
        assert_eq!(fills(h, "a.txt")[0], (1..2, LineFill::Edited));
        assert!(has(h, "1 из 2 решено"));
        press(h, "F7");
        assert_eq!(caret(h), 5);
        assert!(has(h, "Конфликт 2 / 2"));
        press(h, "F7");
        assert!(has(h, "б их"), "следующий файл");
        press(h, "Shift+F7");
        assert!(has(h, "Конфликт 2 / 2"), "{:?}", words(h, &MERGE));
        click(h, MergeSpot::Previous);
        assert_eq!(caret(h), 1);
    });
}

#[test]
fn solved_files_go_to_the_index_and_then_comes_the_message() {
    both_merging(|h| {
        click(h, MergeSpot::Done);
        assert!(
            git_output(h, &["ls-files", "-u"]).contains("a.txt"),
            "ещё не решён"
        );
        click(h, MergeSpot::TakeAll(MergeSide::Theirs));
        click(h, MergeSpot::Done);
        assert_eq!(std::fs::read_to_string(h.path("a.txt")).unwrap(), THEIRS);
        assert!(!git_output(h, &["ls-files", "-u"]).contains("a.txt"));
        assert!(has(h, "б их"), "показан следующий файл");
        click(h, MergeSpot::File(0));
        assert!(has(h, "a.txt"));
        click(h, MergeSpot::File(1));
        click(h, MergeSpot::Take(MergeSide::Ours, 0));
        click(h, MergeSpot::Done);
        refresh(h);
        assert!(!h.is_visible(&MERGE));
        assert!(git_output(h, &["ls-files", "-u"]).is_empty());
        assert!(h.is_visible(&CHANGES));
        let message = words(h, &CHANGES).join(" ");
        assert!(message.contains("Merge branch"), "{message}");
        press(h, "Ctrl+Enter");
        let parents = git_output(h, &["log", "-1", "--format=%p"]);
        assert_eq!(parents.split_whitespace().count(), 2, "коммит слияния");
    });
}

/// Служебные строки сообщения начинаются со знака из настроек git.
#[test]
fn service_lines_with_another_mark_are_left_out_of_the_message() {
    both_repo(&[("a.txt", BASE)], |h| {
        git(h, &["config", "core.commentChar", ";"]);
        begin_merge(h, &[("a.txt", Some(OURS), Some(THEIRS))]);
        let prepared = std::fs::read_to_string(h.path(".git/MERGE_MSG")).unwrap();
        assert!(prepared.contains("; Conflicts:"), "{prepared}");
        git(h, &["add", "a.txt"]);
        refresh(h);
        press(h, "Ctrl+K");
        press(h, "Ctrl+Enter");
        let message = git_output(h, &["log", "-1", "--format=%B"]);
        assert_eq!(message.trim(), "Merge branch 'их' into trunk");
    });
}

/// Пока решённый файл записывается, показан уже другой: первый всё равно отмечен решённым.
#[test]
fn file_shown_meanwhile_does_not_cancel_the_solved_one() {
    both_merging(|h| {
        click(h, MergeSpot::TakeAll(MergeSide::Theirs));
        press_spot(h, MergeSpot::Done);
        press_spot(h, MergeSpot::File(1));
        h.settle();
        assert!(!git_output(h, &["ls-files", "-u"]).contains("a.txt"));
        assert!(has(h, "б их"), "показан выбранный файл");
    });
}

/// Назад к файлу, который ещё не читали: показан его последний конфликт.
#[test]
fn step_back_shows_the_last_conflict_of_an_unread_file() {
    both_repo(&[("a.txt", BASE), ("b.txt", "б\n")], |h| {
        begin_merge(
            h,
            &[
                ("a.txt", Some(OURS), Some(THEIRS)),
                ("b.txt", Some("б свой\n"), Some("б их\n")),
            ],
        );
        h.exec.send(DiffsMsg::Merge(Some("b.txt".into())));
        h.settle();
        press(h, "Shift+F7");
        assert!(has(h, "Конфликт 2 / 2"), "{:?}", words(h, &MERGE));
    });
}

/// Закрытое окно ничего не теряет: решённое остаётся в тексте, и работа продолжается с него.
#[test]
fn window_is_closed_and_opened_again() {
    both_merging(|h| {
        click(h, MergeSpot::Take(MergeSide::Ours, 1));
        click(h, MergeSpot::Close);
        assert!(!h.is_visible(&MERGE));
        assert!(h.text("a.txt").starts_with("один\nдва свои\n"));
        press(h, "Ctrl+K");
        h.click_label(&CHANGES, "a.txt");
        h.settle();
        assert!(has(h, "1 из 2 решено"), "{:?}", words(h, &MERGE));
        press(h, "Esc");
        assert!(!h.is_visible(&MERGE));
    });
}

/// Строку над конфликтом поправили, добавили строку и под ним: нетронутый конфликт остаётся
/// нерешённым и в окне, открытом заново.
#[test]
fn edits_around_a_conflict_do_not_solve_it_in_the_reopened_window() {
    both_merging(|h| {
        let type_at = |h: &mut Harness, line: usize, text: &str| {
            h.exec.send(TextsMsg::MoveCaret {
                path: h.path("a.txt"),
                at: (line, 0).into(),
                cause: JumpCause::NoHistory,
            });
            h.type_in(text);
            h.settle();
        };
        type_at(h, 2, "под ");
        type_at(h, 0, "над ");
        assert!(
            has(h, "осталось 2 конфликта в этом файле"),
            "{:?}",
            words(h, &MERGE)
        );
        click(h, MergeSpot::Close);
        press(h, "Ctrl+K");
        h.click_label(&CHANGES, "a.txt");
        h.settle();
        assert!(h.text("a.txt").starts_with("над один\nдва\nпод три\n"));
        assert!(
            has(h, "осталось 2 конфликта в этом файле"),
            "{:?}",
            words(h, &MERGE)
        );
        click(h, MergeSpot::TakeAll(MergeSide::Ours));
        assert!(h.text("a.txt").starts_with("над один\nдва свои\nпод три\n"));
    });
}

#[test]
fn merge_is_aborted_from_the_window() {
    both_merging(|h| {
        click(h, MergeSpot::Abort);
        assert!(h.is_visible(&MODAL) && h.is_visible(&MERGE));
        h.click_label(&MODAL, t(UiText::AbortMerge));
        assert_eq!(h.shown_work(), Some(UiText::WorkAborting), "ход виден");
        h.settle();
        assert_eq!(h.shown_work(), None);
        refresh(h);
        assert!(!h.is_visible(&MERGE));
        assert_eq!(std::fs::read_to_string(h.path("a.txt")).unwrap(), OURS);
    });
}

/// Одна сторона файл удалила, другая правила: взять удаление - значит удалить файл.
#[test]
fn deletion_against_an_edit_is_solved_too() {
    for (side, theirs, expected) in [
        (MergeSide::Ours, "их\n", None),
        (MergeSide::Theirs, "их\n", Some("их\n")),
        (MergeSide::Theirs, "", Some("")),
        (MergeSide::Ours, "", None),
    ] {
        both_repo(&[("a.txt", "а\n"), ("b.txt", "б\n")], |h| {
            begin_merge(h, &[("a.txt", None, Some(theirs))]);
            h.exec.send(DiffsMsg::Merge(None));
            h.settle();
            click(h, MergeSpot::TakeAll(side));
            click(h, MergeSpot::Done);
            refresh(h);
            assert!(!h.is_visible(&MERGE), "{side:?}");
            let text = std::fs::read_to_string(h.path("a.txt")).ok();
            assert_eq!(text.as_deref(), expected);
            assert!(git_output(h, &["ls-files", "-u"]).is_empty());
        });
    }
}

/// Перенос коммита останавливается на конфликте так же, как слияние.
#[test]
fn conflict_of_a_cherry_pick_goes_the_same_way() {
    both_repo(&[("a.txt", "а\n"), ("b.txt", "б\n")], |h| {
        git(h, &["checkout", "-q", "-b", "их"]);
        std::fs::write(h.path("a.txt"), "их\n").unwrap();
        git(h, &["commit", "-q", "-am", "перенести"]);
        git(h, &["checkout", "-q", "trunk"]);
        std::fs::write(h.path("a.txt"), "свои\n").unwrap();
        git(h, &["commit", "-q", "-am", "свои правки"]);
        git_refused(h, &["cherry-pick", "их"]);
        h.resize(1300.0, 800.0);
        refresh(h);
        h.exec.send(DiffsMsg::Merge(None));
        h.settle();
        let title = format!("{}: a.txt", t(UiText::PickTitle));
        assert!(has(h, &title), "{:?}", words(h, &MERGE));
        click(h, MergeSpot::Take(MergeSide::Theirs, 0));
        click(h, MergeSpot::Done);
        refresh(h);
        assert!(words(h, &CHANGES).join(" ").contains("перенести"));
        click_commit(h);
        assert_eq!(git_output(h, &["show", "HEAD:a.txt"]), "их");
    });
}

fn click_commit(h: &mut Harness) {
    press(h, "Ctrl+Enter");
}

#[test]
fn window_survives_a_panic() {
    both_merging(|h| {
        click(h, MergeSpot::Take(MergeSide::Ours, 1));
        h.exec.panic_component(ComponentId::Diffs);
        h.settle();
        assert!(h.is_visible(&MERGE) && has(h, "1 из 2 решено"));
    });
}

/// В узком окне подпись остатка конфликтов обрезана, а не лежит на кнопке отмены.
#[test]
fn rest_of_the_conflicts_does_not_cover_the_abort_button() {
    both_merging(|h| {
        let texts = |h: &Harness| -> Vec<(String, f32, f32, i32)> {
            let list = h.exec.drawn(&MERGE).next().unwrap();
            let texts = list.texts().into_iter();

            texts
                .map(|it| (it.text.to_owned(), it.left, it.left + it.width, it.top))
                .collect()
        };
        for width in [1300.0, 700.0, 560.0, 480.0] {
            h.resize(width, 800.0);
            let texts = texts(h);
            let abort = t(UiText::AbortMerge);
            let abort = texts.iter().rfind(|it| it.0 == abort).unwrap();
            let is_beside = |it: &&(String, f32, f32, i32)| (it.3 - abort.3).abs() < 12;
            for other in texts.iter().filter(is_beside).filter(|it| it.0 != abort.0) {
                assert!(
                    other.0.is_empty() || other.1 >= abort.2,
                    "{width}: {other:?}"
                );
            }
        }
    });
}

/// Таб в крайних колонках той же ширины, что в самом файле.
#[test]
fn tab_in_the_sides_is_as_wide_as_in_the_file() {
    let config = ".editorconfig";
    let settings = "root = true\n[*]\ntab_width = 8\n";
    both_repo(&[(config, settings), ("a.txt", "один\n")], |h| {
        begin_merge(h, &[("a.txt", Some("\tсвоё\n"), Some("\tих\n"))]);
        h.exec.send(DiffsMsg::Merge(None));
        h.settle();
        let list = h.exec.drawn(&MERGE).next().unwrap();
        let width = |text: &str| {
            list.texts()
                .iter()
                .find(|it| it.text == text)
                .unwrap()
                .width
        };
        let letter = width("\tсвоё") - width("\tих");
        assert!((width("\tих") - 5.0 * letter).abs() < 1.0, "{letter}");
    });
}

/// Удаление взяли, отменили и отказались от него: опустошённый руками файл остаётся пустым файлом.
#[test]
fn refused_deletion_does_not_delete_an_emptied_file() {
    both_repo(&[("a.txt", "а\n"), ("b.txt", "б\n")], |h| {
        begin_merge(h, &[("a.txt", Some("свой\n"), None)]);
        h.exec.send(DiffsMsg::Merge(None));
        h.settle();
        press(h, "x");
        click(h, MergeSpot::TakeAll(MergeSide::Theirs));
        assert_eq!(h.text("a.txt"), "");
        press(h, "Ctrl+Z");
        assert_eq!(h.text("a.txt"), "xсвой\n");
        click(h, MergeSpot::Refuse(MergeSide::Theirs, 0));
        press(h, "Ctrl+A");
        press(h, "Delete");
        assert_eq!(h.text("a.txt"), "");
        click(h, MergeSpot::Done);
        refresh(h);
        assert_eq!(h.on_disk("a.txt"), "");
        assert_eq!(git_output(h, &["ls-files", "a.txt"]), "a.txt");
    });
}

/// Взятое удаление отменили: конфликт снова открыт, и "Готово" его не решает, а возврат отмены
/// возвращает и выбор.
#[test]
fn undone_deletion_leaves_the_conflict_open() {
    both_repo(&[("a.txt", "а\n"), ("b.txt", "б\n")], |h| {
        begin_merge(h, &[("a.txt", Some("свой\n"), None)]);
        h.exec.send(DiffsMsg::Merge(None));
        h.settle();
        click(h, MergeSpot::TakeAll(MergeSide::Theirs));
        assert_eq!(h.text("a.txt"), "");
        h.key("Ctrl+Z");
        h.settle();
        assert_eq!(h.text("a.txt"), "свой\n");
        click(h, MergeSpot::Done);
        refresh(h);
        assert!(h.is_visible(&MERGE), "выбора нет");
        assert!(!git_output(h, &["ls-files", "-u"]).is_empty());
        h.key("Ctrl+Shift+Z");
        h.settle();
        assert_eq!(h.text("a.txt"), "");
        click(h, MergeSpot::Done);
        refresh(h);
        assert!(!h.is_visible(&MERGE));
        assert!(!h.path("a.txt").exists());
        assert!(git_output(h, &["ls-files", "-u"]).is_empty());
    });
}

/// Пока спрашивали, прервать ли слияние, его прервали в терминале и начали перенос коммита: согласие
/// к нему не относится.
#[test]
fn consent_to_abort_a_merge_does_not_abort_what_came_after() {
    both_merging(|h| {
        click(h, MergeSpot::Abort);
        assert!(h.is_visible(&MODAL));
        git(h, &["merge", "--abort"]);
        git_refused(h, &["cherry-pick", "их"]);
        refresh(h);
        let button = h.label(&MODAL, t(UiText::AbortMerge));
        h.click_at(button, Button::Left);
        h.settle();
        assert!(h.path(".git/CHERRY_PICK_HEAD").exists());
    });
}
