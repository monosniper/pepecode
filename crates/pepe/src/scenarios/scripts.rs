//! Сценарии письменностей: набор через метод ввода, строки справа налево, составные знаки и эмодзи,
//! невидимые символы.

use pepe_ui::draw::{DrawList, Item};

use super::{
    harness::{Harness, in_both_orders},
    texts::{carets_text, delete_on_disk},
};
use crate::{
    config::{msg::ConfigMsg, view::Style},
    exec::{
        input::Button,
        view::{AreaKey, Rect},
    },
    files::view::TREE,
    search::view::INPUT_LINE,
    status::view::STATUS_AREA,
    texts::view::{Row, Viewport},
};

const SIGNS: &str = include_str!("../../tests/data/символы.txt");
const ARABIC: usize = 6;
const HEBREW: usize = 7;
const HINDI: usize = 8;
const EMOJI: usize = 5;
const INVISIBLE: usize = 11;

fn row(h: &Harness, name: &str, line: usize) -> Row {
    let viewport = h.see::<Viewport>(&h.path(name)).unwrap();

    (viewport.rows.iter().find(|row| row.line == line))
        .unwrap()
        .clone()
}

/// Ячейки курсора перед каждым символом ряда и в его конце.
fn caret_cells(h: &Harness, name: &str, line: usize) -> Vec<usize> {
    let cell = h.see::<Viewport>(&h.path(name)).unwrap().grid.cell;
    let row = row(h, name, line);

    (row.from..=row.from + row.laid_line.text().chars().count())
        .map(|column| (row.char_edge(column) / cell).round() as usize)
        .collect()
}

/// Заливки цвета `color` в области: левый край и ширина в ячейках от начала текста и верх.
fn fills(h: &Harness, name: &str, color: u32) -> Vec<(i32, i32, i32)> {
    let viewport = h.see::<Viewport>(&h.path(name)).unwrap();
    let (cell, gutter) = (viewport.grid.cell, viewport.grid.gutter);
    let in_cells = |x: f32| (x / cell).round() as i32;
    let fills = exact_fills(h, name, color).into_iter();
    let fills = fills.map(|((left, right), top, _)| {
        let row = top / viewport.grid.line as i32;

        (in_cells(left - gutter), in_cells(right - left), row)
    });

    fills.collect()
}

fn selection(h: &Harness, name: &str) -> Vec<(i32, i32, i32)> {
    fills(h, name, h.see::<Style>(&()).unwrap().theme.selection)
}

/// Что показано в области, строка за строкой.
fn row_texts(h: &Harness, area: &AreaKey) -> Vec<String> {
    h.rows(area).into_iter().map(|(_, text)| text).collect()
}

/// Ставит курсор текста `name` щелчком и клавишей Home в начало строки `line`.
fn go_to_line(h: &mut Harness, name: &str, line: usize) {
    let point = h.at(&h.text_area(name), line, 0);
    h.click_at(point, Button::Left);
    h.key("Home");
}

fn caret_column(h: &Harness, name: &str) -> usize {
    let text = carets_text(h, name);

    text.split([':', '-']).nth(1).unwrap().parse().unwrap()
}

#[test]
fn composed_text_is_shown_at_the_caret_and_typed_when_confirmed() {
    in_both_orders(&[("a.txt", "abcd\nef\n")], |h| {
        h.open("a.txt", false);
        h.key("Right");
        h.key("Right");
        let old_caret = h.exec.text_caret().unwrap();
        h.compose("ni", 2);
        assert_eq!(
            (h.text("a.txt"), h.is_dirty("a.txt")),
            ("abcd\nef\n".into(), false)
        );
        assert!(row_texts(h, &h.text_area("a.txt")).contains(&"ni".into()));
        // Текст за курсором раздвинут, а сам курсор - внутри набираемого.
        let cell = f64::from(h.see::<Viewport>(&h.path("a.txt")).unwrap().grid.cell);
        assert_eq!(caret_cells(h, "a.txt", 0), [0, 1, 4, 5, 6]);
        let caret = h.exec.text_caret().unwrap();
        assert_eq!(((caret.x - old_caret.x) / cell).round(), 2.0);
        assert_eq!((caret.y, caret.height), (old_caret.y, old_caret.height));
        h.compose("你", 0);
        assert_eq!(caret_cells(h, "a.txt", 0), [0, 1, 4, 5, 6]);
        assert_eq!(h.exec.text_caret().unwrap().x, old_caret.x);
        h.compose("", 0);
        h.commit("你好");
        assert_eq!(h.text("a.txt"), "ab你好cd\nef\n");
        assert_eq!(caret_cells(h, "a.txt", 0), [0, 1, 2, 4, 6, 7, 8]);
        assert_eq!(carets_text(h, "a.txt"), "0:4");
        // Подтверждённое отменяется само по себе: набранное рядом клавишами остаётся.
        h.type_in("xy");
        h.commit("世界");
        h.commit("！");
        for expected in ["ab你好xy世界cd", "ab你好xycd", "ab你好cd", "abcd"] {
            h.key("Ctrl+Z");
            assert_eq!(h.text("a.txt"), format!("{expected}\nef\n"));
        }
        assert!(!h.is_dirty("a.txt"));
    });
}

#[test]
fn confirmed_text_replaces_the_selection_and_reaches_every_caret() {
    in_both_orders(&[("a.txt", "раз\nдва\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Alt+Down");
        h.key("Shift+Right");
        h.compose("か", 1);
        assert_eq!(
            h.text("a.txt"),
            "раз\nдва\n",
            "до подтверждения ничего не стёрто"
        );
        // Подтверждают и без пустого набора перед этим: неподтверждённое всё равно убрано.
        h.commit("か");
        assert_eq!(caret_cells(h, "a.txt", 1), [0, 2, 3, 4]);
        assert_eq!(h.text("a.txt"), "かаз\nかва\n");
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.txt"), "раз\nдва\n");
        assert_eq!(carets_text(h, "a.txt"), "0:1-0:0 1:1-1:0");
    });
}

#[test]
fn composition_is_dropped_when_the_caret_leaves() {
    in_both_orders(&[("a.txt", "abcd\nef\n")], |h| {
        h.open("a.txt", false);
        h.compose("ni", 2);
        assert!(!h.exec.take_dropped_composition());
        let point = h.code("a.txt", (1, 1));
        h.click_at(point, Button::Left);
        assert!(
            h.exec.take_dropped_composition(),
            "система узнаёт о прерванном наборе"
        );
        assert!(!h.exec.take_dropped_composition());
        assert_eq!(caret_cells(h, "a.txt", 0), [0, 1, 2, 3, 4]);
        assert_eq!(h.text("a.txt"), "abcd\nef\n");
        // Набор прерывает и строка ввода, которая взяла клавиши.
        h.compose("ni", 2);
        h.key("Ctrl+F");
        assert!(h.exec.take_dropped_composition());
        assert_eq!(caret_cells(h, "a.txt", 1), [0, 1, 2]);
        h.key("Esc");
        h.commit("你");
        assert_eq!(h.text("a.txt"), "abcd\ne你f\n");
        assert!(!h.exec.take_dropped_composition(), "набора не было");
        let point = h.code("a.txt", (0, 1));
        h.click_at(point, Button::Left);
        assert!(!h.exec.take_dropped_composition(), "набор уже подтверждён");
        // Пустой набор, когда ничего не набирают, - не нажатие: система шлёт его и сама.
        let frame_count = h.exec.frame_count();
        h.compose("", 0);
        assert_eq!(h.exec.frame_count(), frame_count);
    });
}

#[test]
fn composed_text_goes_to_the_field_in_focus() {
    in_both_orders(&[("a.txt", "x 你好 y\n")], |h| {
        h.open("a.txt", false);
        let text_caret = h.exec.text_caret().unwrap();
        h.key("Ctrl+F");
        h.type_in("q");
        h.key("Backspace");
        h.compose("nihao", 2);
        assert!(row_texts(h, &INPUT_LINE).contains(&"nihao".into()));
        assert_eq!(h.prompt().unwrap().text, "", "до подтверждения не ищут");
        let field_caret = h.exec.text_caret().unwrap();
        assert_ne!(field_caret, text_caret);
        h.compose("nihao", 5);
        assert!(h.exec.text_caret().unwrap().x > field_caret.x);
        h.compose("", 0);
        h.commit("你好");
        h.settle();
        assert_eq!(h.prompt().unwrap().text, "你好");
        assert_eq!(carets_text(h, "a.txt"), "0:4-0:2", "найденное выделено");
        h.commit("吗");
        h.key("Ctrl+Z");
        assert_eq!(
            h.prompt().unwrap().text,
            "你好",
            "по записи на подтверждение"
        );
        h.key("Esc");
        assert_eq!(h.text("a.txt"), "x 你好 y\n");
    });
}

#[test]
fn new_file_is_named_through_the_input_method() {
    in_both_orders(&[("a.txt", "")], |h| {
        h.open("a.txt", false);
        h.choose("a.txt");
        h.key("Shift+F6");
        h.compose("zi", 2);
        assert!(
            row_texts(h, &TREE).iter().any(|text| text.contains("zi")),
            "{:?}",
            row_texts(h, &TREE)
        );
        h.commit("字");
        h.key("Enter");
        h.settle();
        assert!(
            h.path("字.txt").exists() || h.path("a.txt字").exists(),
            "{:?}",
            h.tree()
        );
    });
}

#[test]
fn text_is_not_awaited_where_letters_go_nowhere() {
    in_both_orders(&[("a.txt", "a\n"), ("b.txt", "")], |h| {
        h.open("a.txt", false);
        assert!(h.exec.awaits_text());
        h.key("x");
        delete_on_disk(h, "a.txt");
        h.compose("ni", 2);
        assert!(!row_texts(h, &h.text_area("a.txt")).contains(&"ni".into()));
        h.commit("你");
        assert_eq!(h.text("a.txt"), "xa\n");
        // Вопрос о файле закрыт, и клавиши берёт дерево.
        std::fs::write(h.path("a.txt"), "xa\n").unwrap();
        h.watched(&["a.txt"]);
        h.settle();
        h.key("Alt+1");
        assert_eq!(h.focus(), TREE);
        assert!(!h.exec.awaits_text(), "в дереве не набирают");
        h.commit("你");
        assert_eq!(h.text("a.txt"), "xa\n");
        assert!(!row_texts(h, &STATUS_AREA).is_empty());
    });
}

#[test]
fn right_to_left_line_is_drawn_and_walked_as_it_is_read() {
    in_both_orders(&[("a.txt", "שלום abc\nx שלום y\n")], |h| {
        h.open("a.txt", false);
        // Первая строка читается справа: её начало - у правого края, а латиница - слева от букв.
        assert_eq!(caret_cells(h, "a.txt", 0), [8, 7, 6, 5, 4, 0, 1, 2, 0]);
        // Вторая - слева направо, и только слово в ней перевёрнуто.
        assert_eq!(caret_cells(h, "a.txt", 1), [0, 1, 6, 5, 4, 3, 6, 7, 8]);
        // Стрелка влево ведёт влево: в строке справа налево это к следующей букве.
        h.key("Left");
        assert_eq!(carets_text(h, "a.txt"), "0:1");
        h.key("Ctrl+Left");
        assert_eq!(carets_text(h, "a.txt"), "0:4");
        h.key("Right");
        assert_eq!(carets_text(h, "a.txt"), "0:3");
        h.key("End");
        assert_eq!(carets_text(h, "a.txt"), "0:8");
        h.key("Left");
        assert_eq!(
            carets_text(h, "a.txt"),
            "1:0",
            "за концом строки - следующая"
        );
        // В строке слева направо движение идёт по порядку символов.
        for column in [1, 2, 3] {
            h.key("Right");
            assert_eq!(caret_column(h, "a.txt"), column);
        }
        h.key("Backspace");
        assert_eq!(
            h.text("a.txt"),
            "שלום abc\nx לום y\n",
            "стёрта буква перед курсором"
        );
        h.key("Delete");
        assert_eq!(h.text("a.txt"), "שלום abc\nx ום y\n");
    });
}

#[test]
fn selection_of_a_mixed_line_covers_the_selected_letters() {
    in_both_orders(&[("a.txt", "ab שלום cd\n")], |h| {
        h.open("a.txt", false);
        for _ in 0..5 {
            h.key("Shift+Right");
        }
        // "ab " стоит слева, а две первые буквы слова - у его правого края.
        assert_eq!(selection(h, "a.txt"), [(0, 3, 0), (5, 2, 0)]);
        assert_eq!(carets_text(h, "a.txt"), "0:5-0:0");
        h.key("Shift+End");
        assert_eq!(selection(h, "a.txt"), [(0, 10, 0)]);
        // Щелчок ставит курсор к тому краю буквы, который ближе.
        let cell = f64::from(h.see::<Viewport>(&h.path("a.txt")).unwrap().grid.cell);
        let first_cell = h.at(&h.text_area("a.txt"), 0, 0).x;
        for (cells, column) in [
            (6.6, 3),
            (6.4, 4),
            (3.4, 7),
            (3.6, 6),
            (2.6, 3),
            (0.0, 0),
            (30.0, 10),
        ] {
            let edge = h.code("a.txt", (0, 0));
            let left = edge.x - cell / 4.0;
            let point = crate::exec::view::Point {
                x: left + cells * cell,
                ..edge
            };
            h.click_at(point, Button::Left);
            assert_eq!(caret_column(h, "a.txt"), column, "{cells} {first_cell}");
        }
        // Двойной щелчок выделяет слово под указателем.
        let point = h.code("a.txt", (0, 8));
        h.click_times(point, Button::Left, 2);
        assert_eq!(carets_text(h, "a.txt"), "0:10-0:8");
    });
}

#[test]
fn composed_text_opens_a_gap_in_a_right_to_left_line() {
    in_both_orders(&[("a.txt", "שלום\n")], |h| {
        h.open("a.txt", false);
        h.key("Left");
        h.compose("ab", 2);
        assert_eq!(caret_cells(h, "a.txt", 0), [6, 3, 2, 1, 0]);
        h.commit("בב");
        assert_eq!(h.text("a.txt"), "שבבלום\n");
    });
}

#[test]
fn caret_steps_over_whole_signs_of_the_sample() {
    in_both_orders(&[("a.txt", SIGNS)], |h| {
        h.open("a.txt", false);
        let steps = |h: &mut Harness, line: usize, count: usize| -> Vec<usize> {
            go_to_line(h, "a.txt", line);
            (0..15).for_each(|_| h.key("Right"));
            let first = caret_column(h, "a.txt");
            assert_eq!(first, 15);

            (0..count)
                .map(|_| {
                    h.key("Right");
                    caret_column(h, "a.txt") - first
                })
                .collect()
        };
        // Лица, оттенок кожи, флаг, семья, сердце с выбором вида, соединённые человек и ноутбук.
        assert_eq!(
            steps(h, EMOJI, 13),
            [1, 2, 3, 4, 6, 7, 9, 10, 17, 18, 20, 21, 24]
        );
        for expected_len in [21, 20, 18, 17, 10] {
            h.key("Backspace");
            assert_eq!(caret_column(h, "a.txt") - 15, expected_len);
        }
        for _ in 0..5 {
            h.key("Ctrl+Z");
        }
        assert_eq!(h.text("a.txt"), SIGNS);
        // Слоги хинди: "на", "ма", "сте" и пробел.
        let syllables = steps(h, HINDI, 4);
        assert_eq!(syllables.last(), Some(&7), "{syllables:?}");
        go_to_line(h, "a.txt", HINDI);
        (0..17).for_each(|_| h.key("Right"));
        h.key("Delete");
        let line = h.text("a.txt").lines().nth(HINDI).unwrap().to_owned();
        assert!(line.starts_with("Хинди:         नम दुनिया"), "{line}");
        h.key("Ctrl+Z");
        // Отдельный знак ударения стоит со своей основой - пробелом.
        go_to_line(h, "a.txt", 10);
        (0..22).for_each(|_| h.key("Right"));
        assert_eq!(caret_column(h, "a.txt"), 22);
        h.key("Shift+Right");
        assert_eq!(carets_text(h, "a.txt"), "10:24-10:22");
    });
}

#[test]
fn columns_of_wide_and_narrow_signs_are_even() {
    in_both_orders(&[("a.txt", SIGNS)], |h| {
        h.resize(1000.0, 800.0);
        h.open("a.txt", false);
        let edges = |line: usize| {
            let row = row(h, "a.txt", line);
            let bars = (row.laid_line.text().chars().enumerate()).filter(|(_, ch)| *ch == '|');

            bars.map(|(column, _)| row.char_edge(column).round())
                .collect::<Vec<_>>()
        };
        let expected = edges(14);
        assert_eq!(expected.len(), 2);
        for line in 15..18 {
            assert_eq!(edges(line)[..2], expected[..], "строка {line}");
        }
    });
}

#[test]
fn right_to_left_words_of_the_sample_are_reversed_and_the_rest_is_not() {
    in_both_orders(&[("a.txt", SIGNS)], |h| {
        h.open("a.txt", false);
        for (line, count) in [(ARABIC, 13), (HEBREW, 9)] {
            let cells = caret_cells(h, "a.txt", line);
            assert_eq!(cells[..15], (0..15).collect::<Vec<_>>());
            let word: Vec<usize> = (0..count).map(|index| 15 + count - index).collect();
            assert_eq!(cells[15..15 + count], word);
            let rest = &cells[15 + count..];
            assert!(rest.is_sorted() && rest[0] == 15 + count, "{rest:?}");
        }
    });
}

#[test]
fn invisible_signs_are_marked_unless_turned_off() {
    in_both_orders(&[("a.txt", SIGNS), ("b.txt", "a\u{202e}b\n")], |h| {
        h.open("a.txt", false);
        let warning = h.see::<Style>(&()).unwrap().theme.warning;
        let marks = |h: &Harness, name: &str| -> Vec<(i32, i32)> {
            let marks = fills(h, name, warning).into_iter();

            marks.map(|(left, _, row)| (left, row)).collect()
        };
        // Черта между "a" и "b" и две засечки; у соединителей в эмодзи и слогах отметок нет.
        let row = INVISIBLE as i32;
        assert_eq!(marks(h, "a.txt"), [(16, row); 3]);
        h.exec.send(ConfigMsg::Store(vec![(
            "invisible_characters".into(),
            Some("off".into()),
        )]));
        h.settle();
        assert_eq!(marks(h, "a.txt"), []);
        h.open("b.txt", false);
        assert_eq!(marks(h, "b.txt"), []);
        h.configure(|settings| settings.invisibles = true);
        assert_eq!(marks(h, "b.txt").len(), 3);
    });
}

/// Место курсора для окон метода ввода лежит в области, где набирают.
#[test]
fn place_of_the_caret_is_inside_the_area_that_takes_the_text() {
    in_both_orders(&[("a.txt", "abc\n")], |h| {
        h.open("a.txt", false);
        let is_inside = |h: &Harness, area: &AreaKey| {
            let Rect {
                x,
                y,
                width,
                height,
            } = crate::exec::place_of(&h.exec, area).unwrap();
            let caret = h.exec.text_caret().unwrap();

            (x..x + width).contains(&caret.x) && (y..y + height).contains(&caret.y)
        };
        h.key("End");
        assert!(is_inside(h, &h.text_area("a.txt")));
        // Погасший курсор места не теряет.
        let caret = h.exec.text_caret();
        h.wait(530);
        assert_eq!(h.exec.text_caret(), caret);
        h.key("Ctrl+F");
        assert!(is_inside(h, &INPUT_LINE));
    });
}

#[test]
fn wrapped_right_to_left_line_is_reversed_row_by_row() {
    let line = "שלום עולם ".repeat(30);
    in_both_orders(&[("a.txt", &line)], |h| {
        h.configure(|settings| settings.wrap = true);
        h.open("a.txt", false);
        let viewport = h.see::<Viewport>(&h.path("a.txt")).unwrap();
        assert!(viewport.rows.len() > 2);
        for row in &viewport.rows {
            let edges: Vec<f32> = (row.from..row.to).map(|it| row.char_edge(it)).collect();
            assert!(edges.is_sorted_by(|a, b| a > b), "{edges:?}");
            assert_eq!(edges[0], row.first_char_x + row.laid_line.width());
        }
        // Вниз курсор идёт по рядам, а в ряду стрелка влево ведёт влево.
        let second_row = viewport.rows[1].from;
        h.key("Down");
        assert_eq!(caret_column(h, "a.txt"), second_row);
        h.key("Left");
        assert_eq!(caret_column(h, "a.txt"), second_row + 1);
    });
}

/// Число после арабского слова читается одинаково, осталось ли слово в прошлом ряду или стоит рядом.
#[test]
fn wrapped_number_is_read_by_the_letters_of_the_row_before() {
    const NUMBER: &str = "123-456";
    let line = format!("{} مرحبا {NUMBER}", "x".repeat(20));
    in_both_orders(&[("a.txt", &line)], |h| {
        h.open("a.txt", false);
        let number_start = line.chars().count() - NUMBER.len();
        // Места знаков числа слева направо.
        let order = |h: &Harness| -> (usize, Vec<usize>) {
            let viewport = h.see::<Viewport>(&h.path("a.txt")).unwrap();
            let row = viewport.rows.last().unwrap();
            let mut columns: Vec<usize> = (number_start..number_start + NUMBER.len()).collect();
            let left = |column: usize| {
                row.laid_line
                    .char_ranges(column - row.from, column - row.from + 1)[0]
                    .0
            };
            columns.sort_by(|a, b| left(*a).total_cmp(&left(*b)));

            (row.from, columns)
        };
        let (_, whole_order) = order(h);
        assert_ne!(whole_order[0], number_start, "части числа переставлены");
        h.configure(|settings| settings.wrap = true);
        let mut width = 800.0;
        while order(h).0 != number_start {
            width -= 4.0;
            assert!(width > 300.0, "число не переносится отдельно");
            h.resize(width, 600.0);
            h.settle();
        }
        assert_eq!(order(h), (number_start, whole_order));
    });
}

#[test]
fn view_follows_the_caret_of_a_long_right_to_left_line() {
    let line = "שלום ".repeat(80);
    in_both_orders(&[("a.txt", &line)], |h| {
        h.open("a.txt", false);
        let left = |h: &Harness| h.see::<Viewport>(&h.path("a.txt")).unwrap().left;
        h.key("End");
        assert_eq!(left(h), 0.0, "конец строки - слева");
        h.key("Home");
        h.settle();
        h.wait(1000);
        let shown_from = left(h);
        assert!(shown_from > 100.0, "{shown_from}");
        let caret = h.exec.text_caret().unwrap();
        let place = crate::exec::place_of(&h.exec, &h.text_area("a.txt")).unwrap();
        assert!((place.x..place.x + place.width).contains(&caret.x));
    });
}

/// Куски строк слева направо и справа налево: латиница, иврит, цифры, арабский и скобки.
const MIXED: [&str; 2] = ["abc שלום 123 مرحبا (x) ", "שלום abc 123 مرحبا (x) "];
const LONG_LINE_LEN: usize = 100_000;

/// Курсор, его место и выделенные участки. Места - в ячейках от начала строки: у строки справа
/// налево оно справа.
fn caret_and_selection(h: &Harness, name: &str) -> (String, i32, Vec<(i32, i32)>) {
    let viewport = h.see::<Viewport>(&h.path(name)).unwrap();
    let grid = viewport.grid;
    let row = row(h, name, 0);
    let in_cells = |x: f32| (x / grid.cell).round() as i32;
    let width = in_cells(row.laid_line.width());
    let is_right_to_left = row.laid_line.caret_at(-1.0) > 0;
    let from_start = |cell: i32| if is_right_to_left { width - cell } else { cell };
    let caret = in_cells(row.char_edge(caret_column(h, name)));
    let shift = in_cells(grid.shift);
    let ranges = selection(h, name).into_iter().map(|(left, width, _)| {
        let edges = (from_start(left + shift), from_start(left + shift + width));

        (edges.0.min(edges.1), edges.0.max(edges.1))
    });
    let mut selected_ranges: Vec<(i32, i32)> = ranges.collect();
    selected_ranges.sort_unstable();

    (carets_text(h, name), from_start(caret), selected_ranges)
}

#[test]
fn long_mixed_line_behaves_like_a_short_one() {
    for words in MIXED {
        let word_len = words.chars().count();
        let (short, long) = (words.repeat(20), words.repeat(LONG_LINE_LEN / word_len));
        in_both_orders(&[("short.txt", &short), ("long.txt", &long)], |h| {
            h.resize(1000.0, 600.0);
            let mut steps_by_file = Vec::new();
            for name in ["short.txt", "long.txt"] {
                h.open(name, false);
                h.key("Home");
                let mut steps = Vec::new();
                for shortcut in [
                    "Right",
                    "Left",
                    "Left",
                    "Left",
                    "Right",
                    "Ctrl+Left",
                    "Ctrl+Right",
                    "ש",
                    "a",
                    "1",
                    "ب",
                    "Backspace",
                    "Ctrl+Z",
                    "Ctrl+Z",
                ] {
                    for _ in 0..3 {
                        h.key(shortcut);
                        h.settle();
                        h.wait(1000);
                        steps.push((shortcut, caret_and_selection(h, name)));
                    }
                }
                h.key("Home");
                for shortcut in ["Shift+Left", "Shift+Right", "Ctrl+Shift+Left"] {
                    for _ in 0..12 {
                        h.key(shortcut);
                        steps.push((shortcut, caret_and_selection(h, name)));
                    }
                }
                // Щелчок ставит курсор у буквы под указателем, а протяжка выделяет до неё.
                for column in [2, 6, 11, 16, 20, 30] {
                    let start = h.code(name, (0, column));
                    let end = h.code(name, (0, column + 9));
                    h.click_at(start, Button::Left);
                    steps.push(("щелчок", caret_and_selection(h, name)));
                    h.wait(1000);
                    h.exec.move_pointer(start);
                    h.exec.press(start, Button::Left);
                    h.exec.move_pointer(end);
                    h.exec.release(end, Button::Left);
                    steps.push(("протяжка", caret_and_selection(h, name)));
                    h.wait(1000);
                }
                steps_by_file.push(steps);
            }
            for (short, long) in steps_by_file[0].iter().zip(&steps_by_file[1]) {
                assert_eq!(short, long);
            }
        });
    }
}

#[test]
fn caret_is_visible_all_along_a_long_mixed_line() {
    for words in MIXED {
        let word_len = words.chars().count();
        let half = words.repeat(LONG_LINE_LEN / 2 / word_len);
        let line = format!("{half}игла{half}");
        let middle = half.chars().count();
        in_both_orders(&[("a.txt", &line)], |h| {
            h.open("a.txt", false);
            let assert_caret_at = |h: &mut Harness, column: usize| {
                h.settle();
                h.wait(1000);
                assert_eq!(caret_column(h, "a.txt"), column);
                let place = crate::exec::place_of(&h.exec, &h.text_area("a.txt")).unwrap();
                let caret = h.exec.text_caret().unwrap();
                assert!(
                    (place.x..place.x + place.width).contains(&caret.x),
                    "{column}"
                );
            };
            h.key("Home");
            assert_caret_at(h, 0);
            h.key("End");
            assert_caret_at(h, line.chars().count());
            h.key("Ctrl+F");
            h.type_in("игла");
            h.settle();
            h.key("Esc");
            // Найденное выделено, курсор - за ним.
            assert_caret_at(h, middle + 4);
            // Найденное показано у края, под полосой прокрутки. В окне шире полоса от него отходит.
            h.resize(1200.0, 600.0);
            let point = h.code("a.txt", (0, middle + 2));
            h.click_at(point, Button::Left);
            h.key("א");
            assert_caret_at(h, middle + 3);
            assert!(h.text("a.txt").contains("игאла"));
        });
    }
}

#[test]
fn wrapped_long_mixed_line_is_reordered_row_by_row() {
    let line = MIXED[1].repeat(LONG_LINE_LEN / MIXED[1].chars().count());
    in_both_orders(&[("a.txt", &line)], |h| {
        h.configure(|settings| settings.wrap = true);
        h.open("a.txt", false);
        h.key("Ctrl+End");
        h.settle();
        h.wait(1000);
        let viewport = h.see::<Viewport>(&h.path("a.txt")).unwrap();
        assert!(viewport.rows.len() > 2);
        assert!(viewport.rows.iter().all(|row| row.laid_line.is_reordered()));
    });
}

#[test]
fn found_words_are_marked_where_their_letters_are() {
    in_both_orders(&[("a.txt", "ab שלום cd\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+F");
        h.type_in("b ש");
        h.settle();
        assert_eq!(carets_text(h, "a.txt"), "0:4-0:1");
        // "b " стоит слева, а первая буква слова - у его правого края.
        assert_eq!(selection(h, "a.txt"), [(1, 2, 0), (6, 1, 0)]);
        let match_color = h.see::<Style>(&()).unwrap().theme.found;
        assert_eq!(fills(h, "a.txt", match_color), [(1, 2, 0), (6, 1, 0)]);
    });
}

/// Найденное отмечено под своими буквами и в продолжении перенесённой строки, и при сдвиге вбок.
#[test]
fn found_words_are_marked_in_wrapped_and_shifted_lines() {
    let line = format!("\t{}игла{}", "слово ".repeat(40), " слово".repeat(40));
    in_both_orders(&[("a.txt", &line)], |h| {
        h.open("a.txt", false);
        for is_wrapped in [false, true] {
            h.configure(|settings| settings.wrap = is_wrapped);
            h.key("Ctrl+F");
            h.key("Ctrl+A");
            h.type_in("игла");
            h.settle();
            h.wait(1000);
            let viewport = h.see::<Viewport>(&h.path("a.txt")).unwrap();
            assert_eq!(viewport.left > 0.0, !is_wrapped);
            let start = viewport.find((0, 241)).unwrap();
            let match_color = h.see::<Style>(&()).unwrap().theme.found;
            let mut marks = exact_fills(h, "a.txt", match_color);
            marks.retain(|(edges, ..)| edges.0 < edges.1);
            let [((left, right), top, _)] = marks[..] else {
                panic!("{marks:?}");
            };
            assert!((f64::from(left) - start.x).abs() < 0.01, "{left} {start:?}");
            assert_eq!(((right - left) / viewport.grid.cell).round(), 4.0);
            assert_eq!(f64::from(top), start.y);
            h.key("Esc");
        }
    });
}

/// Заливки области текста цвета `color`: края, верх и высота в точках.
fn exact_fills(h: &Harness, name: &str, color: u32) -> Vec<((f32, f32), i32, usize)> {
    let area = h.text_area(name);
    let place = crate::exec::place_of(&h.exec, &area).unwrap().area();
    let items = h.exec.drawn(&area).flat_map(DrawList::placed);

    (items.filter_map(|(corner, item)| match item {
        Item::Fill {
            edges,
            top,
            height,
            color: item_color,
        } if *item_color == color => {
            let left = corner.0 as f32 - place.left as f32;
            let top = corner.1 as i32 - place.top as i32 + top;

            Some(((left + edges.0, left + edges.1), top, *height))
        }
        _ => None,
    }))
    .collect()
}

#[test]
fn composed_text_is_underlined_and_holds_the_caret() {
    in_both_orders(&[("a.txt", "ж\nabcd\n")], |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Alt+Down");
        let theme = h.see::<Style>(&()).unwrap().theme;
        let viewport = h.see::<Viewport>(&h.path("a.txt")).unwrap();
        let (cell, line_height) = (viewport.grid.cell, viewport.grid.line);
        let start = viewport.find((1, 0)).unwrap().x as f32;
        // Того же цвета черта у номера строки и отметка на полосе прокрутки.
        let carets = |h: &Harness| -> Vec<_> {
            let fills = exact_fills(h, "a.txt", theme.cursor).into_iter();

            fills
                .filter(|(edges, _, height)| edges.0 >= start && *height == line_height)
                .collect()
        };
        let bar = |cells: f32, row: i32| {
            let left = start + cells * cell;

            ((left, left + 2.0), row * line_height as i32, line_height)
        };
        assert_eq!(carets(h), [bar(0.0, 0), bar(0.0, 1)]);
        // Набор - у главного курсора, добавленного последним.
        for (caret, cells) in [(0, 0.0), (1, 1.0), (3, 3.0), (9, 3.0)] {
            h.compose("nih", caret);
            assert_eq!(carets(h), [bar(0.0, 0), bar(cells, 1)], "{caret}");
        }
        let underline = ((start, start + 3.0 * cell), 2 * line_height as i32 - 2, 1);
        assert_eq!(exact_fills(h, "a.txt", theme.text), [underline]);
        let texts = h.rows(&h.text_area("a.txt"));
        let (place, _) = texts.iter().find(|(_, text)| text == "nih").unwrap();
        let area = crate::exec::place_of(&h.exec, &h.text_area("a.txt")).unwrap();
        assert_eq!((place.x - area.x) as f32, start);
    });
}

#[test]
fn mark_of_an_invisible_sign_is_a_bar_with_serifs() {
    in_both_orders(&[("a.txt", "x\nab\u{200b}c\n")], |h| {
        h.open("a.txt", false);
        let warning = h.see::<Style>(&()).unwrap().theme.warning;
        let viewport = h.see::<Viewport>(&h.path("a.txt")).unwrap();
        let left = viewport.find((1, 2)).unwrap().x.round() as f32;
        let (top, height) = (viewport.grid.line as i32, viewport.grid.line);
        let serif = (left - 2.0, left + 3.0);
        assert_eq!(
            exact_fills(h, "a.txt", warning),
            [
                ((left, left + 1.0), top, height),
                (serif, top, 1),
                (serif, top + height as i32 - 1, 1)
            ]
        );
    });
}

/// Выделенный перевод строки справа налево показан ячейкой справа от текста.
#[test]
fn selected_line_break_of_a_right_to_left_line_is_shown() {
    in_both_orders(&[("a.txt", "אבג\nab\n")], |h| {
        h.open("a.txt", false);
        h.key("Shift+Down");
        assert_eq!(selection(h, "a.txt"), [(0, 3, 0), (3, 1, 0)]);
    });
}

/// Набор в конце длинной строки - сдвинутой вбок и перенесённой: он стоит у курсора.
#[test]
fn composed_text_stands_at_the_caret_of_a_long_line() {
    in_both_orders(&[("a.txt", &"z".repeat(180))], |h| {
        h.open("a.txt", false);
        h.key("End");
        for mode in ["без переноса", "с переносом"] {
            let viewport = h.see::<Viewport>(&h.path("a.txt")).unwrap();
            let cell = f64::from(viewport.grid.cell);
            assert!(viewport.rows.last().unwrap().from > 0);
            for column in [180, 170] {
                let caret = h.exec.text_caret().unwrap();
                h.compose("ni", 1);
                let area = h.text_area("a.txt");
                let rows = h.rows(&area);
                let (preedit, _) = rows.iter().find(|(_, text)| text == "ni").unwrap();
                assert!(
                    (preedit.x - caret.x).abs() < 1.0,
                    "{mode}, {column}: {preedit:?} {caret:?}"
                );
                let composing = h.exec.text_caret().unwrap();
                assert_eq!((composing.y, preedit.y), (caret.y, caret.y));
                assert!((composing.x - caret.x - cell).abs() < 1.0, "{mode}");
                h.compose("", 0);
                assert_eq!(h.exec.text_caret().unwrap(), caret, "{mode}");
                (0..10).for_each(|_| h.key("Left"));
            }
            h.key("End");
            h.key("Alt+Z");
        }
    });
}

/// В длинной строке, прокрученной вбок, табы стоят на своих местах и после широкого знака.
#[test]
fn tabs_keep_their_places_when_the_line_is_scrolled_sideways() {
    let line = format!("漢b漢{}", "ab\tc".repeat(300));
    let files: &[(&str, &str)] = &[("a.txt", &format!("{line}\n"))];
    in_both_orders(files, |h| {
        h.open("a.txt", false);
        let whole_line = caret_cells_of_line(&line);
        h.key("End");
        h.settle();
        let row = row(h, "a.txt", 0);
        assert!(row.from > 0, "разложена часть строки");
        let shown_cells = caret_cells(h, "a.txt", 0);
        assert_eq!(
            shown_cells[..],
            whole_line[row.from..row.from + shown_cells.len()]
        );
    });
}

/// Ячейка перед каждым символом строки `line` и за последним, если показать её целиком.
fn caret_cells_of_line(line: &str) -> Vec<usize> {
    let mut end = 0;
    let mut cells = Vec::new();
    for grapheme in pepe_core::cells::graphemes(line, 0, pepe_core::TAB_WIDTH) {
        cells.push(grapheme.cell);
        end = grapheme.end;
    }
    cells.push(end);

    cells
}
