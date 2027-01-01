//! История переходов: какие уходы с места она записывает, шаги назад и вперёд, переименование файла
//! и смена проекта.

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
    let path = h.path(name);
    h.exec.send(TextsMsg::MoveCaret {
        path,
        at: (line, 0).into(),
        cause: JumpCause::Jump,
    });
}

/// Имя показанного файла и строка курсора в нём.
fn current_location(h: &Harness) -> (String, usize) {
    let shown_files = h.see::<crate::panes::view::ShownFiles>(&()).unwrap();
    let path = shown_files.active().unwrap();
    let line = h.see::<Caret>(path).unwrap().position.line;

    (
        path.file_name().unwrap().to_string_lossy().into_owned(),
        line,
    )
}

/// Места, в которые ведут шаги назад, пока они есть.
fn walk_back(h: &mut Harness) -> Vec<(String, usize)> {
    let mut locations = Vec::new();
    loop {
        let location = current_location(h);
        h.key("Alt+Left");
        h.settle();
        let next_location = current_location(h);
        if next_location == location {
            return locations;
        }
        locations.push(next_location);
    }
}

fn location(name: &str, line: usize) -> (String, usize) {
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
        assert_eq!(current_location(h), location("a.txt", 3));
        for expected in [
            location("b.txt", 1),
            location("a.txt", 3),
            location("a.txt", 0),
        ] {
            h.key("Alt+Left");
            assert_eq!(current_location(h), expected);
        }
        h.key("Alt+Left");
        assert_eq!(current_location(h), location("a.txt", 0), "дальше некуда");
        for expected in [
            location("a.txt", 3),
            location("b.txt", 1),
            location("a.txt", 3),
        ] {
            h.key("Alt+Right");
            assert_eq!(current_location(h), expected);
        }
        // Боковые кнопки мыши делают то же самое.
        let point = h.at(&h.text_area("a.txt"), 0, 0);
        h.exec.press(point, Button::Back);
        assert_eq!(current_location(h), location("b.txt", 1));
        h.exec.press(point, Button::Forward);
        assert_eq!(current_location(h), location("a.txt", 3));
        // Новый переход стирает шаги вперёд.
        h.key("Alt+Left");
        h.open("c.txt", false);
        h.key("Alt+Right");
        assert_eq!(current_location(h), location("c.txt", 0));
        assert_eq!(walk_back(h)[0], location("b.txt", 1));
    });
}

/// Курсор сам стоит на последнем месте истории, и с него переходят: записывать нечего, но шаги
/// вперёд всё равно забыты.
#[test]
fn jump_from_the_remembered_place_forgets_the_way_forward() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        for line in [3, 5] {
            jump(h, "a.txt", line);
        }
        h.key("Alt+Left");
        assert_eq!(current_location(h), location("a.txt", 3));
        h.key("Ctrl+Home");
        jump(h, "a.txt", 2);
        h.key("Alt+Right");
        assert_eq!(current_location(h), location("a.txt", 2));
        assert_eq!(walk_back(h), [location("a.txt", 0)]);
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
        assert_eq!(current_location(h), location("a.txt", 3));
        h.key("Alt+Right");
        assert_eq!(current_location(h), location("b.txt", 0));
    });
}

/// Название способа перейти и сам переход.
type NamedJump = (&'static str, fn(&mut Harness));

#[test]
fn every_choice_of_a_tab_or_a_panel_is_a_leaving() {
    let choices: [NamedJump; 5] = [
        ("клавиша", |h| h.key("Ctrl+Tab")),
        ("вкладка", |h| {
            let tab_point = h.tab("b.txt");
            h.click_at(tab_point, Button::Left);
        }),
        ("панель", |h| h.key("Ctrl+2")),
        ("вкладка другой панели", |h| {
            let tab_point = h.tab("c.txt");
            h.click_at(tab_point, Button::Left);
        }),
        ("текст другой панели", |h| {
            h.click(&h.text_area("c.txt"), 1, 0);
        }),
    ];
    for (name, change_tab) in choices {
        in_both_orders(FILES, |h| {
            h.open("b.txt", false);
            h.open("c.txt", true);
            h.key("Ctrl+1");
            h.open("a.txt", false);
            jump(h, "a.txt", 3);
            change_tab(h);
            assert_ne!(current_location(h), location("a.txt", 3), "{name}");
            h.key("Alt+Left");
            assert_eq!(current_location(h), location("a.txt", 3), "{name}");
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
        assert_eq!(current_location(h), location("b.txt", 0));
        h.key("Alt+Left");
        assert_eq!(current_location(h), location("a.txt", 0));
    });
}

/// Пока поиск открыт, переходы не пишутся в историю, какой бы компонент их ни просил.
#[test]
fn jumps_while_searching_leave_no_history() {
    let sources: [NamedJump; 6] = [
        // Дерево, настройки и авторы строк открывают файл, а отметка и хлебные крошки ведут к месту
        // в нём.
        ("файл", |h| h.open("b.txt", false)),
        ("файл в соседней панели", |h| {
            h.open("b.txt", true)
        }),
        ("место", |h| jump(h, "a.txt", 3)),
        ("место в другом файле", |h| {
            let (path, at) = (h.path("c.txt"), Some((1, 0).into()));
            let params = OpenParams {
                show: true,
                ..OpenParams::default()
            };
            h.exec.send(TextsMsg::Open { path, at, params });
        }),
        // В поле поиска Ctrl+Tab ходит по частям строки, поэтому вкладки листаются из текста.
        ("следующая вкладка", |h| {
            h.focus_text_below("a.txt");
            h.key("Down");
            h.key("Ctrl+Tab");
        }),
        ("щелчок по вкладке", |h| {
            let tab_point = h.tab("c.txt");
            h.click_at(tab_point, Button::Left);
        }),
    ];
    for (name, make_jump) in sources {
        for is_searching in [false, true] {
            in_both_orders(FILES, |h| {
                h.open("c.txt", false);
                h.open("a.txt", false);
                jump(h, "a.txt", 1);
                if is_searching {
                    h.key("Ctrl+F");
                }
                make_jump(h);
                if is_searching {
                    h.key("Esc");
                }
                assert_ne!(
                    current_location(h),
                    location("a.txt", 1),
                    "{name}, поиск: {is_searching}"
                );
                h.key("Alt+Left");
                let expected = if is_searching {
                    location("a.txt", 0)
                } else {
                    location("a.txt", 1)
                };
                assert_eq!(
                    current_location(h),
                    expected,
                    "{name}, поиск: {is_searching}"
                );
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
        assert_eq!(current_location(h), location("a.txt", 5));
        h.key("Esc");
        assert_eq!(walk_back(h), [location("a.txt", 1), location("a.txt", 0)]);
        // Новый поиск снова записывает место, с которого он начат.
        h.key("Ctrl+F");
        h.type_in("foo");
        h.work();
        h.key("F3");
        h.key("Esc");
        assert_eq!(walk_back(h), [location("a.txt", 0)]);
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
        assert_eq!(current_location(h), location("a.txt", 3));
        h.key("Alt+Left");
        assert_eq!(
            current_location(h),
            location("a.txt", 0),
            "предпросмотр ухода не пишет"
        );
        h.key("Alt+Right");
        h.peek("b.txt");
        h.settle();
        h.key("Enter");
        h.settle();
        assert_eq!(current_location(h), location("b.txt", 0));
        h.key("Alt+Left");
        assert_eq!(current_location(h), location("a.txt", 3));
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
        assert_eq!(current_location(h), location("d.txt", 3));
    });
}

#[test]
fn another_project_has_its_own_history() {
    in_both_orders(FILES, |h| {
        h.open("a.txt", false);
        jump(h, "a.txt", 3);
        let (root, other_root) = (h.path(""), h.path("другой"));
        std::fs::create_dir_all(&other_root).unwrap();
        h.exec.set_project(other_root);
        h.settle();
        // Тексты прежнего проекта закрыты, а у нового истории ещё нет, поэтому шаг назад никуда не
        // ведёт.
        h.key("Alt+Left");
        h.settle();
        let shown_files = h.see::<crate::panes::view::ShownFiles>(&()).unwrap();
        assert_eq!(shown_files.active(), None);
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
        assert_eq!(current_location(h), location("a.txt", 3));
        h.key("Alt+Left");
        assert_eq!(current_location(h), location("a.txt", 0));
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
        let locations = walk_back(h);
        assert_eq!(locations.len(), MAX_LOCATIONS);
        assert_eq!(locations.last(), Some(&location("a.txt", 20)));
    });
}
