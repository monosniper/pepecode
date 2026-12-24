//! Снимок окна для README: рисует кадр так же, как в окно, и пишет его в `docs/screenshot.png`.
//! Запускается вручную: `cargo test -p pepe -- --ignored screenshot`.

use std::{fs, path::Path};

use pepe_lib::infra::util::TempDir;

use super::harness::{Harness, window};

const SIZE: (usize, usize) = (1600, 1000);

/// Файлы репозитория в проекте снимка: первый показан слева, последний - справа.
const FILES: [&str; 4] = [
    "crates/pepe/src/texts/msg.rs",
    "crates/pepe/src/exec/component.rs",
    "crates/core/src/buffer.rs",
    "README.md",
];

/// Остальные файлы проекта, кроме модулей редактора: они видны в дереве.
const TREE_FILES: [&str; 6] = [
    "Cargo.toml",
    "install.sh",
    "LICENSE-MIT",
    "crates/core/Cargo.toml",
    "crates/lib/Cargo.toml",
    "crates/ui/Cargo.toml",
];

/// Каталоги, раскрытые в дереве.
const OPEN_DIRS: [&str; 3] = ["crates", "crates/pepe", "crates/pepe/src"];

fn save_png(pixels: &[u32], path: &Path) {
    let file = std::io::BufWriter::new(fs::File::create(path).unwrap());
    let mut encoder = png::Encoder::new(file, SIZE.0 as u32, SIZE.1 as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let rgb_bytes: Vec<u8> = (pixels.iter())
        .flat_map(|pixel| [(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8])
        .collect();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&rgb_bytes).unwrap();
}

#[test]
#[ignore = "снимок для README, запуск руками"]
fn screenshot() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let src_entries = fs::read_dir(root.join("crates/pepe/src")).unwrap();
    let module_paths = src_entries.map(|entry| entry.unwrap().path().join("mod.rs"));
    let modules: Vec<String> = (module_paths.filter(|path| path.exists()))
        .map(|path| path.strip_prefix(&root).unwrap().display().to_string())
        .collect();
    let names = FILES.iter().chain(&TREE_FILES).copied();
    let texts: Vec<(&str, String)> = (names.chain(modules.iter().map(String::as_str)))
        .map(|name| (name, fs::read_to_string(root.join(name)).unwrap()))
        .collect();
    // Каталог проекта назван как репозиторий, потому что его имя видно в заголовке.
    let parent = TempDir::new("screenshot");
    let dir = parent.join("pepecode");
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
    for dir in OPEN_DIRS {
        h.click_row(dir);
    }
    h.work();
    h.settle();
    assert!(h.tree().len() > 30, "{:?}", h.tree());
    let mut pixels = vec![0; SIZE.0 * SIZE.1];
    h.exec.raster(&mut pixels, SIZE);
    let png_path = root.join("docs/screenshot.png");
    save_png(&pixels, &png_path);
    let mut colors = pixels;
    colors.sort_unstable();
    colors.dedup();
    let file_size = fs::metadata(&png_path).unwrap().len();
    assert!(
        file_size > 50_000 && colors.len() > 100,
        "{file_size} байт, цветов {}",
        colors.len()
    );
}
