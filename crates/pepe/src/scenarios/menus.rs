//! Меню и кнопки окна: копирование путей из меню вкладки и строки дерева, цвет строк в списке мест,
//! кнопка настроек, раздел "Окружение" и повтор действия после установки программы.

use pepe_lib::infra::util::TempDir;
use pepe_ui::{
    draw::parts::{Control, Tone},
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

/// Выбирает в открытом меню пункт `text` и выполняет всё, что он начал.
fn choose_item(h: &mut Harness, text: &str) {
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

/// Открывает меню в точке `target`, выбирает пункт `text` и возвращает скопированное.
fn copy_by_menu(h: &mut Harness, target: Point, text: &str) -> Option<String> {
    h.click_at(target, Button::Right);
    choose_item(h, text);

    h.copied_text()
}

/// Меню вкладки и строки дерева копируют полный путь, путь от корня проекта и имя. Для файла вне
/// проекта путь от корня - тоже полный, а при нескольких выделенных строках копируются пути всех.
#[test]
fn tab_and_tree_menus_copy_the_path_its_root_form_and_the_name() {
    let outside_dir = TempDir::new("outside");
    std::fs::write(outside_dir.join("c.rs"), "").unwrap();
    in_both_orders(&[("src/a.rs", ""), ("b.rs", "")], |h| {
        h.open("src/a.rs", false);
        let path = outside_dir.join("c.rs");
        let params = OpenParams {
            show: true,
            ..OpenParams::default()
        };
        h.exec.send(TextsMsg::Open {
            path,
            at: None,
            params,
        });
        h.settle();
        let full_path = |path: std::path::PathBuf| Some(path.display().to_string());
        let copy_items = [UiText::CopyPath, UiText::CopyPathFromRoot, UiText::CopyName].map(t);
        let inner_tab = h.tab("a.rs");
        assert_eq!(
            copy_by_menu(h, inner_tab, copy_items[0]),
            full_path(h.path("src/a.rs"))
        );
        assert_eq!(
            copy_by_menu(h, inner_tab, copy_items[1]).as_deref(),
            Some("src/a.rs")
        );
        assert_eq!(
            copy_by_menu(h, inner_tab, copy_items[2]).as_deref(),
            Some("a.rs")
        );
        let outer_tab = h.tab("c.rs");
        assert_eq!(
            copy_by_menu(h, outer_tab, copy_items[1]),
            full_path(outside_dir.join("c.rs"))
        );
        assert_eq!(
            copy_by_menu(h, outer_tab, copy_items[2]).as_deref(),
            Some("c.rs")
        );

        let folder_row = h.row("src");
        assert_eq!(
            copy_by_menu(h, folder_row, copy_items[0]),
            full_path(h.path("src"))
        );
        assert_eq!(
            copy_by_menu(h, folder_row, copy_items[1]).as_deref(),
            Some("src")
        );
        assert_eq!(
            copy_by_menu(h, folder_row, copy_items[2]).as_deref(),
            Some("src")
        );
        let file_row = h.row("b.rs");
        assert_eq!(
            copy_by_menu(h, file_row, copy_items[0]),
            full_path(h.path("b.rs"))
        );
        assert_eq!(
            copy_by_menu(h, file_row, copy_items[1]).as_deref(),
            Some("b.rs")
        );
        h.choose("b.rs");
        h.key("Ctrl+A");
        let file_row = h.row("b.rs");
        assert_eq!(
            copy_by_menu(h, file_row, copy_items[1]).as_deref(),
            Some("src\nb.rs")
        );
        let message = Phrase::CopiedText(&"src, b.rs").to_string();
        assert_eq!(h.notice().map(|it| it.0), Some(&*message));
    });
}

const DEFINITION: &str = "textDocument/definition";

/// Место в файле `name`, каким его присылает сервер.
fn protocol_location(h: &Harness, name: &str, line: usize, character: usize) -> Value {
    let position = json!({"line": line, "character": character});

    json!({"uri": pepe_lib::lsp::uri(&h.path(name)), "range": {"start": position, "end": position}})
}

/// Строка из середины блочного комментария раскрашена как комментарий, потому что файл разбирается
/// целиком.
#[test]
fn place_line_inside_a_block_comment_is_colored_as_a_comment_of_its_file() {
    let files = [
        ("a.rs", "fn main() {\n    beta();\n}\n"),
        ("b.rs", "fn beta() {}\n/*\n beta\n*/\n"),
    ];
    in_both_orders(&files, |h| {
        h.open("a.rs", false);
        h.click(&h.text_area("a.rs"), 1, 6);
        let places = json!([
            protocol_location(h, "b.rs", 2, 1),
            protocol_location(h, "b.rs", 0, 3)
        ]);
        h.answers(DEFINITION, Ok(places));
        h.key("Ctrl+B");
        h.settle();
        let menu = h.see::<OpenMenu>(&()).expect("список мест");
        let comment_item = menu.items.iter().find(|it| {
            it.location
                .as_ref()
                .is_some_and(|(path, line)| *path == h.path("b.rs") && *line == 2)
        });
        let comment_item = comment_item.unwrap_or_else(|| panic!("{:?}", menu.items));
        let spans = &comment_item.code.as_ref().expect("код").spans;
        assert!(!spans.is_empty(), "{comment_item:?}");
        let comment_scope = SCOPES
            .iter()
            .position(|(name, _)| *name == "comment")
            .unwrap();
        let base_scope = |class: u8| SCOPES.get(usize::from(class)).map(|it| usize::from(it.1));
        for (_, _, class) in spans.iter() {
            assert_eq!(base_scope(class.0), Some(comment_scope), "{comment_item:?}");
        }
        let (start, end) = (spans[0].0, spans[spans.len() - 1].1);
        assert!(end > start, "{comment_item:?}");
        let fn_item = menu.items.iter().find(|it| {
            it.location
                .as_ref()
                .is_some_and(|(path, line)| *path == h.path("b.rs") && *line == 0)
        });
        let fn_spans = &fn_item.expect("строка fn").code.as_ref().unwrap().spans;
        let has_code_color = fn_spans
            .iter()
            .any(|(.., class)| base_scope(class.0) != Some(comment_scope));
        assert!(has_code_color, "строка кода - не комментарий: {fn_spans:?}");
    });
}

fn selected_setting(h: &Harness) -> Option<(usize, usize)> {
    h.see::<SettingsState>(&()).map(|it| it.selected)
}

/// Перебирает точки окна указателем и возвращает первую, под которой `wanted_spot`.
fn find_spot(h: &mut Harness, wanted_spot: HitSpot) -> Point {
    for y in (2..super::harness::HEIGHT as usize).step_by(4) {
        for x in (2..super::harness::WIDTH as usize).step_by(4) {
            let point = Point {
                x: x as f64 + 0.5,
                y: y as f64 + 0.5,
            };
            h.exec.move_pointer(point);
            let target = h
                .see::<PointerTarget>(&())
                .and_then(|hovered| hovered.hovered.clone());
            if target.is_some_and(|(_, spot)| spot == wanted_spot) {
                return point;
            }
        }
    }

    panic!("{wanted_spot:?} не нашлось")
}

/// Кнопка "Настройки" под панелью файлов открывает экран. Повторное нажатие попадает в затемнение
/// над кнопкой и закрывает его, а следующее снова открывает. Экран, открытый клавишами, закрывается
/// так же, и дерево потом работает как обычно.
#[test]
fn settings_button_of_the_footer_opens_and_closes_the_screen() {
    in_both_orders(&[("a.txt", "один\n"), ("b.txt", "два\n")], |h| {
        h.open("a.txt", false);
        let settings_button = find_spot(h, HitSpot::SettingsButton);
        h.click_at(settings_button, Button::Left);
        h.settle();
        assert!(selected_setting(h).is_some(), "открыт кнопкой");
        h.click_at(settings_button, Button::Left);
        h.settle();
        assert_eq!(selected_setting(h), None, "закрыт той же кнопкой");
        h.click_at(settings_button, Button::Left);
        h.settle();
        assert!(selected_setting(h).is_some(), "открыт снова");
        h.key("Esc");
        assert_eq!(selected_setting(h), None);

        h.key("Ctrl+Comma");
        assert!(selected_setting(h).is_some());
        h.click_at(settings_button, Button::Left);
        h.settle();
        assert_eq!(selected_setting(h), None, "затемнение над кнопкой");
        assert_eq!(h.tabs(), "!*a.txt|");
        h.click_row("b.txt");
        assert_eq!(h.tabs(), "!a.txt *b.txt|");
    });
}

/// Надписи экрана настроек.
fn screen_texts(h: &Harness) -> Vec<String> {
    let texts = h.exec.drawn(&SCREEN).flat_map(|it| it.texts());

    texts.map(|it| it.text.to_owned()).collect()
}

/// Первая строка раздела "Окружение" говорит, что идёт проверка, что всё на месте или скольких
/// программ нет. У ненайденной программы нет отметки.
#[test]
fn environment_section_sums_up_what_is_missing() {
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = Harness::not_started(&[], is_order_reversed);
        h.exec.start();
        assert_eq!(h.see::<Environment>(&()), Some(&None), "проверки ещё нет");
        h.key("Ctrl+Comma");
        h.key("Shift+Tab");
        h.key("Shift+Tab");
        assert_eq!(selected_setting(&h).map(|(section, _)| section), Some(5));
        let checking_text = t(UiText::WorkCheckingEnvironment).to_owned();
        assert!(
            screen_texts(&h).contains(&checking_text),
            "{:?}",
            screen_texts(&h)
        );
        h.settle();
        let all_in_place_text = t(UiText::AllInPlace).to_owned();
        assert!(
            screen_texts(&h).contains(&all_in_place_text),
            "{:?}",
            screen_texts(&h)
        );
        h.set_missing_programs(&["ffmpeg"]);
        h.exec.send(RequirementsMsg::Recheck);
        h.settle();
        let missing_text = Phrase::Missing(1).to_string();
        let texts = screen_texts(&h);
        assert!(
            texts.contains(&missing_text) && !texts.contains(&all_in_place_text),
            "{texts:?}"
        );
        let requirements = h.see::<Environment>(&()).unwrap().clone();
        let rows = crate::requirements::view::requirement_rows(requirements.as_deref());
        assert_eq!(rows[0].label, missing_text);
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

/// Распаковка 7z без нужной программы предлагает её установить. После установки распаковка
/// начинается сама, а в разделе "Окружение" программа отмечена найденной.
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
        let finished_works = h.run_works();
        h.finish(finished_works);
        while h.exec.receive_background() {}
        assert_eq!(h.title(), None);
        let is_unpacking = match h.see::<ViewerContent>(&h.path("a.7z")) {
            Some(ViewerContentView::Archive {
                unpacking: is_unpacking,
                ..
            }) => *is_unpacking,
            other => panic!("{other:?}"),
        };
        assert!(is_unpacking, "распаковка началась без второго нажатия");
        let requirements = h.see::<Environment>(&()).unwrap().clone().unwrap();
        let requirement = requirements
            .iter()
            .find(|it| it.name == "7z")
            .expect("строка 7z");
        assert!(requirement.path.is_some());
        let rows = crate::requirements::view::requirement_rows(Some(&requirements));
        let row = rows.iter().find(|row| row.label == "7z").unwrap();
        assert!(matches!(row.control, Control::StatusIcon(true)));
        h.settle();
    });
}

/// Заголовок tar пустого файла `name`: имя, права, размер и сумма байтов заголовка, в которой место
/// самой суммы занято пробелами.
fn empty_tar_entry(name: &str) -> [u8; 512] {
    let mut header = [0; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[100..107].copy_from_slice(b"0000644");
    header[124..135].copy_from_slice(b"00000000000");
    header[148..156].fill(b' ');
    let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
    header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());

    header
}

/// Запись архива с путём вне директории пропускается, и об этом сказано.
#[test]
fn skipped_entries_of_an_archive_are_reported() {
    in_both_orders(&[("a.txt", "a\n")], |h| {
        let headers = ["внутри", "../снаружи"].map(empty_tar_entry);
        std::fs::write(h.path("b.tar"), headers.concat()).unwrap();
        h.open("b.tar", false);
        h.key("Enter");
        h.settle();
        let (target, skipped_count) = (&"b", 1);
        let message = Phrase::UnpackedPartly {
            target,
            skipped_count,
        }
        .to_string();
        assert_eq!(h.notice(), Some((&*message, Tone::Error)));
        assert!(h.path("b/внутри").exists());
    });
}
