//! Репозиторий тестов с необычными именами файлов: на нём проверяются все запросы и команды git.

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use super::path::RepoPath;
use crate::{
    infra::{process::without_repository, util::TempDir},
    platform,
};

/// Имена, на которых ломается разбор вывода git строками, шаблонами или ключами. Рядом с именем,
/// похожим на шаблон, лежит файл, который под него подходит.
pub const ODD_NAMES: &[&[u8]] = &[
    b"\xff\xfe/\xd1\x84.txt",
    b"bad\xff/inner.txt",
    b"a\nb.txt",
    b"nl\ny",
    "\"кавычки\".txt".as_bytes(),
    b"back\\slash.txt",
    b"-n",
    b"--help",
    b"--force",
    "с пробелом .txt".as_bytes(),
    b"tab\there.txt",
    b"tab\t",
    "\u{e9}.txt".as_bytes(),
    "e\u{301}.txt".as_bytes(),
    b"*.rs",
    b"x.rs",
    b"*",
    b"[ab].txt",
    b"a.txt",
    b"[id].tsx",
    b":(top)x",
    b"a:b",
    b"a,b.bin",
    "\u{202e}evil.txt".as_bytes(),
    b"f",
    b"f\r",
    b"rs\x1ex",
];

/// Каталог `root` с файлами `ODD_NAMES`: в каждом - его имя и строка "текст".
pub fn write_odd_files(root: &Path) {
    for name in ODD_NAMES {
        let file = root.join(platform::os_str(name).unwrap());
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text_of(name)).unwrap();
    }
}

/// Что записал в файл `name` `write_odd_files`.
pub fn text_of(name: &[u8]) -> Vec<u8> {
    [name, "\nтекст\n".as_bytes()].concat()
}

/// Все пути `write_odd_files` по порядку git.
pub fn odd_paths() -> Vec<RepoPath> {
    let mut paths: Vec<RepoPath> = ODD_NAMES.iter().map(|name| odd_path(name)).collect();
    paths.sort();

    paths
}

pub fn odd_path(name: &[u8]) -> RepoPath {
    RepoPath::from_git(name).expect("путь внутри репозитория")
}

/// Исполняет команду git с одним и тем же автором, без настроек машины, и отдаёт её вывод.
pub fn git(directory: &Path, arguments: &[impl AsRef<OsStr>]) -> Vec<u8> {
    let output = without_repository(Command::new("git"))
        .args(["-c", "user.name=Автор", "-c", "user.email=t@t"])
        .args(["-c", "protocol.file.allow=always"])
        .args(arguments)
        .current_dir(directory)
        .env("GIT_CONFIG_GLOBAL", platform::NULL_FILE)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let words: Vec<&OsStr> = arguments.iter().map(AsRef::as_ref).collect();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{words:?}: {error}");

    output.stdout
}

/// Вывод команды `git`, в котором нет имён файлов.
pub fn git_line(directory: &Path, arguments: &[impl AsRef<OsStr>]) -> String {
    let output = String::from_utf8(git(directory, arguments)).unwrap();

    output.trim_end().to_owned()
}

/// Репозиторий, где файлы `ODD_NAMES` лежат в первом коммите.
pub struct OddRepository {
    pub root: TempDir,
}

impl OddRepository {
    pub fn new(name: &str) -> Self {
        let root = TempDir::new(name);
        git(&root, &["init", "-q", "-b", "main"]);
        write_odd_files(&root);
        let repository = OddRepository { root };
        repository.commit("начало");

        repository
    }

    pub fn file(&self, name: &[u8]) -> PathBuf {
        odd_path(name).on_disk(&self.root).unwrap()
    }

    /// Коммитит всё, что лежит в рабочей копии, и отдаёт хеш коммита.
    pub fn commit(&self, subject: &str) -> String {
        git(&self.root, &["add", "-A"]);
        git(&self.root, &["commit", "-q", "-m", subject]);

        git_line(&self.root, &["rev-parse", "HEAD"])
    }

    /// Дописывает строку в каждый файл.
    pub fn edit_all(&self, line: &str) {
        for name in ODD_NAMES {
            let text = [&text_of(name)[..], line.as_bytes(), b"\n"].concat();
            fs::write(self.file(name), text).unwrap();
        }
    }
}
