//! Общие помощники: календарь, защита от паники разборщика чужих данных, путь после переезда,
//! чтение чужого файла.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Предел чтения чужого файла целиком.
pub const WHOLE: u64 = 256 << 20;

/// Год, месяц и день (UTC) по числу секунд с начала 1970 года.
pub fn date(seconds: u64) -> (u64, u64, u64) {
    // Дата по числу дней: счёт от 1 марта 0000 года, в эрах по 400 лет.
    let shifted = seconds / 86400 + 719_468;
    let (era, day_of_era) = (shifted / 146_097, shifted % 146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month + 2) / 5 + 1;
    let (month, carry) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };

    (year_of_era + era * 400 + carry, month, day)
}

/// Выполняет разбор чужого файла: паника разборщика становится ошибкой `failure`, а поток,
/// открывающий файл, доходит до конца.
pub fn guarded<T>(failure: &str, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));

    done.unwrap_or_else(|_| Err(failure.to_owned()))
}

/// Путь `path` после переезда `old` в `new`; `None` - путь не внутри `old`.
pub fn moved(path: &Path, old: &Path, new: &Path) -> Option<PathBuf> {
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

/// Размер в байтах, как его пишет файловый менеджер.
pub fn size(bytes: u64) -> String {
    let units = ["Б", "КБ", "МБ", "ГБ", "ТБ"];
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 1024.0 && unit + 1 < units.len() {
        value /= 1024.0;
        unit += 1;
    }

    match unit {
        0 => format!("{bytes} Б"),
        _ => format!("{value:.1} {}", units[unit]),
    }
}

/// Форма слова для числа `count`: `forms` - для 1, для 2-4 и для 5 ("метод", "метода",
/// "методов").
pub fn plural(count: usize, forms: [&'static str; 3]) -> &'static str {
    match (count % 10, count % 100) {
        (1, hundred) if hundred != 11 => forms[0],
        (2..=4, hundred) if !(12..=14).contains(&hundred) => forms[1],
        _ => forms[2],
    }
}

/// Проверяет, что `path` - обычный файл не больше `limit` байт: канал или устройство читались бы
/// без конца. Все чтения чужих путей (вкладки, строки мест, файлы от языкового сервера) идут через
/// неё или `read_regular`.
pub fn regular(path: &Path, limit: u64) -> io::Result<()> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() {
        return Err(io::Error::other("не обычный файл"));
    }
    if meta.len() > limit {
        return Err(io::Error::other(format!("файл больше {} МБ", limit >> 20)));
    }

    Ok(())
}

/// Читает обычный файл `path` не больше `limit` байт целиком, см. `regular`.
pub fn read_regular(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    regular(path, limit)?;

    fs::read(path)
}

/// Текст обычного файла `path` не больше `WHOLE`; не UTF-8 - с заменой битых знаков.
pub fn read_text(path: &Path) -> io::Result<String> {
    let bytes = read_regular(path, WHOLE)?;

    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Временный каталог теста: создаётся пустым, удаляется вместе с помощником.
#[cfg(test)]
pub struct TempDir(PathBuf);

#[cfg(test)]
impl TempDir {
    /// Пустой каталог `pepe-<name>-<процесс>-<номер>`: номер свой у каждого вызова, тесты идут
    /// параллельно.
    pub fn new(name: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("pepe-{name}-{}-{number}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();

        Self(path)
    }

    /// Запускает git с `args` в каталоге, с автором и без подписи коммитов; сбой - паника.
    pub fn git(&self, args: &[&str]) {
        let done = std::process::Command::new("git")
            .arg("-C")
            .arg(&self.0)
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c"])
            .arg("commit.gpgsign=false")
            .args(args)
            .output()
            .unwrap();
        assert!(done.status.success(), "{args:?}");
    }
}

#[cfg(test)]
impl std::ops::Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

#[cfg(test)]
impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

#[cfg(test)]
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_counts_leap_years() {
        assert_eq!(date(0), (1970, 1, 1));
        assert_eq!(date(951_782_400), (2000, 2, 29));
    }

    #[test]
    fn shown_path_is_name_and_folder_from_the_root() {
        let root = Path::new("/p");
        assert_eq!(name(Path::new("/p/src/a.rs")), "a.rs");
        assert_eq!(name(Path::new("/")), "/");
        assert_eq!(folder(Path::new("/p/src/a.rs"), root), "src");
        assert_eq!(folder(Path::new("/p/a.rs"), root), "");
        assert_eq!(folder(Path::new("/q/a.rs"), root), "/q");
    }

    #[test]
    fn sizes_read_like_a_file_manager() {
        assert_eq!(size(512), "512 Б");
        assert_eq!(size(1536), "1.5 КБ");
        assert_eq!(size(56 << 20), "56.0 МБ");
    }

    #[test]
    fn panic_becomes_failure() {
        let failed: Result<(), String> = guarded("упал", || panic!("x"));
        assert_eq!(failed, Err("упал".into()));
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
        let error = read_regular(&dir, WHOLE).unwrap_err().to_string();
        assert_eq!(error, "не обычный файл");
        assert!(read_regular(Path::new("/dev/zero"), WHOLE).is_err());
    }
}
