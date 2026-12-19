//! Файлы аварийного сохранения: несохранённый текст вкладки при сбое, по файлу на вкладку в
//! каталоге проекта. Сам файл вкладки не трогается. Файл восстановления: исходный путь, время
//! сбоя (секунды UTC) и текст, по строке на путь и время.

use crate::text::{Text, t};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// Несохранённый текст файла, найденный после сбоя.
#[derive(Debug, PartialEq)]
pub struct RescuedFile {
    pub path: PathBuf,
    pub text: String,
}

/// Имя файла восстановления для файла `path`.
fn file_of(dir: &Path, path: &Path) -> PathBuf {
    dir.join(format!(
        "{:016x}",
        crate::infra::dirs::stable_hash(crate::platform::bytes(path.as_os_str()))
    ))
}

/// Пишет текст `text` файла `path` в каталог восстановления `dir`.
pub fn write(dir: &Path, path: &Path, text: &str) -> io::Result<()> {
    let Some(shown) = path.to_str().filter(|path| !path.contains('\n')) else {
        return Err(io::Error::other(t(Text::PathNotString)));
    };
    fs::create_dir_all(dir)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();

    fs::write(
        file_of(dir, path),
        format!("{shown}\n{}\n{text}", now.as_secs()),
    )
}

/// Всё сохранённое в каталоге `dir`; нечитаемые файлы пропускаются.
pub fn read(dir: &Path) -> Vec<RescuedFile> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<RescuedFile> = entries
        .flatten()
        .filter_map(|entry| read_one(&entry.path()))
        .collect();
    found.sort_by(|one, other| one.path.cmp(&other.path));

    found
}

/// Файл восстановления `saved`; нечитаемый - `None`.
fn read_one(saved: &Path) -> Option<RescuedFile> {
    let saved = crate::infra::util::read_text(saved).ok()?;
    let (path, rest) = saved.split_once('\n')?;
    let (_, text) = rest.split_once('\n')?;

    Some(RescuedFile {
        path: PathBuf::from(path),
        text: text.to_owned(),
    })
}

/// Убирает сохранённое о файлах `files`, только пока оно то же: спасённое позже остаётся.
/// Каталог `dir`, оставшийся пустым, убирается.
pub fn forget_same(dir: &Path, files: &[RescuedFile]) {
    for file in files {
        let saved = file_of(dir, &file.path);
        if read_one(&saved).as_ref() == Some(file) {
            // Убрано другим - и убирать нечего.
            let _ = fs::remove_file(saved);
        }
    }
    // Не пустой каталог остаётся.
    let _ = fs::remove_dir(dir);
}

/// Убирает сохранённое о файлах `paths`.
pub fn forget(dir: &Path, paths: &[PathBuf]) {
    for path in paths {
        // Файла нет - и убирать нечего.
        let _ = fs::remove_file(file_of(dir, path));
    }
}

/// Убирает весь каталог восстановления `dir`.
pub fn forget_all(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rescued_text_is_written_read_and_forgotten() {
        let home = crate::infra::util::TempDir::new("rescue");
        let dir = home.join("project");
        let (a, b) = (PathBuf::from("/p/a.php"), PathBuf::from("/p/b.php"));
        assert!(read(&dir).is_empty());
        write(&dir, &a, "<?php\nтекст\n").unwrap();
        write(&dir, &b, "").unwrap();
        // Повторная запись того же файла заменяет прежнюю.
        write(&dir, &a, "новое\n").unwrap();
        let rescued = |path: &PathBuf, text: &str| RescuedFile {
            path: path.clone(),
            text: text.into(),
        };
        assert_eq!(read(&dir), [rescued(&a, "новое\n"), rescued(&b, "")]);
        forget(&dir, std::slice::from_ref(&a));
        assert_eq!(read(&dir), [rescued(&b, "")]);
        forget_all(&dir);
        assert!(!dir.exists());
        // Забывается только то же спасённое; пустой каталог убран.
        write(&dir, &a, "позже\n").unwrap();
        write(&dir, &b, "").unwrap();
        forget_same(&dir, &[rescued(&a, "новое\n"), rescued(&b, "")]);
        assert_eq!(read(&dir), [rescued(&a, "позже\n")]);
        forget_same(&dir, &[rescued(&a, "новое\n"), rescued(&a, "позже\n")]);
        assert!(!dir.exists());
        assert!(write(&dir, Path::new("/p/a\nb"), "x").is_err());
    }
}
