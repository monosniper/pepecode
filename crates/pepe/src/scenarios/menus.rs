//! Меню и кнопки окна: пути из меню вкладки и строки дерева, цвет строк мест, кнопка настроек в
//! подвале, раздел "Окружение" и действие, повторённое после установки программы.

use pepe_ui::{
    draw::parts::Control,
    syntax::SCOPES,
    text::{Phrase, UiText, t},
};
use serde_json::{Value, json};

use super::harness::{Harness, in_both_orders};
use crate::{
    exec::{
        input::{Button, HitSpot},
        view::{Point, PointerTarget},
    },
    popup::view::OpenMenu,
    requirements::{msg::RequirementsMsg, view::Environment},
    settings_screen::view::{SCREEN, SettingsState},
    texts::msg::{OpenParams, TextsMsg},
    viewers::view::{ViewerContent, ViewerContentView},
};

/// Пункт `text` открытого меню выбран клавишами и нажат; всё начатое кончено.
fn pick(h: &mut Harness, text: &str) {
    let items: Vec<String> = h
        .see::<OpenMenu>(&())
        .expect("меню")
        .items
        .iter()
        .map(|it| it.text.clone())
        .collect();
    let row = items
        .iter()
        .position(|it| it == text)
        .unwrap_or_else(|| panic!("{text}: {items:?}"));
    for _ in 0..row {
        h.key("Down");
    }
    h.key("Enter");
    h.settle();
    assert!(h.see::<OpenMenu>(&()).is_none(), "меню закрыто");
}

/// Правая кнопка в точке `at`, затем пункт `text`: что скопировано.
fn copied_by(h: &mut Harness, at: Point, text: &str) -> Option<String> {
    h.click_at(at, Button::Right);
    pick(h, text);

    h.copied()
}

/// Меню вкладки и строки дерева копируют полный путь, путь от корня и имя; путь от корня файла
/// вне проекта - полный; среди выделенных строк - пути всех.
#[test]
fn tab_and_tree_menus_copy_the_path_its_root_form_and_the_name() {
    let outside = Harness::folder(&[("c.rs", "")]);
    let outside = &outside;
    in_both_orders(&[("src/a.rs", ""), ("b.rs", "")], |h| {
        h.open("src/a.rs", false);
        let path = outside.join("c.rs");
        let how = OpenParams {
            show: true,
            ..OpenParams::default()
        };
        h.exec.send(TextsMsg::Open {
            path,
            at: None,
            how,
        });
        h.settle();
        let full = |path: std::path::PathBuf| Some(path.display().to_string());
        let tab = [UiText::CopyPath, UiText::CopyPathFromRoot, UiText::CopyName].map(t);
        let a = h.tab("a.rs");
        assert_eq!(copied_by(h, a, tab[0]), full(h.path("src/a.rs")));
        assert_eq!(copied_by(h, a, tab[1]).as_deref(), Some("src/a.rs"));
        assert_eq!(copied_by(h, a, tab[2]).as_deref(), Some("a.rs"));
        let c = h.tab("c.rs");
        assert_eq!(copied_by(h, c, tab[1]), full(outside.join("c.rs")));
        assert_eq!(copied_by(h, c, tab[2]).as_deref(), Some("c.rs"));

        let src = h.row("src");
        assert_eq!(copied_by(h, src, tab[0]), full(h.path("src")));
        assert_eq!(copied_by(h, src, tab[1]).as_deref(), Some("src"));
        assert_eq!(copied_by(h, src, tab[2]).as_deref(), Some("src"));
        let b = h.row("b.rs");
        assert_eq!(copied_by(h, b, tab[0]), full(h.path("b.rs")));
        assert_eq!(copied_by(h, b, tab[1]).as_deref(), Some("b.rs"));
        h.choose("b.rs");
        h.key("Ctrl+A");
        let b = h.row("b.rs");
        assert_eq!(copied_by(h, b, tab[1]).as_deref(), Some("src\nb.rs"));
        let said = Phrase::CopiedText(&"src, b.rs").to_string();
        assert_eq!(h.notice().map(|it| it.0), Some(&*said));
    });
    let _ = std::fs::remove_dir_all(outside);
}

const DEFINITION: &str = "textDocument/definition";

/// Место протокола в файле `name`.
fn place(h: &Harness, name: &str, line: usize, character: usize) -> Value {
    let at = json!({"line": line, "character": character});

    json!({"uri": pepe_lib::lsp::uri(&h.path(name)), "range": {"start": at, "end": at}})
}

/// Строка места внутри блочного комментария окрашена как комментарий: по разбору всего файла.
#[test]
fn place_line_inside_a_block_comment_is_colored_as_a_comment_of_its_file() {
    let files = [
        ("a.rs", "fn main() {\n    beta();\n}\n"),
        ("b.rs", "fn beta() {}\n/*\n beta\n*/\n"),
    ];
    in_both_orders(&files, |h| {
        h.open("a.rs", false);
        h.click(&h.text_area("a.rs"), 1, 6);
        let places = json!([place(h, "b.rs", 2, 1), place(h, "b.rs", 0, 3)]);
        h.answers(DEFINITION, Ok(places));
        h.key("Ctrl+B");
        h.settle();
        let list = h.see::<OpenMenu>(&()).expect("список мест");
        let inside = list.items.iter().find(|it| {
            it.location
                .as_ref()
                .is_some_and(|(path, line)| *path == h.path("b.rs") && *line == 2)
        });
        let inside = inside.unwrap_or_else(|| panic!("{:?}", list.items));
        let spans = &inside.code.as_ref().expect("код").spans;
        assert!(!spans.is_empty(), "{inside:?}");
        let comment = SCOPES
            .iter()
            .position(|(name, _)| *name == "comment")
            .unwrap();
        let base = |class: u8| SCOPES.get(usize::from(class)).map(|it| usize::from(it.1));
        for (_, _, class) in spans.iter() {
            assert_eq!(base(class.0), Some(comment), "{inside:?}");
        }
        let (from, to) = (spans[0].0, spans[spans.len() - 1].1);
        assert!(to > from, "{inside:?}");
        let fn_line = list.items.iter().find(|it| {
            it.location
                .as_ref()
                .is_some_and(|(path, line)| *path == h.path("b.rs") && *line == 0)
        });
        let fn_spans = &fn_line.expect("строка fn").code.as_ref().unwrap().spans;
        let other = fn_spans
            .iter()
            .any(|(.., class)| base(class.0) != Some(comment));
        assert!(other, "строка кода - не комментарий: {fn_spans:?}");
    });
}

fn screen(h: &Harness) -> Option<(usize, usize)> {
    h.see::<SettingsState>(&()).map(|it| it.selected)
}

/// Точка окна над местом с источником нажатия `wanted`: ищется указателем по сетке.
fn find(h: &mut Harness, wanted: HitSpot) -> Point {
    for y in (2..super::harness::HEIGHT as usize).step_by(4) {
        for x in (2..super::harness::WIDTH as usize).step_by(4) {
            let at = Point {
                x: x as f64 + 0.5,
                y: y as f64 + 0.5,
            };
            h.exec.move_pointer(at);
            let over = h
                .see::<PointerTarget>(&())
                .and_then(|hovered| hovered.hovered.clone());
            if over.is_some_and(|(_, spot)| spot == wanted) {
                return at;
            }
        }
    }

    panic!("{wanted:?} не нашлось")
}

/// Кнопка "Настройки" в подвале открывает экран; повторное нажатие на неё (на затемнение над
/// ней) закрывает и забывает, кто открыл: третье открывает снова. Открытое клавишами
/// закрывает нажатие на затемнение над кнопкой, нажатие по строке дерева потом действует как
/// обычно.
#[test]
fn settings_button_of_the_footer_opens_and_closes_the_screen() {
    in_both_orders(&[("a.txt", "один\n"), ("b.txt", "два\n")], |h| {
        h.open("a.txt", false);
        let footer = find(h, HitSpot::SettingsButton);
        h.click_at(footer, Button::Left);
        h.settle();
        assert!(screen(h).is_some(), "открыт кнопкой");
        h.click_at(footer, Button::Left);
        h.settle();
        assert_eq!(screen(h), None, "закрыт той же кнопкой");
        h.click_at(footer, Button::Left);
        h.settle();
        assert!(screen(h).is_some(), "открыт снова");
        h.key("Esc");
        assert_eq!(screen(h), None);

        h.key("Ctrl+Comma");
        assert!(screen(h).is_some());
        h.click_at(footer, Button::Left);
        h.settle();
        assert_eq!(screen(h), None, "затемнение над кнопкой");
        assert_eq!(h.tabs(), "!*a.txt|");
        h.click_row("b.txt");
        assert_eq!(h.tabs(), "!a.txt *b.txt|");
    });
}

/// Надписи экрана настроек.
fn drawn(h: &Harness) -> Vec<String> {
    let drawn = h.exec.drawn(&SCREEN).flat_map(|it| it.texts());

    drawn.map(|it| it.text.to_owned()).collect()
}

/// Первая строка "Окружения": до проверки - "проверка", всё найдено - "всё на месте", иначе -
/// сколько нет; строка ненайденного без отметки.
#[test]
fn environment_section_sums_up_what_is_missing() {
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = Harness::not_started(&[], reversed);
        h.exec.start();
        assert_eq!(h.see::<Environment>(&()), Some(&None), "проверки ещё нет");
        h.key("Ctrl+Comma");
        h.key("Shift+Tab");
        assert_eq!(screen(&h).map(|(section, _)| section), Some(5));
        let checking = t(UiText::WorkCheckingEnvironment).to_owned();
        assert!(drawn(&h).contains(&checking), "{:?}", drawn(&h));
        h.settle();
        let all = t(UiText::AllInPlace).to_owned();
        assert!(drawn(&h).contains(&all), "{:?}", drawn(&h));
        h.set_missing_programs(&["ffmpeg"]);
        h.exec.send(RequirementsMsg::Recheck);
        h.settle();
        let missing = Phrase::Missing(1).to_string();
        let words = drawn(&h);
        assert!(
            words.contains(&missing) && !words.contains(&all),
            "{words:?}"
        );
        let requirements = h.see::<Environment>(&()).unwrap().clone();
        let rows = crate::requirements::view::requirement_rows(requirements.as_deref());
        assert_eq!(rows[0].label, missing);
        let ffmpeg = rows
            .iter()
            .find(|row| row.label == "ffmpeg")
            .expect("ffmpeg");
        assert!(matches!(ffmpeg.control, Control::StatusIcon(false)));
        let git = rows.iter().find(|row| row.label == "git").expect("git");
        assert!(matches!(git.control, Control::StatusIcon(true)));
        h.check();
    }
}

/// Распаковка 7z без программы спрашивает о ней; после установки распаковка начинается сама, а
/// в "Окружении" 7z найден.
#[test]
fn unpacking_repeats_by_itself_after_install() {
    in_both_orders(&[("a.txt", "a\n"), ("a.7z", "7z")], |h| {
        h.open("a.7z", false);
        assert_eq!(h.title(), None);
        h.set_missing_programs(&["7z"]);
        h.exec.send(RequirementsMsg::Recheck);
        h.settle();
        h.key("Enter");
        h.settle();
        assert!(
            h.title().is_some_and(|it| it.contains("7z")),
            "{:?}",
            h.title()
        );
        h.set_missing_programs(&[]);
        h.key("Enter");
        let installed = h.run_works();
        h.finish(installed);
        while h.exec.receive_background() {}
        assert_eq!(h.title(), None);
        let unpacking = match h.see::<ViewerContent>(&h.path("a.7z")) {
            Some(ViewerContentView::Archive { unpacking, .. }) => *unpacking,
            other => panic!("{other:?}"),
        };
        assert!(unpacking, "распаковка началась без второго нажатия");
        let requirements = h.see::<Environment>(&()).unwrap().clone().unwrap();
        let seven = requirements
            .iter()
            .find(|it| it.name == "7z")
            .expect("строка 7z");
        assert!(seven.found.is_some());
        let rows = crate::requirements::view::requirement_rows(Some(&requirements));
        let row = rows.iter().find(|row| row.label == "7z").unwrap();
        assert!(matches!(row.control, Control::StatusIcon(true)));
        h.settle();
    });
}
