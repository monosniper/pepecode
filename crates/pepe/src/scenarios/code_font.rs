//! Шрифт кода: список в настройках, выбор клавишами и мышью, лигатуры, шрифт, которого нет в
//! системе. Шрифты системы здесь - тестовые из репозитория: Test Plain Mono без лигатур и Test Tall
//! Mono с ними и с высокой строкой.

use std::path::Path;

use pepe_lib::{config::settings, keymap::key_press::press};
use pepe_ui::{
    draw::{
        BUILT_IN_CODE_FONT, Face, FontDatabase, Item,
        parts::{SettingsPart, SettingsSpot},
    },
    text::{Phrase, UiText, shown, t},
};

use super::{
    harness::{Harness, WIDTH, in_both_orders, pressed},
    hints::{DOCBLOCK, block_rows, enable_php},
};
use crate::{
    config::view::{CurrentSettings, Language, Style},
    exec::{
        input::{Button, CursorIcon, HitSpot},
        view::{Point, PointerTarget},
    },
    preview::view::preview_area,
    settings_screen::view::{SCREEN, SettingsState},
    texts::view::Viewport,
};

const PLAIN: &str = "Test Plain Mono";
const TALL: &str = "Test Tall Mono";
/// Строка "Шрифт кода" раздела "Вид".
const FONT_ROW: usize = 9;

/// Приносит шрифты системы.
pub(super) fn bring_fonts(h: &mut Harness) {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/assets/test-fonts");
    let mut fonts = FontDatabase::new();
    for name in ["TestPlainMono.ttf", "TestTallMono.ttf"] {
        fonts
            .load_font_file(directory.join(name))
            .expect("шрифт прочитан");
    }
    h.exec.system_fonts(&fonts);
    h.settle();
}

pub(super) fn set_font(h: &mut Harness, family: &str, ligatures: bool) {
    h.configure(|settings| {
        settings.code_font = family.into();
        settings.ligatures = ligatures;
    });
}

fn screen_texts(h: &Harness) -> Vec<String> {
    let rows = h.rows(&SCREEN).into_iter();

    rows.map(|(_, text)| text).collect()
}

fn shows(h: &Harness, text: &str) -> bool {
    screen_texts(h).iter().any(|shown| shown.contains(text))
}

fn is_list_open(h: &Harness) -> bool {
    shows(h, t(UiText::MonospacedFonts))
}

fn cell(h: &Harness) -> f32 {
    let views = h.exec.views();

    views.fonts().cell(views.style().scale)
}

/// Открывает раздел "Вид" и выбирает строку `row`, поэтому она видна.
fn show_row(h: &mut Harness, row: usize) {
    h.key("Ctrl+Comma");
    while h.see::<SettingsState>(&()).unwrap().selected.1 != row {
        h.key("Down");
    }
    h.wait(1000);
}

/// Открывает список шрифтов клавишами.
fn open_list(h: &mut Harness) {
    show_row(h, FONT_ROW);
    h.key("Enter");
    h.settle();
    assert!(is_list_open(h));
}

fn stored_font(h: &Harness) -> String {
    let text = std::fs::read_to_string(h.settings_file()).unwrap_or_default();

    settings::parse(&text).0.code_font
}

fn spot_at(h: &mut Harness, point: Point) -> Option<SettingsSpot> {
    h.exec.move_pointer(point);
    let target = h.see::<PointerTarget>(&()).unwrap().hovered.clone();
    match target {
        Some((_, HitSpot::Settings(spot))) => Some(spot),
        _ => None,
    }
}

/// Набранное ищет шрифт по имени, Enter выбирает его: код сразу написан им, а имя записано.
#[test]
fn font_is_found_by_name_and_applied_at_once() {
    in_both_orders(&[("a.txt", "код => abc\nвторая\n")], |h| {
        bring_fonts(h);
        h.open("a.txt", false);
        let old_cell = cell(h);
        open_list(h);
        for text in [
            &*Phrase::BuiltInFont(shown(BUILT_IN_CODE_FONT)).to_string(),
            PLAIN,
            TALL,
        ] {
            assert!(shows(h, text), "{text}");
        }
        assert!(shows(h, t(UiText::NoLigatures)));
        h.type_in("tall");
        assert!(shows(h, TALL) && !shows(h, PLAIN));
        h.key("Enter");
        h.work();
        assert!(!is_list_open(h) && shows(h, TALL));
        assert_eq!(stored_font(h), TALL);
        assert_ne!(cell(h), old_cell);
        // Строка этого шрифта выше обычной.
        let style = h.see::<Style>(&()).unwrap();
        assert_eq!(style.line(), 23);
        assert_eq!(
            style.scale.line(Face::Mono),
            18,
            "строки интерфейса прежние"
        );
        h.key("Esc");
        let grid = h.see::<Viewport>(&h.path("a.txt")).unwrap().grid;
        assert_eq!((grid.cell, grid.line), (cell(h), 23));
    });
}

/// Стрелки ходят по списку, Esc закрывает только его, и шрифт остаётся прежним.
#[test]
fn list_closes_without_a_choice() {
    in_both_orders(&[("a.txt", "код")], |h| {
        bring_fonts(h);
        open_list(h);
        h.key("Down");
        h.key("Esc");
        assert!(!is_list_open(h));
        assert!(h.see::<SettingsState>(&()).is_some(), "экран открыт");
        h.key("Enter");
        assert!(is_list_open(h));
        // Щелчок мимо списка закрывает его и больше ничего не делает.
        h.click_at(Point { x: 5.0, y: 5.0 }, Button::Left);
        assert!(!is_list_open(h));
        assert!(h.see::<SettingsState>(&()).is_some());
        h.key("Enter");
        h.type_in("нет такого");
        assert!(shows(h, t(UiText::NothingFound)));
        h.key("Enter");
        assert!(is_list_open(h), "выбирать нечего");
        h.work();
        assert_eq!(stored_font(h), BUILT_IN_CODE_FONT);
        h.key("Esc");
        h.key("Enter");
        (0..2).for_each(|_| h.key("Down"));
        h.key("Enter");
        h.work();
        assert_eq!(stored_font(h), TALL);
        // Открытый снова список стоит на выбранном.
        h.key("Enter");
        h.key("Up");
        h.key("Enter");
        h.work();
        assert_eq!(stored_font(h), PLAIN);
    });
}

/// Строка списка под указателем - рука и подсветка, нажатие выбирает её.
#[test]
fn font_is_chosen_by_the_pointer() {
    in_both_orders(&[("a.txt", "код")], |h| {
        bring_fonts(h);
        open_list(h);
        let row = h.label(&SCREEN, PLAIN);
        let plain_frame = h.pixels();
        let spot = spot_at(h, row);
        assert_eq!(spot, Some(SettingsSpot::Spot(SettingsPart::Font(1))));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        assert!(h.pixels() != plain_frame, "строка подсвечена");
        let field = h.label(&SCREEN, t(UiText::FindFont));
        assert_eq!(spot_at(h, field), Some(SettingsSpot::Field(FONT_ROW)));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
        let title = h.label(&SCREEN, t(UiText::MonospacedFonts));
        assert_eq!(
            spot_at(h, title),
            Some(SettingsSpot::Spot(SettingsPart::FontList))
        );
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        h.click_at(title, Button::Left);
        assert!(is_list_open(h));
        h.click_at(row, Button::Left);
        h.work();
        assert!(!is_list_open(h));
        assert_eq!(stored_font(h), PLAIN);
        // Поле с выбранным шрифтом тоже нажимается.
        let select = h.label(&SCREEN, PLAIN);
        spot_at(h, select);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(select, Button::Left);
        assert!(is_list_open(h));
    });
}

/// Список не показывается, пока шрифты не найдены, а набранное за это время не теряется.
#[test]
fn list_waits_for_the_first_search() {
    in_both_orders(&[("a.txt", "код")], |h| {
        bring_fonts(h);
        show_row(h, FONT_ROW);
        h.exec.key(&pressed("Enter"));
        assert!(!is_list_open(h));
        for letter in ["t", "a"] {
            h.exec.key(&press::text(letter));
        }
        h.settle();
        assert!(is_list_open(h) && shows(h, TALL) && !shows(h, PLAIN));
        h.key("Esc");
        h.key("Enter");
        assert!(is_list_open(h), "найденное известно");
    });
}

/// Высота оформленного докблока считается в строках кода, а их высоту даёт шрифт.
#[test]
fn docblock_height_follows_the_font() {
    let docblock = DOCBLOCK.replace("@param int $a первый", "Ещё абзац.");
    in_both_orders(&[("vendor/lib.php", &docblock)], |h| {
        bring_fonts(h);
        enable_php(h);
        h.open("vendor/lib.php", false);
        h.settle();
        let usual_rows = block_rows(h, "vendor/lib.php");
        h.configure(|settings| {
            settings.languages[Language::Php.module()] = true;
            settings.code_font = TALL.into();
        });
        h.settle();
        let tall_rows = block_rows(h, "vendor/lib.php");
        assert!(tall_rows < usual_rows, "{tall_rows} < {usual_rows}");
    });
}

/// Код внутри текста - в докблоке, в подсказке о слове и в просмотре Markdown - остаётся в строке
/// текста и с высоким шрифтом кода: надписи каждого кадра сверяет проверка кадра.
#[test]
fn inline_code_stays_in_its_row_with_a_tall_font() {
    let docblock = DOCBLOCK.replace(
        "Описание.",
        "Описание с `кодом` в строке.\n     *\n     *     let a = 1;",
    );
    let files = [
        ("vendor/lib.php", &*docblock),
        (
            "a.md",
            "# Имя `код`\n\nтекст `код` текст\n\n| a `b` | c |\n|---|---|\n| `d` | e |\n",
        ),
        ("a.rs", "alpha beta\n"),
    ];
    in_both_orders(&files, |h| {
        bring_fonts(h);
        enable_php(h);
        set_font(h, TALL, false);
        h.open("vendor/lib.php", false);
        h.settle();
        let docblock_rows = h.rows(&h.text_area("vendor/lib.php"));
        assert!(docblock_rows.iter().any(|(_, text)| text == "кодом"));
        h.open("a.md", false);
        h.settle();
        let preview_rows = h.rows(&preview_area(h.path("a.md")));
        assert!(preview_rows.iter().any(|(_, text)| text == "код"));
        h.set_reply_mark(" `код`");
        h.open("a.rs", false);
        h.point("a.rs", 0, 0);
        h.settle();
        assert!(h.hint().is_some());
        h.check();
    });
}

/// Список, раскрытый до прихода шрифтов системы, дополняется, когда они приходят.
#[test]
fn open_list_gets_the_fonts_that_come_later() {
    in_both_orders(&[("a.txt", "код")], |h| {
        open_list(h);
        assert!(!shows(h, PLAIN));
        bring_fonts(h);
        h.work();
        assert!(is_list_open(h) && shows(h, PLAIN));
    });
}

/// Шрифта из настроек нет: код написан встроенным, о чём говорит строка настроек. Имя остаётся в
/// настройках, и найденный шрифт начинает действовать.
#[test]
fn missing_font_is_told_and_kept_in_the_settings() {
    in_both_orders(&[("a.txt", "код")], |h| {
        // В окне поуже предупреждение обрезано.
        h.resize(1200.0, 800.0);
        let built_in_cell = cell(h);
        set_font(h, PLAIN, false);
        let warning = Phrase::CodeFontMissing(shown(PLAIN)).to_string();
        show_row(h, FONT_ROW);
        assert!(!shows(h, &warning), "шрифты системы ещё не пришли");
        h.exec.system_fonts(&FontDatabase::new());
        h.settle();
        assert!(shows(h, &warning));
        assert_eq!(h.notice(), None, "предупреждение тихое");
        assert_eq!(cell(h), built_in_cell);
        let settings = &h.see::<CurrentSettings>(&()).unwrap().settings;
        assert_eq!(settings.code_font, PLAIN);
        bring_fonts(h);
        assert!(!shows(h, &warning) && shows(h, PLAIN));
        assert_ne!(cell(h), built_in_cell);
    });
}

/// Сколько глифов в нарисованных строках кода.
fn code_glyph_count(h: &Harness, name: &str) -> usize {
    let area = h.text_area(name);
    let items = h.exec.drawn(&area).flat_map(|list| list.items());
    let code_lines = items.filter_map(|item| match item {
        Item::Text(row) => Some(row.line()),
        _ => None,
    });

    code_lines.map(|line| line.glyph_count()).sum()
}

/// Лигатуры включаются строкой настроек. У шрифта без них переключатель неактивен, а его значение
/// хранится и действует у следующего шрифта.
#[test]
fn ligatures_follow_the_setting_and_the_font() {
    in_both_orders(&[("a.txt", "a => b")], |h| {
        bring_fonts(h);
        h.open("a.txt", false);
        set_font(h, TALL, false);
        let separate_count = code_glyph_count(h, "a.txt");
        show_row(h, FONT_ROW + 1);
        h.key("Right");
        h.work();
        let settings = |h: &Harness| h.see::<CurrentSettings>(&()).unwrap().settings.clone();
        assert!(settings(h).ligatures);
        let text = std::fs::read_to_string(h.settings_file()).unwrap();
        assert!(settings::parse(&text).0.ligatures);
        set_font(h, TALL, true);
        assert_eq!(code_glyph_count(h, "a.txt"), separate_count - 1, "=> слито");

        assert!(!shows(h, t(UiText::LigaturesUnsupported)));
        set_font(h, PLAIN, true);
        assert!(shows(h, t(UiText::LigaturesUnsupported)));
        assert!(settings(h).ligatures, "значение хранится");
        let label = h.label(&SCREEN, t(UiText::Ligatures));
        assert_eq!(spot_at(h, label), None);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        set_font(h, BUILT_IN_CODE_FONT, true);
        assert!(!shows(h, t(UiText::LigaturesUnsupported)));
    });
}

/// В маленьком окне список не выходит за экран настроек, а лишние строки прокручиваются.
#[test]
fn list_stays_inside_a_low_window() {
    in_both_orders(&[("a.txt", "код")], |h| {
        bring_fonts(h);
        h.resize(WIDTH, 420.0);
        open_list(h);
        let is_inside = |h: &Harness| {
            let rows = h.rows(&SCREEN);
            let title = t(UiText::MonospacedFonts);
            let title = rows.iter().find(|(_, text)| text == title);

            title.is_some_and(|(rect, _)| rect.y > 0.0 && rect.y + rect.height < 420.0)
        };
        assert!(is_inside(h));
        (0..2).for_each(|_| h.key("Down"));
        assert!(shows(h, TALL), "выбранная строка видна");
    });
}
