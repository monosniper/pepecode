//! Сценарии широких блоков предпросмотра Markdown: колесо и тачпад вбок над кодом и таблицей, полоса
//! прокрутки, выделение и ссылки в сдвинутом блоке, правка текста и смена ширины.

use pepe_lib::editor::scroll::{BAR_FADE, BAR_VISIBLE_TIME, TOUCHPAD_SPEED, WHEEL_LINES};
use pepe_ui::draw::Item;

use super::harness::{HEIGHT, Harness, WIDTH, in_both_orders, window};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Button, CursorIcon},
        view::{AreaKey, Point, Rect, WindowView},
    },
    preview::view::{PreviewState, preview_area},
    texts::view::Viewport,
};

/// Строка кода и ячейка таблицы, которые в предпросмотр не помещаются.
const CODE: &str = "aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk llll mmmm nnnn oooo end";
const CELL: &str = "очень длинная ячейка таблицы, которая в колонку предпросмотра не помещается";

/// Документ: заголовок, код, таблица со ссылкой в последней ячейке, узкий код. Номера широких
/// блоков - 1 и 2.
fn document() -> String {
    format!(
        "# Имя\n\n```\n{CODE}\n```\n\n| a | b |\n|---|---|\n| {CELL} | [ссылка](https://example.org) |\n\n```\nузкий\n```\n"
    )
}

const CODE_BLOCK: usize = 1;
const TABLE_BLOCK: usize = 2;

fn area(h: &Harness) -> AreaKey {
    preview_area(h.path("a.md"))
}

/// Место текста `text`, нарисованного в предпросмотре: у того, что обрезано, - вместе с невидимой
/// частью.
fn label_rect(h: &Harness, text: &str) -> Rect {
    let rows = h.rows(&area(h));
    let row = rows.iter().find(|(_, it)| it.contains(text));

    row.unwrap_or_else(|| panic!("{text}: {rows:?}")).0
}

/// Точка строки с текстом `text` посередине предпросмотра.
fn point_on(h: &Harness, text: &str) -> Point {
    let (label, preview) = (label_rect(h, text), preview_rect(h));

    Point {
        x: preview.x + preview.width / 2.0,
        y: label.y + label.height / 2.0,
    }
}

fn preview_rect(h: &Harness) -> Rect {
    let views = h.exec.views();

    views
        .place(&area(h))
        .expect("предпросмотр на экране")
        .1
        .rect
}

/// На сколько пикселей сдвинуто содержимое блока.
fn shift(h: &Harness, block: usize) -> f64 {
    let state = h.see::<PreviewState>(&h.path("a.md")).unwrap();
    let shifts = &state.wide_block_shifts;

    (shifts.iter().find(|(it, _)| *it == block)).map_or(0.0, |(_, left)| *left)
}

/// Верх и левый край самого текста.
fn text_origin(h: &Harness) -> (f64, f64) {
    let viewport = h.see::<Viewport>(&h.path("a.md")).unwrap();

    (viewport.top, viewport.left)
}

/// Ползунки в предпросмотре: место и непрозрачность.
fn thumbs(h: &Harness) -> Vec<(Rect, u32)> {
    let preview_area = area(h);
    let place = preview_rect(h);
    let (mut origins, mut thumbs) = (vec![(0.0, 0.0)], Vec::new());
    let mut lists = h.exec.drawn(&preview_area);
    for item in lists.next().unwrap().items() {
        let (x, y) = *origins.last().unwrap();
        match item {
            Item::BeginClip(clip) => origins.push((x + clip.left as f64, y + clip.top as f64)),
            Item::EndClip => _ = origins.pop(),
            Item::Pill {
                edges,
                top,
                height,
                alpha,
                ..
            } => {
                let width = (edges.1 - edges.0) as f64;
                let rect = Rect::new(x + edges.0 as f64, y + *top as f64, width, *height as f64);
                assert!(rect.x >= place.x && rect.x + width <= place.x + place.width);
                thumbs.push((rect, *alpha));
            }
            _ => {}
        }
    }

    thumbs
}

fn center(rect: Rect) -> Point {
    Point {
        x: rect.x + rect.width / 2.0,
        y: rect.y + rect.height / 2.0,
    }
}

/// Самый правый сдвиг блока под точкой `at`.
fn scroll_to_end(h: &mut Harness, at: Point) {
    h.wheel_sideways(at, 1000.0);
    h.wait(5000);
}

/// Колесо с Shift, колесо вбок и пальцы на тачпаде сдвигают только тот широкий блок, над которым
/// указатель. Ни текст, ни соседний блок, ни остальной документ не двигаются.
#[test]
fn sideways_wheel_moves_only_the_block_under_the_pointer() {
    in_both_orders(&[("a.md", &document())], |h| {
        h.open("a.md", false);
        let (code, table) = (point_on(h, CODE), point_on(h, CELL));
        let (code_left, title_left) = (label_rect(h, CODE).x, label_rect(h, "Имя").x);
        let cell = label_rect(h, CODE).width / CODE.len() as f64;
        h.hold("Shift");
        h.wheel(code, 1.0);
        h.hold("");
        let notch = shift(h, CODE_BLOCK);
        assert!((notch - WHEEL_LINES * cell).abs() < 0.01, "{notch} {cell}");
        // Прокрутка плавная: сначала блок нарисован на прежнем месте.
        assert_eq!(label_rect(h, CODE).x, code_left);
        assert!(h.exec.is_animating());
        h.wait(30);
        let moving_left = label_rect(h, CODE).x;
        assert!(moving_left < code_left && moving_left > code_left - notch);
        h.wait(5000);
        assert!((label_rect(h, CODE).x - (code_left - notch)).abs() <= 1.0);
        assert_eq!(shift(h, TABLE_BLOCK), 0.0);
        h.wheel_sideways(code, 1.0);
        h.wait(5000);
        assert!((shift(h, CODE_BLOCK) - 2.0 * notch).abs() < 0.01);
        h.touch(table, Some((-20.0, 5.0)));
        assert_eq!(
            shift(h, TABLE_BLOCK),
            20.0 * TOUCHPAD_SPEED,
            "пальцы - сразу"
        );
        assert!((shift(h, CODE_BLOCK) - 2.0 * notch).abs() < 0.01);
        assert_eq!(text_origin(h), (0.0, 0.0));
        assert_eq!(label_rect(h, "Имя").x, title_left);
    });
}

/// Сдвиг не выходит за края: справа виден конец строки с полем блока, слева - начало.
#[test]
fn block_stops_at_its_ends() {
    in_both_orders(&[("a.md", &document())], |h| {
        h.open("a.md", false);
        for (text, block) in [(CODE, CODE_BLOCK), (CELL, TABLE_BLOCK)] {
            let (at, start) = (point_on(h, text), label_rect(h, text).x);
            h.wheel_sideways(at, -5.0);
            h.wait(5000);
            assert_eq!(label_rect(h, text).x, start);
            scroll_to_end(h, at);
            assert!(shift(h, block) > 0.0);
            assert!((label_rect(h, text).x - (start - shift(h, block))).abs() <= 1.0);
            let end = shift(h, block);
            h.touch(at, Some((-50.0, 0.0)));
            assert_eq!(shift(h, block), end);
            h.touch(at, Some((1e5, 0.0)));
            assert_eq!(shift(h, block), 0.0);
        }
        let code = point_on(h, CODE);
        scroll_to_end(h, code);
        let (label, preview) = (label_rect(h, CODE), preview_rect(h));
        let right_gap = preview.x + preview.width - (label.x + label.width);
        assert!((20.0..60.0).contains(&right_gap), "{right_gap}");
    });
}

/// Над узким блоком и над заголовком движение вбок ничего не сдвигает, даже длинные строки самого
/// текста. Движение вниз над широким блоком прокручивает текст.
#[test]
fn sideways_over_a_narrow_block_moves_nothing() {
    let long_document = format!("{}{}", document(), "\nабзац\n".repeat(80));
    in_both_orders(&[("a.md", &long_document)], |h| {
        h.open("a.md", false);
        for text in ["узкий", "Имя"] {
            let at = point_on(h, text);
            h.wheel_sideways(at, 3.0);
            h.touch(at, Some((-50.0, 5.0)));
            h.hold("Shift");
            h.wheel(at, 3.0);
            h.hold("");
            h.wait(5000);
            assert_eq!(text_origin(h), (0.0, 0.0), "{text}");
            let state = h.see::<PreviewState>(&h.path("a.md")).unwrap();
            assert_eq!(state.wide_block_shifts, [], "{text}");
        }
        let code = point_on(h, CODE);
        h.wheel(code, 1.0);
        h.wait(5000);
        assert_eq!(text_origin(h), (WHEEL_LINES, 0.0));
        // С Ctrl колесо меняет размер кода, куда бы его ни вели.
        let code = point_on(h, CODE);
        h.hold("Ctrl");
        h.wheel_sideways(code, 1.0);
        h.hold("");
        assert_eq!(shift(h, CODE_BLOCK), 0.0);
    });
}

/// Содержимое широкого блока обрезано по его краям: и в поле справа, и в поле слева от него
/// остаётся фон.
#[test]
fn wide_block_is_cut_at_its_edges() {
    in_both_orders(&[("a.md", &document())], |h| {
        h.open("a.md", false);
        let background = h.exec.views().style().theme.background;
        let preview = preview_rect(h);
        for scroll_count in [0, 1] {
            for text in [CODE, CELL] {
                let at = point_on(h, text);
                for _ in 0..scroll_count {
                    h.wheel_sideways(at, 4.0);
                    h.wait(5000);
                }
                h.wait(5000);
                let pixels = h.pixels();
                let row = label_rect(h, text);
                let right = (preview.x + preview.width) as usize;
                let left = preview.x as usize + 10;
                for y in row.y as usize..(row.y + row.height) as usize {
                    let line = &pixels[y * WIDTH as usize..];
                    let margins = line[left..left + 12]
                        .iter()
                        .chain(&line[right - 31..right - 1]);
                    assert!(
                        margins.into_iter().all(|it| *it == background),
                        "{text} {y}"
                    );
                }
            }
        }
    });
}

/// После прокрутки у блока видна полоса, которая затем гаснет. Под указателем она видна снова,
/// ползунок тянут мышью, и клавиши остаются у текста.
#[test]
fn bar_of_the_block_fades_and_is_dragged() {
    in_both_orders(&[("a.md", &document())], |h| {
        h.open("a.md", false);
        for (text, block) in [(CODE, CODE_BLOCK), (CELL, TABLE_BLOCK)] {
            let at = point_on(h, text);
            assert_eq!(thumbs(h), []);
            h.touch(at, Some((-10.0, 0.0)));
            let (thumb, alpha) = thumbs(h)[0];
            assert_eq!((thumbs(h).len(), alpha), (1, 255));
            assert!(thumb.width > thumb.height, "лежит вдоль нижнего края");
            h.advance_and_wake(BAR_VISIBLE_TIME + BAR_FADE / 2);
            assert_eq!(thumbs(h)[0].1, 127);
            h.advance_and_wake(BAR_FADE);
            assert_eq!(thumbs(h), []);
            h.exec.move_pointer(center(thumb));
            assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
            assert_eq!(thumbs(h)[0].1, 255);
            let focus = h.focus();
            let press_point = center(thumbs(h)[0].0);
            let moved_point = Point {
                x: press_point.x + 40.0,
                ..press_point
            };
            let thumb_left = thumbs(h)[0].0.x;
            h.exec.press(press_point, Button::Left);
            h.exec.move_pointer(moved_point);
            assert!((thumbs(h)[0].0.x - thumb_left - 40.0).abs() <= 1.0);
            // Пока ползунок держат, указатель может уйти с полосы.
            let far_point = Point { x: 1e4, y: 0.0 };
            h.exec.move_pointer(far_point);
            let end = shift(h, block);
            h.exec.release(far_point, Button::Left);
            h.settle();
            assert_eq!(h.focus(), focus);
            h.exec.move_pointer(press_point);
            assert_eq!(shift(h, block), end, "отпущенный ползунок не тянется");
            scroll_to_end(h, at);
            assert_eq!(shift(h, block), end, "ползунок дотянули до конца");
            h.exec.move_pointer(at);
            h.advance_and_wake(BAR_VISIBLE_TIME + BAR_FADE);
        }
    });
}

/// Выделение мышью и ссылка в сдвинутом блоке - там, где они нарисованы. Ссылка за краем блока не
/// нажимается, а точка за краем указывает на ближний видимый символ.
#[test]
fn pointer_hits_what_the_shifted_block_shows() {
    in_both_orders(&[("a.md", &document())], |h| {
        h.open("a.md", false);
        let (code, table) = (point_on(h, CODE), point_on(h, CELL));
        // Полоса у нижнего края блока выделению не мешает.
        let bar_point = Point {
            y: label_rect(h, CODE).y + label_rect(h, CODE).height + 5.0,
            ..code
        };
        h.exec.press(code, Button::Left);
        h.exec.move_pointer(bar_point);
        assert_ne!(h.exec.cursor_icon(), CursorIcon::Pointer);
        assert_eq!(thumbs(h), []);
        h.exec.release(bar_point, Button::Left);
        h.wait(1000);
        scroll_to_end(h, code);
        let row = label_rect(h, CODE);
        let word_point = Point {
            x: row.x + row.width - 5.0,
            y: code.y,
        };
        h.click_times(word_point, Button::Left, 2);
        h.key("Ctrl+C");
        assert_eq!(h.copied_text().as_deref(), Some("end"));
        // Начало строки ушло за левый край: протяжка от него берёт только видимое.
        h.wait(5000);
        let before_block = Point {
            x: preview_rect(h).x + 12.0,
            y: code.y,
        };
        h.exec.press(before_block, Button::Left);
        h.exec.move_pointer(Point {
            x: row.x + row.width + 2.0,
            y: code.y,
        });
        h.exec.release(word_point, Button::Left);
        h.settle();
        h.key("Ctrl+C");
        let visible_text = h.copied_text().unwrap();
        assert!(CODE.ends_with(&visible_text) && visible_text.len() < CODE.len());

        let link = label_rect(h, "ссылка");
        let preview = preview_rect(h);
        assert!(link.x > preview.x + preview.width, "ссылка пока за краем");
        scroll_to_end(h, table);
        let link_point = center(label_rect(h, "ссылка"));
        h.exec.move_pointer(link_point);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(link_point, Button::Left);
        h.settle();
        assert_eq!(h.browsed_links(), ["https://example.org"]);
        // Ссылка наполовину за правым краем: в поле справа от таблицы её нет.
        h.wait(5000);
        let hidden_width = preview.x + preview.width - 16.0 - link_point.x;
        h.touch(table, Some((hidden_width / TOUCHPAD_SPEED, 0.0)));
        let link_point = center(label_rect(h, "ссылка"));
        assert!((link_point.x - (preview.x + preview.width - 16.0)).abs() <= 1.0);
        h.exec.move_pointer(link_point);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
    });
}

/// Сдвиг идёт за своим блоком, когда правка меняет номера блоков, и пропадает вместе с ним.
/// Укороченный блок не сдвинут дальше своего предела.
#[test]
fn shift_follows_its_block_through_edits() {
    in_both_orders(&[("a.md", &document())], |h| {
        h.open("a.md", false);
        let (code, table) = (point_on(h, CODE), point_on(h, CELL));
        scroll_to_end(h, code);
        scroll_to_end(h, table);
        let (code_shift, table_shift) = (shift(h, CODE_BLOCK), shift(h, TABLE_BLOCK));
        assert!(code_shift > 0.0 && table_shift > 0.0 && code_shift != table_shift);
        // Новый абзац сверху.
        h.click(&h.text_area("a.md"), 0, 0);
        h.key("я");
        h.key("Enter");
        h.key("Enter");
        h.settle();
        assert_eq!(shift(h, CODE_BLOCK + 1), code_shift);
        assert_eq!(shift(h, TABLE_BLOCK + 1), table_shift);
        assert_eq!(shift(h, CODE_BLOCK), 0.0);
        // Строка кода стала короче на 5 ячеек.
        let cell = label_rect(h, CODE).width / CODE.len() as f64;
        h.click(&h.text_area("a.md"), 5, 0);
        for _ in 0..5 {
            h.key("Delete");
        }
        h.settle();
        let clamped_shift = shift(h, CODE_BLOCK + 1);
        assert!((clamped_shift - (code_shift - 5.0 * cell)).abs() <= 1.0);
        assert_eq!(shift(h, TABLE_BLOCK + 1), table_shift);
        // Код удалён целиком: его сдвиг таблице не достаётся.
        h.click(&h.text_area("a.md"), 4, 0);
        for _ in 0..3 {
            h.key("Shift+Down");
        }
        h.key("Delete");
        h.settle();
        let state = h.see::<PreviewState>(&h.path("a.md")).unwrap();
        assert_eq!(state.wide_block_shifts, [(TABLE_BLOCK, table_shift)]);
    });
}

/// Ползунок держат, пока правка меняет номер блока: тянется тот же блок.
#[test]
fn held_bar_stays_with_its_block_through_an_edit() {
    in_both_orders(&[("a.md", &document())], |h| {
        h.open("a.md", false);
        let code = point_on(h, CODE);
        h.touch(code, Some((-10.0, 0.0)));
        let thumb = center(thumbs(h)[0].0);
        h.exec.press(thumb, Button::Left);
        let focus = h.focus();
        assert_eq!(focus, h.text_area("a.md"));
        for key in ["я", "Enter", "Enter"] {
            h.key(key);
        }
        h.settle();
        h.exec.move_pointer(Point { x: 1e4, ..thumb });
        assert!(shift(h, CODE_BLOCK + 1) > 100.0);
        assert_eq!(shift(h, CODE_BLOCK), 0.0);
        assert_eq!(shift(h, TABLE_BLOCK + 1), 0.0);
        h.exec.release(thumb, Button::Left);
    });
}

/// Сдвиг помнится, пока файл открыт: и под другой вкладкой, и при спрятанном предпросмотре. Когда
/// предпросмотр стал шире блока, сдвиг сброшен и после возврата ширины не появляется.
#[test]
fn shift_is_kept_until_the_block_fits() {
    in_both_orders(&[("a.md", &document()), ("b.rs", "")], |h| {
        h.open("a.md", false);
        let code = point_on(h, CODE);
        h.wheel_sideways(code, 2.0);
        let kept_shift = shift(h, CODE_BLOCK);
        h.wait(30);
        h.open("b.rs", false);
        assert!(!h.exec.is_animating(), "скрытый блок не движется");
        h.open("a.md", false);
        let stopped_shift = shift(h, CODE_BLOCK);
        assert!(stopped_shift > 0.0 && stopped_shift < kept_shift);
        assert_eq!(thumbs(h), []);
        h.key("Ctrl+Shift+V");
        h.key("Ctrl+Shift+V");
        assert_eq!(shift(h, CODE_BLOCK), stopped_shift);
        // Чуть шире: блок всё ещё не помещается, предел ближе.
        let code = point_on(h, CODE);
        scroll_to_end(h, code);
        let narrow_end = shift(h, CODE_BLOCK);
        let narrow_width = preview_rect(h).width;
        h.resize(WIDTH + 100.0, HEIGHT);
        let added_width = preview_rect(h).width - narrow_width;
        assert!(added_width > 0.0);
        assert!((shift(h, CODE_BLOCK) - (narrow_end - added_width)).abs() <= 1.0);
        // Мельче: пикселей у содержимого меньше, а места столько же.
        h.resize(WIDTH, HEIGHT);
        let code = point_on(h, CODE);
        scroll_to_end(h, code);
        h.exec.window(WindowView {
            scale: 0.8,
            ..window(WIDTH, HEIGHT)
        });
        let scaled_shift = shift(h, CODE_BLOCK);
        assert!(scaled_shift > 0.0 && scaled_shift < 0.8 * narrow_end);
        h.wheel_sideways(code, 5.0);
        assert_eq!(shift(h, CODE_BLOCK), scaled_shift, "сдвиг у предела");
        h.resize(WIDTH * 3.0, HEIGHT);
        h.resize(WIDTH, HEIGHT);
        assert_eq!(shift(h, CODE_BLOCK), 0.0);
        let state = h.see::<PreviewState>(&h.path("a.md")).unwrap();
        assert_eq!(state.wide_block_shifts, []);
    });
}

/// Закрытый файл сдвигов не оставляет, а паника предпросмотра прерывает только движение.
#[test]
fn panic_stops_the_block_and_closing_forgets_it() {
    in_both_orders(&[("a.md", &document())], |h| {
        h.open("a.md", false);
        let code = point_on(h, CODE);
        h.wheel_sideways(code, 4.0);
        h.wait(30);
        h.panic_at(ComponentId::Preview, ComponentCall::Handle, 0);
        h.key("Ctrl+Shift+V");
        h.settle();
        h.assert_panicked();
        assert!(!h.exec.is_animating());
        assert!(shift(h, CODE_BLOCK) > 0.0);
        h.key("Ctrl+W");
        h.open("a.md", false);
        assert_eq!(shift(h, CODE_BLOCK), 0.0);
    });
}
