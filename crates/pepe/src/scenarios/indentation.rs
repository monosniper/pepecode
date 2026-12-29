//! Сценарии отступа файла: слои `.editorconfig`, настроек и угаданного по тексту, Enter, Tab,
//! Shift+Tab, ширина таба на экране и отступ в строке статуса.

use pepe_core::{Command, IndentStyle};

use super::{
    harness::{Harness, in_both_orders},
    probes::ObserverProbeMsg,
    texts::{carets_text, delete_on_disk},
};
use crate::{
    config::msg::ConfigMsg,
    texts::{
        msg::TextsMsg,
        view::{Text, Viewport},
    },
};

const TABS: &str = "fn a() {\n\tb();\n\tc();\n}\n";
const TWO: &str = "fn a() {\n  b();\n  c();\n}\n";
const FOUR: &str = "fn a() {\n    b();\n    c();\n}\n";
const MIXED: &str = "fn a() {\n  b();\n  c();\n\td();\n}\nfn e() {\n  f();\n}\n";
const FILES: &[(&str, &str)] = &[
    ("tabs.rs", TABS),
    ("two.rs", TWO),
    ("four.rs", FOUR),
    ("mixed.rs", MIXED),
    ("a.ts", FOUR),
    ("src/b.rs", FOUR),
    (".editorconfig", "root = true\n"),
];

/// Стиль, шаг и ширина таба открытого файла.
fn indentation(h: &Harness, name: &str) -> (IndentStyle, usize, usize) {
    let indentation = h.see::<Text>(&h.path(name)).unwrap().indentation;

    (indentation.style, indentation.size, indentation.tab_width)
}

/// Набирает в начале файла строку со скобкой, Enter и Tab и возвращает отступ новой строки.
fn typed_indent(h: &mut Harness, name: &str) -> String {
    h.key("Ctrl+Home");
    h.type_in("x {");
    h.key("Enter");
    h.key("Tab");
    h.key("y");
    let text = h.text(name);
    let line = text.lines().nth(1).unwrap();

    line.split('y').next().unwrap().to_owned()
}

/// Применяет текст файла настроек.
fn apply_settings(h: &mut Harness, text: &str) {
    let (settings, problems) = pepe_lib::config::settings::parse(text);
    assert_eq!(problems, Vec::<String>::new());
    h.exec.send(ConfigMsg::Settings(Box::new(settings)));
    h.settle();
}

fn write_editorconfig(h: &mut Harness, text: &str) {
    std::fs::write(h.path(".editorconfig"), text).unwrap();
    h.watched(&[".editorconfig"]);
    h.settle();
}

fn status(h: &Harness) -> Vec<String> {
    let area = crate::status::view::STATUS_AREA;

    h.rows(&area).into_iter().map(|(_, text)| text).collect()
}

fn shows(h: &Harness, label: &str) -> bool {
    status(h).iter().any(|text| text.ends_with(label))
}

#[test]
fn enter_and_tab_step_as_the_file_is_already_indented() {
    in_both_orders(FILES, |h| {
        for (name, unit, label) in [
            ("tabs.rs", "\t", "LF · Таб 4"),
            ("two.rs", "  ", "LF · 2"),
            ("four.rs", "    ", "LF · 4"),
            ("mixed.rs", "  ", "LF · 2"),
        ] {
            h.open(name, false);
            assert!(shows(h, label), "{name}: {:?}", status(h));
            assert_eq!(typed_indent(h, name), unit.repeat(2), "{name}");
        }
    });
}

/// В тексте без отступов шаг берётся из описания языка.
#[test]
fn text_without_indents_takes_the_step_of_its_language() {
    in_both_orders(&[("a.pp", "x\n"), ("a.rs", "x\n")], |h| {
        for (name, step) in [("a.pp", "  "), ("a.rs", "    ")] {
            h.open(name, false);
            assert_eq!(typed_indent(h, name), step.repeat(2), "{name}");
        }
    });
}

#[test]
fn shift_tab_takes_one_step_of_the_file_from_the_caret_line() {
    in_both_orders(FILES, |h| {
        for (name, left) in [
            ("tabs.rs", "b();"),
            ("two.rs", "b();"),
            ("four.rs", "b();"),
            ("mixed.rs", "b();"),
        ] {
            h.open(name, false);
            let old_text = h.text(name);
            h.key("Shift+Tab");
            assert!(!h.is_dirty(name), "{name}: у строки нет отступа");
            h.key("Down");
            h.key("End");
            let column = old_text.lines().nth(1).unwrap().len();
            h.key("Shift+Tab");
            let expected = old_text.replacen(old_text.lines().nth(1).unwrap(), left, 1);
            assert_eq!(h.text(name), expected, "{name}");
            assert_eq!(carets_text(h, name), format!("1:{}", left.len()));
            h.key("Ctrl+Z");
            assert_eq!(
                (h.text(name), h.is_dirty(name)),
                (old_text, false),
                "{name}"
            );
            assert_eq!(carets_text(h, name), format!("1:{column}"));
        }
        // Шаг из `.editorconfig` сильнее угаданного.
        write_editorconfig(h, "root = true\n[*]\nindent_size = 3\n");
        h.key("Shift+Tab");
        assert_eq!(h.text("mixed.rs"), MIXED.replacen("  b", "b", 1));
        h.open("four.rs", false);
        h.key("Shift+Tab");
        assert_eq!(h.text("four.rs"), FOUR.replacen("    b", " b", 1));
    });
}

#[test]
fn shift_tab_moves_selected_lines_and_every_caret_in_one_step() {
    in_both_orders(FILES, |h| {
        h.open("four.rs", false);
        h.key("Shift+Down");
        h.key("Shift+Down");
        h.key("Shift+Down");
        h.key("Shift+Tab");
        assert_eq!(h.text("four.rs"), "fn a() {\nb();\nc();\n}\n");
        assert_eq!(carets_text(h, "four.rs"), "3:0-0:0");
        h.key("Ctrl+Z");
        assert_eq!(
            (h.text("four.rs"), h.is_dirty("four.rs")),
            (FOUR.into(), false)
        );
        h.key("Esc");
        h.key("Ctrl+Home");
        h.key("Down");
        h.key("End");
        h.key("Ctrl+Alt+Down");
        // Удержанная клавиша сдвигает и дальше.
        h.key("Tab");
        h.key("Home");
        h.key("Tab");
        h.key("Shift+Tab");
        h.repeat("Shift+Tab");
        assert_eq!(h.text("four.rs"), "fn a() {\nb();    \nc();    \n}\n");
        assert_eq!(carets_text(h, "four.rs"), "1:0 2:0");
        h.key("Ctrl+Z");
        assert_eq!(
            h.text("four.rs"),
            "fn a() {\n    b();    \n    c();    \n}\n"
        );
    });
}

#[test]
fn shift_tab_in_a_field_and_under_a_question_leaves_the_text_alone() {
    in_both_orders(FILES, |h| {
        h.open("four.rs", false);
        h.key("Down");
        h.key("Ctrl+F");
        h.type_in("b");
        h.key("Shift+Tab");
        assert!(!h.is_dirty("four.rs"));
        h.key("Esc");
        h.key("x");
        let new_text = h.text("four.rs");
        delete_on_disk(h, "four.rs");
        h.key("Shift+Tab");
        assert_eq!(h.text("four.rs"), new_text);
    });
}

#[test]
fn editorconfig_beats_the_settings_and_they_beat_the_text() {
    in_both_orders(FILES, |h| {
        for name in ["two.rs", "a.ts", "src/b.rs"] {
            h.open(name, false);
        }
        assert_eq!(indentation(h, "two.rs"), (IndentStyle::Spaces, 2, 4));
        apply_settings(
            h,
            "indent = 3\ntab_width = 6\nindent.typescript = tab\ntab_width.typescript = 2\n",
        );
        assert_eq!(indentation(h, "two.rs"), (IndentStyle::Spaces, 3, 6));
        assert_eq!(indentation(h, "a.ts").0, IndentStyle::Tabs);
        assert_eq!(indentation(h, "a.ts").2, 2);

        write_editorconfig(
            h,
            "root = true\n[*]\nindent_style = space\nindent_size = 8\n[src/*.rs]\nindent_style = tab\n",
        );
        assert_eq!(indentation(h, "two.rs"), (IndentStyle::Spaces, 8, 8));
        assert_eq!(indentation(h, "a.ts"), (IndentStyle::Spaces, 8, 8));
        assert_eq!(indentation(h, "src/b.rs"), (IndentStyle::Tabs, 8, 8));
        assert_eq!(typed_indent(h, "src/b.rs"), "\t\t");

        write_editorconfig(h, "root = true\n");
        assert_eq!(indentation(h, "two.rs"), (IndentStyle::Spaces, 3, 6));
        apply_settings(h, "");
        assert_eq!(indentation(h, "two.rs"), (IndentStyle::Spaces, 2, 4));
    });
}

#[test]
fn editorconfig_saved_in_the_editor_is_read_again() {
    in_both_orders(FILES, |h| {
        h.open("two.rs", false);
        h.open(".editorconfig", false);
        h.key("Ctrl+End");
        h.type_in("[*.rs]");
        h.key("Enter");
        h.type_in("indent_size = 5");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(indentation(h, "two.rs"), (IndentStyle::Spaces, 5, 5));
    });
}

#[test]
fn moved_file_takes_the_indentation_of_its_new_folder() {
    let rules = "root = true\n[src/*]\nindent_size = 6\n";
    let files = &[
        ("two.rs", TWO),
        ("src/b.rs", FOUR),
        (".editorconfig", rules),
    ];
    in_both_orders(files, |h| {
        h.open("two.rs", false);
        assert_eq!(indentation(h, "two.rs").1, 2);
        let (old, new) = (h.path("two.rs"), h.path("src/two.rs"));
        std::fs::rename(&old, &new).unwrap();
        h.exec.send(ObserverProbeMsg::Moved { old, new });
        h.settle();
        assert_eq!(indentation(h, "src/two.rs").1, 6);
    });
}

#[test]
fn tab_is_drawn_as_wide_as_the_file_says() {
    in_both_orders(FILES, |h| {
        h.open("tabs.rs", false);
        let tab_cells = |h: &Harness| {
            let viewport = h.see::<Viewport>(&h.path("tabs.rs")).unwrap();

            (viewport.rows[1].char_edge(1) / viewport.grid.cell).round()
        };
        assert_eq!(tab_cells(h), 4.0);
        write_editorconfig(h, "root = true\n[*]\ntab_width = 8\n");
        assert_eq!(tab_cells(h), 8.0);
        assert!(shows(h, "LF · Таб 8"));
    });
}

/// Длинная строка раскладывается от начала видимой части, а табы в ней стоят там же, где от начала
/// строки: и при ширине таба, на которую шаг видимой части не делится.
#[test]
fn tabs_of_a_shifted_line_stand_where_they_do_from_its_start() {
    let line = "a\tbc\tdef\t".repeat(60);
    in_both_orders(
        &[("a.txt", &line), (".editorconfig", "root = true\n")],
        |h| {
            h.open("a.txt", false);
            for tab_width in [4, 6] {
                write_editorconfig(h, &format!("root = true\n[*]\ntab_width = {tab_width}\n"));
                for _ in 0..4 {
                    let path = h.path("a.txt");
                    let revision = h.see::<Text>(&path).unwrap().revision();
                    h.exec.send(TextsMsg::Edit {
                        path: path.clone(),
                        revision,
                        command: Command::ScrollSideways(75.0),
                        reveal: false,
                    });
                    let viewport = h.see::<Viewport>(&path).unwrap();
                    let row = &viewport.rows[0];
                    assert!(row.from > 0 && row.to - row.from > 5);
                    for column in row.from..row.to {
                        let cell = pepe_core::cells::advance(&line[..column], 0, tab_width);
                        let drawn_cell = (row.char_edge(column) / viewport.grid.cell).round();
                        assert_eq!(drawn_cell, cell as f32, "{tab_width}: {column}");
                    }
                }
            }
        },
    );
}

/// Файл переформатировали снаружи: отступ угадан по новому тексту.
#[test]
fn indentation_is_detected_again_after_a_reload() {
    in_both_orders(FILES, |h| {
        h.open("tabs.rs", false);
        assert_eq!(indentation(h, "tabs.rs").0, IndentStyle::Tabs);
        h.change_on_disk("tabs.rs", TWO);
        assert_eq!(h.text("tabs.rs"), TWO);
        let (style, size, _) = indentation(h, "tabs.rs");
        assert_eq!((style, size), (IndentStyle::Spaces, 2));
        assert_eq!(typed_indent(h, "tabs.rs"), "    ");
    });
}

/// Tab по выделению в несколько строк сдвигает их, а не заменяет отступом.
#[test]
fn tab_moves_the_selected_lines_and_undo_returns_them() {
    in_both_orders(FILES, |h| {
        h.open("four.rs", false);
        h.key("Down");
        h.key("Shift+Down");
        h.key("Shift+Down");
        h.key("Tab");
        let moved_text = "fn a() {\n        b();\n        c();\n}\n";
        assert_eq!(h.text("four.rs"), moved_text);
        h.key("Shift+Tab");
        assert_eq!(h.text("four.rs"), FOUR, "выделение осталось на строках");
        h.key("Tab");
        h.key("Ctrl+Z");
        assert_eq!(h.text("four.rs"), FOUR);
    });
}

/// Пока текст об отступе не говорит, у шаблона он - языка результата.
#[test]
fn template_is_indented_like_its_result() {
    let files = [
        ("a.json.erb", "{}\n"),
        ("b.erb", "{}\n"),
        ("c.erb", "слова\n"),
    ];
    in_both_orders(&files, |h| {
        for (name, size) in [("a.json.erb", 4), ("b.erb", 4), ("c.erb", 2)] {
            h.open(name, false);
            assert_eq!(
                indentation(h, name),
                (IndentStyle::Spaces, size, 4),
                "{name}"
            );
        }
    });
}
