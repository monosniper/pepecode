//! Вид сменился, а текст прежний: пришли шрифты системы, другая тема, масштаб или размер кода. Окно
//! показывает то же, что открытое сразу с этим видом.

use pepe_ui::{
    draw::{FontDatabase, PixelRect},
    theme::Theme,
};

use super::{
    code_font::bring_fonts,
    harness::{HEIGHT, Harness, WIDTH, in_both_orders, window},
    viewers::PNG,
};
use crate::exec::view::{Window, WindowView};

/// Размер окна в точках: при двойном масштабе в нём видно и текст.
const SIZE: (usize, usize) = (WIDTH as usize, HEIGHT as usize);

/// Строка с лигатурами, которая шире окна.
const LONG_LINE: &str = "fn main() {\n    match value { Some(one) => one != two && three >= four, None => first == second || third != fourth, _ => value -> other === last }\n}\n";

const FILES: &[(&str, &str)] = &[
    ("a.txt", "код\nключ = \"漢字\" 😀\n漢\n"),
    ("漢字.md", "# 漢字\n\nтекст 😀 `漢`\n\n![a](a.png)\n"),
    ("длинный.rs", LONG_LINE),
];

fn system_fonts(h: &mut Harness) {
    let mut fonts = FontDatabase::new();
    for path in pepe_replay::FONTS {
        fonts.load_font_file(path).expect("шрифт прочитан");
    }
    h.exec.system_fonts(&fonts);
}

/// Показанный буфер и картинка композитора.
fn shown_frames(h: &Harness) -> [Vec<u32>; 2] {
    h.exec.screen().shown_frames().map(<[u32]>::to_vec)
}

/// Открывает файл `name`, меняет вид и сверяет два следующих кадра, по одному в каждый буфер, с
/// кадром окна, где вид сменился до открытия файла.
#[track_caller]
fn assert_look_reaches_the_screen(name: &str, change_look: impl Fn(&mut Harness)) {
    for is_order_reversed in [false, true] {
        let dir = Harness::folder(FILES);
        std::fs::write(dir.join("a.png"), PNG).unwrap();
        let started_window = || {
            pepe_core::local_revisions(1);
            // Без фокуса курсор не мигает: сверяется вид, а не фаза мигания.
            let window = WindowView {
                focused: false,
                ..window(WIDTH, HEIGHT)
            };
            let mut h = Harness::with_project(dir.clone(), window, is_order_reversed);
            h.begin();

            h
        };

        let mut h = started_window();
        h.open(name, false);
        h.wait(1000);
        h.exec.show_on_screen();
        let [old_picture, _] = shown_frames(&h);
        change_look(&mut h);
        let first = shown_frames(&h);
        h.exec.show_on_screen();
        let second = shown_frames(&h);
        h.check();

        let mut h = started_window();
        change_look(&mut h);
        h.open(name, false);
        h.wait(1000);
        let mut expected = vec![0; SIZE.0 * SIZE.1];
        h.exec.raster(&mut expected, SIZE);
        assert!(old_picture != expected, "{name}: вид не сменился");
        for (frame, pictures) in [first, second].into_iter().enumerate() {
            for (picture, picture_name) in pictures.iter().zip(["буфер", "композитор"])
            {
                let wrong_count = (picture.iter().zip(&expected))
                    .filter(|(shown_frame, expected)| shown_frame != expected)
                    .count();
                assert_eq!(wrong_count, 0, "{name}, кадр {frame}, {picture_name}");
            }
        }
    }
}

#[test]
fn fonts_of_the_system_replace_the_stubs_in_the_open_text() {
    assert_look_reaches_the_screen("a.txt", system_fonts);
}

#[test]
fn fonts_of_the_system_replace_the_stubs_in_the_preview() {
    assert_look_reaches_the_screen("漢字.md", system_fonts);
}

/// Кадр после прихода шрифтов рисуется целиком, даже если на экране ничего не изменилось.
#[test]
fn fonts_of_the_system_name_the_whole_window_to_the_compositor() {
    in_both_orders(&[("a.txt", "код")], |h| {
        h.open("a.txt", false);
        h.exec.show_on_screen();
        assert_eq!(h.exec.screen().damage(), []);
        system_fonts(h);
        let full_rect = PixelRect {
            width: SIZE.0,
            height: SIZE.1,
            ..PixelRect::default()
        };
        assert_eq!(h.exec.screen().damage(), [full_rect]);
    });
}

#[test]
fn theme_repaints_the_text_the_preview_and_the_picture() {
    for name in ["a.txt", "漢字.md", "a.png"] {
        assert_look_reaches_the_screen(name, |h| {
            h.configure(|settings| {
                settings.theme_name = "light".into();
                settings.theme = Theme::named("light").unwrap();
            });
        });
    }
}

#[test]
fn scale_repaints_the_text_the_preview_and_the_picture() {
    for name in ["a.txt", "漢字.md", "a.png"] {
        assert_look_reaches_the_screen(name, |h| {
            let window = *h.see::<Window>(&()).unwrap();
            h.exec.window(WindowView {
                scale: 1.5,
                ..window
            });
            h.settle();
        });
    }
}

#[test]
fn code_size_repaints_the_text() {
    assert_look_reaches_the_screen("a.txt", |h| {
        h.configure(|settings| settings.code_size = Some(20.0));
    });
}

/// Шрифт кода задаёт ширину знака и высоту строки: от них зависят перенос, номера строк и места
/// всего, что стоит у кода.
#[test]
fn code_font_repaints_the_text_and_the_preview() {
    for name in ["a.txt", "漢字.md", "длинный.rs"] {
        for (family, ligatures) in [("Test Plain Mono", false), ("Test Tall Mono", true)] {
            assert_look_reaches_the_screen(name, |h| {
                bring_fonts(h);
                h.configure(|settings| {
                    settings.wrap = true;
                    settings.code_font = family.into();
                    settings.ligatures = ligatures;
                });
            });
        }
    }
}

#[test]
fn ligatures_repaint_the_text() {
    assert_look_reaches_the_screen("длинный.rs", |h| {
        h.configure(|settings| settings.ligatures = true);
    });
}
