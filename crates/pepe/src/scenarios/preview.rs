//! Предпросмотр справа: Markdown, таблица, SVG; разбор по ревизии, выделение и копия, ссылки,
//! картинки, масштаб SVG, доля места.

use pepe_lib::viewers::preview::MAX_PREVIEW_SIZE;
use pepe_ui::{
    draw::{DEFAULT_STYLE, Item, parts::ZoomState},
    text::{Phrase, UiText, t},
};

use super::{
    harness::{Harness, in_both_orders},
    viewers::PNG,
};
use crate::{
    exec::{
        ComponentCall, ComponentId,
        input::{Button, DOUBLE_CLICK_TIME},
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

fn aside(h: &Harness) -> Option<PreviewPaneView> {
    h.see::<PreviewPane>(&()).cloned().flatten()
}

fn place(h: &Harness, area: &AreaKey) -> Rect {
    let views = h.exec.views();

    views.place(area).map_or(Rect::default(), |(_, it)| it.rect)
}

/// Подписи, нарисованные в предпросмотре.
fn words(h: &Harness, name: &str) -> Vec<String> {
    h.rows(&area(h, name))
        .into_iter()
        .map(|(_, text)| text)
        .collect()
}

/// Примитивы предпросмотра.
fn items(h: &Harness, name: &str) -> Vec<Item> {
    let area = area(h, name);
    let list = h.exec.drawn(&area).next().cloned().unwrap_or_default();

    list.items().to_vec()
}

/// Точка у левого (`x` = 0) или правого (1) края подписи `text` предпросмотра.
fn at(h: &Harness, name: &str, text: &str, x: f64) -> Point {
    let rows = h.rows(&area(h, name));
    let (rect, _) = rows
        .iter()
        .find(|(_, it)| it == text)
        .unwrap_or_else(|| panic!("{text}: {rows:?}"));

    Point {
        x: rect.x + 1.0 + (rect.width - 2.0) * x,
        y: rect.y + rect.height / 2.0,
    }
}

/// Markdown разобран и нарисован справа от текста, место текста уже; Ctrl+Shift+V прячет и
/// возвращает его.
#[test]
fn markdown_stands_right_of_the_text_and_toggles() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        let text = place_of_text(h, "a.md");
        assert!(h.visible(&area(h, "a.md")));
        let preview = drawn(h);
        assert_eq!(preview.x, text.x + text.width, "справа вплотную");
        assert!(words(h, "a.md").contains(&"Заголовок".to_owned()));
        h.key("Ctrl+Shift+V");
        assert_eq!(aside(h), None);
        assert!(!h.visible(&area(h, "a.md")));
        let wide = place_of_text(h, "a.md");
        assert_eq!(wide.width, text.width + preview.width);
        h.key("Ctrl+Shift+V");
        assert!(h.visible(&area(h, "a.md")));
    });
}

fn place_of_text(h: &Harness, name: &str) -> Rect {
    let text = h.text_area(name);
    let id = PlaceId {
        area: text,
        parent: EDITOR,
    };

    h.see::<Place>(&id).unwrap().rect
}

/// Предпросмотр - только у Markdown, таблицы и SVG, только в активной панели и не под окошком
/// поиска по проекту.
#[test]
fn preview_is_for_the_shown_text_of_the_active_pane_only() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        assert_eq!(aside(h), None);
        h.open("a.md", false);
        assert_eq!(aside(h).map(|it| it.is_separate_pane), Some(false));
        h.open("a.rs", true);
        assert_eq!(aside(h), None, "активна другая панель");
        assert!(!h.visible(&area(h, "a.md")));
        h.key("Ctrl+1");
        assert!(h.visible(&area(h, "a.md")));
        h.open("a.svg", true);
        assert!(h.visible(&area(h, "a.svg")));
        assert!(!h.visible(&area(h, "a.md")), "место - только у показанного");
        h.key("Ctrl+Shift+F");
        assert_eq!(aside(h), None, "окошко поиска по проекту");
    });
}

/// Правка во время разбора: ответ о прежней ревизии показан, за ним разбирается последняя.
#[test]
fn parse_follows_the_text_typed_while_it_ran() {
    in_both_orders(&[("a.md", "текст\n")], |h| {
        h.open("a.md", false);
        h.key("а");
        let ran = h.run_works();
        h.key("б");
        h.finish(ran);
        h.settle();
        assert!(
            words(h, "a.md").contains(&"абтекст".to_owned()),
            "{:?}",
            words(h, "a.md")
        );
    });
}

/// Разбор, пришедший после закрытия вкладки, отброшен; вновь открытый файл разбирается заново.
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
        let ran = h.run_works();
        h.key("Ctrl+Z");
        h.key("Ctrl+W");
        h.finish(ran);
        h.settle();
        assert_eq!(aside(h), None);
        assert!(!h.visible(&area(h, "a.md")));
        h.open("a.md", false);
        assert!(words(h, "a.md").contains(&"Заголовок".to_owned()));
    });
}

/// Крупный файл не разбирается: на месте предпросмотра - надпись.
#[test]
fn large_file_says_it_is_too_large() {
    let big = "строка\n".repeat(MAX_PREVIEW_SIZE / "строка\n".len() + 1);
    in_both_orders(&[("a.md", &big)], |h| {
        h.open("a.md", false);
        let note = Phrase::PreviewTooBig(MAX_PREVIEW_SIZE >> 10).to_string();
        let shown = words(h, "a.md");
        assert!(
            !shown.is_empty() && shown.iter().all(|it| note.contains(it.trim())),
            "{shown:?}"
        );
    });
}

/// Выделение мышью от заголовка до конца, Ctrl+C копирует видимый текст; двойное нажатие -
/// слово, тройное - абзац.
#[test]
fn drag_selects_and_ctrl_c_copies_the_shown_text() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        let from = at(h, "a.md", "Заголовок", 0.0);
        let to = at(h, "a.md", "пункт", 1.0);
        h.exec.press(from, Button::Left);
        h.exec.move_pointer(to);
        h.exec.release(to, Button::Left);
        h.settle();
        assert_eq!(h.focus(), area(h, "a.md"));
        h.key("Ctrl+C");
        let all = "Заголовок\n\nАбзац со ссылкой и словом.\n\nпункт";
        assert_eq!(h.copied().as_deref(), Some(all));
        let word = at(h, "a.md", " и словом.", 0.6);
        h.click_times(word, Button::Left, 2);
        h.key("Ctrl+C");
        assert_eq!(h.copied().as_deref(), Some("словом"));
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.click_times(word, Button::Left, 3);
        h.key("Ctrl+C");
        assert_eq!(h.copied().as_deref(), Some("Абзац со ссылкой и словом."));
        // Одиночное нажатие - пустое выделение: копировать нечего.
        h.click_at(word, Button::Left);
        h.key("Ctrl+C");
        assert_eq!(h.copied().as_deref(), Some("Абзац со ссылкой и словом."));
    });
}

/// Ctrl+C - того, у кого фокус: предпросмотра, текста, дерева; выделение невыбранного
/// предпросмотра его не берёт.
#[test]
fn ctrl_c_copies_what_has_the_keys() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        let word = at(h, "a.md", " и словом.", 0.6);
        h.click_times(word, Button::Left, 2);
        h.key("Ctrl+C");
        assert_eq!(h.copied().as_deref(), Some("словом"));
        h.click(&h.text_area("a.md"), 0, 1);
        assert_eq!(selected(h, "a.md"), None, "клавиши ушли - выделение снято");
        h.key("Ctrl+C");
        assert_eq!(line(h), "# Заголовок", "клавиши у текста");
        h.click_times(word, Button::Left, 2);
        h.key("Alt+1");
        h.key("Ctrl+C");
        assert_eq!(line(h), "# Заголовок", "дерево свой файл не кладёт");
        assert!(selected(h, "a.md").is_some(), "выделение держится");
        h.key("Esc");
        assert_eq!(h.focus(), area(h, "a.md"), "клавиши снова у предпросмотра");
        h.key("Ctrl+C");
        assert_eq!(
            h.copied().as_deref(),
            Some("словом"),
            "копия того же выделения"
        );
    });
}

/// Фокус у предпросмотра рядом с текстом - черта показанной вкладки цвета фокуса: выделение в
/// предпросмотре фокус у редактора не берёт; у дерева - приглушённая.
#[test]
fn tab_line_stays_highlighted_while_the_preview_has_the_keys() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        let hovered = |h: &Harness| {
            let theme = h.exec.views().style().theme;
            let strip = crate::panes::view::tab_bar_area(false);
            let fills: Vec<u32> = h
                .exec
                .drawn(&strip)
                .flat_map(|it| it.items().to_vec())
                .filter_map(|it| match it {
                    Item::Fill { color, .. } => Some(color),
                    _ => None,
                })
                .collect();
            (fills.contains(&theme.accent), fills.contains(&theme.dim))
        };
        assert_eq!(hovered(h), (true, false), "клавиши у текста");
        let word = at(h, "a.md", " и словом.", 0.6);
        h.click_times(word, Button::Left, 2);
        assert_eq!(h.focus(), area(h, "a.md"));
        assert_eq!(hovered(h), (true, false), "клавиши у предпросмотра");
        h.key("Alt+1");
        assert_eq!(hovered(h), (false, true), "клавиши у дерева");
    });
}

/// Выделение - место в тексте документа, не точка: прокрутка текста его не сдвигает.
#[test]
fn selection_stays_while_the_text_scrolls() {
    let long = format!("{MD}{}", "\nабзац\n".repeat(80));
    in_both_orders(&[("a.md", &long)], |h| {
        h.open("a.md", false);
        let word = at(h, "a.md", " и словом.", 0.6);
        h.click_times(word, Button::Left, 2);
        let before = selected(h, "a.md");
        let text = place_of_text(h, "a.md");
        let middle = Point {
            x: text.x + text.width / 2.0,
            y: text.y + text.height / 2.0,
        };
        h.wheel(middle, 3.0);
        h.wait(1000);
        assert_eq!(h.focus(), area(h, "a.md"));
        let chosen = h.see::<PreviewSelection>(&()).cloned().flatten();
        assert!(
            chosen.is_some_and(|it| it.1 != it.2),
            "выделение уехало вместе с текстом"
        );
        h.wheel(middle, -3.0);
        h.wait(1000);
        assert_eq!(selected(h, "a.md"), before);
        assert!(before.is_some());
        h.key("Ctrl+C");
        assert_eq!(h.copied().as_deref(), Some("словом"));
    });
}

/// Markdown движется за текстом долей его прокрутки по всем рядам: верх в четверти текста - не
/// конец документа.
#[test]
fn markdown_follows_the_share_of_the_text_scroll() {
    let long = format!("{MD}{}\nконец\n", "\nабзац\n".repeat(80));
    in_both_orders(&[("a.md", &long)], |h| {
        h.open("a.md", false);
        let text = place_of_text(h, "a.md");
        let middle = Point {
            x: text.x + text.width / 2.0,
            y: text.y + text.height / 2.0,
        };
        h.wheel(middle, 10.0);
        h.wait(1000);
        let top = scrolled(h);
        assert!(top > 20.0 && top < 100.0, "{top}");
        assert!(!words(h, "a.md").contains(&"конец".to_owned()));
        h.wheel(middle, 1000.0);
        h.wait(1000);
        assert!(words(h, "a.md").contains(&"конец".to_owned()));
    });
}

/// Выключенный предпросмотр и доля места переживают панику `Preview`.
#[test]
fn toggle_and_share_survive_a_panic() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        let divider = place(h, &area(h, "a.md"));
        let at = Point {
            x: divider.x + 1.0,
            y: divider.y + divider.height / 2.0,
        };
        h.exec.press(at, Button::Left);
        let to = Point { x: 0.0, ..at };
        h.exec.move_pointer(to);
        h.exec.release(to, Button::Left);
        h.settle();
        h.panic_at(ComponentId::Preview, ComponentCall::Handle, 0);
        h.key("Ctrl+Shift+V");
        h.settle();
        h.assert_panicked();
        assert_eq!(aside(h).map(|it| it.share), Some(MAX_SHARE));
        h.key("Ctrl+Shift+V");
        assert_eq!(aside(h), None);
        h.panic_at(ComponentId::Preview, ComponentCall::Handle, 0);
        h.key("Ctrl+Shift+V");
        h.settle();
        h.assert_panicked();
        assert_eq!(aside(h), None);
    });
}

/// Скопированная строка без перевода строки.
fn line(h: &Harness) -> String {
    h.copied().unwrap_or_default().trim_end().to_owned()
}

/// Верх текста `a.md` в рядах.
fn scrolled(h: &Harness) -> f64 {
    h.see::<Viewport>(&h.path("a.md")).map_or(0.0, |it| it.top)
}

/// Верх подложки выделения в предпросмотре.
fn selected(h: &Harness, name: &str) -> Option<i32> {
    let theme = DEFAULT_STYLE.theme;
    items(h, name).iter().find_map(|item| match item {
        Item::Fill { top, color, .. } if *color == theme.selection => Some(*top),
        _ => None,
    })
}

/// Нажатие на ссылку без перетаскивания открывает её браузером; перетаскивание от ссылки выделяет.
#[test]
fn press_on_a_link_opens_it_only_without_a_drag() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        let link = at(h, "a.md", "ссылкой", 0.5);
        h.click_at(link, Button::Left);
        h.settle();
        assert_eq!(h.browsed(), ["https://example.org"]);
        let said = Phrase::Opening(&"https://example.org").to_string();
        assert_eq!(h.notice().map(|it| it.0.to_owned()), Some(said));
        let to = at(h, "a.md", " и словом.", 0.5);
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.exec.press(link, Button::Left);
        h.exec.move_pointer(to);
        h.exec.release(to, Button::Left);
        h.settle();
        assert_eq!(
            h.browsed(),
            Vec::<String>::new(),
            "протяжка ссылку не открывает"
        );
    });
}

/// Нажатие в пустой документ - мимо текста: фокус остаётся у текста, Ctrl+C - о нём.
#[test]
fn press_into_an_empty_document_leaves_the_keys_to_the_text() {
    in_both_orders(&[("a.md", "\n")], |h| {
        h.open("a.md", false);
        let preview = place(h, &area(h, "a.md"));
        let middle = Point {
            x: preview.x + preview.width / 2.0,
            y: preview.y + preview.height / 2.0,
        };
        h.click_at(middle, Button::Left);
        assert_eq!(h.focus(), h.text_area("a.md"));
    });
}

/// Картинка из папки файла и картинка вне проекта - растром в документе, недостающая -
/// заглушкой с подписью.
#[test]
fn pictures_come_from_the_folder_and_from_outside_the_project() {
    in_both_orders(&[("a.md", "")], |h| {
        std::fs::create_dir_all(h.path("img")).unwrap();
        std::fs::write(h.path("img/a.png"), PNG).unwrap();
        let outside = h.path("").with_extension("png");
        std::fs::write(&outside, PNG).unwrap();
        let text = format!(
            "![a](img/a.png)\n\n![b]({})\n\n![Схема](нет.png)\n",
            outside.display()
        );
        std::fs::write(h.path("a.md"), text).unwrap();
        h.open("a.md", false);
        let shrunk = (items(h, "a.md").iter())
            .filter(|item| matches!(item, Item::ScaledPicture { .. }))
            .count();
        assert_eq!(shrunk, 2);
        assert!(words(h, "a.md").contains(&"Схема".to_owned()));
    });
}

/// Таблица - отдельной панелью: полоса вкладок уже, в предпросмотре шапка и ячейки.
#[test]
fn table_is_an_island_with_its_cells() {
    in_both_orders(FILES, |h| {
        h.open("a.csv", false);
        assert_eq!(aside(h).map(|it| it.is_separate_pane), Some(true));
        let cells = words(h, "a.csv");
        for cell in ["id", "имя", "Иванов", "10.5"] {
            assert!(cells.contains(&cell.to_owned()), "{cell}: {cells:?}");
        }
        // Полоса вкладок - над страницей панели, а не над всей панелью.
        let text = place_of_text(h, "a.csv");
        let id = PlaceId {
            area: crate::panes::view::tab_bar_area(false),
            parent: EDITOR,
        };
        let tabs = h.see::<Place>(&id).unwrap().rect;
        assert_eq!(tabs.width, text.width);
        assert_eq!(place(h, &area(h, "a.csv")).x, text.x + text.width);
    });
}

/// SVG - картинкой с масштабом: кнопка и колесо его меняют; кривой - надпись.
#[test]
fn svg_is_zoomed_by_its_buttons_and_the_wheel() {
    in_both_orders(FILES, |h| {
        h.open("a.svg", false);
        let zoom = |h: &Harness| {
            items(h, "a.svg").iter().find_map(|item| match item {
                Item::ZoomedPicture { zoom, .. } => Some(*zoom),
                _ => None,
            })
        };
        let fit: ZoomState = zoom(h).expect("картинка");
        let preview = place(h, &area(h, "a.svg"));
        let middle = Point {
            x: preview.x + preview.width / 2.0,
            y: preview.y + preview.height / 3.0,
        };
        h.wheel(middle, 1.0);
        let wheeled = zoom(h).unwrap();
        assert_ne!(wheeled.scale, fit.scale);
        h.open("bad.svg", false);
        assert!(words(h, "bad.svg").contains(&t(UiText::SvgNotParsed).to_owned()));
    });
}

/// Границу тянут: доля места меняется в пределах, двойной щелчок её возвращает.
#[test]
fn grip_pulls_the_share_and_double_press_keeps_it() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        let preview = place(h, &area(h, "a.md"));
        let divider = Point {
            x: preview.x + 1.0,
            y: preview.y + preview.height / 2.0,
        };
        let share = |h: &Harness| aside(h).unwrap().share;
        h.exec.press(divider, Button::Left);
        let to = Point {
            x: preview.x - 100.0,
            ..divider
        };
        h.exec.move_pointer(to);
        h.exec.release(to, Button::Left);
        h.settle();
        assert!(share(h) > DEFAULT_SHARE);
        let far = Point { x: 0.0, ..divider };
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.exec.press(
            Point {
                x: place(h, &area(h, "a.md")).x + 1.0,
                ..divider
            },
            Button::Left,
        );
        h.exec.move_pointer(far);
        h.exec.release(far, Button::Left);
        h.settle();
        assert_eq!(share(h), MAX_SHARE);
        let divider = Point {
            x: place(h, &area(h, "a.md")).x + 1.0,
            ..divider
        };
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.click_times(divider, Button::Left, 2);
        assert_eq!(
            share(h),
            MAX_SHARE,
            "двойного нажатия на границе предпросмотра нет"
        );
        // Граница - и половина зазора над текстом, и над полосой вкладок.
        let drawn = drawn(h);
        for at in [
            Point {
                x: drawn.x - 2.0,
                ..divider
            },
            Point {
                x: drawn.x + 1.0,
                y: drawn.y - 10.0,
            },
        ] {
            h.advance_and_wake(DOUBLE_CLICK_TIME);
            h.exec.move_pointer(at);
            assert_eq!(
                h.exec.cursor_icon(),
                crate::exec::input::CursorIcon::EwResize,
                "{at:?}"
            );
            h.exec.press(at, Button::Left);
            h.exec.move_pointer(far);
            h.exec.release(far, Button::Left);
            h.settle();
            assert_eq!(share(h), MAX_SHARE, "{at:?}");
            h.advance_and_wake(DOUBLE_CLICK_TIME);
            h.click_times(divider, Button::Left, 2);
        }
        // Над предпросмотром вне границы - не он: указатель и нажатие идут ниже.
        let above = Point {
            x: drawn.x + drawn.width / 2.0,
            y: drawn.y - 10.0,
        };
        h.exec.move_pointer(above);
        assert_eq!(h.exec.views().hovered_spot(&area(h, "a.md")), None);
    });
}

/// Нарисованное место предпросмотра: без границы над текстом и над вкладками.
fn drawn(h: &Harness) -> Rect {
    let panes = h.see::<crate::panes::view::PaneRects>(&()).unwrap();

    panes.1.map_or(Rect::default(), |(area, _)| area.into())
}

/// Набор после щелчка в предпросмотр правит текст под ним.
#[test]
fn typing_after_a_press_in_the_preview_edits_the_text() {
    in_both_orders(FILES, |h| {
        h.open("a.md", false);
        h.click_at(at(h, "a.md", "Заголовок", 0.5), Button::Left);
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

/// Колесо над Markdown листает текст, предпросмотр движется за ним.
#[test]
fn wheel_over_the_markdown_scrolls_the_text() {
    let long = format!("{MD}{}", "\nабзац\n".repeat(80));
    in_both_orders(&[("a.md", &long)], |h| {
        h.open("a.md", false);
        let preview = place(h, &area(h, "a.md"));
        let middle = Point {
            x: preview.x + preview.width / 2.0,
            y: preview.y + preview.height / 2.0,
        };
        h.wheel(middle, 3.0);
        h.wait(1000);
        assert!(scrolled(h) > 0.0);
    });
    let long = format!("{CSV}{}", "3;Сидоров;1\n".repeat(80));
    in_both_orders(&[("a.csv", &long)], |h| {
        h.open("a.csv", false);
        let preview = place(h, &area(h, "a.csv"));
        let middle = Point {
            x: preview.x + preview.width / 2.0,
            y: preview.y + preview.height / 2.0,
        };
        h.wheel(middle, 3.0);
        h.wait(1000);
        let top = h.see::<Viewport>(&h.path("a.csv")).unwrap().top;
        assert!(top > 0.0, "колесо над таблицей листает текст");
    });
}
