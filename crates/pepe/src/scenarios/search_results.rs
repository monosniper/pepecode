//! Сценарии найденного: место в пути файла, нажатие с Shift, regex, замена в кодировке файла, цвета
//! и сводка списка, отмена в поле поиска, смена проекта.

use std::fs;

use pepe_lib::{
    files::disk::encodings::tests::{SAMPLE, encoded},
    search::project_search::MAX_LINES,
};
use pepe_ui::{
    draw::{Item, parts::Tone},
    text::{Phrase, UiText, t},
};

use super::{
    harness::{Harness, in_both_orders},
    search::{highlighted_matches, panel_texts, shows_text},
};
use crate::{
    exec::{
        input::{Button, CursorIcon},
        view::Project,
    },
    search::view::{INPUT_LINE, SearchKind, TYPING_DELAY},
};

/// Набирает `typed_text` в поиске файла и открывает найденный по Enter.
fn open_found(h: &mut Harness, typed_text: &str) {
    h.key("Ctrl+Shift+N");
    h.type_in(typed_text);
    h.work();
    h.key("Enter");
    h.work();
}

/// Переход к месту открытого файла попадает в историю переходов. Если строки или столбца за концом
/// текста нет, курсор стоит у края.
#[test]
fn place_in_the_open_file_is_in_the_history_and_stops_at_the_edge() {
    in_both_orders(&[("a.txt", "one\ntwo\nthree\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Shift+N");
        h.type_in("a.txt:2:3");
        h.work();
        assert!(shows_text(h, ":2:3"), "{:?}", panel_texts(h));
        h.key("Enter");
        h.work();
        assert!(h.prompt().is_none());
        assert_eq!(h.caret_line_column("a.txt"), (1, 2));
        h.key("Alt+Left");
        h.settle();
        assert_eq!(h.caret_line_column("a.txt"), (0, 0));
        open_found(h, "a.txt:1:99");
        assert_eq!(h.caret_line_column("a.txt"), (0, 3));
        open_found(h, "a.txt:99");
        assert_eq!(h.caret_line_column("a.txt").0, 3);
    });
}

/// Нажатие с Shift по строке списка файлов открывает файл в другой панели и закрывает строку
/// поиска.
#[test]
fn shift_press_in_the_file_list_opens_aside_and_closes_the_line() {
    in_both_orders(&[("a.txt", "a"), ("b.txt", "b")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Shift+N");
        h.work();
        let row_point = h.label(&INPUT_LINE, "b.txt");
        h.hold("Shift");
        h.click_at(row_point, Button::Left);
        h.hold("");
        h.work();
        assert!(h.prompt().is_none());
        assert_eq!(h.tabs(), "*a.txt|!*b.txt");
    });
}

/// Выключенный regex убирает ошибку шаблона, и тот же текст ищется буквально.
#[test]
fn regex_switched_off_drops_the_error_and_finds_the_text_as_is() {
    in_both_orders(&[("a.txt", "a(b\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+F");
        h.key("Alt+R");
        h.type_in("a(b");
        h.work();
        let pattern_error = h
            .prompt()
            .unwrap()
            .pattern_error
            .clone()
            .expect("ошибка шаблона");
        assert!(
            shows_text(h, &pattern_error),
            "{pattern_error} {:?}",
            panel_texts(h)
        );
        assert_eq!(highlighted_matches(h, "a.txt"), []);
        h.key("Alt+R");
        h.work();
        assert_eq!(h.prompt().unwrap().pattern_error, None);
        assert!(!shows_text(h, &pattern_error));
        assert_eq!(highlighted_matches(h, "a.txt"), [(0, 0, 3)]);
    });
}

/// Заменяет `pattern` на `replacement` во всём проекте.
fn replace_in_project(h: &mut Harness, pattern: &str, replacement: &str) {
    h.key("Ctrl+Shift+R");
    h.key("Ctrl+A");
    h.type_in(replacement);
    h.key("Shift+Tab");
    h.key("Ctrl+A");
    h.type_in(pattern);
    h.advance_and_wake(TYPING_DELAY);
    h.work();
    assert_eq!(
        h.prompt().unwrap().rows.unwrap().count,
        2,
        "{:?}",
        panel_texts(h)
    );
    h.click_label(&INPUT_LINE, t(UiText::ReplaceAll));
    h.settle();
}

/// Закрытый файл не в UTF-8 записывается в своей кодировке. Если символа замены в ней нет, файл не
/// меняется, и об отказе сказано. Предпросмотр показывает первый файл списка, а он уже открыт.
#[test]
fn closed_file_not_in_utf8_is_written_in_its_encoding_or_left_alone() {
    in_both_orders(&[("a.txt", "булок\n")], |h| {
        let cp1251 = pepe_core::FileEncoding::named("windows-1251").unwrap();
        let to_cp1251 = |text: &str| encoded(text, cp1251);
        fs::write(h.path("z.txt"), to_cp1251(SAMPLE)).unwrap();
        h.open("a.txt", false);
        replace_in_project(h, "булок", "中");
        assert_eq!(fs::read(h.path("z.txt")).unwrap(), to_cp1251(SAMPLE));
        assert_eq!(h.text("z.txt"), "<закрыт>");
        let notice = h.notice();
        let is_refusal =
            |(message, tone): (&str, Tone)| message.contains("z.txt") && tone == Tone::Error;
        assert!(notice.is_some_and(is_refusal), "{notice:?}");
        h.key("Esc");
        h.open("a.txt", false);
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.txt"), "булок\n");
        replace_in_project(h, "булок", "пирожков");
        let replaced_text = SAMPLE.replace("булок", "пирожков");
        assert_eq!(
            fs::read(h.path("z.txt")).unwrap(),
            to_cp1251(&replaced_text)
        );
    });
}

/// Для каждой нарисованной в окошке строки `text` - раскрашена ли она.
fn line_colored(h: &Harness, text: &str) -> Vec<bool> {
    let items = h.exec.drawn(&INPUT_LINE).next().unwrap().items();
    let is_colored = items.iter().filter_map(|item| match item {
        Item::Text(row) if row.line().text() == text => {
            row.tint().map(|tint| !tint.spans.is_empty())
        }
        _ => None,
    });

    is_colored.collect()
}

/// Найденная строка вкладки сразу раскрашена её цветами, есть в ней правки или нет.
#[test]
fn found_line_of_a_tab_is_coloured_at_once() {
    in_both_orders(&[("a.rs", "fn foo() {}\n"), ("c.txt", "shown\n")], |h| {
        h.open("a.rs", false);
        h.open("c.txt", false);
        h.grep("foo");
        assert_eq!(line_colored(h, "fn foo() {}"), [true], "цвета вкладки");
        h.key("Esc");
        h.work();
        h.open("a.rs", false);
        h.key("Ctrl+Home");
        h.type_in("// ");
        h.settle();
        assert!(h.is_dirty("a.rs"));
        h.open("c.txt", false);
        h.parsed();
        h.grep("fn");
        assert_eq!(line_colored(h, "// fn foo() {}"), [true]);
        assert!(h.parsed().is_empty(), "файл с диска не разбирается");
    });
}

/// В открытом файле ищется текст вкладки с несохранёнными правками, как и заменяется в нём. После
/// правки или её отмены прежний список устаревает.
#[test]
fn edited_tab_is_searched_instead_of_its_file() {
    in_both_orders(&[("a.txt", "старое\n"), ("b.txt", "б\n")], |h| {
        h.open("a.txt", false);
        h.grep("нов");
        h.work();
        assert_eq!(h.prompt().unwrap().rows.unwrap().count, 0);
        h.key("Esc");
        h.type_in("новое ");
        h.settle();
        let reopen = |h: &mut Harness| {
            h.key("Ctrl+Shift+F");
            h.advance_and_wake(TYPING_DELAY);
            h.work();
        };
        reopen(h);
        assert_eq!(h.prompt().unwrap().rows.unwrap().count, 1);
        assert!(shows_text(h, "новое старое"), "{:?}", panel_texts(h));
        h.key("Esc");
        h.key("Ctrl+Z");
        h.settle();
        assert!(!h.is_dirty("a.txt"));
        reopen(h);
        assert_eq!(h.prompt().unwrap().rows.unwrap().count, 0);
    });
}

/// Если список обрезан по пределу, в сводке после числа стоит "+", а пока поиск идёт, там "поиск…".
#[test]
fn cut_list_is_reported_with_a_plus_and_the_search_in_progress_too() {
    let long_text = "x\n".repeat(MAX_LINES + 1);
    in_both_orders(&[("a.txt", &long_text), ("c.txt", "shown\n")], |h| {
        h.open("c.txt", false);
        h.key("Ctrl+Shift+F");
        h.type_in("x");
        h.advance_and_wake(TYPING_DELAY);
        assert!(shows_text(h, t(UiText::Searching)), "{:?}", panel_texts(h));
        h.work();
        let rows = h.prompt().unwrap().rows.unwrap();
        let summary = Phrase::MatchesInFiles {
            matches: rows.count,
            has_more: true,
            files: 1,
        };
        assert_eq!(rows.count, MAX_LINES);
        assert!(shows_text(h, &summary.to_string()), "{:?}", panel_texts(h));
    });
}

#[test]
fn incomplete_search_says_so_even_when_nothing_is_found() {
    for text in ["shown", "нет такого"] {
        in_both_orders(&[("c.txt", "shown\n")], |h| {
            h.cut_searches_short();
            h.key("Ctrl+Shift+F");
            h.type_in(text);
            h.advance_and_wake(TYPING_DELAY);
            h.settle();
            assert!(
                shows_text(h, t(UiText::SearchIncomplete)),
                "{:?}",
                panel_texts(h)
            );
        });
    }
}

/// Отмена и повтор в строке поиска относятся к набранному в ней, а правок вкладки не трогают.
#[test]
fn undo_in_the_search_line_leaves_the_edited_tab_alone() {
    in_both_orders(&[("a.rs", "a\n")], |h| {
        h.open("a.rs", false);
        h.key("b");
        h.key("Ctrl+F");
        h.key("x");
        h.work();
        h.key("Ctrl+Z");
        h.work();
        assert_eq!(h.prompt().unwrap().text, "");
        h.key("Ctrl+Z");
        h.work();
        assert_eq!((h.text("a.rs"), h.is_dirty("a.rs")), ("ba\n".into(), true));
        assert!(h.prompt().is_some());
        h.key("Ctrl+Y");
        h.work();
        assert_eq!(h.prompt().unwrap().text, "x");
        assert_eq!(h.text("a.rs"), "ba\n");
    });
}

/// Смена проекта закрывает строку поиска. Список файлов прежнего проекта, прочитанный уже после
/// смены, отброшен, и в новом списке только файлы нового.
#[test]
fn project_switch_drops_the_search_and_the_late_files_of_the_former_project() {
    let files = [("a.txt", "foo"), ("src/c.txt", "foo"), ("src/d.txt", "d")];
    in_both_orders(&files, |h| {
        h.grep("foo");
        h.work();
        h.key("Esc");
        h.key("Ctrl+Shift+N");
        let late_works = h.run_works();
        let root = h.path("src");
        h.exec.set_project(root.clone());
        h.settle();
        assert_eq!(h.see::<Project>(&()), Some(&root));
        assert!(h.prompt().is_none());
        h.finish(late_works);
        h.settle();
        assert!(h.prompt().is_none());
        h.key("Ctrl+Shift+N");
        h.work();
        assert_eq!(h.prompt().unwrap().kind, SearchKind::File);
        assert_eq!(
            h.prompt().unwrap().rows.unwrap().count,
            2,
            "{:?}",
            panel_texts(h)
        );
        assert!(!shows_text(h, "a.txt"), "{:?}", panel_texts(h));
        h.key("Esc");
        h.key("Ctrl+Shift+F");
        assert_eq!(
            h.prompt().unwrap().rows.unwrap().count,
            0,
            "найденное забыто"
        );
    });
}

/// Обход проекта оборван на пределе: итог замены говорит, что просмотрено не всё.
#[test]
fn replacement_in_a_truncated_project_says_so() {
    in_both_orders(&[("a.txt", "раз\n"), ("b.txt", "раз\n")], |h| {
        h.truncate_scans();
        replace_in_project(h, "раз", "два");
        let done = Phrase::Replaced { count: 2, files: 2 };
        let expected = Phrase::ReplaceTruncated(done.into()).to_string();
        assert_eq!(h.notice(), Some((expected.as_str(), Tone::Plain)));
        assert_eq!(h.on_disk("b.txt"), "два\n");
    });
}

/// Окно ниже самой панели поиска: строк списка в нём нет, и поверх подвала они не рисуются.
#[test]
fn list_without_a_room_draws_no_rows() {
    in_both_orders(&[("c.txt", "shown here\n")], |h| {
        h.grep("shown");
        h.settle();
        // Имя файла стоит в заголовке предпросмотра и в строке списка; в низком окне нет ни того, ни
        // другого.
        let names = |h: &Harness| {
            let texts = panel_texts(h).into_iter();

            texts.filter(|text| text == "c.txt").count()
        };
        assert_eq!(names(h), 2);
        h.resize(1000.0, 200.0);
        assert_eq!(names(h), 0, "{:?}", panel_texts(h));
    });
}

/// Номер строки из шести цифр помещается в списке целиком.
#[test]
fn long_line_number_stays_inside_the_list() {
    let text = format!("{}shown\n", "\n".repeat(123_455));
    in_both_orders(&[("c.txt", &text)], |h| {
        h.grep("shown");
        h.settle();
        let list = h.exec.drawn(&INPUT_LINE).next().unwrap();
        // Левый край подложки выбранной строки, в которой стоит номер.
        let mut row_left = 0.0;
        for item in list.items() {
            match item {
                Item::Round { edges, .. } => row_left = edges.0,
                Item::Text(row) if row.line().text() == "123456" => {
                    let left = row.at().0;

                    return assert!(left >= row_left, "{left} {row_left}");
                }
                _ => {}
            }
        }
        panic!("номера нет: {:?}", panel_texts(h));
    });
}

/// Файлы, под которыми стоит по нескольку найденных.
const SEVERAL_FILES: &[(&str, &str)] = &[
    ("a.txt", "id\nid\n"),
    ("b.txt", "\nid\nid\n"),
    ("c.txt", "id\n"),
];

fn search_several(h: &mut Harness) {
    h.resize(1300.0, 800.0);
    h.key("Ctrl+Shift+F");
    h.key("Ctrl+A");
    h.type_in("id");
    h.advance_and_wake(TYPING_DELAY);
    h.settle();
}

fn selected_match(h: &Harness) -> usize {
    h.prompt().unwrap().rows.unwrap().selected
}

#[test]
fn f4_opens_the_found_place_like_enter() {
    in_both_orders(SEVERAL_FILES, |h| {
        for key in ["Enter", "F4"] {
            search_several(h);
            h.key("Alt+Down");
            h.settle();
            h.key(key);
            h.settle();
            assert!(h.prompt().is_none(), "{key}");
            assert_eq!(h.tabs(), "!*b.txt|", "{key}");
            assert_eq!(h.caret_line_column("b.txt"), (1, 0), "{key}");
            h.key("Ctrl+W");
            h.settle();
        }
        // Фокус в предпросмотре клавишу не отнимает, а её удержание ничего не открывает.
        search_several(h);
        let place = h.code("a.txt", (0, 0));
        h.click_at(place, Button::Left);
        h.repeat("F4");
        h.settle();
        assert!(h.prompt().is_some());
        h.key("F4");
        h.settle();
        assert!(h.prompt().is_none());
        assert_eq!(h.tabs(), "!*a.txt|");
    });
}

/// Найденное правее видимых колонок: предпросмотр прокручен к нему вбок.
#[test]
fn preview_shows_a_match_far_in_its_line() {
    let line = format!("{}id\n", "- ".repeat(300));
    in_both_orders(&[("a.txt", &*line), ("b.txt", "id\n")], |h| {
        h.configure(|settings| settings.wrap = false);
        search_several(h);
        let left = |h: &Harness, name: &str| {
            let viewport = h.see::<crate::texts::view::Viewport>(&h.path(name));

            viewport.expect("предпросмотр").left
        };
        // Найденное стоит в ячейках 600-601.
        assert!(
            (500.0..600.0).contains(&left(h, "a.txt")),
            "{}",
            left(h, "a.txt")
        );
        h.key("Down");
        h.settle();
        assert_eq!(left(h, "b.txt"), 0.0);
    });
}

#[test]
fn button_over_the_preview_opens_the_found_place() {
    in_both_orders(SEVERAL_FILES, |h| {
        search_several(h);
        h.key("Down");
        h.settle();
        let button = h.label(&INPUT_LINE, t(UiText::OpenButton));
        h.exec.move_pointer(button);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(button, Button::Left);
        h.settle();
        assert!(h.prompt().is_none());
        assert_eq!(h.caret_line_column("a.txt"), (1, 0));
        // Без найденного нет ни кнопки, ни действия клавиши.
        h.key("Ctrl+Shift+F");
        h.key("Ctrl+A");
        h.type_in("нет такого");
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        assert!(!shows_text(h, t(UiText::OpenButton)));
        h.key("F4");
        h.settle();
        assert!(h.prompt().is_some());
    });
}

/// Шаг по файлам ведёт к первому найденному в соседнем файле, а у крайнего остаётся на месте.
#[test]
fn alt_arrows_step_over_the_files() {
    in_both_orders(SEVERAL_FILES, |h| {
        search_several(h);
        h.key("Down");
        let mut steps = Vec::new();
        for key in [
            "Alt+Down", "Down", "Alt+Down", "Alt+Down", "Alt+Up", "Alt+Up", "Alt+Up",
        ] {
            h.key(key);
            h.settle();
            steps.push(selected_match(h));
        }
        assert_eq!(steps, [2, 3, 4, 4, 2, 0, 0]);
        assert_eq!(h.prompt().unwrap().text, "id");
    });
}

/// Имена файлов в списке - те же строки: страница проходит столько найденного, сколько видно, а имя
/// файла видно вместе с первым найденным в нём.
#[test]
fn page_does_not_pass_over_the_found() {
    let names: Vec<String> = (0..24).map(|index| format!("f{index:02}.txt")).collect();
    let files: Vec<_> = names.iter().map(|name| (&**name, "id\n")).collect();
    in_both_orders(&files, |h| {
        search_several(h);
        let shown_names = |h: &Harness| -> Vec<usize> {
            let shown = panel_texts(h);

            (0..names.len())
                .filter(|&index| shown.contains(&names[index]))
                .collect()
        };
        let mut seen = shown_names(h);
        let page = seen.len();
        let mut press_count = 0;
        while selected_match(h) + 1 < names.len() {
            press_count += 1;
            let selected = selected_match(h);
            h.key("PageDown");
            h.wait(1000);
            assert!(selected_match(h) > selected);
            seen.extend(shown_names(h));
        }
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), names.len(), "страница - {page}");
        // Одно найденное прежней страницы остаётся на виду.
        let expected_count = (names.len() - 1).div_ceil(page - 1);
        assert_eq!(press_count, expected_count, "страница - {page}");
        h.key("PageUp");
        h.key("PageUp");
        h.wait(1000);
        assert!(shown_names(h).contains(&selected_match(h)));
    });
}

/// Кнопка подвала и Ctrl+Shift+R открывают замену тому же запросу в той же области.
#[test]
fn search_turns_into_a_replacement_of_the_same() {
    in_both_orders(SEVERAL_FILES, |h| {
        search_several(h);
        h.key("Alt+K");
        h.type_in("b.*");
        h.advance_and_wake(TYPING_DELAY);
        h.settle();
        let button = h.label(&INPUT_LINE, t(UiText::ReplaceInProject));
        h.exec.move_pointer(button);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        // Фокус из предпросмотра уходит в поле замены.
        h.click_at(h.code("b.txt", (1, 0)), Button::Left);
        h.click_at(button, Button::Left);
        h.settle();
        let assert_same_search = |h: &Harness| {
            let prompt = h.prompt().unwrap();
            let shown = (prompt.text.as_str(), prompt.scope.as_str());
            assert_eq!((shown, prompt.rows.unwrap().count), (("id", "b.*"), 2));
        };
        let is_replace = |h: &Harness| h.prompt().unwrap().replacement.is_some();
        assert_same_search(h);
        assert!(is_replace(h) && h.prompt().unwrap().focused_field == 1);
        assert_eq!(h.focus(), INPUT_LINE);
        assert!(
            !shows_text(h, t(UiText::ReplaceInProject)),
            "замена уже открыта"
        );
        h.type_in("key");
        h.key("Ctrl+Shift+R");
        assert_same_search(h);
        assert!(!is_replace(h));
        h.key("Ctrl+Shift+R");
        assert_same_search(h);
        assert!(is_replace(h));
    });
}
