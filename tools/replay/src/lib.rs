//! Записи ввода `replay/*.txt`, итоги их прогона и сравнение словами с принятыми итогами. От редактора не
//! зависит, от `pepe-ui` берёт список нарисованного; у редактора - только в тестах.
//!
//! Принятые итоги лежат рядом с записями (`replay/итоги/`, `replay/ошибки/итоги/`), тест `replay`
//! крейта `pepe` сверяет с ними прогон; `PEPE_ACCEPT=1` - принять итоги нынешнего прогона.

mod compare;
mod outcome;
mod record;

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

pub use compare::{Comparison, compare};
pub use outcome::{DrawnEntry, Frame, Outcome};
pub use record::{FONTS, Point, RecordedButton, Recording, Server, Step, parse};

/// Каталог записей репозитория.
pub fn recordings_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../replay")
}

/// Записи каталога `dir` по имени файла без `.txt`; `dir` - файл: одна эта запись.
pub fn read(dir: &Path) -> Result<Vec<(String, Recording)>, String> {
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

/// Место прогонов: одно у всех, потому что путь проекта бывает виден в окне. Занято другим
/// прогоном - ждёт.
pub struct RunDir {
    /// Каталог начального состояния одной записи, перед каждой пустой. Путь - латиницей: адреса
    /// файлов в ответах серверов других символов без кодирования не терпят.
    pub dir: PathBuf,
    _lock: File,
}

impl RunDir {
    /// `name` - каталог во временном каталоге системы; обычный - `RunDir::SHARED_DIR_NAME`, вместо
    /// него - `PEPE_REPLAY_DIR`, если задано: прогоны рядом не ждут друг друга.
    pub fn lock(name: &str) -> RunDir {
        let own = std::env::var(Self::DIR_VARIABLE)
            .ok()
            .filter(|_| name == Self::SHARED_DIR_NAME);
        let dir = std::env::temp_dir().join(own.as_deref().unwrap_or(name));
        fs::create_dir_all(&dir).expect("каталог прогонов");
        let lock = File::create(dir.join(".lock")).expect("замок прогонов");
        lock.lock().expect("замок прогонов");

        RunDir {
            dir: dir.join("record"),
            _lock: lock,
        }
    }

    pub const SHARED_DIR_NAME: &str = "pepe-replay";
    pub const DIR_VARIABLE: &str = "PEPE_REPLAY_DIR";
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
        // Один и тот же коммит в каждом прогоне: время правки строк - в сводке `Vcs`.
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
    let mut observed = Vec::new();
    walk(dir, dir, &mut observed);

    observed
}

fn walk(root: &Path, dir: &Path, observed: &mut Vec<(String, String)>) {
    let mut paths: Vec<_> = (fs::read_dir(dir).expect("каталог проекта"))
        .map(|entry| entry.expect("файл проекта").path())
        .filter(|path| !path.ends_with(".git"))
        .collect();
    paths.sort();
    for path in paths {
        let name = path.strip_prefix(root).expect("файл проекта").display();
        if path.is_dir() {
            observed.push((format!("каталог {name}"), "есть".into()));
            walk(root, &path, observed);
        } else {
            let text = fs::read(&path).expect("файл проекта");
            let text = format!("{:?}", String::from_utf8_lossy(&text));
            observed.push((format!("файл {name}"), text));
        }
    }
}

/// Итоги `one` и `other` - одни и те же байты; иначе - паника с рассказом.
pub fn assert_same(one: &Path, other: &Path) {
    let first = bytes(one);
    assert!(!first.is_empty(), "записей нет");
    if first != bytes(other) {
        let told = compare(one, other).expect("итоги прочитаны").lines;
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
