//! Проверки смысла вида по списку нарисованного (`paint::drawn`): кадр рисуется в память тем же
//! путём, что в окно, на реальных экранах; без картинок и эталонов.

use crate::app::VcsEvent;
use std::{fs, sync::Arc, sync::mpsc::Receiver, time::Duration};

use pepe_core::{Buffer, Command, Cursor, Editor, Entry};
use winit::dpi::PhysicalPosition;

use crate::app::component::Screen;
use crate::app::{App, Event, tests::headless};
use crate::frame::derive::{layout, other_layout};
use crate::infra::util::TempDir;
use crate::paint::{
    self, Icon, Target,
    drawn::{self, Drawn, Kind, Place},
};
use crate::text::{CountNoun, Phrase};

mod search;

mod git;

mod keys;

mod lang;
mod menu;

mod need;

mod screenshot;

const HEIGHT: u32 = 900;

/// Кадр тем же путём, что в окно: раскладка, кадр в память, место под указателем после кадра.
/// Дважды: наведение берётся из карты прошлого кадра.
fn frame(app: &mut App) -> (Vec<u32>, Vec<Drawn>) {
    let mut pixels = Vec::new();
    for _ in 0..2 {
        app.derive();
        app.draw_to(&mut pixels).unwrap();
        app.point();
        app.update_cursor_icon();
    }

    (pixels, drawn::list())
}

/// Окно без дисплея шириной `width` при масштабе 1.
fn sized(width: u32) -> (App, Receiver<Event>) {
    let (app, events) = headless();
    crate::app::harness::window(crate::app::component::Screen {
        width,
        height: HEIGHT,
        factor: 1.0,
        maximized: false,
    });

    (app, events)
}

/// Проект во временной папке: файлы `names` (с подпапками) с текстом `text`, строки корня
/// в дереве, файлы `tabs` во вкладках.
fn project(
    width: u32,
    names: &[&str],
    tabs: &[&str],
    text: &str,
) -> (TempDir, App, Receiver<Event>) {
    let dir = TempDir::new("drawn");
    for name in names {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
    }
    let (mut app, events) = sized(width);
    app.parts.files.open_project(dir.to_path_buf());
    app.show_panel();
    let mut entries: Vec<_> = (names.iter())
        .map(|name| match name.split_once('/') {
            Some((folder, _)) => (folder, true),
            None => (*name, false),
        })
        .collect();
    entries.dedup();
    let entries = (entries.into_iter())
        .map(|(name, dir)| Entry {
            name: name.into(),
            dir,
        })
        .collect();
    crate::app::tests::listed(&mut app, &dir, entries);
    // Вкладки открыты, как после чтения: держатели копий получают `Opened`; путь от `/` - как есть.
    for (index, name) in tabs.iter().enumerate() {
        let path = dir.join(name);
        crate::app::tests::add_tab(&mut app, Editor::new(Buffer::open(&path).unwrap()));
        crate::app::tests::opened(&mut app, index);
    }

    (dir, app, events)
}

/// Цвет темы по имени.
fn color(app: &App, name: &str) -> u32 {
    let mut theme = app.parts.config.settings().theme;

    *theme.color(name).unwrap()
}

fn light(color: u32) -> u32 {
    let channel = |shift: u32| (color >> shift) & 0xff;

    channel(16) * 2126 + channel(8) * 7152 + channel(0) * 722
}

fn hit(app: &App, target: Target) -> Place {
    let rect = (app.painter.hits().find(target))
        .unwrap_or_else(|| panic!("{target:?}"))
        .rect;

    Place {
        left: rect.left,
        top: rect.top as f32,
        right: rect.right(),
        bottom: rect.top as f32 + rect.height as f32,
    }
}

fn screen(_: &App) -> Screen {
    crate::app::harness::screen().expect("окно теста")
}

/// Нарисованное в полосе вкладок.
fn in_tabs(app: &App, list: &[Drawn]) -> Vec<Drawn> {
    let tabs = Place::from(layout(&app.parts, screen(app)).tabs);

    (list.iter())
        .filter(|drawn| drawn.place.within(&tabs))
        .cloned()
        .collect()
}

#[test]
fn known_file_types_have_their_logo_in_tabs_and_tree_and_others_the_plain_file() {
    let names = ["a.php", "b.rs", "c.ts", "d.json", "e.xyz"];
    let (_dir, mut app, _events) = project(1600, &names, &names, "x\n");
    let (_, list) = frame(&mut app);
    let parts = layout(&app.parts, screen(&app));
    let (tabs, panel) = (Place::from(parts.tabs), Place::from(parts.panel));
    let list: Vec<Drawn> = (list.into_iter())
        .filter(|drawn| drawn.place.within(&tabs) || drawn.place.within(&panel))
        .collect();
    let icons = [
        Icon::LogoPhp,
        Icon::LogoRust,
        Icon::LogoTypescript,
        Icon::LogoJson,
        Icon::File,
    ];
    for (name, icon) in names.into_iter().zip(icons) {
        let labels = drawn::texts(&list, name);
        // Вкладка и строка дерева.
        assert_eq!(labels.len(), 2, "{name}");
        for label in labels {
            assert_eq!(drawn::icon_at(&list, label), Some(icon), "{name}");
        }
    }
}

#[test]
fn tabs_of_foreign_files_are_signed_in_the_foreign_tint_and_own_in_the_plain_one() {
    let outside = TempDir::new("drawn-outside");
    let far = outside.join("far.rs");
    fs::write(&far, "x\n").unwrap();
    let names = ["shown.rs", "own.rs", "vendor/lib.php", "node_modules/m.js"];
    let mut tabs = names.to_vec();
    tabs.push(far.to_str().unwrap());
    let (_dir, mut app, _events) = project(1600, &names, &tabs, "x\n");
    crate::app::tests::switch(&mut app, 0);
    let (_, list) = frame(&mut app);
    let list = in_tabs(&app, &list);
    let plain = drawn::text_color(&list, "own.rs").unwrap();
    assert_eq!(plain, color(&app, "muted"));
    let foreign = paint::drawn::blend(plain, color(&app, "foreign"), 170);
    assert_ne!(foreign, plain);
    for name in ["lib.php", "m.js", "far.rs"] {
        assert_eq!(drawn::text_color(&list, name), Some(foreign), "{name}");
    }
}

#[test]
fn three_tab_rows_fill_in_order_and_the_shown_tab_has_its_sheet_in_any_row() {
    let names: Vec<String> = (0..11).map(|at| format!("tab_number_{at:02}.rs")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let (_dir, mut app, _events) = project(1100, &names, &names, "x\n");
    let background = color(&app, "background");
    let mut rows_seen = Vec::new();
    for shown in [0, 5, 10] {
        crate::app::tests::switch(&mut app, shown);
        let (_, list) = frame(&mut app);
        let places: Vec<Place> = (0..names.len())
            .map(|at| hit(&app, Target::Tab(at, false)))
            .collect();
        let mut tops: Vec<i32> = places.iter().map(|place| place.top as i32).collect();
        tops.dedup();
        assert_eq!(tops.len(), 3, "три ряда");
        let area = Place::from(layout(&app.parts, screen(&app)).tabs);
        let first = places[0].left;
        for pair in places.windows(2) {
            let (before, after) = (pair[0], pair[1]);
            if before.top == after.top {
                assert!(before.right <= after.left, "в ряду - слева направо");
                continue;
            }
            assert!(before.top < after.top, "ряды - сверху вниз");
            assert_eq!(after.left, first, "ряд начинается от края");
            // Конец ряда пуст, только если следующая вкладка в него не влезает.
            let spare = area.right - before.right;
            assert!(spare < after.width() + 24.0, "пустое место в середине ряда");
        }
        let sheet = drawn::rects(&list, background, &places[shown]);
        let on_tab = |drawn: &&Drawn| {
            (drawn.place.left - places[shown].left).abs() < 1.0
                && (drawn.place.right - places[shown].right).abs() < 1.0
        };
        assert!(sheet.iter().any(on_tab), "подложка показанной {shown}");
        rows_seen.push(places[shown].top as i32);
    }
    rows_seen.dedup();
    assert_eq!(rows_seen.len(), 3, "показанная побывала в каждом ряду");
}

/// Полосы границы под указателем: узкие и высокие прямоугольники цвета `strong`.
fn grip_strips<'a>(app: &App, list: &'a [Drawn]) -> Vec<&'a Drawn> {
    let strong = color(app, "strong");
    let whole = Place {
        left: 0.0,
        top: 0.0,
        right: f32::MAX,
        bottom: f32::MAX,
    };

    (drawn::rects(list, strong, &whole).into_iter())
        .filter(|drawn| drawn.place.width() <= 3.0 && drawn.place.bottom - drawn.place.top > 100.0)
        .collect()
}

#[test]
fn tree_grip_lies_on_the_tree_border_also_with_the_right_pane_active() {
    for split in [false, true] {
        let names = ["a.rs", "b.rs"];
        let (_dir, mut app, _events) = project(1400, &names, &names, "x\n");
        if split {
            app.move_tab_to_other_pane(1, Some(true));
        }
        frame(&mut app);
        let parts = layout(&app.parts, screen(&app));
        let halves = crate::frame::derive::halves(&app.parts);
        assert_eq!(split, halves.is_some_and(|halves| halves.right));
        let (left, gap) = paint::panel_gap(&parts).unwrap();
        let at = (
            (left + gap / 2) as f64,
            (parts.panel.top + parts.panel.height / 2) as f64,
        );
        app.cursor_moved(PhysicalPosition::new(at.0, at.1));
        let (_, list) = frame(&mut app);
        let strips = grip_strips(&app, &list);
        assert!(!strips.is_empty(), "полоса видна");
        let mut panes = vec![Place::from(parts.pane)];
        panes.extend(other_layout(&app.parts, screen(&app)).map(|other| Place::from(other.pane)));
        for strip in strips {
            let place = strip.place;
            assert!(place.left >= left as f32 && place.right <= (left + gap) as f32);
            assert!(
                panes.iter().all(|pane| !place.meets(pane)),
                "не в редакторе"
            );
        }
    }
}

#[test]
fn rendered_docblock_has_no_darker_backing_a_left_guide_and_a_capped_width() {
    let long = "A very long method description that does not fit into a single line of the block. "
        .repeat(6);
    let source = format!(
        "<?php\nclass A\n{{\n    /**\n     * {long}\n     *\n     * @param int $a number\n     */\n    function a($a) {{}}\n}}\n"
    );
    let names = ["vendor/lib.php"];
    let (_dir, mut app, _events) = project(2400, &names, &names, &source);
    let (_, list) = frame(&mut app);
    let pane = Place::from(layout(&app.parts, screen(&app)).pane);
    let prose: Vec<&Drawn> = (list.iter())
        .filter(|drawn| {
            matches!(
                drawn.kind,
                Kind::Text {
                    family: "Onest",
                    ..
                }
            )
        })
        .filter(|drawn| drawn.place.within(&pane))
        .collect();
    assert!(prose.len() > 2, "блок оформлен");
    let fold = |pick: fn(&Place) -> f32, min: bool| {
        let values = prose.iter().map(|drawn| pick(&drawn.place));
        match min {
            true => values.fold(f32::MAX, f32::min),
            false => values.fold(f32::MIN, f32::max),
        }
    };
    let (left, right) = (
        fold(|place| place.left, true),
        fold(|place| place.right, false),
    );
    let (top, bottom) = (
        fold(|place| place.top, true),
        fold(|place| place.bottom, false),
    );
    assert!(right - left <= 680.0, "ширина текста {}", right - left);
    let background = color(&app, "background");
    let guide = (list.iter()).find(|drawn| {
        drawn.kind == Kind::Rect
            && drawn.place.width() <= 3.0
            && drawn.place.right <= left
            && left - drawn.place.right < 40.0
            && drawn.place.top <= top
            && drawn.place.bottom >= bottom
    });
    assert!(
        guide.is_some_and(|guide| guide.color != background),
        "линия слева"
    );
    let block = Place {
        left,
        top,
        right,
        bottom,
    };
    let darker = (list.iter())
        .filter(|drawn| drawn.kind == Kind::Rect && drawn.place.meets(&block))
        .find(|drawn| light(drawn.color) < light(background));
    assert_eq!(darker, None, "подложка темнее фона");
}

#[test]
fn authors_column_leaves_the_cursor_row_plain_and_signs_every_committed_row() {
    let names = ["a.rs"];
    let (_dir, mut app, events) = project(1400, &names, &names, "0\n1\n2\n3\n4\n5\n");
    crate::app::tests::tab_mut(&mut app, 0).apply(Command::Place {
        cursor: Cursor { line: 1, column: 0 },
        select: false,
    });
    app.git(crate::vcs::Git::ToggleBlame);
    let (path, asked) = loop {
        match events.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::Vcs(VcsEvent::BlameReady(path, asked, _)) => break (path, asked),
            _ => continue,
        }
    };
    let commit = |label: &str, time| {
        Some(Arc::new(pepe_ui::blame::Blame {
            author: label.into(),
            time,
            summary: String::new(),
            label: label.into(),
        }))
    };
    let (a, b) = (
        commit("A. First", 1_600_000_000),
        commit("B. Second", 1_700_000_000),
    );
    let lines = vec![a.clone(), a.clone(), a, None, b.clone(), b, None];
    app.git(crate::vcs::Git::Done(VcsEvent::BlameReady(
        path,
        asked,
        lines.clone(),
    )));
    let (_, list) = frame(&mut app);
    let column = Place::from(layout(&app.parts, screen(&app)).blame);
    assert!(column.width() > 0.0, "колонка показана");
    let line = crate::frame::derive::line_px(&app.parts, Some(screen(&app))) as f32;
    let row = |at: usize| Place {
        top: column.top + at as f32 * line,
        bottom: column.top + (at + 1) as f32 * line,
        ..column
    };
    // Цвет ряда - последний прямоугольник, закрывший его середину.
    let tint = |at: usize| {
        let middle = Place {
            top: row(at).top + line / 2.0,
            bottom: row(at).top + line / 2.0 + 1.0,
            ..column
        };
        (list.iter())
            .rev()
            .find(|drawn| drawn.kind == Kind::Rect && middle.within(&drawn.place))
            .map(|drawn| drawn.color)
    };
    assert_eq!(tint(1), tint(0), "строка курсора не подсвечена");
    assert_eq!(tint(1), tint(2));
    for (at, written) in lines.iter().enumerate().take(6) {
        let signs = (list.iter())
            .filter(|drawn| matches!(drawn.kind, Kind::Text { .. }))
            .filter(|drawn| drawn.place.within(&row(at)))
            .count();
        let expected = if written.is_some() { 2 } else { 0 };
        assert_eq!(signs, expected, "строка {at}: автор и дата");
    }
}

/// Доля пикселей знака со своим цветом, а не серых.
fn tinted(app: &App, pixels: &[u32]) -> usize {
    let place = hit(app, Target::Logo);
    let stride = screen(app).width as usize;
    let mut count = 0;
    for y in place.top as usize..place.bottom as usize {
        for x in place.left as usize..place.right as usize {
            let pixel = pixels[y * stride + x];
            let (red, blue) = ((pixel >> 16) & 0xff, pixel & 0xff);
            count += usize::from(red.abs_diff(blue) > 8);
        }
    }

    count
}

#[test]
fn pig_on_the_empty_editor_is_gray_and_takes_its_colors_under_the_pointer() {
    let (_dir, mut app, _events) = project(1400, &["a.rs"], &[], "x\n");
    let pig = pepe_ui::picture::Picture {
        width: 64,
        height: 64,
        pixels: vec![0xff_ff8090; 64 * 64],
        frames: Vec::new(),
    };
    app.painter.favicon(pig);
    let (pixels, _) = frame(&mut app);
    assert_eq!(tinted(&app, &pixels), 0, "серая");
    let place = hit(&app, Target::Logo);
    let middle = (
        (place.left + place.right) / 2.0,
        (place.top + place.bottom) / 2.0,
    );
    app.cursor_moved(PhysicalPosition::new(middle.0 as f64, middle.1 as f64));
    let (pixels, _) = frame(&mut app);
    assert!(tinted(&app, &pixels) > 0, "цветная под указателем");
}

/// Текст-глиф значка: символ из области частного пользования иконочных шрифтов, стрелки,
/// геометрические фигуры, дингбаты, крестик.
fn glyph_icon(text: &str) -> bool {
    text.chars().any(|sign| {
        matches!(sign as u32,
            0xe000..=0xf8ff | 0xf0000.. | 0x2190..=0x21ff | 0x2500..=0x25ff | 0x2700..=0x27bf)
            || sign == '×'
    })
}

#[test]
fn interface_signs_are_icons_and_never_glyphs_of_an_icon_font() {
    let names = ["a.php", "b.rs", "dir/c.ts"];
    let (_dir, mut app, _events) = project(1400, &names, &["a.php", "b.rs"], "x\n");
    app.move_tab_to_other_pane(1, Some(true));
    app.git(crate::vcs::Git::ToggleBlame);
    let (_, busy) = frame(&mut app);
    let (_dir, mut app, _events) = project(1400, &names, &[], "x\n");
    let (_, empty) = frame(&mut app);
    let (mut app, _events) = sized(1400);
    let (_, welcome) = frame(&mut app);
    for list in [busy, empty, welcome] {
        assert!(list.iter().any(|drawn| matches!(drawn.kind, Kind::Icon(_))));
        for drawn in &list {
            if let Kind::Text { text, .. } = &drawn.kind {
                assert!(!glyph_icon(text), "глиф вместо значка: {text}");
            }
        }
    }
}

#[test]
fn file_encoding_is_a_button_in_the_status_line_lit_under_the_pointer() {
    let (dir, mut app, _events) = project(1400, &["a.txt"], &[], "x\n");
    let path = dir.join("a.txt");
    let cp1251 = pepe_core::Encoding::named("windows-1251").unwrap();
    let text = crate::files::disk::encodings::tests::SAMPLE;
    fs::write(
        &path,
        crate::files::disk::encodings::tests::encoded(text, cp1251),
    )
    .unwrap();
    crate::app::tests::add_tab(&mut app, Editor::new(Buffer::open(&path).unwrap()));
    let (_, list) = frame(&mut app);
    let status = Place::from(layout(&app.parts, screen(&app)).status);
    let label = drawn::text(&list, "windows-1251").expect("кодировка в строке статуса");
    let button = hit(&app, Target::Encoding);
    assert!(label.place.within(&button) && button.within(&status));
    assert!(drawn::text(&list, "LF · 4").is_some_and(|rest| rest.place.left > button.right));
    assert_eq!(label.color, color(&app, "muted"));
    let backing = |list: &[Drawn]| {
        (list.iter())
            .filter(|drawn| drawn.kind == Kind::Rect && drawn.place.within(&button))
            .count()
    };
    assert_eq!(backing(&list), 0, "без подложки в покое");
    let middle = (button.left + button.right) / 2.0;
    let height = (button.top + button.bottom) / 2.0;
    app.cursor_moved(PhysicalPosition::new(middle as f64, height as f64));
    let (_, list) = frame(&mut app);
    assert_eq!(backing(&list), 1, "подложка под указателем");
    assert_eq!(
        drawn::text_color(&list, "windows-1251"),
        Some(color(&app, "text"))
    );
    // Щелчок - меню над строкой статуса, его первая строка - список кодировок, нынешняя
    // отмечена галочкой.
    crate::app::tests::click_encoding(&mut app);
    let (_, list) = frame(&mut app);
    let reread = drawn::text(&list, crate::text::t(crate::text::Text::RereadInEncoding));
    let reread = reread.expect("меню кодировки");
    assert!(reread.place.bottom <= status.top);
    crate::app::tests::choose_row(&mut app, Some(0));
    let (_, list) = frame(&mut app);
    let listed = drawn::texts(&list, "windows-1251");
    let row = listed.iter().find(|drawn| drawn.place.bottom <= status.top);
    let row = row.expect("кодировка в списке над строкой статуса");
    assert_eq!(drawn::icon_at(&list, row), Some(Icon::Check));
    assert!(drawn::text(&list, "KOI8-R").is_some());
}

#[test]
fn every_caret_and_selection_is_drawn_and_the_status_counts_carets() {
    let names = ["carets.txt"];
    let (_dir, mut app, _events) = project(1400, &names, &names, "one two\nthree\nfour\n");
    let at = |line, column| Cursor { line, column };
    crate::app::tests::tab_mut(&mut app, 0).apply(Command::Carets(vec![
        (at(0, 0), at(0, 3)),
        (at(2, 1), at(2, 4)),
    ]));
    app.parts.blink.set_focused(true);
    let (_, list) = frame(&mut app);
    let text = Place::from(layout(&app.parts, screen(&app)).pane);
    let rects = |name: &str| -> Vec<Place> {
        let color = color(&app, name);
        (list.iter())
            .filter(|drawn| drawn.kind == Kind::Rect && drawn.color == color)
            .map(|drawn| drawn.place)
            .filter(|place| place.within(&text))
            .collect()
    };
    let (carets, selections) = (rects("cursor"), rects("selection"));
    // Черта строки главного курсора у края области и отметка на полосе прокрутки - не курсоры.
    let carets: Vec<_> = (carets.into_iter())
        .filter(|place| place.left > text.left && place.width() < 4.0)
        .collect();
    assert_eq!(carets.len(), 2, "курсор у каждого");
    assert!(carets[0].top < carets[1].top);
    assert_eq!(selections.len(), 2, "выделение у каждого");
    for (caret, selection) in carets.iter().zip(&selections) {
        assert_eq!((caret.top, caret.left), (selection.top, selection.right));
    }
    let count = Phrase::Count(CountNoun::Carets, 2).to_string();
    let counted =
        (list.iter()).any(|drawn| matches!(&drawn.kind, Kind::Text { text, .. } if *text == count));
    assert!(counted, "в строке статуса - число курсоров");
}

#[test]
fn tab_and_tree_menus_end_with_the_copy_path_rows_without_keys() {
    use crate::text::{Text, t};
    let (_dir, mut app, _events) = project(1400, &["a.rs"], &["a.rs"], "");
    let menus = [
        (
            paint::Zone::Tabs,
            Target::Tab(0, false),
            Text::MoveToOtherPane,
        ),
        (paint::Zone::Panel, Target::Row(0), Text::Delete),
    ];
    for (zone, target, last) in menus {
        crate::app::tests::right_click(&mut app, zone, target);
        let (_, list) = frame(&mut app);
        let mut above = drawn::text(&list, t(last)).expect("основной пункт").place;
        for label in [Text::CopyPath, Text::CopyPathFromRoot, Text::CopyName].map(t) {
            let row = drawn::text(&list, label).expect("пункт пути").place;
            assert!(row.top >= above.bottom, "{label} ниже основных пунктов");
            let key = (list.iter()).find(|drawn| {
                matches!(drawn.kind, Kind::Text { .. })
                    && drawn.place.left > row.right
                    && drawn.place.top < row.bottom
                    && drawn.place.bottom > row.top
            });
            assert!(key.is_none(), "у {label} нет клавиши: {key:?}");
            above = row;
        }
        crate::app::tests::close_list(&mut app);
    }
}
