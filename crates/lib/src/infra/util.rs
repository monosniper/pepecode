//! Общие помощники: пути для показа, путь после переименования директории, безопасное чтение чужих
//! файлов, размер файла, временный каталог и подставные программы тестов.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, BufRead, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use pepe_core::{ShownName, visible_path};

use crate::{
    files::untitled::untitled_title,
    infra::failure::Failure,
    text::{Phrase, UiText, t},
};

/// Сколько байт чужого файла можно прочитать целиком: столько же, сколько у текста во вкладке.
pub const MAX_FILE_SIZE: u64 = pepe_core::MAX_FILE_SIZE;

/// Сколько байт может занимать файл состояния редактора (настройки, сеанс, недавние проекты, окно).
pub const MAX_STATE_FILE_SIZE: u64 = 16 << 20;
pub use pepe_ui::util::date;

/// Путь `path` после переименования `old` в `new`; `None` - путь не внутри `old`.
pub fn path_after_move(path: &Path, old: &Path, new: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(old).ok()?;

    // Если переименован сам `path`, остаток пути пуст.
    Some(match rest.as_os_str().is_empty() {
        true => new.to_owned(),
        false => new.join(rest),
    })
}

/// Путь `path` от корня проекта `root`; вне проекта - как есть.
pub fn relative<'a>(path: &'a Path, root: &Path) -> &'a Path {
    path.strip_prefix(root).unwrap_or(path)
}

/// Имя файла `path` для показа, а у безымянного текста - его название. У пути без имени (корень) -
/// весь путь.
pub fn shown_file_name(path: &Path) -> ShownName<'_> {
    match untitled_title(path) {
        Some(title) => ShownName::plain(title),
        None => visible_path(path.file_name().unwrap_or(path.as_os_str())),
    }
}

/// Текст имени `shown_file_name`.
pub fn name(path: &Path) -> String {
    shown_file_name(path).into_text()
}

/// Директория файла `path` от корня проекта `root` для показа. Для файла в самом корне - пустая строка.
pub fn folder(path: &Path, root: &Path) -> String {
    (path.parent())
        .map(|dir| visible_path(relative(dir, root)).into_text())
        .unwrap_or_default()
}

/// Путь файла `path` для подсказки: внутри проекта - от его корня `root`, вне его - полный, с `~`
/// вместо домашнего каталога `home`. У безымянного текста вместо пути его название.
pub fn display_path(path: &Path, root: &Path, home: &Path) -> String {
    if let Some(title) = untitled_title(path) {
        return title;
    }
    match path.strip_prefix(root) {
        Ok(rest) => visible_path(rest).into_text(),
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
    // С этого значения один знак после запятой округлился бы до 1024.0.
    while value >= 1023.95 && unit + 1 < units.len() {
        value /= 1024.0;
        unit += 1;
    }

    match unit {
        0 => format!("{bytes} {}", units[0]),
        _ => format!("{value:.1} {}", units[unit]),
    }
}

/// Размер `part` в единицах размера `total` и сам `total`: "148.0" и "411.9 КБ".
pub fn part_of_size(part: u64, total: u64) -> (String, String) {
    let total_text = size(total);
    let unit_size = match total {
        0..1024 => 1.0,
        _ => {
            let shown: f64 = (total_text.split(' ').next())
                .and_then(|number| number.parse().ok())
                .unwrap_or(1.0);

            // Степень 1024, в которой показан `total`.
            1024_f64.powf((total as f64 / shown).log(1024.0).round())
        }
    };
    let part_text = match unit_size {
        1.0 => part.to_string(),
        unit_size => format!("{:.1}", part as f64 / unit_size),
    };

    (part_text, total_text)
}

/// Проверяет, что `path` - обычный файл не больше `limit` байт: чтение канала или устройства могло
/// бы не кончиться. Все чтения чужих путей (вкладки, строки мест, файлы от языкового сервера) идут
/// через эту функцию или `read_regular`.
pub fn regular(path: &Path, limit: u64) -> io::Result<()> {
    check_regular(&fs::metadata(path)?, limit)
}

fn check_regular(metadata: &fs::Metadata, limit: u64) -> io::Result<()> {
    if !metadata.is_file() {
        return Err(io::Error::other(Failure::from(UiText::NotRegularFile)));
    }
    if metadata.len() > limit {
        return Err(io::Error::other(Failure::from(Phrase::FileOverMb(
            limit >> 20,
        ))));
    }

    Ok(())
}

/// Читает целиком обычный файл `path` не больше `limit` байт. Проверяется уже открытый файл, поэтому
/// подмена пути каналом чтение не остановит. Файл, который вырос после проверки, читается не дальше
/// `limit` и даёт ту же ошибку.
pub fn read_regular(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open_regular(path, limit)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other(Failure::from(Phrase::FileOverMb(
            limit >> 20,
        ))));
    }

    Ok(bytes)
}

/// Открывает для чтения обычный файл `path` не больше `limit` байт, как `read_regular`.
pub fn open_regular(path: &Path, limit: u64) -> io::Result<fs::File> {
    let mut options = fs::File::options();
    let file = (crate::platform::non_blocking(options.read(true)).open(path))
        // Сокет не открывается вовсе, а причина та же: файл не обычный.
        .map_err(|error| regular(path, limit).err().unwrap_or(error))?;
    check_regular(&file.metadata()?, limit)?;

    Ok(file)
}

/// Строки `input` без перевода строки, каждая не длиннее `limit` байт. Остаток длинной строки
/// пропускается, а сама она возвращается с `true`. После ошибки чтения строки кончаются.
pub fn lines(mut input: impl BufRead, limit: u64) -> impl Iterator<Item = (Vec<u8>, bool)> {
    std::iter::from_fn(move || {
        let mut line = Vec::new();
        let read_result = (&mut input).take(limit + 1).read_until(b'\n', &mut line);
        if read_result.ok()? == 0 {
            return None;
        }
        if line.last() == Some(&b'\n') {
            line.pop();
            return Some((line, false));
        }
        let is_cut = line.len() as u64 > limit;
        if is_cut {
            line.truncate(limit as usize);
            input.skip_until(b'\n').ok()?;
        }

        Some((line, is_cut))
    })
}

/// Текст обычного файла `path` не больше `MAX_FILE_SIZE` в кодировке, определённой по байтам. Если
/// байты не похожи на текст, неверные символы заменяются.
pub fn read_text(path: &Path) -> io::Result<String> {
    let bytes = read_regular(path, MAX_FILE_SIZE)?;

    Ok(match pepe_core::decode(&bytes, None) {
        Some((text, _)) => text,
        None => String::from_utf8_lossy(&bytes).into_owned(),
    })
}

/// Создаёт файл `path`, доступный только владельцу. Если имя занято, возвращает ошибку, чтобы не
/// затереть чужой файл.
pub fn create_private(path: &Path) -> io::Result<fs::File> {
    crate::platform::owner_only(fs::File::options().write(true).create_new(true)).open(path)
}

/// Слова команды `text`, как их поделила бы оболочка: кавычки и `\\` убраны. Знак из `separators` вне
/// кавычек кончает одну команду и начинает следующую; слова каждой - отдельно.
pub fn quoted_words(text: &str, separators: &str) -> Vec<Vec<String>> {
    let (mut commands, mut words, mut word) = (Vec::new(), Vec::new(), None::<String>);
    let mut quote = None;
    let mut chars = text.chars();
    while let Some(char) = chars.next() {
        match (quote, char) {
            (Some(open), _) if char == open => quote = None,
            (None, '"' | '\'') => {
                quote = Some(char);
                word.get_or_insert_default();
            }
            (None, '\\') => word.get_or_insert_default().extend(chars.next()),
            // В двойных кавычках черта действует только перед этими знаками, иначе остаётся.
            (Some('"'), '\\') if chars.clone().next().is_some_and(|it| "$`\"\\".contains(it)) => {
                word.get_or_insert_default().extend(chars.next());
            }
            (None, _) if separators.contains(char) => {
                words.extend(word.take());
                commands.push(std::mem::take(&mut words));
            }
            (None, _) if char.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(char),
        }
    }
    words.extend(word);
    commands.push(words);

    commands
}

/// Соседнее с `target` место, в котором он готовится: `.<имя>.<процесс>.<номер><ending>`. Номер у
/// каждого вызова свой: один каталог бывает, что готовят две работы сразу. Каталоги и файлы, которые
/// остались от оборванной подготовки, удаляются: их процессов уже нет.
pub fn unfinished_dir(target: &Path, ending: &str) -> io::Result<PathBuf> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let name = target.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let mut prefix = OsString::from(".");
    prefix.push(name);
    prefix.push(".");
    let process_of = |name: &OsStr| -> Option<u32> {
        let rest = name.as_encoded_bytes();
        let rest = rest.strip_prefix(prefix.as_encoded_bytes())?;

        let rest = std::str::from_utf8(rest.strip_suffix(ending.as_bytes())?).ok()?;
        // Прежние версии номера не писали.
        let (process, number) = rest.split_once('.').unwrap_or((rest, "0"));
        number.parse::<usize>().ok()?;

        process.parse().ok()
    };
    let siblings = target.parent().and_then(|parent| fs::read_dir(parent).ok());
    for entry in siblings.into_iter().flatten().flatten() {
        let is_abandoned = |process| !crate::platform::is_process_alive(process);
        if process_of(&entry.file_name()).is_some_and(is_abandoned) {
            let _ = fs::remove_dir_all(entry.path()).or_else(|_| fs::remove_file(entry.path()));
        }
    }
    let mut own_name = prefix.clone();
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    own_name.push(format!("{}.{number}{ending}", std::process::id()));

    Ok(target.with_file_name(own_name))
}

/// Временный каталог теста: создаётся пустым и удаляется вместе со значением `TempDir`.
#[cfg(feature = "tests")]
pub struct TempDir(PathBuf);

#[cfg(feature = "tests")]
impl TempDir {
    /// Пустой каталог `pepe-<name>-<процесс>-<номер>`. Номер свой у каждого вызова, потому что
    /// тесты идут параллельно, и всегда одной длины, чтобы не менялась длина путей.
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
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

/// Кладёт в `path` сценарий оболочки, готовый к запуску.
#[cfg(feature = "tests")]
pub fn write_program(path: &Path, script: &str) {
    write_executable(path, &format!("#!/bin/sh\n{script}\n"));
}

/// Кладёт в `path` файл с текстом `content` и правом запуска. Пишет его другой процесс: файл,
/// открытый на запись здесь, унаследовал бы процесс, который в этот миг запускает соседний тест, и
/// до своего `exec` держал бы его открытым, а такой файл система не исполняет (ETXTBSY).
#[cfg(feature = "tests")]
pub fn write_executable(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Путь к оболочке полный: тест бывает запущен с одними подставными программами в PATH.
    let status = std::process::Command::new("/bin/sh")
        .args(["-c", "printf '%s' \"$2\" > \"$1\"", "sh"])
        .arg(path)
        .arg(content)
        .status();
    assert!(status.unwrap().success());
    crate::platform::set_mode(path, 0o755).unwrap();
}

/// Запускает тест `name` ещё раз в новом процессе, перед которым оболочка выполняет `shell_prefix`
/// (сигналы, пределы), и требует, чтобы он прошёл. `true` - код уже выполняется в этом новом
/// процессе.
#[cfg(test)]
pub fn is_rerun(shell_prefix: &str, name: &str) -> bool {
    const RERUN: &str = "PEPE_TEST_RERUN";
    if std::env::var_os(RERUN).is_some() {
        return true;
    }
    let output = std::process::Command::new("sh")
        .args(["-c", &format!("{shell_prefix} \"$0\" --exact \"$1\"")])
        .arg(std::env::current_exe().unwrap())
        .arg(name)
        .env(RERUN, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("1 passed"), "{stdout}");

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_split_as_by_the_shell() {
        let words = |text| quoted_words(text, "").remove(0);
        assert_eq!(
            words(r#"a "b c" 'd "e' f\ g"#),
            ["a", "b c", "d \"e", "f g"]
        );
        assert_eq!(
            words(r#"--x="1 2" "" "a\"b\c""#),
            ["--x=1 2", "", r#"a"b\c"#]
        );
        assert_eq!(words("  "), [""; 0]);
        assert_eq!(words("a;b"), ["a;b"]);
        let commands = quoted_words("a b;c 'd;e' | f", ";|");
        assert_eq!(commands, [vec!["a", "b"], vec!["c", "d;e"], vec!["f"]]);
    }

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
        assert_eq!(size(1023), "1023 Б");
        assert_eq!(size(1023 * 1024), "1023.0 КБ");
        assert_eq!(size(1_048_575), "1.0 МБ");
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
        // Открытие канала без писателя не ждёт.
        for (name, make_special) in [
            ("fifo", crate::platform::fifo as fn(&Path) -> io::Result<()>),
            ("socket", crate::platform::socket),
        ] {
            make_special(&dir.join(name)).unwrap();
            let error = read_regular(&dir.join(name), MAX_FILE_SIZE).unwrap_err();
            assert_eq!(error.to_string(), t(UiText::NotRegularFile), "{name}");
        }
        // Система сообщает размер 0, хотя текст в файле есть: читается не дальше предела.
        assert!(read_regular(Path::new("/proc/self/status"), 10).is_err());
    }

    #[test]
    fn long_lines_are_cut_and_the_rest_skipped() {
        let input = b"short\n0123456789abc\n01234567\nlast";
        let result: Vec<_> = lines(&input[..], 8).collect();
        assert_eq!(
            result,
            [
                (b"short".to_vec(), false),
                (b"01234567".to_vec(), true),
                (b"01234567".to_vec(), false),
                (b"last".to_vec(), false),
            ]
        );
    }

    #[test]
    fn unfinished_folders_of_dead_processes_are_removed() {
        let directory = TempDir::new("unfinished");
        let mut ended = std::process::Command::new("true").spawn().unwrap();
        ended.wait().unwrap();
        let folder = |process: u32| directory.join(format!(".1.0.{process}.pepe-install"));
        let (ended_dir, other_dir) = (folder(ended.id()), directory.join(".1.0.x.pepe-install"));
        let numbered_dir = directory.join(format!(".1.0.{}.7.pepe-install", ended.id()));
        // Процесс 1 жив всегда, хотя послать ему сигнал нельзя.
        for path in [&ended_dir, &numbered_dir, &folder(1), &other_dir] {
            fs::create_dir_all(path.join("файлы")).unwrap();
        }
        let own_dir = || unfinished_dir(&directory.join("1.0"), ".pepe-install").unwrap();
        let first_dir = own_dir();
        fs::create_dir(&first_dir).unwrap();
        assert!(!ended_dir.exists() && !numbered_dir.exists());
        assert!(folder(1).exists() && other_dir.exists());
        // Вторая подготовка того же каталога первой не мешает.
        assert_ne!(own_dir(), first_dir);
        assert!(first_dir.exists());
    }
}
