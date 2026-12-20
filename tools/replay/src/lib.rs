//! Двойной прогон: записи ввода `replay/*.txt`, итоги исполнения и их сравнение - общее для
//! обвязок обоих редакторов и программы `frame-diff`. От редакторов не зависит, от `pepe-ui`
//! берёт список нарисованного; у редакторов - только в тестах.
//!
//! Эталон: `PEPE_REPLAY=<каталог> cargo test -p pepe replay::player::replay`, сравнение -
//! `cargo run -p pepe-replay -- <эталон> <проверяемый> tools/replay/frames-allowed.txt`.
//! Проверяемый - `PEPE_REPLAY=<каталог> cargo test -p pepe-next replay`. Записи не из `replay/` -
//! `PEPE_REPLAY_RECORDS=<каталог или файл записи>`.

mod compare;
mod outcome;
pub mod random;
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

/// Откуда берутся записи вместо каталога репозитория: каталог или одна запись.
pub const RECORDS: &str = "PEPE_REPLAY_RECORDS";

/// Каталог записей репозитория или путь из `RECORDS`.
pub fn records() -> PathBuf {
    match std::env::var_os(RECORDS) {
        Some(path) => PathBuf::from(path),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../replay"),
    }
}

/// Записи берутся из каталога репозитория.
pub fn own_records() -> bool {
    std::env::var_os(RECORDS).is_none()
}

/// Записи каталога `dir` по имени файла без `.txt`; `dir` - файл: одна эта запись.
pub fn read(dir: &Path) -> Result<Vec<(String, Record)>, String> {
    let shown = |error: std::io::Error| format!("{}: {error}", dir.display());
    let mut paths: Vec<PathBuf> = match dir.is_file() {
        true => vec![dir.to_owned()],
        false => (fs::read_dir(dir).map_err(shown)?)
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| path.extension().is_some_and(|extension| extension == "txt"))
            .collect(),
    };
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
    /// `name` - каталог во временном каталоге системы; обычный - `Place::COMMON`, вместо него -
    /// `PEPE_REPLAY_PLACE`, если задано: прогоны рядом не ждут друг друга.
    pub fn take(name: &str) -> Place {
        let own = std::env::var(Self::OWN)
            .ok()
            .filter(|_| name == Self::COMMON);
        let dir = std::env::temp_dir().join(own.as_deref().unwrap_or(name));
        fs::create_dir_all(&dir).expect("каталог прогонов");
        let lock = File::create(dir.join(".lock")).expect("замок прогонов");
        lock.lock().expect("замок прогонов");

        Place {
            dir: dir.join("record"),
            _lock: lock,
        }
    }

    pub const COMMON: &str = "pepe-replay";
    pub const OWN: &str = "PEPE_REPLAY_PLACE";
}

/// Запасные шрифты прогона с размерами файлов.
pub fn fonts() -> String {
    let named = FONTS.map(|path| {
        let size = fs::metadata(path).map(|file| file.len());
        let size = size.unwrap_or_else(|error| panic!("шрифт записи {path}: {error}"));

        format!("{path} {size}")
    });

    named.join(", ")
}

/// `git init` и коммит всех файлов каталога.
pub fn init_git(dir: &Path) {
    let git = |args: &[&str]| {
        // Один и тот же коммит в обоих проходах: время правки строк - в сводке `Vcs`.
        let done = std::process::Command::new("git")
            .env("GIT_AUTHOR_DATE", "2000-01-01T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2000-01-01T00:00:00Z")
            .args(["-c", "user.name=pepe", "-c", "user.email=pepe@localhost"])
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git");
        assert!(done.status.success(), "git {args:?}: {done:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "обстановка"]);
}

/// Файлы каталога `dir` с текстом, по порядку имён; внутренности git - мимо.
pub fn files(dir: &Path) -> Vec<(String, String)> {
    let mut seen = Vec::new();
    walk(dir, dir, &mut seen);

    seen
}

fn walk(root: &Path, dir: &Path, seen: &mut Vec<(String, String)>) {
    let mut paths: Vec<_> = (fs::read_dir(dir).expect("каталог проекта"))
        .map(|entry| entry.expect("файл проекта").path())
        .filter(|path| !path.ends_with(".git"))
        .collect();
    paths.sort();
    for path in paths {
        let name = path.strip_prefix(root).expect("файл проекта").display();
        if path.is_dir() {
            seen.push((format!("каталог {name}"), "есть".into()));
            walk(root, &path, seen);
        } else {
            let text = fs::read(&path).expect("файл проекта");
            let text = format!("{:?}", String::from_utf8_lossy(&text));
            seen.push((format!("файл {name}"), text));
        }
    }
}

/// Итоги `one` и `other` - одни и те же байты; иначе - паника с рассказом.
pub fn assert_same(one: &Path, other: &Path) {
    let first = bytes(one);
    assert!(!first.is_empty(), "записей нет");
    if first != bytes(other) {
        let told = compare(one, other, &[]).expect("итоги прочитаны").lines;
        panic!("прогоны разошлись:\n{}", told.join("\n"));
    }
}

fn bytes(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut all = Vec::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).expect("каталог итогов") {
            let path = entry.expect("итог").path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                let short = path.strip_prefix(root).expect("итог").to_owned();
                all.push((short, fs::read(&path).expect("итог")));
            }
        }
    }
    all.sort();

    all
}
