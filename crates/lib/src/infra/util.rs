//! Общие помощники: календарь, путь после переезда, чтение чужого файла.

use crate::text::{Phrase, UiText, t};
use std::fs;
use std::io::{self, BufRead, Read};
use std::path::{Path, PathBuf};

/// Предел чтения чужого файла целиком, байт: как у текста во вкладке.
pub const MAX_FILE_SIZE: u64 = pepe_core::MAX_FILE_SIZE;

/// Предел своего файла состояния (настройки, сеанс, недавние проекты, окно), байт.
pub const MAX_STATE_FILE_SIZE: u64 = 16 << 20;
pub use pepe_ui::util::date;

/// Путь `path` после переезда `old` в `new`; `None` - путь не внутри `old`.
pub fn path_after_move(path: &Path, old: &Path, new: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(old).ok()?;

    // Путь самого файла совпадает с прежним целиком: остатка нет.
    Some(match rest.as_os_str().is_empty() {
        true => new.to_owned(),
        false => new.join(rest),
    })
}

/// Путь `path` от корня проекта `root`; вне проекта - как есть.
pub fn relative<'a>(path: &'a Path, root: &Path) -> &'a Path {
    path.strip_prefix(root).unwrap_or(path)
}

/// Имя файла `path` для показа; у пути без имени (корень) - путь целиком.
pub fn name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Папка файла `path` от корня проекта `root` для показа; у файла в корне - пусто.
pub fn folder(path: &Path, root: &Path) -> String {
    (path.parent())
        .map(|dir| relative(dir, root).display().to_string())
        .unwrap_or_default()
}

/// Путь файла `path` для подсказки: от корня проекта `root`, вне проекта - полный, с `~`
/// вместо домашнего каталога `home`.
pub fn display_path(path: &Path, root: &Path, home: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(rest) => rest.display().to_string(),
        Err(_) => crate::infra::dirs::shorten_home(path, home),
    }
}

/// Размер в байтах, как его пишет файловый менеджер.
pub fn size(bytes: u64) -> String {
    let units = [
        t(UiText::UnitB),
        t(UiText::UnitKb),
        t(UiText::UnitMb),
        t(UiText::UnitGb),
        t(UiText::UnitTb),
    ];
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 1024.0 && unit + 1 < units.len() {
        value /= 1024.0;
        unit += 1;
    }

    match unit {
        0 => format!("{bytes} {}", units[0]),
        _ => format!("{value:.1} {}", units[unit]),
    }
}

/// Проверяет, что `path` - обычный файл не больше `limit` байт: канал или устройство читались бы
/// без конца. Все чтения чужих путей (вкладки, строки мест, файлы от языкового сервера) идут через
/// неё или `read_regular`.
pub fn regular(path: &Path, limit: u64) -> io::Result<()> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() {
        return Err(io::Error::other(t(UiText::NotRegularFile)));
    }
    if meta.len() > limit {
        return Err(io::Error::other(
            Phrase::FileOverMb(limit >> 20).to_string(),
        ));
    }

    Ok(())
}

/// Читает обычный файл `path` не больше `limit` байт целиком, см. `regular`. Файл, выросший
/// после проверки размера, читается не дальше `limit` и даёт ту же ошибку.
pub fn read_regular(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    regular(path, limit)?;
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other(
            Phrase::FileOverMb(limit >> 20).to_string(),
        ));
    }

    Ok(bytes)
}

/// Строки `input` без перевода строки, каждая не длиннее `limit` байт: остаток длинной строки
/// пропускается, а сама она приходит с `true`. Ошибка чтения - конец строк.
pub fn lines(mut input: impl BufRead, limit: u64) -> impl Iterator<Item = (Vec<u8>, bool)> {
    std::iter::from_fn(move || {
        let mut line = Vec::new();
        let read = (&mut input).take(limit + 1).read_until(b'\n', &mut line);
        if read.ok()? == 0 {
            return None;
        }
        if line.last() == Some(&b'\n') {
            line.pop();
            return Some((line, false));
        }
        let cut = line.len() as u64 > limit;
        if cut {
            line.truncate(limit as usize);
            input.skip_until(b'\n').ok()?;
        }

        Some((line, cut))
    })
}

/// Текст обычного файла `path` не больше `MAX_FILE_SIZE` в кодировке, найденной по его байтам; не
/// похожий на текст - с заменой битых символов.
pub fn read_text(path: &Path) -> io::Result<String> {
    let bytes = read_regular(path, MAX_FILE_SIZE)?;

    Ok(match pepe_core::decode(&bytes, None) {
        Some((text, _)) => text,
        None => String::from_utf8_lossy(&bytes).into_owned(),
    })
}

/// Создаёт файл `path`, доступный только владельцу; занятое имя - отказ: чужой
/// файл не затирается.
pub fn create_private(path: &Path) -> io::Result<fs::File> {
    crate::platform::owner_only(fs::File::options().write(true).create_new(true)).open(path)
}

/// Временный каталог теста: создаётся пустым, удаляется вместе с помощником.
#[cfg(feature = "tests")]
pub struct TempDir(PathBuf);

#[cfg(feature = "tests")]
impl TempDir {
    /// Пустой каталог `pepe-<name>-<процесс>-<номер>`: номер свой у каждого вызова, тесты идут
    /// параллельно; номер одной длины - пути каталогов одного имени одной длины.
    pub fn new(name: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("pepe-{name}-{}-{number:06}", std::process::id()));

        Self::at(path)
    }

    /// Пустой каталог по пути `path`.
    pub fn at(path: PathBuf) -> Self {
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();

        Self(path)
    }
}

#[cfg(feature = "tests")]
impl std::ops::Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

#[cfg(feature = "tests")]
impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

#[cfg(feature = "tests")]
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Повторяет тест `name` в новом процессе, который запускает оболочка началом команды `before` (сигналы, пределы);
/// `true` - это и есть новый процесс. Отказ теста в нём - отказ теста.
#[cfg(test)]
pub fn rerun_after(before: &str, name: &str) -> bool {
    const RERUN: &str = "PEPE_TEST_RERUN";
    if std::env::var_os(RERUN).is_some() {
        return true;
    }
    let done = std::process::Command::new("sh")
        .args(["-c", &format!("{before} \"$0\" --exact \"$1\"")])
        .arg(std::env::current_exe().unwrap())
        .arg(name)
        .env(RERUN, "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&done.stdout);
    assert!(said.contains("1 passed"), "{said}");

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_path_is_name_and_folder_from_the_root() {
        let root = Path::new("/p");
        assert_eq!(name(Path::new("/p/src/a.rs")), "a.rs");
        assert_eq!(name(Path::new("/")), "/");
        assert_eq!(folder(Path::new("/p/src/a.rs"), root), "src");
        assert_eq!(folder(Path::new("/p/a.rs"), root), "");
        assert_eq!(folder(Path::new("/q/a.rs"), root), "/q");
        let home = Path::new("/home/u");
        assert_eq!(
            display_path(Path::new("/p/src/a.rs"), root, home),
            "src/a.rs"
        );
        let outside = Path::new("/home/u/lib/b.rs");
        assert_eq!(display_path(outside, root, home), "~/lib/b.rs");
        assert_eq!(display_path(Path::new("/q/a.rs"), root, home), "/q/a.rs");
    }

    #[test]
    fn sizes_read_like_a_file_manager() {
        assert_eq!(size(512), "512 Б");
        assert_eq!(size(1536), "1.5 КБ");
        assert_eq!(size(56 << 20), "56.0 МБ");
    }

    #[test]
    fn reads_only_small_regular_files() {
        let dir = TempDir::new("regular");
        let file = dir.join("a.txt");
        fs::write(&file, "abc").unwrap();
        assert_eq!(read_regular(&file, 3).unwrap(), b"abc");
        assert_eq!(
            read_regular(&file, 2).unwrap_err().to_string(),
            "файл больше 0 МБ"
        );
        let error = read_regular(&dir, MAX_FILE_SIZE).unwrap_err().to_string();
        assert_eq!(error, "не обычный файл");
        assert!(read_regular(Path::new("/dev/zero"), MAX_FILE_SIZE).is_err());
        // Размер 0 в сведениях о файле, а текст есть: читается не дальше предела.
        assert!(read_regular(Path::new("/proc/self/status"), 10).is_err());
    }

    #[test]
    fn long_lines_are_cut_and_the_rest_skipped() {
        let input = b"short\n0123456789abc\n01234567\nlast";
        let read: Vec<_> = lines(&input[..], 8).collect();
        assert_eq!(
            read,
            [
                (b"short".to_vec(), false),
                (b"01234567".to_vec(), true),
                (b"01234567".to_vec(), false),
                (b"last".to_vec(), false),
            ]
        );
    }
}
