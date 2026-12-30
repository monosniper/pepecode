//! Сценарии предпросмотра справа от текста (Markdown, таблица, SVG): разбор после правок, выделение
//! и копирование, ссылки, картинки, масштаб SVG и граница, которой меняют ширину.

use pepe_lib::viewers::preview::MAX_PREVIEW_SIZE;
use pepe_ui::{
    draw::{
        DEFAULT_STYLE, Item,
        buttons::ZoomButton,
        parts::{PreviewSpot, Tone, ZoomState},
    },
    text::{LanguageChoice, Phrase, UiLanguage, UiText, t},
};

use super::{
    harness::{Harness, in_both_orders},
    viewers::PNG,
};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Button, DOUBLE_CLICK_TIME, HitSpot},
        view::{AreaKey, EDITOR, Place, PlaceId, Point, Rect},
    },
    preview::view::{
        DEFAULT_SHARE, MAX_SHARE, PreviewPane, PreviewPaneView, PreviewSelection, preview_area,
    },
    texts::view::Viewport,
};

const MD: &str = "# Заголовок\n\nАбзац со [ссылкой](https://example.org) и словом.\n\n- пункт\n";
const CSV: &str = "id;имя;сумма\n1;Иванов;10.5\n2;Петров;7\n";
const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"/>"#;

const FILES: &[(&str, &str)] = &[
    ("a.md", MD),
    ("a.rs", "fn main() {}\n"),
    ("a.csv", CSV),
    ("a.svg", SVG),
    ("bad.svg", "<svg"),
];

fn area(h: &Harness, name: &str) -> AreaKey {
    preview_area(h.path(name))
}

fn preview_view(h: &Harness) -> Option<PreviewPaneView> {
    h.see::<PreviewPane>(&()).cloned().flatten()
}

fn area_place(h: &Harness, area: &AreaKey) -> Rect {
    let views = h.exec.views();

    (views.place(area)).expect("предпросмотр показан").1.rect
}

/// Подписи, нарисованные в предпросмотре.
fn preview_texts(h: &Harness, name: &str) -> Vec<String> {
    h.rows(&area(h, name))
        .into_iter()
        .map(|(_, text)| text)
        .collect()
}

/// Примитивы предпросмотра.
fn preview_items(h: &Harness, name: &str) -> Vec<Item> {
    let area = area(h, name);
    let list = h.exec.drawn(&area).next().cloned().unwrap_or_default();

    list.items().to_vec()
}

/// Точка на подписи `text` предпросмотра: `ratio` 0 - левый край, 1 - правый.
fn label_point(h: &Harness, name: &str, text: &str, ratio: f64) -> Point {
    let rows = h.rows(&area(h, name));
    let (rect, _) = rows
        .iter()
        .find(|(_, it)| it == text)
        .unwrap_or_else(|| panic!("{text}: {rows:?}"));

    Point {
        x: rect.x + 1.0 + (rect.width - 2.0) * ratio,
        y: rect.y + rect.height / 2.0,
    }
}

/// Разобранный Markdown нарисован справа от текста, и текст из-за этого уже. Ctrl+Shift+V прячет
/// предпросмотр и показывает снова.
#[test]
fn markdown_stands_right_of_the_text_and_toggles() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        let narrow_text = text_place(h, "a.md");
        assert!(h.is_visible(&area(h, "a.md")));
        let pane_rect = pane_rect(h);
        assert_eq!(
            pane_rect.x,
            narrow_text.x + narrow_text.width,
            "справа вплотную"
        );
        assert!(preview_texts(h, "a.md").contains(&"Заголовок".to_owned()));
        h.key("Ctrl+Shift+V");
        assert_eq!(preview_view(h), None);
        assert!(!h.is_visible(&area(h, "a.md")));
        let wide_text = text_place(h, "a.md");
        assert_eq!(wide_text.width, narrow_text.width + pane_rect.width);
        h.key("Ctrl+Shift+V");
        assert!(h.is_visible(&area(h, "a.md")));
    });
}

fn text_place(h: &Harness, name: &str) -> Rect {
    let text_area = h.text_area(name);
    let place_id = PlaceId {
        area: text_area,
        parent: EDITOR,
    };

    h.see::<Place>(&place_id).unwrap().rect
}

/// Предпросмотр есть только у Markdown, таблицы и SVG и только в активной панели. Окошко поиска по
/// проекту его закрывает.
#[test]
fn preview_is_for_the_shown_text_of_the_active_pane_only() {
    in_both_orders(FILES, |h| {
        h.resize(1600.0, 800.0);
        h.open("a.rs", false);
        assert_eq!(preview_view(h), None);
        h.open("a.md", false);
        assert_eq!(preview_view(h).map(|it| it.is_separate_pane), Some(false));
        h.open("a.rs", true);
        assert_eq!(preview_view(h), None, "активна другая панель");
        assert!(!h.is_visible(&area(h, "a.md")));
        h.key("Ctrl+1");
        assert!(h.is_visible(&area(h, "a.md")));
        h.open("a.svg", true);
        assert!(h.is_visible(&area(h, "a.svg")));
        assert!(
            !h.is_visible(&area(h, "a.md")),
            "место - только у показанного"
        );
        h.key("Ctrl+Shift+F");
        assert_eq!(preview_view(h), None, "окошко поиска по проекту");
    });
}

/// Пока шёл разбор, текст правили: показан итог для прежней ревизии, затем разбирается последняя.
#[test]
fn parse_follows_the_text_typed_while_it_ran() {
    in_both_orders(&[("a.md", "текст\n")], |h| {
        h.open("a.md", false);
        h.key("а");
        let finished_parses = h.run_works();
        h.key("б");
        h.finish(finished_parses);
        h.settle();
        assert!(
            preview_texts(h, "a.md").contains(&"абтекст".to_owned()),
            "{:?}",
            preview_texts(h, "a.md")
        );
    });
}

/// Итог разбора, пришедший после закрытия вкладки, отброшен, а вновь открытый файл разбирается
/// заново.
#[test]
fn parse_of_a_closed_text_is_dropped() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        h.key("Ctrl+Shift+V");
        h.key("Ctrl+Shift+V");
        h.open("a.rs", false);
        h.open("a.md", false);
        h.key("Ctrl+W");
        h.settle();
        h.open("a.md", false);
        h.key("х");
        let finished_parses = h.run_works();
        h.key("Ctrl+Z");
        h.key("Ctrl+W");
        h.finish(finished_parses);
        h.settle();
        assert_eq!(preview_view(h), None);
        assert!(!h.is_visible(&area(h, "a.md")));
        h.open("a.md", false);
        assert!(preview_texts(h, "a.md").contains(&"Заголовок".to_owned()));
    });
}

/// Слишком большой файл не разбирается: на месте предпросмотра показано сообщение об этом.
#[test]
fn large_file_says_it_is_too_large() {
    let large_text = "строка\n".repeat(MAX_PREVIEW_SIZE / "строка\n".len() + 1);
    in_both_orders(&[("a.md", &large_text)], |h| {
        h.open("a.md", false);
        let message = Phrase::PreviewTooBig(MAX_PREVIEW_SIZE >> 10).to_string();
        let texts = preview_texts(h, "a.md");
        assert!(
            !texts.is_empty() && texts.iter().all(|it| message.contains(it.trim())),
            "{texts:?}"
        );
    });
}

/// Сообщение вместо предпросмотра переведено сразу после смены языка, а у текста, которого не видно, -
/// когда его покажут.
#[test]
fn message_instead_of_the_preview_follows_the_language() {
    let large_text = "строка\n".repeat(MAX_PREVIEW_SIZE / "строка\n".len() + 1);
    in_both_orders(&[("a.md", &large_text), ("b.md", &large_text)], |h| {
        h.open("a.md", false);
        h.open("b.md", false);
        let russian_texts = preview_texts(h, "b.md");
        h.configure(|settings| settings.ui_language = LanguageChoice::Fixed(UiLanguage::English));
        let message = Phrase::PreviewTooBig(MAX_PREVIEW_SIZE >> 10).to_string();
        let assert_translated = |h: &Harness, name: &str| {
            let texts = preview_texts(h, name);
            assert_ne!(texts, russian_texts, "{name}");
            assert!(
                !texts.is_empty() && texts.iter().all(|it| message.contains(it.trim())),
                "{name}: {texts:?}"
            );
        };
        assert_translated(h, "b.md");
        h.open("a.md", false);
        assert_translated(h, "a.md");
    });
}

/// Ctrl+C копирует видимый текст, выделенный мышью от заголовка до конца. Двойное нажатие выделяет
/// слово, тройное - абзац.
#[test]
fn drag_selects_and_ctrl_c_copies_the_shown_text() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        let drag_start = label_point(h, "a.md", "Заголовок", 0.0);
        let drag_end = label_point(h, "a.md", "пункт", 1.0);
        h.exec.press(drag_start, Button::Left);
        h.exec.move_pointer(drag_end);
        h.exec.release(drag_end, Button::Left);
        h.settle();
        assert_eq!(h.focus(), area(h, "a.md"));
        h.key("Ctrl+C");
        let whole_text = "Заголовок\n\nАбзац со ссылкой и словом.\n\nпункт";
        assert_eq!(h.copied_text().as_deref(), Some(whole_text));
        let word_point = label_point(h, "a.md", " и словом.", 0.6);
        h.click_times(word_point, Button::Left, 2);
        h.key("Ctrl+C");
        assert_eq!(h.copied_text().as_deref(), Some("словом"));
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.click_times(word_point, Button::Left, 3);
        h.key("Ctrl+C");
        assert_eq!(
            h.copied_text().as_deref(),
            Some("Абзац со ссылкой и словом.")
        );
        // Одиночное нажатие оставляет пустое выделение: копировать нечего.
        h.click_at(word_point, Button::Left);
        h.key("Ctrl+C");
        assert_eq!(
            h.copied_text().as_deref(),
            Some("Абзац со ссылкой и словом.")
        );
    });
}

/// Ctrl+C копирует из того, у кого фокус: из предпросмотра, текста или дерева. Выделение в
/// предпросмотре без фокуса на копирование не влияет.
#[test]
fn ctrl_c_copies_what_has_the_keys() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        let word_point = label_point(h, "a.md", " и словом.", 0.6);
        h.click_times(word_point, Button::Left, 2);
        h.key("Ctrl+C");
        assert_eq!(h.copied_text().as_deref(), Some("словом"));
        h.click(&h.text_area("a.md"), 0, 1);
        assert_eq!(
            selection_top(h, "a.md"),
            None,
            "клавиши ушли - выделение снято"
        );
        h.key("Ctrl+C");
        assert_eq!(copied_line(h), "# Заголовок", "клавиши у текста");
        h.click_times(word_point, Button::Left, 2);
        h.key("Alt+1");
        h.key("Ctrl+C");
        assert_eq!(copied_line(h), "# Заголовок", "дерево свой файл не кладёт");
        assert!(selection_top(h, "a.md").is_some(), "выделение держится");
        h.key("Esc");
        assert_eq!(h.focus(), area(h, "a.md"), "клавиши снова у предпросмотра");
        h.key("Ctrl+C");
        assert_eq!(
            h.copied_text().as_deref(),
            Some("словом"),
            "копия того же выделения"
        );
    });
}

/// Пока фокус у предпросмотра рядом с текстом, черта показанной вкладки остаётся цвета фокуса,
/// будто он у редактора. Когда фокус у дерева, черта приглушённая.
#[test]
fn tab_line_stays_highlighted_while_the_preview_has_the_keys() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        let tab_line_colors = |h: &Harness| {
            let theme = h.exec.views().style().theme;
            let tab_bar = h.tab_bar(0);
            let fills: Vec<u32> = h
                .exec
                .drawn(&tab_bar)
                .flat_map(|it| it.items().to_vec())
                .filter_map(|it| match it {
                    Item::Fill { color, .. } => Some(color),
                    _ => None,
                })
                .collect();
            (fills.contains(&theme.accent), fills.contains(&theme.dim))
        };
        assert_eq!(tab_line_colors(h), (true, false), "клавиши у текста");
        let word_point = label_point(h, "a.md", " и словом.", 0.6);
        h.click_times(word_point, Button::Left, 2);
        assert_eq!(h.focus(), area(h, "a.md"));
        assert_eq!(tab_line_colors(h), (true, false), "клавиши у предпросмотра");
        h.key("Alt+1");
        assert_eq!(tab_line_colors(h), (false, true), "клавиши у дерева");
    });
}

/// Выделение хранит место в тексте документа, а не точку окна, поэтому прокрутка текста его не
/// сдвигает.
#[test]
fn selection_stays_while_the_text_scrolls() {
    let long_text = format!("{MD}{}", "\nабзац\n".repeat(80));
    in_both_orders(&[("a.md", &long_text)], |h| {
        h.open("a.md", false);
        let word_point = label_point(h, "a.md", " и словом.", 0.6);
        h.click_times(word_point, Button::Left, 2);
        let initial_top = selection_top(h, "a.md");
        let text = text_place(h, "a.md");
        let middle = Point {
            x: text.x + text.width / 2.0,
            y: text.y + text.height / 2.0,
        };
        h.wheel(middle, 3.0);
        h.wait(1000);
        assert_eq!(h.focus(), area(h, "a.md"));
        let selection = h.see::<PreviewSelection>(&()).cloned().flatten();
        assert!(
            selection.is_some_and(|it| it.1 != it.2),
            "выделение уехало вместе с текстом"
        );
        h.wheel(middle, -3.0);
        h.wait(1000);
        assert_eq!(selection_top(h, "a.md"), initial_top);
        assert!(initial_top.is_some());
        h.key("Ctrl+C");
        assert_eq!(h.copied_text().as_deref(), Some("словом"));
    });
}

/// Markdown прокручивается на ту же долю, что и текст, считая все ряды: если текст прокручен на
/// четверть, конца документа ещё не видно.
#[test]
fn markdown_follows_the_share_of_the_text_scroll() {
    let long_text = format!("{MD}{}\nконец\n", "\nабзац\n".repeat(80));
    in_both_orders(&[("a.md", &long_text)], |h| {
        h.open("a.md", false);
        let text = text_place(h, "a.md");
        let middle = Point {
            x: text.x + text.width / 2.0,
            y: text.y + text.height / 2.0,
        };
        h.wheel(middle, 10.0);
        h.wait(1000);
        let scroll_top = text_scroll_top(h);
        assert!(scroll_top > 20.0 && scroll_top < 100.0, "{scroll_top}");
        assert!(!preview_texts(h, "a.md").contains(&"конец".to_owned()));
        h.wheel(middle, 1000.0);
        h.wait(1000);
        assert!(preview_texts(h, "a.md").contains(&"конец".to_owned()));
    });
}

/// Выключенный предпросмотр и его доля ширины переживают панику `Preview`.
#[test]
fn toggle_and_share_survive_a_panic() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        let preview_place = area_place(h, &area(h, "a.md"));
        let divider_point = Point {
            x: preview_place.x + 1.0,
            y: preview_place.y + preview_place.height / 2.0,
        };
        h.exec.press(divider_point, Button::Left);
        let drag_end = Point {
            x: 0.0,
            ..divider_point
        };
        h.exec.move_pointer(drag_end);
        h.exec.release(drag_end, Button::Left);
        h.settle();
        h.panic_at(ComponentId::Preview, ComponentCall::Handle, 0);
        h.key("Ctrl+Shift+V");
        h.settle();
        h.assert_panicked();
        assert_eq!(preview_view(h).map(|it| it.share), Some(MAX_SHARE));
        h.key("Ctrl+Shift+V");
        assert_eq!(preview_view(h), None);
        h.panic_at(ComponentId::Preview, ComponentCall::Handle, 0);
        h.key("Ctrl+Shift+V");
        h.settle();
        h.assert_panicked();
        assert_eq!(preview_view(h), None);
    });
}

/// Скопированная строка без перевода строки.
fn copied_line(h: &Harness) -> String {
    h.copied_text().unwrap_or_default().trim_end().to_owned()
}

/// Верх текста `a.md` в рядах.
fn text_scroll_top(h: &Harness) -> f64 {
    h.see::<Viewport>(&h.path("a.md")).map_or(0.0, |it| it.top)
}

/// Верх подложки выделения в предпросмотре.
fn selection_top(h: &Harness, name: &str) -> Option<i32> {
    let theme = DEFAULT_STYLE.theme;
    preview_items(h, name).iter().find_map(|item| match item {
        Item::Fill { top, color, .. } if *color == theme.selection => Some(*top),
        _ => None,
    })
}

/// Нажатие на ссылку без перетаскивания открывает её в браузере, а перетаскивание от ссылки
/// выделяет текст.
#[test]
fn press_on_a_link_opens_it_only_without_a_drag() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        let link_point = label_point(h, "a.md", "ссылкой", 0.5);
        h.click_at(link_point, Button::Left);
        h.settle();
        assert_eq!(h.browsed_links(), ["https://example.org"]);
        let opening_message = Phrase::Opening("https://example.org".into()).to_string();
        assert_eq!(h.notice().map(|it| it.0.to_owned()), Some(opening_message));
        let drag_end = label_point(h, "a.md", " и словом.", 0.5);
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.exec.press(link_point, Button::Left);
        h.exec.move_pointer(drag_end);
        h.exec.release(drag_end, Button::Left);
        h.settle();
        assert_eq!(
            h.browsed_links(),
            Vec::<String>::new(),
            "протяжка ссылку не открывает"
        );
    });
}

/// Нажатие в пустой документ не попадает в его текст: фокус остаётся у редактора.
#[test]
fn press_into_an_empty_document_leaves_the_keys_to_the_text() {
    in_both_orders(&[("a.md", "\n")], |h| {
        h.open("a.md", false);
        let preview_place = area_place(h, &area(h, "a.md"));
        let middle = Point {
            x: preview_place.x + preview_place.width / 2.0,
            y: preview_place.y + preview_place.height / 2.0,
        };
        h.click_at(middle, Button::Left);
        assert_eq!(h.focus(), h.text_area("a.md"));
    });
}

/// Картинки из директории файла и из каталога вне проекта нарисованы в документе, а вместо недостающей
/// показана заглушка с подписью.
#[test]
fn pictures_come_from_the_folder_and_from_outside_the_project() {
    in_both_orders(&[("a.md", "")], |h| {
        std::fs::create_dir_all(h.path("img")).unwrap();
        std::fs::write(h.path("img/a.png"), PNG).unwrap();
        let outside_path = h.path("").with_extension("png");
        std::fs::write(&outside_path, PNG).unwrap();
        let text = format!(
            "![a](img/a.png)\n\n![b]({})\n\n![Схема](нет.png)\n",
            outside_path.display()
        );
        std::fs::write(h.path("a.md"), text).unwrap();
        h.open("a.md", false);
        let picture_count = (preview_items(h, "a.md").iter())
            .filter(|item| matches!(item, Item::ScaledPicture { .. }))
            .count();
        assert_eq!(picture_count, 2);
        assert!(preview_texts(h, "a.md").contains(&"Схема".to_owned()));
    });
}

/// Таблица стоит отдельной панелью: полоса вкладок из-за неё уже, в предпросмотре видны шапка и
/// ячейки.
#[test]
fn table_is_an_island_with_its_cells() {
    in_both_orders(FILES, |h| {
        h.open("a.csv", false);
        assert_eq!(preview_view(h).map(|it| it.is_separate_pane), Some(true));
        let cells = preview_texts(h, "a.csv");
        for cell in ["id", "имя", "Иванов", "10.5"] {
            assert!(cells.contains(&cell.to_owned()), "{cell}: {cells:?}");
        }
        // Полоса вкладок тянется над страницей панели, а не над всей панелью.
        let text = text_place(h, "a.csv");
        let place_id = PlaceId {
            area: h.tab_bar(0),
            parent: EDITOR,
        };
        let tab_bar = h.see::<Place>(&place_id).unwrap().rect;
        assert_eq!(tab_bar.width, text.width);
        assert_eq!(area_place(h, &area(h, "a.csv")).x, text.x + text.width);
    });
}

/// SVG показан картинкой, масштаб которой меняет колесо. Вместо SVG с ошибкой показано сообщение.
#[test]
fn svg_is_zoomed_by_the_wheel() {
    in_both_orders(FILES, |h| {
        h.open("a.svg", false);
        let zoom = |h: &Harness| {
            preview_items(h, "a.svg")
                .iter()
                .find_map(|item| match item {
                    Item::ZoomedPicture { zoom, .. } => Some(*zoom),
                    _ => None,
                })
        };
        let initial_zoom: ZoomState = zoom(h).expect("картинка");
        let preview_place = area_place(h, &area(h, "a.svg"));
        let wheel_point = Point {
            x: preview_place.x + preview_place.width / 2.0,
            y: preview_place.y + preview_place.height / 3.0,
        };
        h.wheel(wheel_point, 1.0);
        let changed_zoom = zoom(h).unwrap();
        assert!(changed_zoom.scale < initial_zoom.scale);
        h.open("bad.svg", false);
        assert!(preview_texts(h, "bad.svg").contains(&t(UiText::SvgNotParsed).to_owned()));
    });
}

/// Перетаскивание границы меняет долю предпросмотра в допустимых пределах, а двойное нажатие на
/// границу ничего не меняет.
#[test]
fn grip_pulls_the_share_and_double_press_keeps_it() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        let preview_place = area_place(h, &area(h, "a.md"));
        let divider = Point {
            x: preview_place.x + 1.0,
            y: preview_place.y + preview_place.height / 2.0,
        };
        let share = |h: &Harness| preview_view(h).unwrap().share;
        h.exec.press(divider, Button::Left);
        let drag_end = Point {
            x: preview_place.x - 100.0,
            ..divider
        };
        h.exec.move_pointer(drag_end);
        h.exec.release(drag_end, Button::Left);
        h.settle();
        assert!(share(h) > DEFAULT_SHARE);
        let window_edge = Point { x: 0.0, ..divider };
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.exec.press(
            Point {
                x: area_place(h, &area(h, "a.md")).x + 1.0,
                ..divider
            },
            Button::Left,
        );
        h.exec.move_pointer(window_edge);
        h.exec.release(window_edge, Button::Left);
        h.settle();
        assert_eq!(share(h), MAX_SHARE);
        let moved_divider = Point {
            x: area_place(h, &area(h, "a.md")).x + 1.0,
            ..divider
        };
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.click_times(moved_divider, Button::Left, 2);
        assert_eq!(
            share(h),
            MAX_SHARE,
            "двойного нажатия на границе предпросмотра нет"
        );
        // За границу можно взяться и в половине зазора над текстом, и рядом с полосой вкладок.
        let pane_rect = pane_rect(h);
        for divider_point in [
            Point {
                x: pane_rect.x - 2.0,
                ..moved_divider
            },
            Point {
                x: pane_rect.x + 1.0,
                y: pane_rect.y - 10.0,
            },
        ] {
            h.advance_and_wake(DOUBLE_CLICK_TIME);
            h.exec.move_pointer(divider_point);
            assert_eq!(
                h.exec.cursor_icon(),
                crate::exec::input::CursorIcon::EwResize,
                "{divider_point:?}"
            );
            h.exec.press(divider_point, Button::Left);
            h.exec.move_pointer(Point {
                x: divider_point.x + 60.0,
                ..divider_point
            });
            h.settle();
            assert!(share(h) < MAX_SHARE, "{divider_point:?}");
            h.exec.move_pointer(window_edge);
            h.exec.release(window_edge, Button::Left);
            h.settle();
            assert_eq!(share(h), MAX_SHARE, "{divider_point:?}");
            h.advance_and_wake(DOUBLE_CLICK_TIME);
            h.click_times(moved_divider, Button::Left, 2);
            assert_eq!(share(h), MAX_SHARE, "{divider_point:?}");
        }
        // Точка над предпросмотром в стороне от границы ему не принадлежит: указатель и нажатие
        // достаются области под ним.
        let point_above = Point {
            x: pane_rect.x + pane_rect.width / 2.0,
            y: pane_rect.y - 10.0,
        };
        h.exec.move_pointer(point_above);
        assert_eq!(h.exec.views().hovered_spot(&area(h, "a.md")), None);
    });
}

/// Прямоугольник самого предпросмотра: без границы рядом с текстом и полосы вкладок сверху.
fn pane_rect(h: &Harness) -> Rect {
    let pane_rects = h.see::<crate::panes::view::PaneRects>(&()).unwrap();

    pane_rects
        .preview
        .map_or(Rect::default(), |(pixel_rect, _)| pixel_rect.into())
}

/// После нажатия в предпросмотр набор правит текст, который он показывает.
#[test]
fn typing_after_a_press_in_the_preview_edits_the_text() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        h.click_at(label_point(h, "a.md", "Заголовок", 0.5), Button::Left);
        assert_eq!(h.focus(), area(h, "a.md"));
        h.key("x");
        assert!(h.text("a.md").starts_with('x'));
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.md"), MD, "правка - тексту под предпросмотром");
        assert_eq!(h.focus(), area(h, "a.md"));
        h.click(&h.text_area("a.md"), 0, 1);
        assert_eq!(
            h.focus(),
            h.text_area("a.md"),
            "нажатие в текст - клавиши ему"
        );
    });
}

/// Колесо над предпросмотром прокручивает текст, а предпросмотр движется за ним.
#[test]
fn wheel_over_the_markdown_scrolls_the_text() {
    let long_markdown = format!("{MD}{}", "\nабзац\n".repeat(80));
    in_both_orders(&[("a.md", &long_markdown)], |h| {
        h.open("a.md", false);
        let preview_place = area_place(h, &area(h, "a.md"));
        let middle = Point {
            x: preview_place.x + preview_place.width / 2.0,
            y: preview_place.y + preview_place.height / 2.0,
        };
        let preview = area(h, "a.md");
        let old_rows = h.rows(&preview);
        h.wheel(middle, 3.0);
        h.wait(1000);
        assert!(text_scroll_top(h) > 0.0);
        assert_ne!(h.rows(&preview), old_rows, "предпросмотр сдвинулся");
    });
    let long_table = format!("{CSV}{}", "3;Сидоров;1\n".repeat(80) + "4;последний;1\n");
    in_both_orders(&[("a.csv", &long_table)], |h| {
        h.open("a.csv", false);
        let preview_place = area_place(h, &area(h, "a.csv"));
        let middle = Point {
            x: preview_place.x + preview_place.width / 2.0,
            y: preview_place.y + preview_place.height / 2.0,
        };
        h.wheel(middle, 3.0);
        h.wait(1000);
        let scroll_top = h.see::<Viewport>(&h.path("a.csv")).unwrap().top;
        assert!(scroll_top > 0.0, "колесо над таблицей листает текст");
        // Строки таблицы выше строк кода, но последняя видна и в ней.
        assert!(!preview_texts(h, "a.csv").contains(&"последний".to_owned()));
        h.wheel(middle, 1000.0);
        h.wait(1000);
        assert!(preview_texts(h, "a.csv").contains(&"последний".to_owned()));
    });
}

/// В панели, где тексту и предпросмотру вместе не хватает двух наименьших ширин панели,
/// предпросмотра нет; в широкой он возвращается.
#[test]
fn narrow_pane_shows_the_text_without_the_preview() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        assert!(h.is_visible(&area(h, "a.md")));
        h.resize(400.0, 400.0);
        assert!(
            !h.is_visible(&area(h, "a.md")),
            "тексту и предпросмотру нет места"
        );
        h.resize(800.0, 400.0);
        assert!(h.is_visible(&area(h, "a.md")));
    });
}

/// Ссылка на соседний файл открывает его в редакторе, а адрес с чужой схемой не открывается ничем:
/// документ бывает и чужим.
#[test]
fn link_of_a_document_opens_a_neighbour_and_no_foreign_scheme() {
    let text = "[рядом](../src/%D0%B0%20b.rs#L1) [файл](file:///tmp/x.desktop) [глава](#глава)\n";
    let files = [("docs/a.md", text), ("src/а b.rs", "fn b() {}\n")];
    in_both_orders(&files, |h| {
        let press = |h: &mut Harness, label: &str| {
            h.open("docs/a.md", false);
            let point = label_point(h, "docs/a.md", label, 0.5);
            h.click_at(point, Button::Left);
            h.settle();
        };
        press(h, "рядом");
        assert_eq!(h.tabs(), "!a.md *а b.rs|");
        press(h, "файл");
        let (notice, tone) = h.notice().expect("отказ");
        assert!(notice.contains("file:///tmp/x.desktop"), "{notice}");
        assert_eq!(tone, Tone::Error);
        assert!(h.externally_opened().is_empty());
        press(h, "глава");
        assert_eq!(h.browsed_links(), [] as [String; 0]);
        assert_eq!(h.tabs(), "!*a.md а b.rs|");
    });
}

/// Кнопки масштаба увеличивают SVG и возвращают его прежним.
#[test]
fn svg_is_zoomed_by_its_buttons() {
    in_both_orders(FILES, |h| {
        h.open("a.svg", false);
        let zoom = |h: &Harness| {
            let items = preview_items(h, "a.svg").into_iter();
            let mut zooms = items.filter_map(|item| match item {
                Item::ZoomedPicture { zoom, .. } => Some(zoom.scale),
                _ => None,
            });

            zooms.next().expect("картинка")
        };
        let initial_zoom = zoom(h);
        let place = area_place(h, &area(h, "a.svg"));
        let points: Vec<Point> = (place.x as usize..(place.x + place.width) as usize)
            .step_by(4)
            .flat_map(|x| {
                let rows = (place.y as usize..(place.y + place.height) as usize).step_by(4);

                rows.map(move |y| Point {
                    x: x as f64,
                    y: y as f64,
                })
            })
            .collect();
        let press = |h: &mut Harness, zoom_button: ZoomButton| {
            let is_over_button = |point: &Point| {
                h.exec.move_pointer(*point);
                let hovered_spot = h.exec.views().hovered_spot(&area(h, "a.svg"));

                hovered_spot == Some(HitSpot::Preview(PreviewSpot::Zoom(zoom_button)))
            };
            let point = points.iter().copied().find(is_over_button);
            let point = point.unwrap_or_else(|| panic!("кнопки {zoom_button:?} нет"));
            h.click_at(point, Button::Left);
            h.wait(1000);
        };
        press(h, ZoomButton::In);
        let larger = zoom(h);
        assert!(larger > initial_zoom, "{larger} {initial_zoom}");
        press(h, ZoomButton::Out);
        assert_eq!(zoom(h), initial_zoom);
    });
}
