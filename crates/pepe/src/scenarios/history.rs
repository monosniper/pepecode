//! Назад и вперёд: кто пишет уход с места, шаги, переименование, смена проекта.

use super::harness::{Harness, in_both_orders};
use crate::{
    exec::{ComponentCall, ComponentId, input::Button},
    history::msg::MAX_LOCATIONS,
    texts::{
        msg::{JumpCause, OpenParams, TextsMsg},
        view::Caret,
    },
};

const FILES: &[(&str, &str)] = &[
    ("a.txt", "a1\na2\nfoo\na4\nfoo\nfoo\n"),
    ("b.txt", "b1\nb2\nb3\n"),
    ("c.txt", "c1\nc2\n"),
];

fn jump(h: &mut Harness, name: &str, line: usize) {
    let (path, at, cause) = (h.path(name), (line, 0).into(), JumpCause::Jump);
    h.exec.send(TextsMsg::MoveCaret { path, at, cause });
}

/// Показанный файл и строка курсора.
fn here(h: &Harness) -> (String, usize) {
    let shown = h.see::<crate::panes::view::ShownFiles>(&()).unwrap();
    let path = shown.active().unwrap();
    let line = h.see::<Caret>(path).unwrap().position.line;

    (
        path.file_name().unwrap().to_string_lossy().into_owned(),
        line,
    )
}

/// Куда ведут шаги назад, пока они есть.
fn way(h: &mut Harness) -> Vec<(String, usize)> {
    let mut way = Vec::new();
    loop {
        let before = here(h);
        h.key("Alt+Left");
        h.settle();
        let now = here(h);
        if now == before {
            return way;
        }
        way.push(now);
    }
}

fn at(name: &str, line: usize) -> (String, usize) {
    (name.into(), line)
}

#[test]
fn steps_lead_back_and_forward_through_files_and_places() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        jump(h, "a.txt", 3);
        h.open("b.txt", false);
        h.key("Down");
        h.key("Ctrl+Tab");
        assert_eq!(here(h), at("a.txt", 3));
        for place in [at("b.txt", 1), at("a.txt", 3), at("a.txt", 0)] {
            h.key("Alt+Left");
            assert_eq!(here(h), place);
        }
        h.key("Alt+Left");
        assert_eq!(here(h), at("a.txt", 0), "дальше некуда");
        for place in [at("a.txt", 3), at("b.txt", 1), at("a.txt", 3)] {
            h.key("Alt+Right");
            assert_eq!(here(h), place);
        }
        // Кнопки мыши ведут так же.
        let text = h.at(&h.text_area("a.txt"), 0, 0);
        h.exec.press(text, Button::Back);
        assert_eq!(here(h), at("b.txt", 1));
        h.exec.press(text, Button::Forward);
        assert_eq!(here(h), at("a.txt", 3));
        // Новый переход забывает путь вперёд.
        h.key("Alt+Left");
        h.open("c.txt", false);
        h.key("Alt+Right");
        assert_eq!(here(h), at("c.txt", 0));
        assert_eq!(way(h)[0], at("b.txt", 1));
    });
}

#[test]
fn closed_file_of_the_history_is_read_again() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        jump(h, "a.txt", 3);
        h.open("b.txt", false);
        h.close("a.txt");
        h.settle();
        h.key("Alt+Left");
        h.settle();
        assert_eq!(here(h), at("a.txt", 3));
        h.key("Alt+Right");
        assert_eq!(here(h), at("b.txt", 0));
    });
}

/// Чем перешли.
type Source = (&'static str, fn(&mut Harness));

#[test]
fn every_choice_of_a_tab_or_a_panel_is_a_leaving() {
    let choices: [Source; 5] = [
        ("клавиша", |h| h.key("Ctrl+Tab")),
        ("вкладка", |h| {
            let at = h.tab("b.txt");
            h.click_at(at, Button::Left);
        }),
        ("панель", |h| h.key("Ctrl+2")),
        ("вкладка другой панели", |h| {
            let at = h.tab("c.txt");
            h.click_at(at, Button::Left);
        }),
        ("текст другой панели", |h| {
            h.click(&h.text_area("c.txt"), 1, 0);
        }),
    ];
    for (name, choose) in choices {
        in_both_orders(FILES, |h| {
            h.open("b.txt", false);
            h.open("c.txt", true);
            h.key("Ctrl+1");
            h.open("a.txt", false);
            jump(h, "a.txt", 3);
            choose(h);
            assert_ne!(here(h), at("a.txt", 3), "{name}");
            h.key("Alt+Left");
            assert_eq!(here(h), at("a.txt", 3), "{name}");
        });
    }
}

#[test]
fn closing_and_moving_a_tab_is_not_a_leaving() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        h.open("b.txt", false);
        h.open("c.txt", false);
        h.key("Alt+Shift+Right");
        h.key("Alt+Shift+Left");
        h.key("Ctrl+W");
        h.settle();
        assert_eq!(here(h), at("b.txt", 0));
        h.key("Alt+Left");
        assert_eq!(here(h), at("a.txt", 0));
    });
}

/// Переходы при открытом поиске, кто бы их ни просил.
#[test]
fn jumps_while_searching_leave_no_history() {
    let sources: [Source; 6] = [
        // Дерево, настройки и авторы открывают файл, отметка и хлебные крошки ведут к месту.
        ("файл", |h| h.open("b.txt", false)),
        ("файл в соседней панели", |h| {
            h.open("b.txt", true)
        }),
        ("место", |h| jump(h, "a.txt", 3)),
        ("место в другом файле", |h| {
            let (path, at) = (h.path("c.txt"), Some((1, 0).into()));
            let how = OpenParams {
                show: true,
                ..OpenParams::default()
            };
            h.exec.send(TextsMsg::Open { path, at, how });
        }),
        // Из поля Ctrl+Tab ходит по частям строки: вкладки листаются из текста.
        ("следующая вкладка", |h| {
            h.focus_text_below("a.txt");
            h.key("Down");
            h.key("Ctrl+Tab");
        }),
        ("щелчок по вкладке", |h| {
            let at = h.tab("c.txt");
            h.click_at(at, Button::Left);
        }),
    ];
    for (name, make_jump) in sources {
        for searching in [false, true] {
            in_both_orders(FILES, |h| {
                h.open("c.txt", false);
                h.open("a.txt", false);
                jump(h, "a.txt", 1);
                if searching {
                    h.key("Ctrl+F");
                }
                make_jump(h);
                if searching {
                    h.key("Esc");
                }
                assert_ne!(here(h), at("a.txt", 1), "{name}, поиск: {searching}");
                h.key("Alt+Left");
                let back = if searching {
                    at("a.txt", 0)
                } else {
                    at("a.txt", 1)
                };
                assert_eq!(here(h), back, "{name}, поиск: {searching}");
            });
        }
    }
}

#[test]
fn search_leaves_the_place_it_began_at() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        jump(h, "a.txt", 1);
        h.key("Ctrl+F");
        h.type_in("foo");
        h.work();
        for key in ["F3", "F3"] {
            h.key(key);
        }
        assert_eq!(here(h), at("a.txt", 5));
        h.key("Esc");
        assert_eq!(way(h), [at("a.txt", 1), at("a.txt", 0)]);
        // Искать начали снова - место снова в истории.
        h.key("Ctrl+F");
        h.type_in("foo");
        h.work();
        h.key("F3");
        h.key("Esc");
        assert_eq!(way(h), [at("a.txt", 0)]);
    });
}

#[test]
fn selected_in_the_preview_is_a_leaving_and_the_preview_is_not() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        jump(h, "a.txt", 3);
        h.peek("b.txt");
        h.settle();
        h.key("Esc");
        assert_eq!(here(h), at("a.txt", 3));
        h.key("Alt+Left");
        assert_eq!(here(h), at("a.txt", 0), "предпросмотр ухода не пишет");
        h.key("Alt+Right");
        h.peek("b.txt");
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(here(h), at("b.txt", 0));
        h.key("Alt+Left");
        assert_eq!(here(h), at("a.txt", 3));
    });
}

#[test]
fn places_follow_the_renamed_file() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        jump(h, "a.txt", 3);
        h.open("b.txt", false);
        h.close("a.txt");
        h.rename("a.txt", "d.txt");
        h.settle();
        h.key("Alt+Left");
        h.settle();
        assert_eq!(here(h), at("d.txt", 3));
    });
}

#[test]
fn another_project_has_its_own_history() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        jump(h, "a.txt", 3);
        let (root, other) = (h.path(""), h.path("другой"));
        std::fs::create_dir_all(&other).unwrap();
        h.exec.set_project(other);
        h.settle();
        // Тексты прежнего проекта закрыты, а истории у нового нет: шаг назад - никуда.
        h.key("Alt+Left");
        h.settle();
        let shown = h.see::<crate::panes::view::ShownFiles>(&()).unwrap();
        assert_eq!(shown.active(), None);
        h.exec.set_project(root);
        h.settle();
    });
}

#[test]
fn history_outlives_its_panic() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        jump(h, "a.txt", 3);
        h.panic_at(ComponentId::History, ComponentCall::Handle, 0);
        h.key("Alt+Left");
        h.assert_panicked();
        assert_eq!(here(h), at("a.txt", 3));
        h.key("Alt+Left");
        assert_eq!(here(h), at("a.txt", 0));
    });
}

#[test]
fn history_remembers_a_hundred_places() {
    let text = "x\n".repeat(MAX_LOCATIONS + 50);
    in_both_orders(&[("a.txt", &text)], |h| {
        h.open("a.txt", false);
        for line in 1..=MAX_LOCATIONS + 20 {
            jump(h, "a.txt", line);
        }
        let way = way(h);
        assert_eq!(way.len(), MAX_LOCATIONS);
        assert_eq!(way.last(), Some(&at("a.txt", 20)));
    });
}
