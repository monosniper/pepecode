//! Переход к месту в файле запроса на слияние, где неизменённые строки свёрнуты, и прокрутка такого
//! файла до конца.

use pepe_ui::text::Phrase;

use super::{
    harness::Harness,
    vcs::{press, review_window, words},
};
use crate::{
    exec::place_of,
    texts::{
        msg::{JumpCause, JumpTarget, OpenParams, TextsMsg},
        view::{Row, Viewport, ViewportView},
    },
    widget::scroll::page_rows,
};

/// Изменённые строки: между соседними свёрнуто всё, кроме трёх строк у каждой.
const CHANGED: [usize; 6] = [8, 20, 32, 44, 56, LAST_CHANGED];
const LAST_CHANGED: usize = 88;
const LINE_COUNT: usize = 137;
/// Сколько строк свёрнуто под последним изменением, вместе с пустой в конце.
const TAIL: usize = LINE_COUNT - LAST_CHANGED - 3;
const FAR: &str = "far.txt";

/// Строки "строка 0" и дальше, в каждой - её номер.
fn text() -> String {
    (0..LINE_COUNT)
        .map(|line| format!("строка {line}\n"))
        .collect()
}

/// Запрос, в котором показан `a.txt`, а `far.txt` ещё не открывали.
fn both_requests(scenario: impl Fn(&mut Harness)) {
    let old = text();
    let change =
        |text: String, line| text.replace(&format!("строка {line}\n"), &format!("линия {line}\n"));
    let new = CHANGED.into_iter().fold(text(), change);
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let files = &[("a.txt", "а\n"), (FAR, &*old)];
        let changed = &[("a.txt", "б\n"), (FAR, &*new)];
        let mut h = review_window(files, changed, is_order_reversed);
        h.resize(1200.0, 700.0);
        h.settle();
        scenario(&mut h);
        h.check();
    }
}

fn open_at(h: &mut Harness, at: JumpTarget) {
    h.exec.send(TextsMsg::Open {
        path: h.path(FAR),
        at: Some(at),
        params: OpenParams {
            show: true,
            ..OpenParams::default()
        },
    });
    h.settle();
}

fn move_caret(h: &mut Harness, at: JumpTarget) {
    h.exec.send(TextsMsg::MoveCaret {
        path: h.path(FAR),
        at,
        cause: JumpCause::Jump,
    });
    h.settle();
}

fn viewport(h: &Harness) -> &ViewportView {
    h.see::<Viewport>(&h.path(FAR)).unwrap()
}

fn row(h: &Harness, line: usize) -> Option<&Row> {
    viewport(h).rows.iter().find(|row| row.line == line)
}

/// Сколько рядов помещается в тексте.
fn page(h: &Harness) -> usize {
    let height = place_of(&h.exec, &h.text_area(FAR)).unwrap().area().height;

    page_rows(height, viewport(h).grid.line)
}

/// В каком по счёту ряду экрана стоит строка `line`.
fn row_on_screen(h: &Harness, line: usize) -> usize {
    let row = row(h, line).unwrap_or_else(|| panic!("строки {line} не видно"));

    row.top as usize / viewport(h).grid.line
}

/// Подписи свёрнутого, сверху вниз.
fn folded(h: &Harness) -> Vec<String> {
    let is_label = |text: &String| text.ends_with("без изменений");

    words(h, &h.text_area(FAR))
        .into_iter()
        .filter(is_label)
        .collect()
}

fn label(count: usize) -> String {
    Phrase::UnchangedLines(count).to_string()
}

/// Последний ряд текста стоит у нижнего края, пустого места под ним меньше ряда.
fn assert_ends_at_the_edge(h: &Harness) {
    let viewport = viewport(h);
    assert_eq!(viewport.top, (viewport.total - page(h)) as f64);
}

/// Верх файла прокручен по его строкам, а потом выше места перехода свернулось больше экрана: место
/// остаётся на экране вместе со строками над ним.
#[test]
fn jump_into_a_new_file_shows_the_place_after_the_folds_come() {
    both_requests(|h| {
        open_at(h, (LAST_CHANGED + 1, 0).into());
        assert_eq!(h.caret_position(FAR).line, LAST_CHANGED + 1);
        assert!(row(h, LAST_CHANGED - 3).is_some(), "строки над местом");
        assert!(row(h, LAST_CHANGED + 1).is_some());
        assert_eq!(folded(h).last(), Some(&label(TAIL)), "низ не раскрыт");
        assert_ends_at_the_edge(h);
    });
}

/// Место в свёрнутом раскрывает только свой кусок и встаёт в середину экрана: и в файле, который
/// открывается, и в уже открытом.
#[test]
fn jump_into_the_folded_unfolds_that_block_only() {
    both_requests(|h| {
        let assert_landed = |h: &Harness, line: usize| {
            assert_eq!(h.caret_position(FAR).line, line);
            assert_eq!(row_on_screen(h, line), page(h) / 2, "середина экрана");
        };
        open_at(h, (110, 2).into());
        assert_landed(h, 110);
        let total = viewport(h).total;
        move_caret(h, (26, 0).into());
        assert_landed(h, 26);
        assert_eq!(viewport(h).total, total + 5 - 1, "раскрыты пять строк");
        move_caret(h, (LAST_CHANGED, 0).into());
        assert!(
            !folded(h).contains(&label(TAIL)),
            "раскрыто прошлым переходом"
        );
        assert!(folded(h).contains(&label(25)), "{:?}", folded(h));
    });
}

/// Поиск по файлу находит строку в свёрнутом и показывает её.
#[test]
fn search_in_the_file_unfolds_the_found() {
    both_requests(|h| {
        open_at(h, (LAST_CHANGED, 0).into());
        press(h, "Ctrl+F");
        h.type_in("строка 27");
        press(h, "Enter");
        h.settle();
        assert_eq!(h.caret_position(FAR).line, 27);
        assert_eq!(row_on_screen(h, 27), page(h) / 2);
    });
}

/// Место, которое и так видно, свёрток не меняет, и раскрытое пользователем остаётся раскрытым.
#[test]
fn jump_to_a_shown_place_keeps_the_folds() {
    both_requests(|h| {
        open_at(h, (LAST_CHANGED, 0).into());
        let total = viewport(h).total;
        move_caret(h, (LAST_CHANGED + 2, 0).into());
        assert_eq!(viewport(h).total, total);
        let area = h.text_area(FAR);
        h.click_label(&area, &label(25));
        h.settle();
        assert_eq!(viewport(h).total, total + 25 - 1);
        move_caret(h, (20, 0).into());
        move_caret(h, (LAST_CHANGED + 1, 0).into());
        assert_eq!(viewport(h).total, total + 25 - 1);
    });
}

/// После перехода текст прокрутили: сравнение, посчитанное потом, к месту перехода не возвращает.
#[test]
fn scrolled_text_does_not_return_to_the_place() {
    both_requests(|h| {
        open_at(h, (110, 0).into());
        let area = h.text_area(FAR);
        h.wheel(h.at(&area, 2, 3), -4.0);
        h.wait(1000);
        let (top, line) = (viewport(h).top, viewport(h).rows[0].line);
        let new = h.text(FAR).replace("строка 26\n", "линия 26\n");
        h.change_on_disk(FAR, &new);
        h.settle();
        assert_ne!(viewport(h).top, top, "рядов выше стало больше");
        assert_eq!(viewport(h).rows[0].line, line, "видно то же самое");
    });
}

/// Колесо не уводит текст за последний ряд, хотя в файле строк больше, чем рядов.
#[test]
fn folded_text_is_not_scrolled_past_its_end() {
    both_requests(|h| {
        open_at(h, (20, 0).into());
        let area = h.text_area(FAR);
        h.wheel(h.at(&area, 2, 3), 500.0);
        h.wait(2000);
        assert_ends_at_the_edge(h);
        assert_eq!(folded(h).last(), Some(&label(TAIL)));
        // Окно выросло: под последним рядом места не появляется.
        h.resize(1200.0, 760.0);
        h.settle();
        assert_ends_at_the_edge(h);
    });
}
