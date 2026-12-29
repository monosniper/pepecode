//! Копии текстов в каталоге состояния: несохранённые правки вкладок (аварийная копия) и прежнее
//! содержимое файлов, которые пишутся на месте (резервная копия). Первая строка файла копии -
//! исходный путь, вторая - время записи (наносекунды UTC), дальше идёт текст. У безымянного текста во
//! второй строке стоит ещё длина истории правок, а сама история лежит перед текстом. Файл заперт, пока жив
//! записавший его редактор: незапертую копию оставил сбой.

use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::{self, File, TryLockError},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use pepe_core::{EditHistory, FileEncoding, Snapshot};

use crate::files::disk::save;

/// Копия, найденная после сбоя.
#[derive(Clone, Debug, PartialEq)]
pub struct RescuedFile {
    pub path: PathBuf,
    pub text: String,
    /// История правок безымянного текста.
    pub history: Option<EditHistory>,
    /// Файл самой копии.
    pub copy: PathBuf,
}

/// Что нашлось в каталоге копий.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RescuedFiles {
    /// По путям исходных файлов; копии одного файла - от старых к новым.
    pub files: Vec<RescuedFile>,
    /// Файлы копий, которые не прочитались.
    pub unreadable: Vec<PathBuf>,
}

/// Слово второй строки копии, за которым стоит длина истории правок.
const HISTORY: &str = "history";

fn nanoseconds() -> u128 {
    let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH);

    since_epoch.unwrap_or_default().as_nanos()
}

/// Неповторимый конец имени файла копии: процесс, время и номер.
fn unique_suffix() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);

    format!("{:x}-{:x}-{number:x}", std::process::id(), nanoseconds())
}

/// Переводы строки в пути заменены нулевыми байтами: в путях их не бывает.
fn swap_bytes(path: &[u8], from: u8, to: u8) -> Vec<u8> {
    let swapped_path = path
        .iter()
        .map(|&byte| if byte == from { to } else { byte });

    swapped_path.collect()
}

/// Файл копии, запертый этим редактором.
#[derive(Debug)]
pub struct HeldCopy {
    path: PathBuf,
    locked_file: File,
}

impl Drop for HeldCopy {
    /// Замок снимается сразу: закрытый здесь файл ещё мог бы унаследовать запускаемый процесс.
    fn drop(&mut self) {
        let _ = self.locked_file.unlock();
    }
}

impl HeldCopy {
    /// Пишет в каталог `directory` копию файла `source`; её содержимое пишет `fill`. Кодировка
    /// `encoding` остаётся в копии, если известна. Каталог и файл доступны только владельцу.
    pub fn create(
        directory: &Path,
        source: &Path,
        encoding: Option<FileEncoding>,
        fill: impl Fn(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<Self> {
        let encoding = encoding.map(|encoding| encoding.name());

        Self::write(
            directory,
            (source, encoding.as_deref()),
            &unique_suffix(),
            fill,
        )
    }

    /// Как `create`, но с заданным концом имени: копия с тем же концом заменяется. `mark` стоит после
    /// времени записи.
    fn write(
        directory: &Path,
        (source, mark): (&Path, Option<&str>),
        suffix: &str,
        fill: impl Fn(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<Self> {
        let source = crate::platform::bytes(source.as_os_str());
        let hash = crate::infra::dirs::stable_hash(source);
        let path = directory.join(format!("{hash:016x}-{suffix}"));
        let write_file = || {
            crate::platform::ensure_private_dir(directory)?;

            save::replace_private(&path, |writer| {
                writer.write_all(&swap_bytes(source, b'\n', 0))?;
                write!(writer, "\n{}", nanoseconds())?;
                if let Some(mark) = mark {
                    write!(writer, " {mark}")?;
                }
                writeln!(writer)?;

                fill(writer)
            })
        };
        // Опустевший каталог мог удалить другой редактор (`remove_copy`) сразу после создания.
        let locked_file = match write_file() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => write_file()?,
            result => result?,
        };

        Ok(HeldCopy { path, locked_file })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Удаляет копию.
    pub fn remove(self) {
        remove_copy(&self.path);
    }
}

/// Аварийные копии одного окна: у каждого файла - одна, и у каждого окна - свои.
#[derive(Debug)]
pub struct WindowCopies {
    suffix: String,
    /// По пути исходного файла: номер скопированного текста и копия.
    held_copies: HashMap<PathBuf, (u64, HeldCopy)>,
}

impl Default for WindowCopies {
    fn default() -> Self {
        WindowCopies {
            suffix: unique_suffix(),
            held_copies: HashMap::new(),
        }
    }
}

impl WindowCopies {
    /// Пишет в каталог `directory` копию текста и его истории правок взамен прежней копии того же
    /// файла. Если прежняя новее, она остаётся: запоздавшая работа не затирает копию, сделанную при
    /// сбое.
    pub fn write(
        &mut self,
        directory: &Path,
        text: &Snapshot,
        history: Option<&EditHistory>,
    ) -> io::Result<()> {
        let source = text.path();
        let is_newer_held = (self.held_copies.get(source))
            .is_some_and(|(copied_revision, _)| *copied_revision > text.revision());
        if is_newer_held {
            return Ok(());
        }
        let history = history.map(EditHistory::to_text);
        let mark = (history.as_ref()).map(|history| format!("{HISTORY} {}", history.len()));
        let source_and_mark = (source, mark.as_deref());
        let copy = HeldCopy::write(directory, source_and_mark, &self.suffix, |writer| {
            writer.write_all(history.as_deref().unwrap_or_default().as_bytes())?;
            text.byte_chunks(0..text.len_bytes())
                .try_for_each(|chunk| writer.write_all(chunk.as_bytes()))
        })?;
        let copy_path = copy.path.clone();
        let previous = (self.held_copies).insert(source.to_owned(), (text.revision(), copy));
        if let Some((_, previous)) = previous.filter(|(_, copy)| copy.path != copy_path) {
            previous.remove();
        }

        Ok(())
    }

    /// Удаляет копию файла `source`, если она не новее текста `revision`.
    pub fn forget(&mut self, source: &Path, revision: u64) {
        let is_old = (self.held_copies.get(source))
            .is_some_and(|(copied_revision, _)| *copied_revision <= revision);
        if is_old && let Some((_, copy)) = self.held_copies.remove(source) {
            copy.remove();
        }
    }
}

/// Копия текста `text` файла `source`, которую оставил сбой.
#[cfg(feature = "tests")]
pub fn write_abandoned(directory: &Path, source: &Path, text: &str) -> io::Result<PathBuf> {
    let copy = HeldCopy::create(directory, source, None, |writer| {
        writer.write_all(text.as_bytes())
    })?;

    Ok(copy.path.clone())
}

/// Удаляет файл копии и опустевший каталог.
pub fn remove_copy(copy: &Path) {
    // Файл мог уже удалить другой редактор, а непустой каталог система не удалит.
    if let Err(error) = fs::remove_file(copy)
        && error.kind() != io::ErrorKind::NotFound
    {
        crate::log!("копия {} не удалена: {error}", copy.display());
    }
    if let Some(directory) = copy.parent() {
        let _ = fs::remove_dir(directory);
    }
}

/// Переводит содержимое копии в текст; второй параметр - её кодировка, если она записана в копии.
/// `None` - это не текст.
pub type DecodeFn = fn(&[u8], Option<FileEncoding>) -> Option<String>;

/// Копии каталога `directory`, оставшиеся после сбоя: запертые другим редактором пропускаются.
pub fn read(directory: &Path, decode: DecodeFn) -> RescuedFiles {
    read_where(directory, decode, |copy| {
        !matches!(copy.try_lock_shared(), Err(TryLockError::WouldBlock))
    })
}

/// Все копии каталога, в том числе запертые.
#[cfg(feature = "tests")]
pub fn read_all(directory: &Path, decode: DecodeFn) -> RescuedFiles {
    read_where(directory, decode, |_| true)
}

fn read_where(
    directory: &Path,
    decode: DecodeFn,
    is_wanted: impl Fn(&File) -> bool,
) -> RescuedFiles {
    let mut found_files: Vec<(RescuedFile, u128)> = Vec::new();
    let mut unreadable = Vec::new();
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        // Временный файл записи - копия, которую не дописали.
        if save::is_temporary(&entry.file_name()) {
            continue;
        }
        let copy = entry.path();
        let mut options = File::options();
        // Открытие канала ждало бы писателя.
        let open_result = crate::platform::non_blocking(options.read(true)).open(&copy);
        if open_result.is_ok_and(|file| !is_wanted(&file)) {
            continue;
        }
        match read_copy(&copy, decode) {
            Ok(rescued_file) => found_files.push(rescued_file),
            // Другой редактор удалил копию, пока её читали.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                crate::log!("копия {} не прочиталась: {error}", copy.display());
                unreadable.push(copy);
            }
        }
    }
    found_files.sort_by(|(left, left_time), (right, right_time)| {
        (&left.path, left_time, &left.copy).cmp(&(&right.path, right_time, &right.copy))
    });
    unreadable.sort();

    RescuedFiles {
        files: found_files.into_iter().map(|(file, _)| file).collect(),
        unreadable,
    }
}

/// Читает файл копии и время её записи.
fn read_copy(copy: &Path, decode: DecodeFn) -> io::Result<(RescuedFile, u128)> {
    // Предел размера файла здесь ни при чём: копия длиннее исходного файла.
    let content = crate::infra::util::read_regular(copy, u64::MAX)?;
    let parse = || {
        let mut parts = content.splitn(3, |&byte| byte == b'\n');
        let (path, time, text) = (parts.next()?, parts.next()?, parts.next()?);
        let time = std::str::from_utf8(time).ok()?;
        let (time, mark) = match time.split_once(' ') {
            Some((time, mark)) => (time, Some(mark)),
            None => (time, None),
        };
        let history_len = (mark.and_then(|mark| mark.strip_prefix(HISTORY)))
            .map(|len| len.trim().parse::<usize>().ok());
        let encoding = match mark.filter(|_| history_len.is_none()) {
            Some(name) => Some(FileEncoding::named(name)?),
            None => None,
        };
        let (record, text) = text.split_at_checked(history_len.unwrap_or(Some(0))?)?;
        let text = decode(text, encoding)?;
        // Без истории текст всё равно цел.
        let history = (history_len.and(std::str::from_utf8(record).ok()))
            .and_then(|record| EditHistory::parse(record, &text));
        let path = swap_bytes(path, 0, b'\n');
        let path: &OsStr = crate::platform::os_str(&path);

        Some((PathBuf::from(path), (text, history), time.parse().ok()?))
    };
    let (path, (text, history), time) = parse().ok_or(io::ErrorKind::InvalidData)?;
    let copy = copy.to_owned();

    let rescued_file = RescuedFile {
        path,
        text,
        history,
        copy,
    };

    Ok((rescued_file, time))
}

/// Текст аварийной копии: она всегда в UTF-8.
pub fn decode_utf8(bytes: &[u8], _: Option<FileEncoding>) -> Option<String> {
    std::str::from_utf8(bytes).map(str::to_owned).ok()
}

/// Текст резервной копии: она в кодировке своего файла.
pub fn decode_file(bytes: &[u8], encoding: Option<FileEncoding>) -> Option<String> {
    pepe_core::decode(bytes, encoding).map(|(text, _)| text)
}

#[cfg(test)]
mod tests {
    use pepe_core::{Buffer, Command, Editor};

    use super::*;
    use crate::{
        infra::util::TempDir,
        platform::{mode, set_mode},
    };

    fn snapshot(directory: &Path, text: &str) -> Snapshot {
        let path = directory.join("файл\nс переводом строки");
        fs::write(&path, text).unwrap();

        Buffer::open(&path).unwrap().snapshot()
    }

    /// По байтам короткого текста кодировку, выбранную вручную, не угадать.
    #[test]
    fn copy_is_read_in_the_encoding_of_its_file() {
        let directory = TempDir::new("rescue-encoding");
        let encoding = FileEncoding::named("IBM866").unwrap();
        let mut bytes = Vec::new();
        encoding.write(std::iter::once("Ёж"), &mut bytes).unwrap();
        assert_ne!(decode_file(&bytes, None).as_deref(), Some("Ёж"));
        let copy = HeldCopy::create(&directory, Path::new("/a.txt"), Some(encoding), |writer| {
            writer.write_all(&bytes)
        });
        drop(copy.unwrap());
        let rescued_files = read(&directory, decode_file);
        assert_eq!(
            (rescued_files.files.len(), rescued_files.unreadable.len()),
            (1, 0)
        );
        assert_eq!(rescued_files.files[0].text, "Ёж");
    }

    /// Работа со старым текстом дошла до записи после копии, которую сделал сбой.
    #[test]
    fn late_copy_does_not_replace_a_newer_one() {
        let directory = TempDir::new("rescue-late");
        let (old, new) = (snapshot(&directory, "раз"), snapshot(&directory, "два"));
        let mut copies = WindowCopies::default();
        copies.write(&directory.join("копии"), &new, None).unwrap();
        copies.write(&directory.join("копии"), &old, None).unwrap();
        let (_, copy) = copies.held_copies.values().next().unwrap();
        assert!(fs::read_to_string(&copy.path).unwrap().ends_with("два"));
    }

    #[test]
    fn pipe_among_the_copies_is_not_waited_for() {
        let directory = TempDir::new("rescue-pipe");
        let pipe = directory.join("канал");
        crate::platform::fifo(&pipe).unwrap();
        assert_eq!(read(&directory, decode_utf8).unreadable, [pipe]);
    }

    /// Каталог копий удалил другой редактор, пока копия писалась: запись повторяется один раз, а
    /// прочие ошибки не повторяются.
    #[test]
    fn copy_is_written_again_when_its_directory_is_gone() {
        let directory = TempDir::new("rescue-gone");
        let copies = directory.join("recovery");
        let source = Path::new("/a.txt");
        // Сколько первых записей застают каталог удалённым и чем кончается сама запись.
        let write_count = |removals: usize, result: fn() -> io::Result<()>| {
            let count = std::cell::Cell::new(0);
            let copy = HeldCopy::create(&copies, source, None, |writer| {
                count.set(count.get() + 1);
                if count.get() <= removals {
                    fs::remove_dir_all(&copies)?;
                }
                result()?;

                writer.write_all(b"text")
            });
            let text = copy.map(|copy| fs::read_to_string(copy.path()).unwrap());

            (count.get(), text.map_err(|error| error.kind()))
        };
        let (count, text) = write_count(1, || Ok(()));
        assert_eq!(count, 2);
        assert!(text.unwrap().ends_with("\ntext"));
        let not_found = Err(io::ErrorKind::NotFound);
        assert_eq!(write_count(2, || Ok(())), (2, not_found));
        let full = || Err(io::ErrorKind::StorageFull.into());
        assert_eq!(write_count(0, full), (1, Err(io::ErrorKind::StorageFull)));
    }

    #[test]
    fn copy_is_offered_only_after_its_window_is_gone() {
        let directory = TempDir::new("rescue-lock");
        let text = snapshot(&directory, "раз\nдва");
        let copies_directory = directory.join("recovery");
        let mut window = WindowCopies::default();
        window.write(&copies_directory, &text, None).unwrap();
        assert_eq!(
            read(&copies_directory, decode_utf8),
            RescuedFiles::default()
        );
        drop(window);
        let rescued_files = read(&copies_directory, decode_utf8);
        assert_eq!(rescued_files.files.len(), 1);
        assert_eq!(rescued_files.files[0].path, text.path());
        assert_eq!(rescued_files.files[0].text, "раз\nдва");
        remove_copy(&rescued_files.files[0].copy);
        assert!(!copies_directory.exists());
    }

    /// Испорченная история не мешает вернуть сам текст.
    #[test]
    fn history_is_read_with_the_text() {
        let directory = TempDir::new("rescue-history");
        let copies_directory = directory.join("recovery");
        let path = Path::new("/untitled/1");
        let mut editor = Editor::new(Buffer::empty(path));
        editor.apply(Command::Insert("раз\nдва".into()));
        let text = editor.buffer().snapshot();
        let mut window = WindowCopies::default();
        (window.write(&copies_directory, &text, Some(&editor.history()))).unwrap();
        let rescued_file = read_all(&copies_directory, decode_utf8).files.remove(0);
        assert_eq!(rescued_file.text, "раз\nдва");
        let mut restored = Editor::new(Buffer::empty(path));
        restored.apply(Command::Restore {
            text: rescued_file.text,
            history: rescued_file.history.unwrap(),
        });
        assert!(restored.apply(Command::Undo));
        assert_eq!(restored.buffer().snapshot().text(), "");
        let copy = fs::read_to_string(&rescued_file.copy).unwrap();
        fs::write(&rescued_file.copy, copy.replacen("u 0", "u 5", 1)).unwrap();
        let rescued_file = read_all(&copies_directory, decode_utf8).files.remove(0);
        assert_eq!(
            (&*rescued_file.text, rescued_file.history),
            ("раз\nдва", None)
        );
    }

    #[test]
    fn copy_newer_than_the_written_text_is_not_forgotten() {
        let directory = TempDir::new("rescue-forget");
        let text = snapshot(&directory, "раз");
        let copies_directory = directory.join("recovery");
        let mut window = WindowCopies::default();
        window.write(&copies_directory, &text, None).unwrap();
        window.forget(text.path(), text.revision() - 1);
        assert_eq!(read_all(&copies_directory, decode_utf8).files.len(), 1);
        window.forget(text.path(), text.revision());
        assert_eq!(read_all(&copies_directory, decode_utf8).files.len(), 0);
    }

    #[test]
    fn copies_are_closed_from_other_users() {
        let directory = TempDir::new("rescue-private");
        let text = snapshot(&directory, "раз");
        let copies_directory = directory.join("recovery");
        fs::create_dir(&copies_directory).unwrap();
        set_mode(&copies_directory, 0o755).unwrap();
        set_mode(text.path(), 0o644).unwrap();
        let mut window = WindowCopies::default();
        window.write(&copies_directory, &text, None).unwrap();
        let copy = read_all(&copies_directory, decode_utf8)
            .files
            .remove(0)
            .copy;
        assert_eq!(mode(&copies_directory).unwrap() & 0o777, 0o700);
        assert_eq!(mode(&copy).unwrap() & 0o777, 0o600);
        set_mode(&copy, 0o644).unwrap();
        window.write(&copies_directory, &text, None).unwrap();
        assert_eq!(mode(&copy).unwrap() & 0o777, 0o600);
    }

    #[test]
    fn unfinished_and_broken_copies_are_not_offered() {
        let directory = TempDir::new("rescue-broken");
        fs::write(directory.join(".копия.1.2.pepe-save"), "/a\n1\nполовина").unwrap();
        fs::write(directory.join("бита"), "/a\n").unwrap();
        fs::write(directory.join("не текст"), b"/b\n1\n\xff\xfe\xff").unwrap();
        let rescued_files = read(&directory, decode_utf8);
        assert_eq!(rescued_files.files, []);
        assert_eq!(
            rescued_files.unreadable,
            [directory.join("бита"), directory.join("не текст")]
        );
    }

    #[test]
    fn copies_of_one_file_go_from_old_to_new() {
        let directory = TempDir::new("rescue-order");
        for (name, time, text) in [
            ("1", 30, "новая"),
            ("2", 9, "старая"),
            ("3", 9, "ровесница"),
        ] {
            fs::write(directory.join(name), format!("/a\n{time}\n{text}")).unwrap();
        }
        let texts: Vec<String> = (read(&directory, decode_utf8).files.into_iter())
            .map(|file| file.text)
            .collect();
        assert_eq!(texts, ["старая", "ровесница", "новая"]);
    }

    /// Аварийная копия в UTF-8 бывает больше предела открываемого файла.
    #[test]
    fn copy_over_the_file_size_limit_is_read() {
        let directory = TempDir::new("rescue-large");
        let copy = directory.join("1");
        fs::write(&copy, "/a\n1\n").unwrap();
        let file = File::options().append(true).open(&copy).unwrap();
        file.set_len(pepe_core::MAX_FILE_SIZE + 100).unwrap();
        let rescued_files = read(&directory, |bytes, _| Some(bytes.len().to_string()));
        let text_length = pepe_core::MAX_FILE_SIZE + 100 - "/a\n1\n".len() as u64;
        assert_eq!(rescued_files.files[0].text, text_length.to_string());
    }
}
