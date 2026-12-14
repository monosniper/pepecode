//! Снимок окна для README: кадр тем же путём, что в окно, на этом репозитории, в
//! `docs/screenshot.png`. Запуск руками: `cargo test -p pepe -- --ignored screenshot`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::app::{Event, Msg};
use crate::files::msg::FilesMsg;

use super::*;

const WIDTH: u32 = 1600;
const TALL: u32 = 1000;

/// Файлы вкладок от корня; первый показан с курсором в функции `load`, последний - в правой
/// панели.
const TABS: [&str; 5] = [
    "crates/pepe/src/editor/tabs.rs",
    "crates/pepe/src/lang/parse/text_analysis.rs",
    "crates/pepe/src/files/files_panel.rs",
    "crates/core/src/buffer.rs",
    "README.md",
];

const UNFOLDED: [&str; 5] = [
    "crates",
    "crates/pepe",
    "crates/pepe/src",
    "crates/pepe/src/editor",
    "crates/pepe/src/lang",
];

/// Отдаёт приложению события фоновой работы, пока каталоги `dirs` не прочитаны и вкладки не
/// подсвечены.
fn settle(app: &mut App, events: &Receiver<Event>, dirs: &[PathBuf]) {
    let deadline = Instant::now() + Duration::from_secs(60);
    let tree_ready = |app: &App| {
        let nodes = crate::app::tests::files(app).tree().nodes();
        (dirs.iter()).all(|dir| nodes.iter().any(|node| node.path.parent() == Some(dir)))
    };
    let colored = |app: &App| {
        (0..app.parts.panes.len())
            .filter(|&index| crate::frame::derive::language(&app.parts, index).is_some())
            .all(|index| {
                let path = app.parts.texts[&app.parts.panes[index]].buffer().path();
                (crate::app::component::Has::<crate::lang::parse::Parse>::part(&app.parts)
                    .text_facts(path))
                .is_some_and(|known| known.plain.is_some())
            })
    };
    while !tree_ready(app) || !colored(app) {
        let left = deadline.saturating_duration_since(Instant::now());
        let event = (events.recv_timeout(left)).expect("фоновая работа не закончилась");
        if let Event::Reply(msg @ (Msg::Files(_) | Msg::Parse(_) | Msg::Viewers(_))) = event {
            app.send(msg);
        }
    }
}

fn save(pixels: &[u32], out: &Path) {
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    let file = std::io::BufWriter::new(std::fs::File::create(out).unwrap());
    let mut encoder = png::Encoder::new(file, WIDTH, TALL);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let data: Vec<u8> = (pixels.iter())
        .flat_map(|pixel| [(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8])
        .collect();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&data).unwrap();
}

#[test]
#[ignore = "README screenshot, run by hand"]
fn screenshot() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = root.canonicalize().unwrap();
    let (mut app, events) = headless();
    crate::app::harness::window(crate::app::component::Screen {
        width: WIDTH,
        height: TALL,
        factor: 1.0,
        maximized: false,
    });
    // Проект без сеанса, недавних, git и серверов: только дерево и вкладки.
    crate::app::tests::open_project(&mut app, root.clone());
    let dirs: Vec<PathBuf> = UNFOLDED.iter().map(|dir| root.join(dir)).collect();
    let resume = FilesMsg::Resume {
        dirs: dirs.clone(),
        hidden: false,
    };
    app.send(resume);
    app.send(FilesMsg::List {
        dir: root.clone(),
        quiet: true,
    });
    for name in TABS {
        crate::app::tests::add_tab(
            &mut app,
            Editor::new(Buffer::open(&root.join(name)).unwrap()),
        );
        let last = app.parts.panes.len() - 1;
        crate::app::tests::opened(&mut app, last);
    }
    crate::app::tests::carry(&mut app, TABS.len() - 1, Some(true));
    let shown = app.parts.panes.index_of(&root.join(TABS[0])).unwrap();
    crate::app::tests::switch(&mut app, shown);
    let buffer = app.parts.texts[&app.parts.panes[shown]].buffer();
    let load = (0..buffer.line_count())
        .find(|&line| {
            buffer
                .line(line, 0..buffer.line_len(line))
                .contains("fn load(")
        })
        .unwrap();
    app.edit_shown(
        Command::Scroll(load as f64 - 6.0),
        crate::editor::texts::msg::ScrollAfter::Stay,
    );
    let place = Command::Place {
        cursor: Cursor {
            line: load + 9,
            column: 12,
        },
        select: false,
    };
    app.edit_shown(place, crate::editor::texts::msg::ScrollAfter::Stay);
    settle(&mut app, &events, &dirs);
    let (pixels, _) = frame(&mut app);
    let out = root.join("docs/screenshot.png");
    save(&pixels, &out);
    let size = std::fs::metadata(&out).unwrap().len();
    let mut colors = pixels.clone();
    colors.sort_unstable();
    colors.dedup();
    assert!(size > 50_000, "размер {size}");
    assert!(colors.len() > 100, "цветов {}", colors.len());
    println!("{}: {size} bytes, {} colors", out.display(), colors.len());
}
