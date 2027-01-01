//! Сценарии поиска: в тексте, файла по имени, по проекту, а также замена в тексте и по проекту.

use std::time::Duration;

use pepe_core::TextPosition;
use pepe_lib::{
    infra::panics::internal_error,
    search::project_search::{CONTEXT_CHARS, MAX_LINES, MAX_SEARCHED_FILE_SIZE},
};
use pepe_ui::{
    draw::{
        Item,
        parts::{FinderSpot, Tone},
    },
    text::{Phrase, UiText, Wording, t},
};

use super::{
    harness::{self, Harness, in_both_orders},
    panics::panic_at_every_point_in,
};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon, DOUBLE_CLICK_TIME, HitSpot, KeyAction, TooltipText},
        place_of,
        view::{AreaId, AreaKey, Point, PointerTarget, Rect, Tooltip},
    },
    panes::view::search_preview_text,
    panes::view::{ShownFiles, text_area},
    popup::view::Dialog,
    search::view::{INPUT_LINE, SearchKind, TYPING_DELAY},
    texts::{
        msg::TextsMsg,
        view::{Caret, Decorations, Text, Viewport},
    },
};

const MODAL: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};

const TEXT_FILES: &[(&str, &str)] = &[("a.txt", "x foo\nFoo foobar\n\nfoo\n"), ("b.txt", "beta\n")];

/// Границы главного выделения. Когда выделения нет, обе равны месту курсора.
fn selection_range(h: &Harness, name: &str) -> ((usize, usize), (usize, usize)) {
    let caret = h.see::<Caret>(&h.path(name)).unwrap();
    let line_column = |line_column: TextPosition| (line_column.line, line_column.column);
    let (start, end) = caret.selection.unwrap_or((caret.position, caret.position));

    (line_column(start), line_column(end))
}

/// Подсвеченные вхождения: строка, начало и конец.
pub(super) fn highlighted_matches(h: &Harness, name: &str) -> Vec<(usize, usize, usize)> {
    let decorations = h.see::<Decorations>(&(ComponentId::Search, h.path(name)));

    decorations.map_or(Vec::new(), |decorations| {
        decorations.search_matches.to_vec()
    })
}

/// Тексты, нарисованные в строке или окошке поиска.
pub(super) fn panel_texts(h: &Harness) -> Vec<String> {
    let draw_list = h.exec.drawn(&INPUT_LINE).next();
    let texts = draw_list.map(|list| list.texts().into_iter().map(|it| it.text.to_owned()));

    texts.map_or(Vec::new(), Iterator::collect)
}

/// Видна ли в окошке надпись `text`: длинная стоит в нескольких строках.
pub(super) fn shows_text(h: &Harness, text: &str) -> bool {
    panel_texts(h).join(" ").contains(text)
}

fn is_searching(h: &Harness) -> bool {
    h.query_works().contains(&UiText::WorkSearching)
}

fn preview_file_name(h: &Harness) -> Option<String> {
    let path = search_preview_text(&h.exec.views())?;

    Some(path.file_name()?.to_string_lossy().into_owned())
}

fn find(h: &mut Harness, text: &str) {
    h.key("Ctrl+F");
    h.type_in(text);
    h.work();
}

/// Наводит указатель на части окошка поиска по порядку и возвращает точку кнопки с подсказкой
/// `name`.
pub(super) fn button_point(h: &mut Harness, name: &str) -> Point {
    let panel_place = place_of(&h.exec, &INPUT_LINE).unwrap();
    let mut y = panel_place.y + 8.0;
    while y < panel_place.y + panel_place.height {
        let mut x = panel_place.x;
        while x < panel_place.x + panel_place.width {
            let point = Point { x, y };
            h.exec.move_pointer(point);
            let tooltip = h.see::<Tooltip>(&()).cloned().flatten();
            if tooltip.is_some_and(
                |tooltip| matches!(tooltip.text, TooltipText::Button { name: button_name, .. } if button_name == name),
            ) {
                return point;
            }
            x += 6.0;
        }
        y += 10.0;
    }

    panic!("кнопки {name} нет")
}

// В тексте.

#[test]
fn typed_selects_the_nearest_and_steps_go_in_a_circle() {
    in_both_orders(TEXT_FILES, |h| {
        h.open("a.txt", false);
        h.click(&h.text_area("a.txt"), 1, 4);
        find(h, "foo");
        assert_eq!(
            highlighted_matches(h, "a.txt"),
            [(0, 2, 5), (1, 0, 3), (1, 4, 7), (3, 0, 3)]
        );
        assert_eq!(
            selection_range(h, "a.txt"),
            ((1, 4), (1, 7)),
            "ближайшее от курсора"
        );
        assert!(shows_text(h, "3 из 4"), "{:?}", panel_texts(h));
        h.key("Enter");
        assert_eq!(selection_range(h, "a.txt").0, (3, 0));
        h.key("Down");
        assert_eq!(selection_range(h, "a.txt").0, (0, 2), "по кругу");
        for (key, expected_start) in [
            ("Shift+Enter", (3, 0)),
            ("Up", (1, 4)),
            ("Shift+F3", (1, 0)),
            ("F3", (1, 4)),
        ] {
            h.key(key);
            assert_eq!(selection_range(h, "a.txt").0, expected_start, "{key}");
        }
        assert_eq!(h.focus(), INPUT_LINE);
        h.click(&h.text_area("a.txt"), 2, 0);
        assert!(shows_text(h, "4"), "не выделено ни одно");
        h.key("Esc");
        assert_eq!(highlighted_matches(h, "a.txt"), []);
    });
}

#[test]
fn answer_to_the_former_search_is_not_shown() {
    in_both_orders(TEXT_FILES, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+F");
        h.key("x");
        assert!(is_searching(h));
        let former_works = h.run_works();
        h.key("Backspace");
        assert!(!is_searching(h), "искать нечего");
        h.type_in("foob");
        h.finish(former_works);
        assert_eq!(
            (
                highlighted_matches(h, "a.txt"),
                selection_range(h, "a.txt").0
            ),
            (vec![], (0, 0))
        );
        assert!(is_searching(h));
        h.work();
        assert_eq!(highlighted_matches(h, "a.txt"), [(1, 4, 8)]);
        assert!(!is_searching(h));
        h.key("a");
        let late_works = h.run_works();
        h.key("Esc");
        assert!(!is_searching(h), "закрыта - не ищет");
        h.finish(late_works);
        assert_eq!(
            (
                highlighted_matches(h, "a.txt"),
                selection_range(h, "a.txt").0
            ),
            (vec![], (1, 4))
        );
    });
}

#[test]
fn selected_word_is_searched_and_the_former_text_stays_without_it() {
    in_both_orders(TEXT_FILES, |h| {
        h.open("a.txt", false);
        let word_point = h.at(&h.text_area("a.txt"), 1, 5);
        h.click_times(word_point, Button::Left, 2);
        h.key("Ctrl+F");
        h.work();
        assert_eq!(h.prompt().unwrap().text, "foobar");
        h.focus_text_below("a.txt");
        h.key("Ctrl+R");
        let prompt = h.prompt().unwrap();
        assert_eq!(
            (&*prompt.text, prompt.replacement.as_deref()),
            ("foobar", Some(""))
        );
        assert!(prompt.replace_focused, "клавиши - пустому полю замены");
        h.type_in("bar");
        h.key("Tab");
        assert!(!h.prompt().unwrap().replace_focused);
        for key in ["Ctrl+R", "Ctrl+F"] {
            h.focus_text_below("a.txt");
            h.key(key);
            let prompt = h.prompt().unwrap();
            assert_eq!(
                (&*prompt.text, prompt.replacement.as_deref()),
                ("foobar", Some("bar")),
                "{key}"
            );
            assert!(!prompt.replace_focused, "{key}");
        }
        h.key("Ctrl+R");
        assert_eq!(
            h.prompt().unwrap().replacement,
            None,
            "из поля - закрывает поле замены"
        );
        h.key("Esc");
        // Выделение в две строки в поиск не попадает.
        h.click(&h.text_area("a.txt"), 0, 0);
        h.key("Shift+Down");
        h.key("Ctrl+F");
        assert_eq!(h.prompt().unwrap().text, "");
    });
}

#[test]
fn switches_are_one_for_all_searches_and_a_bad_pattern_is_reported() {
    in_both_orders(TEXT_FILES, |h| {
        h.open("a.txt", false);
        find(h, "foo");
        h.key("Alt+C");
        h.work();
        assert_eq!(
            highlighted_matches(h, "a.txt"),
            [(0, 2, 5), (1, 4, 7), (3, 0, 3)]
        );
        h.key("Alt+W");
        h.work();
        assert_eq!(highlighted_matches(h, "a.txt"), [(0, 2, 5), (3, 0, 3)]);
        h.key("Alt+R");
        h.key("(");
        h.work();
        assert_eq!(highlighted_matches(h, "a.txt"), []);
        let pattern_error = h.prompt().unwrap().pattern_error.clone().unwrap();
        assert!(
            shows_text(h, &pattern_error),
            "{pattern_error} {:?}",
            panel_texts(h)
        );
        h.key("F3");
        h.key("Ctrl+Shift+F");
        assert_eq!(h.prompt().unwrap().switches, [true, true, true]);
        h.key("Alt+W");
        h.key("Esc");
        h.key("Ctrl+F");
        assert_eq!(h.prompt().unwrap().switches, [true, false, true]);
        let switch_point = button_point(h, KeyAction::FindRegex.name());
        h.click_at(switch_point, Button::Left);
        assert_eq!(h.prompt().unwrap().switches, [true, false, false]);
    });
}

#[test]
fn edit_of_the_text_searches_again_and_leaves_the_selection() {
    in_both_orders(TEXT_FILES, |h| {
        h.open("a.txt", false);
        find(h, "foo");
        h.focus_text_below("a.txt");
        h.type_in("foo");
        h.work();
        assert_eq!(highlighted_matches(h, "a.txt").len(), 5);
        assert_eq!(selection_range(h, "a.txt"), ((0, 3), (0, 3)));
        h.change_on_disk("b.txt", "foo\n");
        assert_eq!(highlighted_matches(h, "a.txt").len(), 5);
        // Показан другой файл, а искали в прежнем: строка поиска закрыта.
        h.open("b.txt", false);
        assert!(h.prompt().is_none());
    });
}

#[test]
fn replace_swaps_the_selected_and_goes_to_the_next() {
    in_both_orders(TEXT_FILES, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+R");
        h.key("Tab");
        h.type_in("foo");
        h.work();
        h.key("Tab");
        h.type_in("bar");
        h.key("Enter");
        assert_eq!(h.text("a.txt"), "x bar\nFoo foobar\n\nfoo\n");
        // После правки найденное устарело: пока текст не найден заново, замена не работает.
        h.key("Enter");
        assert_eq!(h.text("a.txt"), "x bar\nFoo foobar\n\nfoo\n");
        h.work();
        assert_eq!(selection_range(h, "a.txt"), ((1, 0), (1, 3)));
        h.focus_text_below("a.txt");
        let replace_point = h.label(&INPUT_LINE, t(UiText::Replace));
        h.click_at(replace_point, Button::Left);
        assert_eq!(h.text("a.txt"), "x bar\nFoo foobar\n\nfoo\n", "не выделено");
        assert_eq!(selection_range(h, "a.txt"), ((1, 0), (1, 3)), "по кругу");
        h.click_at(replace_point, Button::Left);
        h.work();
        assert_eq!(h.text("a.txt"), "x bar\nbar foobar\n\nfoo\n");
        assert_eq!(h.focus(), h.text_area("a.txt"), "кнопка клавиш не берёт");
    });
}

#[test]
fn replace_all_is_one_undo_step_and_says_how_many() {
    in_both_orders(&[("a.txt", "a1 a2\nb\na3\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+R");
        h.type_in("<a$1>");
        h.key("Tab");
        h.key("Alt+R");
        h.type_in("a(\\d)");
        h.work();
        h.click_label(&INPUT_LINE, t(UiText::ReplaceAll));
        assert_eq!(h.text("a.txt"), "<a1> <a2>\nb\n<a3>\n");
        h.work();
        let expected_message = Phrase::Replaced { count: 3, files: 1 }.to_string();
        assert_eq!(h.notice(), Some((&*expected_message, Tone::Done)));
        assert_eq!(
            highlighted_matches(h, "a.txt").len(),
            3,
            "ищется и в заменённом"
        );
        h.focus_text_below("a.txt");
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.txt"), "a1 a2\nb\na3\n");
    });
}

/// Текст правили, и найденное устарело: замена всех ждёт нового поиска.
#[test]
fn replace_all_waits_for_the_search_of_the_edited_text() {
    in_both_orders(&[("a.txt", "foo\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+R");
        h.type_in("bar");
        h.key("Tab");
        h.type_in("foo");
        h.work();
        h.focus_text_below("a.txt");
        h.type_in("foo ");
        h.click_label(&INPUT_LINE, t(UiText::ReplaceAll));
        assert_eq!(h.text("a.txt"), "foo foo\n");
        h.work();
        h.click_label(&INPUT_LINE, t(UiText::ReplaceAll));
        assert_eq!(h.text("a.txt"), "bar bar\n");
    });
}

/// Пока о файле есть вопрос, текст не правится. Замена, которую текст не принял, не считается
/// сделанной.
#[test]
fn refused_replace_says_nothing_and_moves_nothing() {
    in_both_orders(TEXT_FILES, |h| {
        h.open("a.txt", false);
        h.key("y");
        h.key("Ctrl+R");
        h.key("Tab");
        h.type_in("foo");
        h.work();
        h.change_on_disk("a.txt", "чужое\n");
        assert_eq!(h.questions(), 1);
        let initial_state = (h.text("a.txt"), selection_range(h, "a.txt"));
        h.exec
            .send(crate::search::msg::SearchMsg::Step { back: false });
        h.exec
            .send(crate::search::msg::SearchMsg::Step { back: true });
        let replace_all_point = h.label(&INPUT_LINE, t(UiText::ReplaceAll));
        h.exec.press(replace_all_point, Button::Left);
        h.work();
        assert_eq!(
            (h.text("a.txt"), selection_range(h, "a.txt")),
            initial_state
        );
        assert_ne!(h.notice().map(|it| it.1), Some(Tone::Done));
    });
}

#[test]
fn alt_enter_puts_a_caret_on_every_match_and_closes_the_line() {
    in_both_orders(TEXT_FILES, |h| {
        h.open("a.txt", false);
        h.click(&h.text_area("a.txt"), 1, 4);
        find(h, "foo");
        h.key("Alt+Enter");
        assert!(h.prompt().is_none());
        let caret = h.see::<Caret>(&h.path("a.txt")).unwrap();
        assert_eq!((caret.carets.len(), caret.position.line), (4, 1));
        assert_eq!(selection_range(h, "a.txt").0, (1, 4), "главный - ближайший");
        h.key("z");
        assert_eq!(h.text("a.txt"), "x z\nz zbar\n\nz\n");
    });
}

#[test]
fn buttons_of_the_line_leave_the_keys_and_the_wheel_goes_to_the_text() {
    let long_text = "foo\n".repeat(200);
    in_both_orders(&[("a.txt", &long_text)], |h| {
        h.open("a.txt", false);
        find(h, "foo");
        let text_area = h.text_area("a.txt");
        h.click(&text_area, 2, 5);
        for (name, expected_line) in [
            (KeyAction::FindNext.name(), 3),
            (KeyAction::FindPrev.name(), 2),
            (KeyAction::FindPrev.name(), 1),
        ] {
            let arrow_point = button_point(h, name);
            assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
            h.click_at(arrow_point, Button::Left);
            assert_eq!(
                (selection_range(h, "a.txt").0.0, h.focus()),
                (expected_line, text_area.clone()),
                "{name}"
            );
        }
        let expand_point = button_point(h, t(UiText::ReplaceRow));
        h.click_at(expand_point, Button::Left);
        assert_eq!(h.prompt().unwrap().replacement.as_deref(), Some(""));
        h.wheel(expand_point, 1.0);
        h.advance_and_wake(Duration::from_secs(2));
        assert_eq!(h.see::<Viewport>(&h.path("a.txt")).unwrap().top, 3.0);
        // Нажатие в поле отдаёт ему фокус, а кнопка закрытия закрывает строку.
        h.click_label(&INPUT_LINE, "foo");
        assert_eq!(h.focus(), INPUT_LINE);
        h.type_in("!");
        h.work();
        let next_point = button_point(h, KeyAction::FindNext.name());
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default, "идти некуда");
        h.click_at(next_point, Button::Left);
        let close_point = button_point(h, t(UiText::CloseFind));
        h.click_at(close_point, Button::Left);
        assert!(h.prompt().is_none());
    });
}

#[test]
fn nothing_is_searched_where_there_is_no_text() {
    in_both_orders(TEXT_FILES, |h| {
        h.key("Ctrl+F");
        assert!(h.prompt().is_none(), "ничего не открыто");
        std::fs::write(h.path("a.bin"), [0x00, 0xff, 0xfe, b'a']).unwrap();
        h.open("a.bin", false);
        h.key("Ctrl+F");
        assert!(h.prompt().is_none(), "не текст");
        h.grep("beta");
        h.work();
        h.key("Ctrl+F");
        assert!(h.prompt().is_none(), "окошко закрыто, а искать не в чем");
    });
}

// Файл по имени.

const NESTED_FILES: &[(&str, &str)] = &[
    ("src/b.rs", "1\n2\n3\n4\n"),
    ("src/a.rs", "a\n"),
    ("lib/deep/a.rs", "a\n"),
    ("readme.md", "# r\n"),
];

#[test]
fn file_is_found_by_its_name_and_opened_at_the_place() {
    in_both_orders(NESTED_FILES, |h| {
        h.key("Ctrl+Shift+N");
        assert!(
            shows_text(h, t(UiText::ReadingFileList)),
            "{:?}",
            panel_texts(h)
        );
        assert!(is_searching(h));
        h.work();
        assert_eq!(h.prompt().unwrap().rows.unwrap().count, 4);
        h.type_in("a.rs");
        h.work();
        let rows = h.prompt().unwrap().rows.unwrap();
        assert_eq!((rows.count, rows.selected), (2, 0));
        h.key("Down");
        h.key("Down");
        assert_eq!(h.prompt().unwrap().rows.unwrap().selected, 1);
        h.key("Ctrl+A");
        h.type_in("b.rs:3:1");
        h.work();
        assert!(shows_text(h, ":3"), "{:?}", panel_texts(h));
        assert_eq!(
            h.prompt().unwrap().rows.unwrap().selected,
            0,
            "набрано другое"
        );
        h.key("Enter");
        assert!(h.prompt().is_none());
        h.work();
        assert_eq!(selection_range(h, "src/b.rs").0, (2, 0));
        // Файл находится по концу чужого пути, а Shift+Enter открывает его в другой панели.
        h.key("Ctrl+Shift+N");
        h.type_in("/var/www/deep/a.rs");
        h.work();
        h.key("Shift+Enter");
        h.work();
        assert_eq!(h.tabs(), "*b.rs|!*a.rs");
        assert_eq!(h.text("lib/deep/a.rs"), "a\n");
    });
}

#[test]
fn answers_about_files_come_only_to_the_open_line() {
    in_both_orders(NESTED_FILES, |h| {
        h.key("Ctrl+Shift+N");
        h.work();
        h.key("a");
        let former_works = h.run_works();
        h.type_in(".rs");
        h.finish(former_works);
        assert_eq!(
            h.prompt().unwrap().rows.unwrap().count,
            4,
            "прежнего набора"
        );
        let late_works = h.run_works();
        h.key("Ctrl+Shift+N");
        assert!(h.prompt().is_none(), "своё сочетание закрывает");
        h.finish(late_works);
        assert!(h.prompt().is_none());
        // Enter в пустом списке ничего не открывает.
        h.key("Ctrl+Shift+N");
        h.type_in("zzzzzz");
        h.work();
        assert!(shows_text(h, t(UiText::NothingFound)));
        h.key("Enter");
        assert_eq!(h.prompt().unwrap().kind, SearchKind::File);
    });
}

#[test]
fn files_changed_on_disk_are_listed_again_and_the_choice_stays() {
    in_both_orders(NESTED_FILES, |h| {
        h.key("Ctrl+Shift+N");
        h.type_in("rs");
        h.work();
        h.key("Down");
        let rows = |h: &Harness| h.prompt().unwrap().rows.unwrap();
        assert_eq!((rows(h).count, rows(h).selected), (3, 1));
        let initial_texts = panel_texts(h);
        std::fs::write(h.path("rs"), "").unwrap();
        h.watched(&["rs"]);
        h.work();
        assert_eq!(rows(h).count, 4);
        assert_eq!(
            rows(h).selected,
            2,
            "{initial_texts:?} {:?}",
            panel_texts(h)
        );
        h.key("Esc");
        h.walks();
        h.watched(&["rs"]);
        h.work();
        assert_eq!(h.walks().0, 0, "строка закрыта");
    });
}

#[test]
fn panicked_or_cut_walk_is_survived() {
    in_both_orders(NESTED_FILES, |h| {
        h.truncate_scans();
        h.key("Ctrl+Shift+N");
        h.work();
        let expected_message = Phrase::WalkLimit(pepe_lib::search::files::MAX_FILES).to_string();
        assert_eq!(h.notice().map(|it| it.0), Some(&*expected_message));
        let count = h.prompt().unwrap().rows.unwrap().count;
        assert!(count > 0);
        std::fs::write(h.path("упадёт.txt"), "").unwrap();
        h.watched(&["упадёт.txt"]);
        h.work();
        assert!(!is_searching(h));
        assert_eq!(h.notice().map(|it| it.0), Some(internal_error()));
        assert_eq!(h.prompt().unwrap().rows.unwrap().count, count);
        std::fs::remove_file(h.path("упадёт.txt")).unwrap();
        h.watched(&["упадёт.txt"]);
        h.work();
        assert_eq!(h.prompt().unwrap().rows.unwrap().count, 4);
    });
}

/// Файл с именем не в UTF-8 открывается по настоящему пути, а не по показанному.
#[test]
fn file_outside_utf8_is_opened() {
    in_both_orders(NESTED_FILES, |h| {
        let name = pepe_lib::platform::os_str(b"needle\xff.txt").unwrap();
        let path = h.path("").join(name);
        std::fs::write(&path, "нашёлся\n").unwrap();
        h.key("Ctrl+Shift+N");
        h.type_in("needle");
        h.work();
        h.key("Enter");
        h.settle();
        let text = h
            .see::<crate::texts::view::Text>(&path)
            .expect("файл открыт");
        assert_eq!(text.snapshot.text(), "нашёлся\n");
    });
}

/// git не ответил: список остаётся прежним, а причина видна в строке статуса.
#[test]
fn unlisted_project_keeps_the_former_names() {
    in_both_orders(NESTED_FILES, |h| {
        h.key("Ctrl+Shift+N");
        h.work();
        let count = h.prompt().unwrap().rows.unwrap().count;
        assert!(count > 0);
        h.fail_scans(Some("нет ответа"));
        std::fs::write(h.path("новый.txt"), "").unwrap();
        h.watched(&["новый.txt"]);
        h.work();
        assert_eq!(h.notice().map(|it| it.0), Some(t(UiText::GitRefusedFiles)));
        assert_eq!(h.prompt().unwrap().rows.unwrap().count, count);
        h.fail_scans(None);
        std::fs::remove_file(h.path("новый.txt")).unwrap();
        h.watched(&["новый.txt"]);
        h.work();
        assert_eq!(h.prompt().unwrap().rows.unwrap().count, count);
    });
}

#[test]
fn list_of_files_is_pressed_and_rolled_over_the_whole_pane() {
    let names: Vec<String> = (0..40)
        .map(|number| format!("имя-{number:02}.txt"))
        .collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (&**name, "текст\n")).collect();
    in_both_orders(&files, |h| {
        h.open("имя-00.txt", false);
        h.key("Ctrl+Shift+N");
        h.work();
        let pane = place_of(&h.exec, &h.text_area("имя-00.txt")).unwrap();
        let point_beside_panel = Point {
            x: pane.x + 3.0,
            y: pane.y + pane.height - 3.0,
        };
        h.wheel(point_beside_panel, 1.0);
        h.advance_and_wake(Duration::from_secs(2));
        assert_eq!(h.prompt().unwrap().rows.unwrap().top, 3.0);
        assert_eq!(h.see::<Viewport>(&h.path("имя-00.txt")).unwrap().top, 0.0);
        h.exec.move_pointer(point_beside_panel);
        assert_eq!(
            h.exec.cursor_icon(),
            CursorIcon::Text,
            "текст под окошком живой"
        );
        let row_point = h.label(&INPUT_LINE, "имя-04.txt");
        h.exec.move_pointer(row_point);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(row_point, Button::Left);
        h.work();
        assert!(h.prompt().is_none());
        assert_eq!(h.tabs(), "!имя-00.txt *имя-04.txt|");
    });
}

// По проекту.

const PROJECT_FILES: &[(&str, &str)] = &[
    ("a.txt", "foo one\nsecond\nthird foo\n"),
    ("b.txt", "nothing\nfoo two\n"),
    ("c.txt", "shown\n"),
];

fn row_count_and_selected(h: &Harness) -> (usize, usize) {
    let rows = h.prompt().unwrap().rows.unwrap();

    (rows.count, rows.selected)
}

#[test]
fn project_is_searched_once_after_a_pause() {
    in_both_orders(PROJECT_FILES, |h| {
        h.open("c.txt", false);
        h.key("Ctrl+Shift+F");
        assert!(
            shows_text(h, t(UiText::WhatToSearch)),
            "{:?}",
            panel_texts(h)
        );
        h.walks();
        let key_interval = Duration::from_millis(100);
        for key in ["f", "o", "o"] {
            h.key(key);
            h.advance_and_wake(key_interval);
            h.work();
        }
        assert_eq!(h.walks().1, 0, "набирают");
        assert!(shows_text(h, t(UiText::Searching)));
        h.advance_and_wake(TYPING_DELAY - key_interval);
        h.work();
        assert_eq!(h.walks().1, 1);
        assert_eq!(row_count_and_selected(h), (3, 0));
        for text in ["a.txt", "b.txt", "foo one", "third foo", "foo two"] {
            assert!(shows_text(h, text), "{text} {:?}", panel_texts(h));
        }
        assert_eq!(preview_file_name(h).as_deref(), Some("a.txt"));
        assert_eq!(selection_range(h, "a.txt"), ((0, 0), (0, 3)));
        h.key("Down");
        assert_eq!(
            (row_count_and_selected(h), selection_range(h, "a.txt").0),
            ((3, 1), (2, 6))
        );
        h.key("Down");
        h.work();
        assert_eq!(
            (
                preview_file_name(h).as_deref(),
                selection_range(h, "b.txt").0
            ),
            (Some("b.txt"), (1, 0))
        );
        assert_eq!(h.text("a.txt"), "<закрыт>", "открыт был ради предпросмотра");
        h.key("Enter");
        h.work();
        assert!(h.prompt().is_none());
        assert_eq!(h.tabs(), "!c.txt *b.txt|");
        assert_eq!(selection_range(h, "b.txt"), ((1, 0), (1, 0)));
    });
}

#[test]
fn window_opens_with_the_former_list_until_the_disk_changes() {
    in_both_orders(PROJECT_FILES, |h| {
        h.open("c.txt", false);
        h.grep("foo");
        h.work();
        h.key("Down");
        h.key("Esc");
        assert_eq!(
            (h.text("a.txt"), preview_file_name(h)),
            ("<закрыт>".into(), None)
        );
        h.walks();
        h.key("Ctrl+Shift+F");
        assert_eq!(
            (h.prompt().unwrap().text.as_str(), row_count_and_selected(h)),
            ("foo", (3, 1))
        );
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert_eq!(h.walks().1, 0, "найденное то же");
        assert_eq!(preview_file_name(h).as_deref(), Some("a.txt"));
        // Набран другой запрос, затем прежний: сохранённый ответ показан сразу, а новый - после
        // поиска.
        h.grep("third");
        h.work();
        assert_eq!(row_count_and_selected(h), (1, 0));
        h.key("Ctrl+A");
        h.type_in("foo");
        h.advance_and_wake(TYPING_DELAY);
        assert_eq!(row_count_and_selected(h), (3, 0), "сразу");
        h.key("Down");
        std::fs::write(h.path("d.txt"), "foo\n").unwrap();
        h.work();
        assert_eq!(row_count_and_selected(h), (4, 1), "выбор стоит");
        h.key("Esc");
        h.watched(&["d.txt"]);
        h.work();
        h.walks();
        h.key("Ctrl+Shift+F");
        assert_eq!(row_count_and_selected(h).0, 0, "диск менялся");
        h.advance_and_wake(TYPING_DELAY);
        assert_eq!(row_count_and_selected(h).0, 0, "сохранённого ответа нет");
        h.work();
        assert_eq!((h.walks().1, row_count_and_selected(h).0), (1, 4));
    });
}

#[test]
fn answer_to_the_former_project_search_is_dropped_and_its_work_too() {
    in_both_orders(PROJECT_FILES, |h| {
        h.open("c.txt", false);
        h.key("Ctrl+Shift+F");
        h.type_in("foo");
        h.advance_and_wake(TYPING_DELAY);
        let former_works = h.run_works();
        h.type_in(" two");
        h.finish(former_works);
        assert_eq!(row_count_and_selected(h).0, 0);
        h.advance_and_wake(TYPING_DELAY);
        // Отменённая работа прекращает поиск на полпути.
        let works = h.exec.take_works();
        assert_eq!(works.len(), 1);
        h.key("Esc");
        h.stale_searches();
        for work in works {
            let finished_work = work.run(&*h.system);
            h.exec.work_finished(finished_work);
        }
        assert_eq!(h.stale_searches(), 1);
        h.key("Ctrl+Shift+F");
        assert_eq!(row_count_and_selected(h).0, 0);
        h.advance_and_wake(TYPING_DELAY);
        assert_eq!(row_count_and_selected(h).0, 0, "брошенное не сохранено");
        h.work();
    });
}

#[test]
fn peek_is_the_text_itself() {
    let long_text: String = (0..100)
        .map(|number| format!("строка {number}\n"))
        .collect();
    in_both_orders(&[("a.txt", &long_text), ("c.txt", "shown\n")], |h| {
        h.open("c.txt", false);
        h.grep("строка 50");
        h.work();
        let preview_area = h.text_area("a.txt");
        let viewport = h.see::<Viewport>(&h.path("a.txt")).unwrap();
        let area_rows = place_of(&h.exec, &preview_area).unwrap().height / harness::ROW_HEIGHT;
        assert_eq!(
            viewport.top,
            50.0 - (area_rows.floor() / 3.0).floor(),
            "в трети области"
        );
        // Строка статуса показывает путь файла, который сейчас в предпросмотре.
        let status_area = AreaKey::new(ComponentId::Status, AreaId::Status);
        let status_path = |h: &Harness| h.rows(&status_area)[0].1.clone();
        assert_eq!(status_path(h), "a.txt");
        h.click(&preview_area, 1, 0);
        assert_eq!(h.focus(), preview_area);
        h.key("!");
        assert!(h.text("a.txt").contains('!'));
        h.key("Alt+C");
        assert_eq!(h.prompt().unwrap().switches, [false; 3], "клавиши у текста");
        h.key("PageDown");
        h.key("Esc");
        assert_eq!(
            (status_path(h), h.tabs()),
            ("c.txt".into(), "!*c.txt a.txt|".into())
        );
        assert!(h.is_dirty("a.txt"), "правленый остаётся вкладкой");
    });
}

/// В списке длинное найденное обрезано, а в предпросмотре выделено целиком.
#[test]
fn long_match_is_selected_whole_in_the_preview() {
    let long_match = "a".repeat(3 * CONTEXT_CHARS);
    in_both_orders(&[("a.txt", &long_match), ("c.txt", "shown\n")], |h| {
        h.open("c.txt", false);
        h.grep(&long_match);
        h.work();
        assert_eq!(selection_range(h, "a.txt"), ((0, 0), (0, long_match.len())));
    });
}

/// Ctrl+F из предпросмотра ищет то, что в нём выделено.
#[test]
fn find_takes_the_selection_of_the_preview() {
    in_both_orders(PROJECT_FILES, |h| {
        h.open("c.txt", false);
        h.grep("foo");
        h.work();
        h.key("Ctrl+F");
        let prompt = h.prompt().unwrap();
        assert_eq!(
            (prompt.kind, &*prompt.text),
            (SearchKind::Find, ""),
            "найденное выделил не он"
        );
        h.grep("foo");
        h.work();
        let word_point = h.at(&h.text_area("a.txt"), 1, 2);
        h.click_times(word_point, Button::Left, 2);
        h.key("Ctrl+F");
        let prompt = h.prompt().unwrap();
        assert_eq!((prompt.kind, &*prompt.text), (SearchKind::Find, "second"));
        assert_eq!(h.text("a.txt"), "<закрыт>");
        h.key("Esc");
        h.key("Ctrl+Shift+F");
        h.work();
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.click_times(h.at(&h.text_area("a.txt"), 1, 2), Button::Left, 2);
        h.key("Ctrl+Shift+F");
        assert_eq!(h.focus(), INPUT_LINE);
        assert_eq!(h.prompt().unwrap().text, "second", "и поиск по проекту");
    });
}

#[test]
fn ctrl_press_in_the_preview_opens_its_file_for_good() {
    in_both_orders(PROJECT_FILES, |h| {
        h.open("c.txt", false);
        h.grep("foo");
        h.work();
        let word_point = h.at(&h.text_area("a.txt"), 1, 3);
        h.hold("Ctrl");
        h.click_at(word_point, Button::Left);
        h.hold("");
        assert!(h.prompt().is_none());
        assert_eq!(
            (h.tabs(), selection_range(h, "a.txt").0),
            ("!c.txt *a.txt|".into(), (1, 3))
        );
        assert_eq!(h.focus(), h.text_area("a.txt"));
    });
}

#[test]
fn rows_are_selected_by_one_press_and_opened_by_two() {
    in_both_orders(PROJECT_FILES, |h| {
        h.open("c.txt", false);
        h.grep("foo");
        h.work();
        let file_row_point = h.label(&INPUT_LINE, "b.txt");
        h.click_at(file_row_point, Button::Left);
        h.work();
        assert_eq!(
            (row_count_and_selected(h).1, preview_file_name(h).as_deref()),
            (2, Some("b.txt"))
        );
        h.click(&h.text_area("b.txt"), 0, 0);
        assert_eq!(h.focus(), h.text_area("b.txt"));
        h.click_label(&INPUT_LINE, t(UiText::ProjectSearch));
        assert_eq!(
            h.focus(),
            INPUT_LINE,
            "окошко берёт клавиши у предпросмотра"
        );
        h.click(&h.text_area("b.txt"), 0, 0);
        h.click_at(h.label(&INPUT_LINE, "third foo"), Button::Left);
        assert_eq!(
            (row_count_and_selected(h).1, h.focus()),
            (1, INPUT_LINE),
            "клавиши - строке"
        );
        h.work();
        h.hold("Shift");
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        // Имя файла и его первое вхождение - одна и та же строка списка.
        h.click_times(file_row_point, Button::Left, 1);
        h.click_times(h.label(&INPUT_LINE, "foo two"), Button::Left, 1);
        h.hold("");
        h.work();
        assert!(h.prompt().is_none());
        assert_eq!(h.tabs(), "*c.txt|!*b.txt");
    });
}

/// Вокруг окошка поиска по проекту текст затемнён: ни наведение, ни колесо на него не действуют.
/// Правая кнопка открывает меню этого текста, и окошко остаётся. Левая только закрывает окошко, а
/// курсор текста не двигает.
#[test]
fn press_past_the_window_closes_it_and_presses_nothing_below() {
    let long_text = "shown\n".repeat(60);
    in_both_orders(&[("a.txt", "foo\n"), ("c.txt", &long_text)], |h| {
        h.open("c.txt", false);
        h.grep("foo");
        h.work();
        let text_place = place_of(&h.exec, &h.text_area("c.txt")).unwrap();
        let panel_point = Point {
            x: text_place.x + text_place.width / 2.0,
            y: text_place.y + 2.0 * harness::ROW_HEIGHT,
        };
        let search_place = place_of(&h.exec, &INPUT_LINE).unwrap();
        assert!(search_place.contains(panel_point));
        let dimmed_point = Point {
            x: text_place.x + text_place.width - 30.0,
            y: text_place.y + 3.0,
        };
        h.exec.move_pointer(dimmed_point);
        assert_eq!(
            h.exec.cursor_icon(),
            CursorIcon::Default,
            "под затемнением наведения нет"
        );
        h.wheel(dimmed_point, 1.0);
        h.advance_and_wake(Duration::from_secs(2));
        assert_eq!(h.see::<Viewport>(&h.path("c.txt")).unwrap().top, 0.0);
        h.click_at(dimmed_point, Button::Right);
        assert!(h.popup(AreaId::Menu), "меню текста");
        h.key("Esc");
        assert!(h.prompt().is_some(), "правая кнопка");
        let initial_start = selection_range(h, "c.txt").0;
        let corner_point = Point {
            x: text_place.x + 4.0,
            y: text_place.y + text_place.height - 6.0,
        };
        h.click_at(corner_point, Button::Left);
        assert!(h.prompt().is_none());
        assert_eq!(
            (h.focus(), selection_range(h, "c.txt").0),
            (h.text_area("c.txt"), initial_start)
        );
    });
}

/// Когда список становится пустым, предпросмотр по-прежнему показывает последний файл.
#[test]
fn preview_stays_while_the_list_is_empty() {
    in_both_orders(PROJECT_FILES, |h| {
        h.open("c.txt", false);
        h.grep("foo");
        h.work();
        assert_eq!(preview_file_name(h).as_deref(), Some("a.txt"));
        h.type_in("zzz");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert_eq!(row_count_and_selected(h).0, 0);
        assert_eq!(preview_file_name(h).as_deref(), Some("a.txt"));
        assert_ne!(h.text("a.txt"), "<закрыт>");
    });
}

/// Над затемнённым текстом указатель - обычная стрелка.
#[test]
fn no_hover_below_the_window() {
    let long_text = "shown\n".repeat(60);
    in_both_orders(&[("a.txt", "foo\n"), ("c.txt", &long_text)], |h| {
        h.open("c.txt", false);
        let text_place = place_of(&h.exec, &h.text_area("c.txt")).unwrap();
        let dimmed_point = Point {
            x: text_place.x + 40.0,
            y: text_place.y + text_place.height - 4.0,
        };
        h.exec.move_pointer(dimmed_point);
        assert_ne!(
            h.exec.cursor_icon(),
            CursorIcon::Default,
            "над текстом без окошка"
        );
        h.grep("foo");
        h.work();
        h.exec.move_pointer(dimmed_point);
        // Тень лежит внутри области: её место отсчитано от угла области, а не окна.
        let is_under_window = |((left, corner_top), item): ((usize, usize), &Item)| match item {
            Item::Shadow {
                edges, top, height, ..
            } => {
                let rows = f64::from(*top)..f64::from(*top) + *height as f64;
                let columns = f64::from(edges.0)..f64::from(edges.1);

                columns.contains(&(dimmed_point.x - left as f64))
                    && rows.contains(&(dimmed_point.y - corner_top as f64))
            }
            _ => false,
        };
        let window = h.exec.drawn(&INPUT_LINE).next().expect("окошко нарисовано");
        let has_shadow = |item: &Item| matches!(item, Item::Shadow { .. });
        assert!(window.items().iter().any(has_shadow));
        assert!(!window.placed().any(is_under_window), "точка вне окошка");
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        let hovered_spot = h
            .see::<PointerTarget>(&())
            .and_then(|target| target.hovered.clone());
        assert!(
            hovered_spot
                .as_ref()
                .is_none_or(|(area, _)| area.component != ComponentId::Texts),
            "{hovered_spot:?}"
        );
    });
}

#[test]
fn near_name_is_searched_by_enter_but_not_by_its_holding() {
    in_both_orders(&[("a.txt", "needle\n"), ("c.txt", "shown\n")], |h| {
        init_git(h);
        h.resize(1300.0, 800.0);
        h.open("c.txt", false);
        h.grep("neddle");
        h.work();
        assert_eq!(row_count_and_selected(h).0, 0);
        assert!(shows_text(h, "needle"), "{:?}", panel_texts(h));
        h.repeat("Enter");
        assert_eq!(h.prompt().unwrap().text, "neddle", "удержание");
        h.key("Enter");
        assert_eq!(h.prompt().unwrap().text, "needle");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert_eq!(row_count_and_selected(h), (1, 0));
        h.repeat("Enter");
        assert!(h.prompt().is_some(), "удержание не открывает");
        h.key("Ctrl+A");
        h.type_in("neddle");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert!(shows_text(h, "needle"), "{:?}", panel_texts(h));
        h.click_at(h.label(&INPUT_LINE, "needle"), Button::Left);
        assert_eq!(h.prompt().unwrap().text, "needle", "и нажатием");
    });
}

/// Создаёт в каталоге проекта репозиторий git: похожие слова ищутся только в отслеживаемых файлах.
fn init_git(h: &Harness) {
    for arguments in [&["init", "-q"][..], &["add", "-A"]] {
        super::vcs::git(h, arguments);
    }
}

#[test]
fn panicked_project_search_leaves_an_empty_list() {
    in_both_orders(PROJECT_FILES, |h| {
        h.open("c.txt", false);
        h.grep("¶");
        assert!(
            shows_text(h, t(UiText::NothingFound)),
            "{:?}",
            panel_texts(h)
        );
        h.grep("foo");
        assert_eq!(row_count_and_selected(h).0, 3);
    });
}

#[test]
fn found_lines_take_the_colours_of_their_files() {
    in_both_orders(&[("a.rs", "fn foo() {}\n"), ("c.txt", "shown\n")], |h| {
        h.open("c.txt", false);
        let is_colored = |h: &Harness| {
            let items = h.exec.drawn(&INPUT_LINE).next().unwrap().items();
            let is_colored = items.iter().filter_map(|item| match item {
                Item::Text(row) if row.line().text() == "fn foo() {}" => {
                    row.tint().map(|tint| !tint.spans.is_empty())
                }
                _ => None,
            });

            is_colored.collect::<Vec<_>>()
        };
        h.grep("foo");
        assert_eq!(is_colored(h), [false]);
        h.work();
        assert_eq!(is_colored(h), [true]);
        assert!(h.parsed().contains(&"a.rs".to_owned()));
        // Цвета, которые готовились для закрытого списка, просто отбрасываются.
        h.key("Esc");
        h.key("Ctrl+Shift+F");
        h.key("Esc");
        h.settle();
    });
}

// Замена по проекту.

const REPLACE_FILES: &[(&str, &str)] = &[
    ("a-open.txt", "id1 id2\n"),
    ("closed.txt", "x id3\r\nid4\n"),
    ("shown.txt", "shown\n"),
    ("skipped.txt", "id5\n"),
];

/// Открывает `a-open.txt` и `shown.txt`, набирает запрос и шаблон замены и ждёт найденного. В
/// предпросмотре - уже открытый `a-open.txt`.
fn prepare_replace(h: &mut Harness) {
    h.resize(800.0, 500.0);
    h.open("a-open.txt", false);
    h.open("shown.txt", false);
    h.key("Ctrl+Shift+R");
    h.type_in("n$1");
    h.key("Shift+Tab");
    h.key("Alt+R");
    h.type_in("id(\\d)");
    h.advance_and_wake(TYPING_DELAY);
    h.work();
}

fn replace_all(h: &mut Harness) {
    h.click_label(&INPUT_LINE, t(UiText::ReplaceAll));
}

fn replaced_message(count: usize, files: usize) -> String {
    Phrase::Replaced { count, files }.to_string()
}

fn not_replaced_message(count: usize, files: usize, failure: Wording) -> String {
    Phrase::NotReplaced {
        done: Phrase::Replaced { count, files }.into(),
        failures: [failure].into(),
    }
    .to_string()
}

/// После поиска на диске появился файл с искомым: "Заменить все" сначала показывает его в списке, а
/// заменяет только со второго раза. Снятые с замены файлы остаются снятыми.
#[test]
fn replace_all_waits_for_the_search_of_the_changed_files() {
    in_both_orders(REPLACE_FILES, |h| {
        prepare_replace(h);
        std::fs::write(h.path("new.txt"), "id9\n").unwrap();
        h.watched_as(&[("new.txt", true)]);
        h.settle();
        let row_count = row_count_and_selected(h).0;
        replace_all(h);
        h.work();
        assert_eq!(h.on_disk("new.txt"), "id9\n", "в списке его не было");
        assert_eq!(h.text("a-open.txt"), "id1 id2\n");
        assert!(row_count_and_selected(h).0 > row_count, "файл найден");
        assert_eq!(h.notice(), Some((t(UiText::MatchesOutdated), Tone::Plain)));
        replace_all(h);
        h.work();
        assert_eq!(h.on_disk("new.txt"), "n9\n");
        assert_eq!(h.text("a-open.txt"), "n1 n2\n");
    });
}

/// Пока буфер обмена читался, фокус ушёл в другое поле: вставка достаётся тому, где её просили.
#[test]
fn paste_goes_to_the_field_where_it_was_asked() {
    for field in [0, 1] {
        in_both_orders(REPLACE_FILES, |h| {
            prepare_replace(h);
            let steps = ["Tab", "Shift+Tab"];
            if field == 1 {
                h.key(steps[0]);
            }
            assert_eq!(h.prompt().unwrap().focused_field, field);
            h.copy_from_outside("вставка");
            h.key("Ctrl+A");
            h.key("Ctrl+V");
            let (text, replacement) = {
                let prompt = h.prompt().unwrap();

                (prompt.text.clone(), prompt.replacement.clone())
            };
            h.key(steps[field]);
            assert_eq!(h.prompt().unwrap().focused_field, 1 - field);
            h.settle();
            let prompt = h.prompt().unwrap();
            let expected = match field {
                1 => (text, Some("вставка".to_owned())),
                _ => ("вставка".to_owned(), replacement),
            };
            assert_eq!((prompt.text.clone(), prompt.replacement.clone()), expected);
        });
    }
}

/// Поиск прошёл не все файлы: замена до них, может быть, дойдёт, поэтому начинается с согласия.
#[test]
fn replace_after_an_incomplete_search_asks_first() {
    in_both_orders(REPLACE_FILES, |h| {
        h.cut_searches_short();
        prepare_replace(h);
        replace_all(h);
        h.settle();
        let question = h.see::<Dialog>(&AreaId::Modal).expect("вопрос");
        assert_eq!(question.text, t(UiText::ReplaceBeyondSearch));
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a-open.txt"), "id1 id2\n", "сначала выбрана отмена");
        for (path, text) in REPLACE_FILES {
            assert_eq!(h.on_disk(path), *text, "{path}");
        }
        replace_all(h);
        h.settle();
        h.click_label(&MODAL, t(UiText::ReplaceAll));
        h.settle();
        assert_eq!(h.text("a-open.txt"), "n1 n2\n");
    });
}

/// Список обрезан по пределу: файлы, которых в нём нет, заменяются только с согласия.
#[test]
fn replace_beyond_the_cut_list_asks_first() {
    let long_text = "id1\n".repeat(MAX_LINES);
    in_both_orders(&[("a.txt", &long_text), ("b.txt", "id2\n")], |h| {
        h.resize(800.0, 500.0);
        h.key("Ctrl+Shift+R");
        h.type_in("x");
        h.key("Shift+Tab");
        h.type_in("id");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert_eq!(h.prompt().unwrap().rows.unwrap().count, MAX_LINES);
        replace_all(h);
        h.settle();
        let question = h.see::<Dialog>(&AreaId::Modal).expect("вопрос");
        assert_eq!(
            question.text,
            Phrase::ReplaceBeyondList(MAX_LINES).to_string()
        );
        h.key("Enter");
        h.settle();
        assert_eq!(
            (h.on_disk("a.txt"), h.on_disk("b.txt")),
            (long_text.clone(), "id2\n".into())
        );
        assert!(h.text("a.txt") == long_text, "и в предпросмотре");
        assert!(h.is_visible(&INPUT_LINE), "окошко поиска осталось");
        replace_all(h);
        h.settle();
        h.click_label(&MODAL, t(UiText::ReplaceAll));
        h.settle();
        assert_eq!(h.on_disk("b.txt"), "x2\n");
        // Первый файл открыт в предпросмотре: правится его текст.
        assert!(h.text("a.txt") == long_text.replace("id", "x"));
    });
}

/// Без списка файлов замена не начинается: угаданный список задел бы файлы не из найденного.
#[test]
fn project_replace_without_the_list_of_files_changes_nothing() {
    in_both_orders(REPLACE_FILES, |h| {
        prepare_replace(h);
        h.fail_scans(Some("нет ответа"));
        replace_all(h);
        h.settle();
        assert_eq!(h.text("a-open.txt"), "id1 id2\n");
        for (path, text) in REPLACE_FILES {
            assert_eq!(h.on_disk(path), *text, "{path}");
        }
        assert_eq!(
            h.notice().map(|it| it.0.to_owned()),
            Some(not_replaced_message(0, 0, UiText::FilesNotListed.into()))
        );
    });
}

/// Большой файл поиск пропускает, поэтому и замена о нём не говорит.
#[test]
fn file_too_large_to_search_is_not_a_failed_replacement() {
    in_both_orders(REPLACE_FILES, |h| {
        let large_text = "id7\n".repeat(MAX_SEARCHED_FILE_SIZE as usize / 4 + 1);
        std::fs::write(h.path("large.txt"), &large_text).unwrap();
        prepare_replace(h);
        replace_all(h);
        h.settle();
        assert_eq!(h.notice(), Some((&*replaced_message(5, 3), Tone::Done)));
        assert_eq!(h.on_disk("large.txt"), large_text);
    });
}

#[test]
fn project_replace_edits_open_texts_and_writes_closed_files() {
    in_both_orders(REPLACE_FILES, |h| {
        prepare_replace(h);
        assert!(
            shows_text(h, "n1 id2") && shows_text(h, "x n3"),
            "{:?}",
            panel_texts(h)
        );
        // Файл со снятым флажком не меняется.
        let mut check_point = h.label(&INPUT_LINE, "skipped.txt");
        let is_over_check = |h: &Harness| {
            let hovered_spot = h
                .see::<PointerTarget>(&())
                .and_then(|target| target.hovered.clone());

            matches!(
                hovered_spot,
                Some((_, HitSpot::Finder(FinderSpot::Check(_))))
            )
        };
        while !is_over_check(h) {
            check_point.x -= 4.0;
            assert!(check_point.x > 0.0, "флажка нет");
            h.exec.move_pointer(check_point);
        }
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(check_point, Button::Left);
        replace_all(h);
        h.settle();
        assert_eq!(
            (h.text("a-open.txt"), h.is_dirty("a-open.txt")),
            ("n1 n2\n".into(), true)
        );
        assert_eq!(
            h.on_disk("a-open.txt"),
            "id1 id2\n",
            "открытый пишет пользователь"
        );
        assert_eq!(h.on_disk("closed.txt"), "x n3\r\nn4\n");
        assert_eq!(h.on_disk("skipped.txt"), "id5\n");
        assert_eq!(h.notice(), Some((&*replaced_message(4, 2), Tone::Done)));
        // После замены ищется заново: запрос остался только в файле, у которого снят флажок.
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert_eq!(row_count_and_selected(h).0, 1);
        let message = h.notice().map(|it| it.0.to_owned());
        assert_eq!(
            message,
            Some(replaced_message(4, 2)),
            "предпросмотр сообщения не гасит"
        );
        h.key("Esc");
        h.open("a-open.txt", false);
        h.key("Ctrl+Z");
        assert_eq!(
            (h.text("a-open.txt"), h.is_dirty("a-open.txt")),
            ("id1 id2\n".into(), false)
        );
    });
}

/// Второе нажатие, пока идёт первая замена, не заменяет уже заменённое.
#[test]
fn second_press_does_not_replace_twice() {
    in_both_orders(&[("a.txt", "id\n"), ("z.txt", "id\n")], |h| {
        h.key("Ctrl+Shift+R");
        h.type_in("id-id");
        h.key("Shift+Tab");
        h.type_in("id");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        let button = h.label(&INPUT_LINE, t(UiText::ReplaceAll));
        h.click_at(button, Button::Left);
        let plans = h.run_works();
        h.finish(plans);
        h.click_at(button, Button::Left);
        h.settle();
        assert_eq!(h.on_disk("z.txt"), "id-id\n");
        assert_eq!(h.text("a.txt"), "id-id\n");
    });
}

#[test]
fn files_changed_meanwhile_are_not_overwritten() {
    in_both_orders(REPLACE_FILES, |h| {
        prepare_replace(h);
        // Файл изменился после поиска: заменяется то, что в нём есть сейчас.
        h.rewrite("skipped.txt", "id9 своё\n");
        h.change_during_replace("closed.txt", "чужое id7\n");
        replace_all(h);
        let finished_plans = h.run_works();
        // Текст правлен, пока замену готовили.
        h.exec.send(TextsMsg::Edit {
            path: h.path("a-open.txt"),
            revision: h.see::<Text>(&h.path("a-open.txt")).unwrap().revision(),
            command: pepe_core::Command::Type("!".into()),
            reveal: false,
        });
        h.finish(finished_plans);
        h.settle();
        assert_eq!(h.text("a-open.txt"), "! id2\n");
        assert_eq!(h.on_disk("closed.txt"), "чужое id7\n");
        assert_eq!(h.on_disk("skipped.txt"), "n9 своё\n");
        let (message, tone) = h.notice().unwrap();
        assert_eq!(tone, Tone::Error);
        let reason = t(UiText::ChangedMeanwhile);
        for name in ["a-open.txt", "closed.txt"] {
            assert!(message.contains(&format!("{name}: {reason}")), "{message}");
        }
        assert!(message.starts_with(&replaced_message(1, 1)), "{message}");
    });
}

/// Файл открыли и правят, пока его замена ждёт записи: правки целы, файл на диске прежний.
#[test]
fn file_opened_and_edited_before_its_turn_is_left_alone() {
    in_both_orders(REPLACE_FILES, |h| {
        prepare_replace(h);
        replace_all(h);
        let finished_plans = h.run_works();
        h.open("closed.txt", false);
        h.click(&h.text_area("closed.txt"), 0, 0);
        h.key("y");
        h.finish(finished_plans);
        h.settle();
        assert_eq!(h.on_disk("closed.txt"), "x id3\r\nid4\n");
        assert_eq!(
            (h.text("closed.txt"), h.questions()),
            ("yx id3\r\nid4\n".into(), 0)
        );
        assert_eq!(h.on_disk("skipped.txt"), "n5\n");
        // Открытый текст без правок берёт заменённое с диска.
        h.key("Ctrl+Z");
        h.key("Ctrl+Shift+R");
        h.key("x");
        h.key("Shift+Tab");
        h.key("Ctrl+A");
        h.type_in("id(\\d)");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        replace_all(h);
        let finished_plans = h.run_works();
        h.finish(finished_plans);
        h.settle();
        assert_eq!(h.text("closed.txt"), "x x\r\nx\n");
    });
}

/// Файл, где искомого нет, открыли и правят, пока замена готовится: на итог он не влияет, отказов
/// нет.
#[test]
fn file_without_matches_edited_meanwhile_is_not_refused() {
    let mut files = REPLACE_FILES.to_vec();
    files.push(("other.txt", "nothing\n"));
    in_both_orders(&files, |h| {
        prepare_replace(h);
        replace_all(h);
        let finished_plans = h.run_works();
        h.open("other.txt", false);
        h.click(&h.text_area("other.txt"), 0, 0);
        h.key("y");
        h.finish(finished_plans);
        h.settle();
        assert_eq!(h.notice(), Some((&*replaced_message(5, 3), Tone::Done)));
        assert_eq!(h.on_disk("other.txt"), "nothing\n");
    });
}

/// Файл открыли, но не правят, пока его замена ждёт записи: он заменён на диске, и текст прочитан
/// заново.
#[test]
fn file_opened_before_its_turn_takes_the_replaced_text() {
    in_both_orders(REPLACE_FILES, |h| {
        prepare_replace(h);
        replace_all(h);
        let finished_plans = h.run_works();
        h.open("closed.txt", false);
        h.finish(finished_plans);
        h.settle();
        assert_eq!(h.on_disk("closed.txt"), "x n3\r\nn4\n");
        assert_eq!(h.text("closed.txt"), "x n3\r\nn4\n");
        assert_eq!((h.is_dirty("closed.txt"), h.questions()), (false, 0));
    });
}

#[test]
fn every_refusal_of_a_write_is_reported_and_harms_nothing() {
    in_both_orders(REPLACE_FILES, |h| {
        prepare_replace(h);
        h.no_writes(true);
        replace_all(h);
        h.settle();
        let refused =
            |file: &str| Wording::from(Phrase::OfFile(file.into())).because(UiText::NoPermission);
        let expected = Phrase::NotReplaced {
            done: Phrase::Replaced { count: 2, files: 1 }.into(),
            failures: [refused("closed.txt"), refused("skipped.txt")].into(),
        };
        assert_eq!(h.notice(), Some((&*expected.to_string(), Tone::Error)));
        assert_eq!(h.on_disk("closed.txt"), "x id3\r\nid4\n");
        h.no_writes(false);
        // Один файл записать не удалось, остальные заменены. Первый в списке открыт в предпросмотре.
        h.rewrite("a-first.txt", "id0\n");
        h.rewrite("closed.txt", "id3 §\n");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        replace_all(h);
        h.settle();
        let (message, tone) = h.notice().unwrap();
        assert!(
            message.contains("closed.txt") && tone == Tone::Error,
            "{message}"
        );
        assert!(
            message.starts_with(&replaced_message(2, 2)),
            "итог после упавшей записи: {message}"
        );
        assert_eq!(h.on_disk("closed.txt"), "id3 §\n");
        assert_eq!(h.on_disk("skipped.txt"), "n5\n");
        assert_eq!(h.query_works(), []);
    });
}

/// `Search`, `Disk` или `Texts` паникует посреди замены. Каждый закрытый файл либо заменён целиком,
/// либо прежний, а открытый файл на диске не тронут.
#[test]
fn panics_amid_the_replace_leave_whole_files() {
    for component in [ComponentId::Search, ComponentId::Disk, ComponentId::Texts] {
        for panic_step in 0..3 {
            in_both_orders(REPLACE_FILES, |h| {
                prepare_replace(h);
                replace_all(h);
                for step in 0..6 {
                    let works = h.run_works();
                    if step == panic_step {
                        h.exec.panic_component(component);
                    }
                    h.finish(works);
                }
                h.settle();
                let closed_text = h.on_disk("closed.txt");
                assert!(
                    ["x id3\r\nid4\n", "x n3\r\nn4\n"].contains(&&*closed_text),
                    "{closed_text}"
                );
                let skipped_text = h.on_disk("skipped.txt");
                assert!(
                    ["id5\n", "n5\n"].contains(&&*skipped_text),
                    "{skipped_text}"
                );
                assert_eq!(h.on_disk("a-open.txt"), "id1 id2\n");
                assert_eq!(h.query_works(), [], "{component:?} {panic_step}");
                if component == ComponentId::Disk && panic_step > 0 {
                    assert_eq!(closed_text, "x n3\r\nn4\n");
                    assert_eq!(h.notice().map(|it| it.1), Some(Tone::Done), "{panic_step}");
                }
            });
        }
    }
}

#[test]
fn nothing_is_replaced_while_searching_or_found_nothing() {
    in_both_orders(REPLACE_FILES, |h| {
        prepare_replace(h);
        h.type_in("x");
        replace_all(h);
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert_eq!(row_count_and_selected(h).0, 0);
        replace_all(h);
        h.settle();
        assert_eq!(h.on_disk("closed.txt"), "x id3\r\nid4\n");
        assert_eq!(h.text("a-open.txt"), "id1 id2\n");
    });
}

/// Окно закрывают посреди замены: начатые записи доходят до конца.
#[test]
fn window_waits_for_the_files_being_replaced() {
    in_both_orders(REPLACE_FILES, |h| {
        prepare_replace(h);
        replace_all(h);
        let finished_plans = h.run_works();
        h.finish(finished_plans);
        h.quit();
        let modal_area = AreaKey::new(ComponentId::Popup, AreaId::Modal);
        h.click_label(&modal_area, t(UiText::DontSave));
        assert!(!h.exec.should_close());
        h.work();
        assert!(h.exec.should_close());
        assert_eq!(h.on_disk("closed.txt"), "x n3\r\nn4\n");
        assert_eq!(h.on_disk("skipped.txt"), "n5\n");
    });
}

/// Файл, открытый в предпросмотре, считается открытым: замена правит его текст, и он остаётся
/// вкладкой.
#[test]
fn replaced_in_the_preview_stays_open() {
    in_both_orders(&REPLACE_FILES[1..], |h| {
        h.open("shown.txt", false);
        h.key("Ctrl+Shift+R");
        h.type_in("z");
        h.key("Shift+Tab");
        h.type_in("id");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        assert_eq!(preview_file_name(h).as_deref(), Some("closed.txt"));
        replace_all(h);
        h.settle();
        h.key("Esc");
        assert_eq!(
            (h.text("closed.txt"), h.is_dirty("closed.txt")),
            ("x z3\r\nz4\n".into(), true)
        );
        assert_eq!(h.on_disk("closed.txt"), "x id3\r\nid4\n");
        assert_eq!(h.on_disk("skipped.txt"), "z5\n");
    });
}

// Паника.

#[test]
fn panicked_search_closes_its_line_and_opens_again() {
    fn open_file(h: &mut Harness) {
        h.open("c.txt", false);
    }
    fn use_every_search(h: &mut Harness) {
        h.key("Ctrl+R");
        h.key("Tab");
        h.type_in("sh");
        h.work();
        h.key("Enter");
        h.key("Ctrl+Shift+N");
        h.work();
        h.key("b");
        h.work();
        h.key("Esc");
        h.grep("foo");
        h.work();
        h.key("Down");
        h.work();
        h.key("Esc");
    }
    for call in [
        ComponentCall::Handle,
        ComponentCall::Input,
        ComponentCall::Changed,
        ComponentCall::ComputeView,
        ComponentCall::OnEvent,
        ComponentCall::Deadline,
    ] {
        let panic_count = panic_at_every_point_in(
            PROJECT_FILES,
            (ComponentId::Search, call),
            (open_file, use_every_search),
            |h, panic_name| {
                h.settle();
                h.key("Esc");
                h.key("Esc");
                assert!(h.prompt().is_none(), "{panic_name}");
                assert_eq!(h.text("a.txt"), "<закрыт>", "{panic_name}");
                assert_eq!(preview_file_name(h), None, "{panic_name}");
                h.key("Ctrl+A");
                h.type_in("own");
                find(h, "own");
                assert_eq!(
                    selection_range(h, "c.txt"),
                    ((0, 0), (0, 3)),
                    "{panic_name}"
                );
                h.key("Esc");
            },
        );
        assert!(panic_count > 0, "{call:?}");
    }
}

/// Переключатели поиска переживают панику `Search`, и когда строка открыта, и когда закрыта.
#[test]
fn switches_survive_a_panicked_search() {
    in_both_orders(TEXT_FILES, |h| {
        h.open("a.txt", false);
        find(h, "foo");
        h.key("Alt+C");
        h.exec.panic_component(ComponentId::Search);
        h.settle();
        h.key("Ctrl+F");
        assert_eq!(h.prompt().unwrap().switches, [true, false, false]);
        h.key("Alt+W");
        h.key("Esc");
        h.exec.panic_component(ComponentId::Search);
        h.settle();
        h.key("Ctrl+F");
        assert_eq!(h.prompt().unwrap().switches, [true, true, false]);
    });
}

/// Файл открыт и во вкладке, и в предпросмотре: под затемнением текст вкладки тоже рисуется.
#[test]
fn text_below_the_window_stays_drawn() {
    in_both_orders(PROJECT_FILES, |h| {
        h.open("a.txt", false);
        h.grep("foo");
        h.work();
        let area = text_area(h.path("a.txt"));
        assert_eq!(h.exec.drawn(&area).count(), 2);
        let active_path = h.see::<ShownFiles>(&()).unwrap().active();
        assert_eq!(active_path, Some(&h.path("a.txt")));
        let search_place: Rect = place_of(&h.exec, &INPUT_LINE).unwrap();
        let preview_place = place_of(&h.exec, &area).unwrap();
        assert!(search_place.contains(Point {
            x: preview_place.x,
            y: preview_place.y
        }));
        assert_eq!(h.focus(), INPUT_LINE);
    });
}

/// Окошко закрыли и открыли, пока файлы пишутся: вторая замена не начинается.
#[test]
fn reopened_window_does_not_replace_twice() {
    in_both_orders(REPLACE_FILES, |h| {
        prepare_replace(h);
        h.key("Tab");
        h.key("Ctrl+A");
        h.type_in("id-id$1");
        h.advance_and_wake(TYPING_DELAY);
        h.work();
        replace_all(h);
        let finished_plans = h.run_works();
        h.finish(finished_plans);
        h.key("Esc");
        h.key("Ctrl+Shift+R");
        replace_all(h);
        h.settle();
        assert_eq!(h.on_disk("closed.txt"), "x id-id3\r\nid-id4\n");
    });
}
