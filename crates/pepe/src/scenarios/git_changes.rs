//! Сценарии вкладки "Изменения": группы, индекс, сообщение и коммит, отказ хука, дополнение и
//! отмена коммита, откат файла.

use pepe_lib::infra::util::write_program;
use pepe_ui::{
    draw::parts::{ChangesSpot, Tone},
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

use super::{
    harness::Harness,
    vcs::{both_repo, git, git_output, press, refresh, words},
};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon, HitSpot, Preedit, TextInput},
        place_of,
        view::{AreaId, AreaKey, Point, PointerTarget, Tooltip},
    },
    files::view::{PanelTab, TREE, panel_list_area},
    popup::view::{Dialog, OpenMenu},
    vcs::view::STATUS_DELAY,
};

const TAB: AreaKey = panel_list_area(ComponentId::Changes);
const OUTPUT: AreaKey = AreaKey {
    component: ComponentId::Status,
    area: AreaId::Output,
};
const MODAL: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};
const MENU: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Menu,
};

const FILES: &[(&str, &str)] = &[
    ("a.txt", "один\nдва\nтри\n"),
    ("b.txt", "б\n"),
    ("src/c.txt", "в\n"),
];

/// Короткий `git status`: что в индексе и что в рабочей копии.
fn status(h: &Harness) -> Vec<String> {
    let output = git_output(h, &["status", "--short", "-uall"]);

    output.lines().map(str::to_owned).collect()
}

/// Открывает вкладку с клавишами у списка.
fn open_list(h: &mut Harness) {
    refresh(h);
    press(h, "Ctrl+K");
    press(h, "Esc");
}

fn click(h: &mut Harness, area: &AreaKey, label: &str) {
    h.click_label(area, label);
    h.settle();
}

/// Ставит указатель на кнопку строки с файлом или группой `label` и возвращает её точку.
fn hover_button(h: &mut Harness, label: &str) -> Point {
    let row = h.label(&TAB, label);
    let place = place_of(&h.exec, &TAB).unwrap();
    let right = place.x + place.width;
    for step in 1..place.width as i32 {
        let at = Point {
            x: right - f64::from(step),
            y: row.y,
        };
        h.exec.move_pointer(at);
        let target = h.see::<PointerTarget>(&()).unwrap();
        if let Some((_, HitSpot::Changes(ChangesSpot::RowButton(_)))) = target.hovered {
            return at;
        }
    }
    panic!("у строки {label} нет кнопки");
}

fn message(h: &Harness) -> String {
    words(h, &TAB).join("\n")
}

fn last_subject(h: &Harness) -> String {
    git_output(h, &["log", "-1", "--format=%s"])
}

fn set_hook(h: &Harness, name: &str, script: &str) {
    write_program(&h.path(".git/hooks").join(name), script);
}

#[test]
fn groups_repeat_the_status_of_git() {
    both_repo(FILES, |h| {
        h.resize(800.0, 700.0);
        std::fs::write(h.path("a.txt"), "один\n2\nтри\nчетыре\n").unwrap();
        std::fs::remove_file(h.path("b.txt")).unwrap();
        std::fs::create_dir(h.path("новое")).unwrap();
        std::fs::write(h.path("новое/x.txt"), "1\n2\n").unwrap();
        std::fs::write(h.path("src/c.txt"), "г\n").unwrap();
        git(h, &["add", "src/c.txt"]);
        refresh(h);
        press(h, "Ctrl+K");
        let texts = words(h, &TAB);
        let expected = [
            t(UiText::GroupStaged),
            "c.txt",
            "src",
            t(UiText::GroupModified),
            "a.txt",
            "b.txt",
            t(UiText::GroupUntracked),
            "x.txt",
            "новое",
        ];
        for text in expected {
            assert!(texts.iter().any(|it| it == text), "{text}: {texts:?}");
        }
        for totals in ["+2", "-1", "M", "D", "U"] {
            assert!(texts.iter().any(|it| it == totals), "{totals}: {texts:?}");
        }
        assert!(texts.contains(&Phrase::CommitFiles(1).to_string()));
    });
}

#[test]
fn space_moves_a_file_to_the_index_and_back() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("a.txt"), "1\n").unwrap();
        std::fs::write(h.path("b.txt"), "2\n").unwrap();
        open_list(h);
        press(h, "Space");
        assert_eq!(status(h), ["M  a.txt", " M b.txt"]);
        // Выбран сосед из той же группы: пробелом добавляют файлы подряд.
        press(h, "Space");
        assert_eq!(status(h), ["M  a.txt", "M  b.txt"]);
        press(h, "Home");
        press(h, "Space");
        assert_eq!(status(h), [" M a.txt", "M  b.txt"]);
    });
}

#[test]
fn buttons_of_a_row_and_of_a_group_name_themselves() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("a.txt"), "1\n").unwrap();
        std::fs::remove_file(h.path("b.txt")).unwrap();
        std::fs::write(h.path("новый.txt"), "2\n").unwrap();
        open_list(h);
        let tooltip = |h: &Harness| format!("{:?}", h.see::<Tooltip>(&()));
        let button = hover_button(h, t(UiText::GroupModified));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        assert!(tooltip(h).contains(t(UiText::StageAll)), "{}", tooltip(h));
        h.click_at(button, Button::Left);
        h.settle();
        assert_eq!(
            status(h),
            [
                "M  a.txt",
                "D  b.txt",
                "?? \"\\320\\275\\320\\276\\320\\262\\321\\213\\320\\271.txt\""
            ]
        );
        let button = hover_button(h, "новый.txt");
        assert!(tooltip(h).contains(t(UiText::StageOne)), "{}", tooltip(h));
        h.click_at(button, Button::Left);
        h.settle();
        assert_eq!(status(h).len(), 3);
        assert!(status(h)[2].starts_with("A "), "{:?}", status(h));
        let button = hover_button(h, t(UiText::GroupStaged));
        assert!(tooltip(h).contains(t(UiText::UnstageAll)), "{}", tooltip(h));
        h.click_at(button, Button::Left);
        h.settle();
        assert_eq!(status(h)[..2], [" M a.txt", " D b.txt"]);
    });
}

/// У переименованного файла в индексе два имени: из него уходят оба.
#[test]
fn renamed_file_leaves_the_index_with_both_names() {
    both_repo(FILES, |h| {
        git(h, &["mv", "a.txt", "д.txt"]);
        open_list(h);
        press(h, "Space");
        let status = status(h);
        assert_eq!(status[0], " D a.txt");
        assert!(status[1].starts_with("??"), "{status:?}");
    });
}

/// Файл, добавленный из терминала не целиком, стоит в обеих группах с пометкой.
#[test]
fn partly_staged_file_is_marked_in_both_groups() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("a.txt"), "1\nдва\nтри\n").unwrap();
        git(h, &["add", "a.txt"]);
        std::fs::write(h.path("a.txt"), "1\nдва\n3\n").unwrap();
        open_list(h);
        let texts = words(h, &TAB);
        let count = |text: &str| texts.iter().filter(|it| *it == text).count();
        assert_eq!((count("a.txt"), count(t(UiText::PartlyStaged))), (2, 2));
        let segment = h.see::<PanelTab>(&ComponentId::Changes).unwrap();
        assert_eq!(segment[0].count, 1, "файл один");
    });
}

#[test]
fn list_follows_the_repository_by_itself() {
    both_repo(FILES, |h| {
        press(h, "Ctrl+K");
        assert!(!words(h, &TAB).contains(&"a.txt".into()));
        std::fs::write(h.path("a.txt"), "1\n").unwrap();
        git(h, &["add", "a.txt"]);
        h.watched(&[".git/index"]);
        h.settle();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        assert!(words(h, &TAB).contains(&"a.txt".into()));
    });
}

#[test]
fn commit_takes_only_the_index_and_clears_the_message() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("a.txt"), "1\n").unwrap();
        std::fs::write(h.path("b.txt"), "2\n").unwrap();
        git(h, &["add", "a.txt"]);
        refresh(h);
        press(h, "Ctrl+K");
        h.type_in("Тема");
        h.key("Enter");
        h.key("Enter");
        h.type_in("подробности");
        press(h, "Ctrl+Enter");
        assert_eq!(
            git_output(h, &["log", "-1", "--format=%B"]),
            "Тема\n\nподробности"
        );
        assert_eq!(status(h), [" M b.txt"]);
        let done = Phrase::Committed("Тема".into()).to_string();
        assert_eq!(h.notice(), Some((&*done, Tone::Done)));
        assert!(!message(h).contains("подробности"));
        // В индексе пусто: второй раз коммитить нечего.
        h.type_in("ещё");
        press(h, "Ctrl+Enter");
        assert_eq!(h.notice(), Some((t(UiText::NothingStaged), Tone::Plain)));
        assert_eq!(last_subject(h), "Тема");
    });
}

#[test]
fn commit_needs_a_message() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("a.txt"), "1\n").unwrap();
        git(h, &["add", "a.txt"]);
        refresh(h);
        press(h, "Ctrl+K");
        press(h, "Ctrl+Enter");
        assert_eq!(h.notice(), Some((t(UiText::NoCommitMessage), Tone::Plain)));
        assert_eq!(last_subject(h), "начало");
    });
}

#[test]
fn refused_hook_shows_its_output_and_can_be_skipped_once() {
    both_repo(FILES, |h| {
        set_hook(h, "pre-commit", "echo строка 33: ошибка; exit 1");
        std::fs::write(h.path("a.txt"), "1\n").unwrap();
        git(h, &["add", "a.txt"]);
        refresh(h);
        press(h, "Ctrl+K");
        h.type_in("правка");
        press(h, "Ctrl+Enter");
        let texts = words(h, &OUTPUT);
        assert!(texts.contains(&t(UiText::CommitRefusedByHook).to_owned()));
        assert!(texts.contains(&"строка 33: ошибка".to_owned()), "{texts:?}");
        assert_eq!(last_subject(h), "начало");
        assert!(message(h).contains("правка"), "сообщение на месте");
        click(h, &OUTPUT, t(UiText::RepeatCommit));
        assert_eq!(last_subject(h), "начало", "хук отказывает снова");
        click(h, &OUTPUT, t(UiText::CommitWithoutHooks));
        assert_eq!(last_subject(h), "правка");
        assert!(!h.is_visible(&OUTPUT));
        // Хуки выключались только на один раз.
        std::fs::write(h.path("a.txt"), "2\n").unwrap();
        git(h, &["add", "a.txt"]);
        refresh(h);
        h.type_in("вторая");
        press(h, "Ctrl+Enter");
        assert!(h.is_visible(&OUTPUT));
    });
}

#[test]
fn key_of_the_task_starts_the_message() {
    both_repo(FILES, |h| {
        git(h, &["checkout", "-q", "-b", "feature/DP-5820"]);
        std::fs::write(h.path("a.txt"), "1\n").unwrap();
        git(h, &["add", "a.txt"]);
        refresh(h);
        press(h, "Ctrl+K");
        assert!(message(h).contains("DP-5820: "), "{}", message(h));
        press(h, "Ctrl+Enter");
        assert_eq!(h.notice(), Some((t(UiText::NoCommitMessage), Tone::Plain)));
        h.type_in("отзыв токенов");
        // Набранное сообщение смена ветки не трогает.
        git(h, &["checkout", "-q", "-b", "feature/DP-1"]);
        refresh(h);
        press(h, "Ctrl+Enter");
        assert_eq!(last_subject(h), "DP-5820: отзыв токенов");
        assert!(message(h).contains("DP-1: "), "{}", message(h));
    });
}

#[test]
fn past_messages_are_walked_and_the_draft_returns() {
    both_repo(FILES, |h| {
        git(h, &["commit", "-q", "--allow-empty", "-m", "второй"]);
        press(h, "Ctrl+K");
        h.type_in("черновик");
        press(h, "Alt+Up");
        assert!(message(h).contains("второй"));
        press(h, "Alt+Up");
        assert!(message(h).contains("начало"));
        press(h, "Alt+Up");
        assert!(message(h).contains("начало"), "старше нет");
        press(h, "Alt+Down");
        press(h, "Alt+Down");
        assert!(message(h).contains("черновик"), "{}", message(h));
    });
}

/// Паника, пока листают прошлые сообщения, отложенного черновика не теряет.
#[test]
fn draft_survives_a_panic_among_the_past_messages() {
    both_repo(FILES, |h| {
        press(h, "Ctrl+K");
        h.type_in("черновик");
        press(h, "Alt+Up");
        assert!(!message(h).contains("черновик"));
        h.panic_at(ComponentId::Changes, ComponentCall::Input, 0);
        press(h, "Alt+Up");
        h.assert_panicked();
        press(h, "Alt+Down");
        press(h, "Alt+Down");
        assert!(message(h).contains("черновик"), "{}", message(h));
    });
}

pub(super) fn choose_in_commit_menu(h: &mut Harness, label: &str) {
    let commit = h.label(&TAB, &Phrase::CommitFiles(staged(h)).to_string());
    let place = place_of(&h.exec, &TAB).unwrap();
    let arrow = Point {
        x: place.x + place.width - 20.0,
        y: commit.y,
    };
    h.click_at(arrow, Button::Left);
    h.settle();
    click(h, &MENU, label);
}

fn staged(h: &Harness) -> usize {
    let output = git_output(h, &["diff", "--cached", "--name-only"]);

    output.lines().count()
}

#[test]
fn last_commit_is_amended_and_undone_from_the_menu() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("a.txt"), "1\n").unwrap();
        git(h, &["commit", "-q", "-am", "вторая"]);
        std::fs::write(h.path("b.txt"), "2\n").unwrap();
        git(h, &["add", "b.txt"]);
        refresh(h);
        press(h, "Ctrl+K");
        choose_in_commit_menu(h, KeyAction::GitAmend.name());
        assert_eq!(last_subject(h), "вторая", "без набранного остаётся прежнее");
        assert_eq!(
            git_output(h, &["show", "--format=", "--name-only"]),
            "a.txt\nb.txt"
        );
        choose_in_commit_menu(h, KeyAction::GitUndoCommit.name());
        assert_eq!(last_subject(h), "начало");
        assert_eq!(status(h), ["M  a.txt", "M  b.txt"], "правки остались");
        assert!(message(h).contains("вторая"), "сообщение вернулось в поле");
    });
}

#[test]
fn pushed_commit_is_amended_only_after_a_warning_and_never_undone() {
    both_repo(FILES, |h| {
        git(h, &["init", "-q", "--bare", ".git/server"]);
        let server = h.path(".git/server").display().to_string();
        git(h, &["remote", "add", "origin", &server]);
        git(h, &["push", "-q", "-u", "origin", "trunk"]);
        press(h, "Ctrl+K");
        choose_in_commit_menu(h, KeyAction::GitUndoCommit.name());
        assert_eq!(
            h.notice(),
            Some((t(UiText::CommitAlreadyPushed), Tone::Plain))
        );
        h.type_in("иначе");
        choose_in_commit_menu(h, KeyAction::GitAmend.name());
        assert_eq!(h.title().as_deref(), Some(t(UiText::AmendTitle)));
        press(h, "Esc");
        assert_eq!(last_subject(h), "начало");
        choose_in_commit_menu(h, KeyAction::GitAmend.name());
        click(h, &MODAL, t(UiText::AmendButton));
        assert_eq!(last_subject(h), "иначе");
    });
}

#[test]
fn commit_and_push_opens_the_push_window() {
    both_repo(FILES, |h| {
        git(h, &["init", "-q", "--bare", ".git/server"]);
        let server = h.path(".git/server").display().to_string();
        git(h, &["remote", "add", "origin", &server]);
        std::fs::write(h.path("a.txt"), "1\n").unwrap();
        git(h, &["add", "a.txt"]);
        refresh(h);
        press(h, "Ctrl+K");
        h.type_in("правка");
        choose_in_commit_menu(h, KeyAction::GitCommitAndPush.name());
        assert_eq!(last_subject(h), "правка");
        let dialog = h.see::<Dialog>(&AreaId::Modal).unwrap();
        assert_eq!(dialog.title, t(UiText::PushTitle));
    });
}

#[test]
fn file_is_reverted_only_after_consent() {
    both_repo(FILES, |h| {
        h.open("a.txt", false);
        std::fs::write(h.path("a.txt"), "1\n").unwrap();
        git(h, &["add", "a.txt"]);
        std::fs::write(h.path("новый.txt"), "2\n").unwrap();
        open_list(h);
        let row = h.label(&TAB, "a.txt");
        h.click_at(row, Button::Right);
        h.settle();
        assert!(h.see::<OpenMenu>(&()).is_some());
        let revert = pepe_ui::keys::KeyAction::GitRevertFile.name();
        click(h, &MENU, revert);
        press(h, "Esc");
        assert_eq!(h.on_disk("a.txt"), "1\n");
        h.click_at(row, Button::Right);
        click(h, &MENU, revert);
        click(h, &MODAL, t(UiText::RevertFileButton));
        assert_eq!(h.on_disk("a.txt"), FILES[0].1);
        assert_eq!(h.text("a.txt"), FILES[0].1);
        // Новый файл уходит в корзину: его можно вернуть.
        let row = h.label(&TAB, "новый.txt");
        h.click_at(row, Button::Right);
        h.settle();
        click(h, &MENU, revert);
        click(h, &MODAL, t(UiText::RevertFileButton));
        assert!(!h.path("новый.txt").exists());
        assert!(status(h).is_empty());
    });
}

#[test]
fn unsaved_file_is_not_staged() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("a.txt"), "1\n").unwrap();
        refresh(h);
        h.open("a.txt", false);
        h.type_in("правка ");
        press(h, "Ctrl+K");
        press(h, "Esc");
        press(h, "Space");
        assert_eq!(status(h), [" M a.txt"]);
        assert!(h.notice().is_some_and(|(text, _)| text.contains("Ctrl+S")));
    });
}

/// Сообщение переживает закрытие вкладки, а сегмент "Файлы" возвращает дерево.
#[test]
fn message_survives_closing_the_tab() {
    both_repo(FILES, |h| {
        press(h, "Ctrl+K");
        h.type_in("черновик");
        press(h, "Ctrl+K");
        assert!(h.is_visible(&TREE) && !h.is_visible(&TAB));
        press(h, "Ctrl+K");
        assert!(message(h).contains("черновик"));
        click(h, &crate::files::view::PANEL, t(UiText::Files));
        assert!(h.is_visible(&TREE));
        click(h, &crate::files::view::PANEL, t(UiText::Changes));
        assert!(h.is_visible(&TAB));
    });
}

/// Вкладка не закрывается, когда открывают окошко веток или поиск файла.
#[test]
fn tab_stays_under_other_windows() {
    both_repo(FILES, |h| {
        press(h, "Ctrl+K");
        for (component, keys) in [
            (ComponentId::Vcs, "Ctrl+Shift+G"),
            (ComponentId::Search, "Ctrl+Shift+N"),
        ] {
            press(h, keys);
            assert_eq!(h.focus().component, component, "{keys}");
            press(h, "Esc");
            assert!(h.is_visible(&TAB), "{keys}");
        }
    });
}

/// Набирает сообщение коммита из пяти строк.
fn type_five_rows(h: &mut Harness) {
    for line in ["первая", "вторая", "третья", "четвёртая", "пятая"]
    {
        h.type_in(line);
        h.key("Enter");
    }
}

/// Длинное сообщение прокручивается за курсором, стрелки ходят по рядам, щелчок ставит курсор.
#[test]
fn message_field_edits_many_rows() {
    both_repo(FILES, |h| {
        press(h, "Ctrl+K");
        type_five_rows(h);
        let texts = message(h);
        assert!(
            !texts.contains("первая") && texts.contains("пятая"),
            "{texts}"
        );
        for _ in 0..5 {
            h.key("Up");
        }
        h.key("End");
        h.type_in("!");
        assert!(message(h).contains("первая!"));
        let at = h.label(&TAB, "вторая");
        h.click_at(at, Button::Left);
        h.key("Home");
        h.type_in("+");
        assert!(message(h).contains("+вторая"), "{}", message(h));
        h.copy_from_outside("один\nдва");
        h.key("Ctrl+V");
        h.settle();
        assert!(message(h).contains("+один\nдвавторая"), "{}", message(h));
    });
}

/// Пробел на краю вставленного остаётся, а перевод строки в конце скопированной строки - нет.
#[test]
fn pasted_words_keep_their_spaces() {
    both_repo(FILES, |h| {
        press(h, "Ctrl+K");
        h.type_in("вторая");
        h.key("Home");
        h.copy_from_outside("первая \n");
        press(h, "Ctrl+V");
        assert!(message(h).contains("первая вторая"), "{}", message(h));
    });
}

/// Правый щелчок по кнопке, которая появилась под указателем, открывает меню файла.
#[test]
fn menu_opens_over_the_button_of_a_row() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("a.txt"), "правка\n").unwrap();
        refresh(h);
        open_list(h);
        let at = hover_button(h, "a.txt");
        h.click_at(at, Button::Right);
        h.settle();
        assert!(h.popup(AreaId::Menu));
        h.label(&MENU, KeyAction::GitRevertFile.name());
    });
}

/// Набираемое через способ ввода видно, где бы ни стоял курсор: и длинное, и со спрятанным
/// курсором.
#[test]
fn composed_text_of_a_long_message_stays_in_view() {
    let long_text = format!("{}конец", "слово ".repeat(40));
    for text in ["набор", &long_text] {
        // У каждого случая своё окно: поле не прокручено прежним.
        for is_caret_hidden in [false, true] {
            both_repo(FILES, |h| {
                press(h, "Ctrl+K");
                for line in ["первая", "вторая", "третья", "четвёртая"] {
                    h.type_in(line);
                    h.key("Enter");
                }
                let preedit = Preedit {
                    text: text.into(),
                    caret: (!is_caret_hidden).then(|| text.chars().count()),
                };
                h.exec.compose(TextInput::Preedit(preedit));
                let last_word = text.rsplit(' ').next().unwrap();
                assert!(
                    message(h).contains(last_word),
                    "{is_caret_hidden}: {}",
                    message(h)
                );
            });
        }
    }
}

/// Тачпад шлёт движение долями ряда: они накапливаются, и сообщение прокручивается.
#[test]
fn message_field_is_scrolled_by_the_touchpad() {
    both_repo(FILES, |h| {
        press(h, "Ctrl+K");
        type_five_rows(h);
        assert!(!message(h).contains("первая"), "{}", message(h));
        let at = h.label(&TAB, "пятая");
        for _ in 0..100 {
            h.touch(at, Some((0.0, 2.0)));
        }
        h.touch(at, None);
        assert!(message(h).contains("первая"), "{}", message(h));
    });
}

#[test]
fn folder_without_a_repository_has_no_tab() {
    super::harness::in_both_orders(FILES, |h| {
        for keys in ["Ctrl+K", "Ctrl+Shift+K"] {
            press(h, keys);
            assert!(!h.is_visible(&TAB));
            assert_eq!(
                h.notice(),
                Some((t(UiText::NoRepository), Tone::Plain)),
                "{keys}"
            );
            h.key("Right");
        }
    });
}

/// Поверх вкладки открыли чужой список: Ctrl+K возвращает её.
#[test]
fn covered_tab_is_shown_again() {
    both_repo(&[("a.txt", "а\n")], |h| {
        press(h, "Ctrl+K");
        h.exec
            .send(super::probes::ObserverProbeMsg::ShowFileList(vec![
                "a.txt".into(),
            ]));
        h.settle();
        assert!(!h.is_visible(&TAB));
        press(h, "Ctrl+K");
        assert!(h.is_visible(&TAB));
    });
}

/// Колесо над шапкой панели прокручивает и вкладку изменений.
#[test]
fn the_wheel_over_the_panel_head_scrolls_the_changes() {
    let names: Vec<String> = (0..60).map(|number| format!("f{number:02}.txt")).collect();
    both_repo(&[("a.txt", "а\n")], |h| {
        for name in &names {
            h.rewrite(name, "новый\n");
        }
        refresh(h);
        press(h, "Ctrl+K");
        let first_row = |h: &Harness| {
            let texts = words(h, &TAB).into_iter();

            texts.filter(|text| names.contains(text)).min()
        };
        let initial_row = first_row(h);
        assert!(initial_row.is_some(), "{:?}", words(h, &TAB));
        let panel = place_of(&h.exec, &crate::files::view::PANEL).unwrap();
        let head = Point {
            x: panel.x + 100.0,
            y: panel.y + 5.0,
        };
        h.wheel(head, 5.0);
        h.wait(1000);
        assert!(first_row(h) > initial_row, "{:?}", first_row(h));
    });
}

/// Пока коммит идёт, кнопка выглядит отключённой.
#[test]
fn commit_button_is_off_while_the_commit_goes() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("a.txt"), "1\n").unwrap();
        git(h, &["add", "a.txt"]);
        refresh(h);
        press(h, "Ctrl+K");
        let label = Phrase::CommitFiles(1).to_string();
        let color = |h: &Harness| {
            let list = h.exec.drawn(&TAB).next().unwrap();
            let texts = list.texts();

            texts.iter().find(|it| it.text == label).unwrap().color
        };
        let disabled = h.exec.views().style().theme.disabled;
        h.type_in("Тема");
        assert_ne!(color(h), disabled);
        h.key("Ctrl+Enter");
        assert_eq!(color(h), disabled);
        h.settle();
        assert_eq!(last_subject(h), "Тема");
    });
}

/// `git add -N` только обещает файл: в последнем коммите его нет, и откат убирает его целиком.
#[test]
fn intended_file_is_reverted_as_a_new_one() {
    both_repo(FILES, |h| {
        std::fs::write(h.path("новый.txt"), "2\n").unwrap();
        git(h, &["add", "-N", "новый.txt"]);
        open_list(h);
        let row = h.label(&TAB, "новый.txt");
        h.click_at(row, Button::Right);
        h.settle();
        click(h, &MENU, pepe_ui::keys::KeyAction::GitRevertFile.name());
        assert!(h.is_visible(&MODAL));
        let question = h.see::<Dialog>(&AreaId::Modal).unwrap();
        assert_eq!(question.text, t(UiText::RevertNewFileNote));
        click(h, &MODAL, t(UiText::RevertFileButton));
        assert!(!h.path("новый.txt").exists());
        assert!(status(h).is_empty());
    });
}

/// Правки не записаны в файле, до которого список не дошёл: в индекс не попадает ничего.
#[test]
fn unsaved_file_beyond_the_list_stops_the_staging() {
    let count = crate::changes::view::MAX_UNTRACKED + 50;
    both_repo(FILES, |h| {
        std::fs::create_dir(h.path("много")).unwrap();
        for number in 0..count {
            std::fs::write(h.path(&format!("много/{number:05}")), "").unwrap();
        }
        let hidden = format!("много/{:05}", count - 1);
        h.open(&hidden, false);
        h.type_in("правка");
        open_list(h);
        assert!(!words(h, &TAB).contains(&hidden));
        let button = hover_button(h, t(UiText::GroupUntrackedCut));
        h.click_at(button, Button::Left);
        h.settle();
        assert_eq!(staged(h), 0);
        let save = h.exec.views().style().keys.get(KeyAction::FileSave);
        let refusal = Phrase::SaveBeforeBranch(save.into()).to_string();
        assert_eq!(h.notice().map(|(text, _)| text), Some(&*refusal));
        h.open(&hidden, false);
        press(h, "Ctrl+S");
        open_list(h);
        let button = hover_button(h, t(UiText::GroupUntrackedCut));
        h.click_at(button, Button::Left);
        h.settle();
        assert_eq!(staged(h), count);
    });
}

/// Новых файлов больше, чем перечисляет список: кнопка группы добавляет все.
#[test]
fn group_button_stages_the_files_beyond_the_list() {
    let count = crate::changes::view::MAX_UNTRACKED + 50;
    both_repo(FILES, |h| {
        std::fs::create_dir(h.path("много")).unwrap();
        for number in 0..count {
            std::fs::write(h.path(&format!("много/{number}")), "").unwrap();
        }
        open_list(h);
        assert!(words(h, &TAB).contains(&t(UiText::GroupUntrackedCut).to_owned()));
        let button = hover_button(h, t(UiText::GroupUntrackedCut));
        h.click_at(button, Button::Left);
        h.settle();
        assert_eq!(staged(h), count);
    });
}
