//! Общие помощники: календарь, путь после переезда, чтение чужого файла.

use crate::text::{Phrase, Text, t};
use std::fs;
use std::io::{self, BufRead, Read};
use std::path::{Path, PathBuf};

/// Предел чтения чужого файла целиком, байт: как у текста во вкладке.
pub const WHOLE: u64 = pepe_core::LARGEST;

/// Предел своего файла состояния (настройки, сеанс, недавние проекты, окно), байт.
pub const STATE: u64 = 16 << 20;
pub use pepe_ui::util::date;

/// Путь `path` после переезда `old` в `new`; `None` - путь не внутри `old`.
pub fn moved(path: &Path, old: &Path, new: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(old).ok()?;

    // Путь самого файла совпадает с прежним целиком: остатка нет.
    Some(match rest.as_os_str().is_empty() {
        true => new.to_owned(),
        false => new.join(rest),
    })
}

/// Пути из `paths` внутри `old` (сам `old` тоже): что забыть или перенести после переезда `old`.
pub fn under<'a>(paths: impl IntoIterator<Item = &'a PathBuf>, old: &Path) -> Vec<PathBuf> {
    (paths.into_iter())
        .filter(|path| path.starts_with(old))
        .cloned()
        .collect()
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
pub fn located(path: &Path, root: &Path, home: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(rest) => rest.display().to_string(),
        Err(_) => crate::infra::dirs::shorten_home(path, home),
    }
}

/// Размер в байтах, как его пишет файловый менеджер.
pub fn size(bytes: u64) -> String {
    let units = [
        t(Text::UnitB),
        t(Text::UnitKb),
        t(Text::UnitMb),
        t(Text::UnitGb),
        t(Text::UnitTb),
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
        return Err(io::Error::other(t(Text::NotRegularFile)));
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

/// Текст обычного файла `path` не больше `WHOLE` в кодировке, найденной по его байтам; не
/// похожий на текст - с заменой битых знаков.
pub fn read_text(path: &Path) -> io::Result<String> {
    let bytes = read_regular(path, WHOLE)?;

    Ok(match pepe_core::decode(&bytes, None) {
        Some((text, _)) => text,
        None => String::from_utf8_lossy(&bytes).into_owned(),
    })
}

/// Есть ли корзина для временных каталогов: на CI её нет, тест пропускается.
#[cfg(feature = "tests")]
pub fn machine_trash() -> bool {
    let ci = std::env::var_os("CI").is_some();
    if ci {
        use std::io::Write;
        let _ = writeln!(io::stderr(), "тест пропущен: на CI нет корзины");
    }

    !ci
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
        assert_eq!(located(Path::new("/p/src/a.rs"), root, home), "src/a.rs");
        let outside = Path::new("/home/u/lib/b.rs");
        assert_eq!(located(outside, root, home), "~/lib/b.rs");
        assert_eq!(located(Path::new("/q/a.rs"), root, home), "/q/a.rs");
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
        let error = read_regular(&dir, WHOLE).unwrap_err().to_string();
        assert_eq!(error, "не обычный файл");
        assert!(read_regular(Path::new("/dev/zero"), WHOLE).is_err());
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
