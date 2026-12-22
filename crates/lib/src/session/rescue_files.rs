//! Файлы аварийного сохранения. При сбое несохранённый текст каждой вкладки пишется в отдельный
//! файл в каталоге проекта, а сам файл вкладки не меняется. Первая строка такого файла - исходный
//! путь, вторая - время сбоя (секунды UTC), дальше идёт текст.

use crate::text::{UiText, t};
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

/// Путь файла восстановления для файла `path`.
fn rescue_path(directory: &Path, path: &Path) -> PathBuf {
    directory.join(format!(
        "{:016x}",
        crate::infra::dirs::stable_hash(crate::platform::bytes(path.as_os_str()))
    ))
}

/// Пишет текст `text` файла `path` в каталог восстановления `directory`.
pub fn write(directory: &Path, path: &Path, text: &str) -> io::Result<()> {
    let Some(path_text) = path.to_str().filter(|path| !path.contains('\n')) else {
        return Err(io::Error::other(t(UiText::PathNotString)));
    };
    fs::create_dir_all(directory)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();

    fs::write(
        rescue_path(directory, path),
        format!("{path_text}\n{}\n{text}", now.as_secs()),
    )
}

/// Все файлы, сохранённые в каталоге `directory`; те, что не читаются, пропускаются.
pub fn read(directory: &Path) -> Vec<RescuedFile> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut rescued_files: Vec<RescuedFile> = entries
        .flatten()
        .filter_map(|entry| read_rescued(&entry.path()))
        .collect();
    rescued_files.sort_by(|left, right| left.path.cmp(&right.path));

    rescued_files
}

/// Читает файл восстановления `rescue_path`; `None` - не читается.
fn read_rescued(rescue_path: &Path) -> Option<RescuedFile> {
    let content = crate::infra::util::read_text(rescue_path).ok()?;
    let (path, rest) = content.split_once('\n')?;
    let (_, text) = rest.split_once('\n')?;

    Some(RescuedFile {
        path: PathBuf::from(path),
        text: text.to_owned(),
    })
}

/// Удаляет файлы восстановления для `files`, если их содержимое не изменилось: аварийная копия,
/// записанная позже, остаётся. Опустевший каталог `directory` тоже удаляется.
pub fn forget_same(directory: &Path, files: &[RescuedFile]) {
    for file in files {
        let rescue_path = rescue_path(directory, &file.path);
        if read_rescued(&rescue_path).as_ref() == Some(file) {
            // Ошибка не важна: файл мог уже удалить другой редактор.
            let _ = fs::remove_file(rescue_path);
        }
    }
    // Непустой каталог система не удалит, он останется.
    let _ = fs::remove_dir(directory);
}
