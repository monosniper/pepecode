//! Читает записи ввода `replay/*.txt`, пишет итоги их прогона и рассказывает словами, чем они
//! отличаются от принятых. От редактора крейт не зависит, у `pepe-ui` берёт список нарисованного;
//! сам редактор пользуется им только в тестах.
//!
//! Принятые итоги лежат рядом с записями (`replay/итоги/`, `replay/ошибки/итоги/`), с ними сверяет
//! прогон тест `replay` крейта `pepe`. Запуск с `PEPE_ACCEPT=1` принимает итоги нынешнего прогона.

mod compare;
mod outcome;
mod record;

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs::{self, File},
    path::{Path, PathBuf},
};

pub use compare::{Comparison, DIRECTORY_READING, JOBS_FIELD, compare, last_state};
pub use outcome::{DrawnEntry, Frame, Outcome};
pub use record::{
    FONTS, Label, Place, Point, RecordedButton, Recording, Release, Server, Step, Target, parse,
};

/// Каталог записей репозитория.
pub fn recordings_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../replay")
}

/// Записи каталога `directory` и их имена - имена файлов без `.txt`. Если `directory` - файл,
/// читает одну эту запись.
pub fn read(directory: &Path) -> Result<Vec<(String, Recording)>, String> {
    let read_error = |error: std::io::Error| format!("{}: {error}", directory.display());
    let mut paths: Vec<PathBuf> = match directory.is_file() {
        true => vec![directory.to_owned()],
        false => (fs::read_dir(directory).map_err(read_error)?)
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| path.extension().is_some_and(|extension| extension == "txt"))
            .collect(),
    };
    paths.sort();

    (paths.iter())
        .map(|path| {
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            let text = fs::read_to_string(path).map_err(read_error)?;
            let recording = parse(&text).map_err(|error| format!("{}: {error}", path.display()))?;

            Ok((name.into_owned(), recording))
        })
        .collect()
}

/// Каталог прогонов. Он у всех один, потому что путь проекта бывает виден в окне, поэтому прогон
/// ждёт, пока его освободит другой.
pub struct RunDir {
    /// Каталог начального состояния одной записи, перед каждой пустой. В его пути только латиница:
    /// в адресах файлов из ответов серверов другие символы пришлось бы кодировать.
    pub dir: PathBuf,
    _lock: File,
}

impl RunDir {
    /// Занимает каталог `name` во временном каталоге системы, обычно `RunDir::SHARED_DIR_NAME`.
    /// Переменная `PEPE_REPLAY_DIR` заменяет обычный каталог другим, чтобы одновременные прогоны
    /// не ждали друг друга.
    pub fn lock(name: &str) -> RunDir {
        let custom_directory = std::env::var(Self::DIR_VARIABLE)
            .ok()
            .filter(|_| name == Self::SHARED_DIR_NAME);
        let directory = std::env::temp_dir().join(custom_directory.as_deref().unwrap_or(name));
        fs::create_dir_all(&directory).expect("каталог прогонов");
        let lock = File::create(directory.join(".lock")).expect("замок прогонов");
        lock.lock().expect("замок прогонов");

        RunDir {
            dir: directory.join("record"),
            _lock: lock,
        }
    }

    pub const SHARED_DIR_NAME: &str = "pepe-replay";
    pub const DIR_VARIABLE: &str = "PEPE_REPLAY_DIR";
}

/// Запасные шрифты прогона с размерами файлов.
pub fn fonts() -> String {
    let fonts = FONTS.map(|path| {
        let size = fs::metadata(path).map(|file| file.len());
        let size = size.unwrap_or_else(|error| panic!("шрифт записи {path}: {error}"));

        format!("{path} {size}")
    });

    fonts.join(", ")
}

/// Делает каталог репозиторием git с одним коммитом, в котором все его файлы.
pub fn init_git(directory: &Path) {
    run_git(directory, &["init", "-q", "-b", "main"]);
    commit(directory, "обстановка");
}

/// Записывает всё, что лежит в репозитории `directory`, коммитом с сообщением `message`.
pub fn commit(directory: &Path, message: &str) {
    run_git(directory, &["add", "-A"]);
    run_git(directory, &["commit", "-qm", message]);
}

fn run_git(directory: &Path, arguments: &[&str]) {
    // Время правки строк видно в сводке `Vcs`, поэтому коммит во всех прогонах один и тот же.
    let output = std::process::Command::new("git")
        // Настройки машины (подпись коммитов, свои хуки) обстановке мешают.
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        // Их ставит git, который запустил тесты из своего хука: команды ушли бы в его репозиторий.
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_AUTHOR_DATE", "2000-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2000-01-01T00:00:00Z")
        .args(["-c", "user.name=pepe", "-c", "user.email=pepe@localhost"])
        .args(arguments)
        .current_dir(directory)
        .output()
        .expect("git");
    assert!(output.status.success(), "git {arguments:?}: {output:?}");
}

/// Файлы каталога `directory` и их тексты по порядку имён; каталог `.git` пропускается.
pub fn files(directory: &Path) -> Vec<(String, String)> {
    let mut files = Vec::new();
    walk(directory, directory, &mut files);

    files
}

fn walk(root: &Path, directory: &Path, files: &mut Vec<(String, String)>) {
    let mut paths: Vec<_> = (fs::read_dir(directory).expect("каталог проекта"))
        .map(|entry| entry.expect("файл проекта").path())
        .filter(|path| !path.ends_with(".git"))
        .collect();
    paths.sort();
    for path in paths {
        let name = path.strip_prefix(root).expect("файл проекта").display();
        if path.is_dir() {
            files.push((format!("каталог {name}"), "есть".into()));
            walk(root, &path, files);
        } else {
            let text = fs::read(&path).expect("файл проекта");
            let text = format!("{:?}", String::from_utf8_lossy(&text));
            files.push((format!("файл {name}"), text));
        }
    }
}

/// Проверяет, что итоги записей `names` в каталогах `accepted` и `actual` совпадают побайтно; иначе
/// паникует и рассказывает, чем они отличаются.
pub fn assert_same(accepted: &Path, actual: &Path, names: &BTreeSet<String>) {
    assert!(!names.is_empty(), "записей нет");
    let is_same = |name: &String| {
        let accepted_files = read_files(&accepted.join(name));

        !accepted_files.is_empty() && accepted_files == read_files(&actual.join(name))
    };
    let differing: BTreeSet<String> = names
        .iter()
        .filter(|name| !is_same(name))
        .cloned()
        .collect();
    if !differing.is_empty() {
        let differences = compare(accepted, actual, &differing)
            .expect("итоги прочитаны")
            .lines;
        panic!("прогоны разошлись:\n{}", differences.join("\n"));
    }
}

/// Имена записей, у которых в каталоге `root` есть итоги.
pub fn outcome_names(root: &Path) -> BTreeSet<String> {
    let entries = fs::read_dir(root).into_iter().flatten().flatten();

    entries
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}

/// Имена и содержимое файлов итога одной записи; нет каталога - нет и файлов.
fn read_files(directory: &Path) -> BTreeMap<OsString, Vec<u8>> {
    let entries = fs::read_dir(directory).into_iter().flatten();

    entries
        .map(|entry| {
            let entry = entry.expect("итог");

            (entry.file_name(), fs::read(entry.path()).expect("итог"))
        })
        .collect()
}
