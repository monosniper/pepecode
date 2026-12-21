//! Снимок окна для README: кадр тем же путём, что в окно, в `docs/screenshot.png`. Запуск руками:
//! `cargo test -p pepe -- --ignored screenshot`.

use std::{fs, path::Path};

use super::harness::{Harness, window};

const SIZE: (usize, usize) = (1600, 1000);

/// Файлы репозитория в проекте снимка: первый показан слева, последний - справа.
const FILES: [&str; 4] = [
    "crates/pepe/src/texts/msg.rs",
    "crates/pepe/src/exec/component.rs",
    "crates/core/src/buffer.rs",
    "README.md",
];

/// Ещё файлы проекта: корень и модули редактора - для дерева.
const MORE: [&str; 6] = [
    "Cargo.toml",
    "install.sh",
    "LICENSE-MIT",
    "crates/core/Cargo.toml",
    "crates/lib/Cargo.toml",
    "crates/ui/Cargo.toml",
];

/// Раскрытые каталоги дерева.
const OPEN: [&str; 3] = ["crates", "crates/pepe", "crates/pepe/src"];

fn save(points: &[u32], out: &Path) {
    let file = std::io::BufWriter::new(fs::File::create(out).unwrap());
    let mut encoder = png::Encoder::new(file, SIZE.0 as u32, SIZE.1 as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let data: Vec<u8> = (points.iter())
        .flat_map(|point| [(point >> 16) as u8, (point >> 8) as u8, *point as u8])
        .collect();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&data).unwrap();
}

#[test]
#[ignore = "снимок для README, запуск руками"]
fn screenshot() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let modules = fs::read_dir(root.join("crates/pepe/src")).unwrap();
    let modules = modules.map(|entry| entry.unwrap().path().join("mod.rs"));
    let modules: Vec<String> = (modules.filter(|path| path.exists()))
        .map(|path| path.strip_prefix(&root).unwrap().display().to_string())
        .collect();
    let names = FILES.iter().chain(&MORE).copied();
    let texts: Vec<(&str, String)> = (names.chain(modules.iter().map(String::as_str)))
        .map(|name| (name, fs::read_to_string(root.join(name)).unwrap()))
        .collect();
    // Каталог проекта назван как репозиторий: имя видно в заголовке.
    let dir = std::env::temp_dir().join("pepe-screenshot/pepecode");
    let _ = fs::remove_dir_all(&dir);
    for (name, text) in &texts {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut h = Harness::with_project(dir, window(SIZE.0 as f64, SIZE.1 as f64), false);
    h.begin();
    for name in &FILES[1..3] {
        h.open(name, false);
    }
    h.open(FILES[3], true);
    h.open(FILES[0], false);
    for dir in OPEN {
        h.click_row(dir);
    }
    h.work();
    h.settle();
    assert!(h.tree().len() > 30, "{:?}", h.tree());
    let mut points = vec![0; SIZE.0 * SIZE.1];
    h.exec.raster(&mut points, SIZE);
    let out = root.join("docs/screenshot.png");
    save(&points, &out);
    let mut colors = points;
    colors.sort_unstable();
    colors.dedup();
    let size = fs::metadata(&out).unwrap().len();
    assert!(
        size > 50_000 && colors.len() > 100,
        "{size} байт, цветов {}",
        colors.len()
    );
}
