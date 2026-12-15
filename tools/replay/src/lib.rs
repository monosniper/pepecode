//! Двойной прогон: записи ввода `replay/*.txt`, итоги исполнения и их сравнение - общее для
//! обвязок обоих редакторов и программы `frame-diff`. От редакторов не зависит; у них - только
//! в тестах.
//!
//! Эталон: `PEPE_REPLAY=<каталог> cargo test -p pepe replay::player::replay`, сравнение -
//! `cargo run -p pepe-replay -- <эталон> <проверяемый> tools/replay/frames-allowed.txt`.
//! Проверяемый - `PEPE_REPLAY=<каталог> cargo test -p pepe-next replay`.

mod compare;
mod outcome;
mod record;
mod wait;

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

pub use compare::{Allowed, Rect, Verdict, compare};
pub use outcome::{Entry, Frame, Outcome};
pub use record::{Button, FONTS, Point, Record, Server, Step, parse};
pub use wait::{Wait, What};

/// Каталог записей репозитория.
pub fn records() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../replay")
}

/// Записи каталога `dir` по имени файла без `.txt`.
pub fn read(dir: &Path) -> Result<Vec<(String, Record)>, String> {
    let shown = |error: std::io::Error| format!("{}: {error}", dir.display());
    let mut paths: Vec<PathBuf> = (fs::read_dir(dir).map_err(shown)?)
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "txt"))
        .collect();
    paths.sort();

    (paths.iter())
        .map(|path| {
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            let text = fs::read_to_string(path).map_err(shown)?;
            let record = parse(&text).map_err(|error| format!("{}: {error}", path.display()))?;

            Ok((name.into_owned(), record))
        })
        .collect()
}

/// Место прогонов: у обоих редакторов одно, потому что путь проекта бывает виден в окне.
/// Занято другим прогоном - ждёт.
pub struct Place {
    /// Каталог обстановки одной записи, перед каждой пустой. Путь - латиницей: адреса файлов в
    /// ответах серверов других знаков без кодирования не терпят.
    pub dir: PathBuf,
    _lock: File,
}

impl Place {
    /// `name` - каталог во временном каталоге системы; обычный - `Place::COMMON`.
    pub fn take(name: &str) -> Place {
        let dir = std::env::temp_dir().join(name);
        fs::create_dir_all(&dir).expect("каталог прогонов");
        let lock = File::create(dir.join(".lock")).expect("замок прогонов");
        lock.lock().expect("замок прогонов");

        Place {
            dir: dir.join("record"),
            _lock: lock,
        }
    }

    pub const COMMON: &str = "pepe-replay";
}
