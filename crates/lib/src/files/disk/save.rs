//! Запись файлов на диск через временный файл рядом с исходным, отметка файла для обнаружения чужих
//! изменений, запись значений в файл настроек.

use std::{
    collections::BTreeSet,
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::SystemTime,
};

use pepe_core::{FileEncoding, Snapshot, visible_path};

use crate::{
    config::settings::{self, SettingsScope, SettingsWrite},
    infra::failure::Failure,
    session::rescue_files::HeldCopy,
    text::{Phrase, UiText, shown},
};

/// Отметка файла на диске. По ней видно, что файл изменила другая программа.
#[derive(Clone, Copy, Debug)]
pub struct FileStamp {
    pub modified: Option<SystemTime>,
    pub len: u64,
    /// Диск и номер файла на нём, если файловая система хранит номера: файл, заменённый в пределах
    /// точности её часов, виден по номеру.
    number: Option<(u64, u64)>,
}

impl FileStamp {
    fn of(metadata: &fs::Metadata, number: Option<(u64, u64)>) -> Self {
        Self {
            modified: metadata.modified().ok(),
            len: metadata.len(),
            number,
        }
    }
}

impl PartialEq for FileStamp {
    /// Номера сравниваются только на одном диске: на другой диск файл переезжает с прежними временем
    /// и размером, но с новым номером.
    fn eq(&self, other: &Self) -> bool {
        let is_replaced = (self.number.zip(other.number))
            .is_some_and(|(one, other)| one.0 == other.0 && one.1 != other.1);

        (self.modified, self.len) == (other.modified, other.len) && !is_replaced
    }
}

/// Отметка файла `path` на диске; `None` - файла нет. Ошибка - узнать о нём нельзя.
pub fn stamp(path: &Path) -> io::Result<Option<FileStamp>> {
    let metadata = match fs::metadata(path) {
        Err(error) if is_not_found(&error) => return Ok(None),
        result => result?,
    };
    // Файл, который нельзя открыть, отмечается без номера; канал открытие не остановит.
    let number = (metadata.is_file())
        .then(|| crate::platform::non_blocking(File::options().read(true)).open(path))
        .and_then(|file| crate::platform::file_number(&file.ok()?));

    Ok(Some(FileStamp::of(&metadata, number)))
}

/// Значит ли ошибка `error`, что файла нет.
pub fn is_not_found(error: &io::Error) -> bool {
    use io::ErrorKind::{NotADirectory, NotFound};

    matches!(error.kind(), NotFound | NotADirectory)
}

/// Каталог `directory`, который заперт, пока открыт. Если его нет, он создаётся.
fn locked_directory(directory: &Path) -> io::Result<File> {
    fs::create_dir_all(directory)?;
    let directory = File::open(directory)?;
    directory.lock()?;

    Ok(directory)
}

/// Записывает значения `write` в файл настроек и возвращает его новый текст. Файл настроек проекта
/// появляется только вместе с первым значением.
pub fn write_settings(write: &SettingsWrite, backups: Option<&Path>) -> Result<String, Failure> {
    let path = &*write.file;
    let is_empty_project = write.scope == SettingsScope::Project && !write.has_values();
    if is_empty_project && !path.exists() {
        return Ok(String::new());
    }
    // Между чтением и записью файл не меняет другое окно.
    let _lock = path.parent().and_then(|directory| {
        locked_directory(directory)
            .inspect_err(|error| log!("{}: запись без блокировки: {error}", directory.display()))
            .ok()
    });
    let text = match settings::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Ok(write.new_file_template().to_owned())
        }
        result => result,
    };
    let result = text.and_then(|text| {
        let text = write.applied_to(text);
        path.parent().map_or(Ok(()), fs::create_dir_all)?;
        replace(path, backups, |writer| writer.write_all(text.as_bytes()))?;

        Ok(text)
    });

    result.map_err(|error| Failure::from(error).of(UiText::SettingsNotWritten))
}

/// Номер записи в имени временного файла.
static SERIAL: AtomicU64 = AtomicU64::new(0);

/// Конец имени временного файла записи.
const TEMPORARY: &str = ".pepe-save";

/// Принадлежит ли имя `name` временному файлу записи: такой файл живёт до переименования поверх
/// исходного.
pub fn is_temporary(name: &OsStr) -> bool {
    writer_of(name).is_some()
}

/// Номер процесса, который пишет временный файл `name`; `None` - имя не из `temporary_path`.
fn writer_of(name: &OsStr) -> Option<u32> {
    let name = (name.as_encoded_bytes().strip_prefix(b"."))?.strip_suffix(TEMPORARY.as_bytes())?;
    let mut parts = name.rsplitn(3, |&byte| byte == b'.');
    let mut number = || std::str::from_utf8(parts.next()?).ok()?.parse::<u64>().ok();
    let (_serial, process) = (number()?, number()?);
    parts.next()?;

    process.try_into().ok()
}

/// Почему файл не записан.
#[derive(Debug)]
pub enum WriteError {
    ReadOnly,
    /// Файл сменился с тех пор, как его прочитали.
    Changed,
    Io(io::Error),
}

impl From<io::Error> for WriteError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<WriteError> for io::Error {
    fn from(error: WriteError) -> Self {
        match error {
            WriteError::ReadOnly => io::Error::new(
                io::ErrorKind::PermissionDenied,
                Failure::from(UiText::ReadOnlyFile),
            ),
            WriteError::Changed => io::Error::other(Failure::from(UiText::ChangedMeanwhile)),
            WriteError::Io(error) => error,
        }
    }
}

/// Пишет снимок во временный файл рядом с исходным и переименовывает его поверх исходного: при сбое
/// посреди записи исходный файл остаётся целым. Файл только для чтения заменяется лишь с
/// `overwrite_read_only`; права, владелец и расширенные атрибуты сохраняются. Файл с жёсткими
/// ссылками, файл, чьи атрибуты новому не передать, и файл в каталоге, закрытом для записи,
/// переписываются на месте: на это время их прежнее содержимое лежит в каталоге `backups`. Если к
/// самой замене отметка файла уже не `expected`, он остаётся как есть. Возвращает отметку
/// записанного файла.
pub fn write(
    snapshot: &Snapshot,
    overwrite_read_only: bool,
    expected: Option<Option<FileStamp>>,
    backups: Option<&Path>,
) -> Result<FileStamp, WriteError> {
    let options = ReplaceOptions {
        overwrite_read_only,
        is_public: true,
        backups,
        encoding: Some(snapshot.encoding()),
        expected,
    };

    replace_numbered(snapshot.path(), next_serial(), options, |writer| {
        snapshot.write_to(writer)
    })
}

/// Заменяет файл `path` текстом, который пишет `fill`, - так же, как `write`. Файл только для чтения
/// не заменяется, а новый доступен только владельцу.
pub fn replace(
    path: &Path,
    backups: Option<&Path>,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    let options = ReplaceOptions {
        overwrite_read_only: false,
        is_public: false,
        backups,
        encoding: None,
        expected: None,
    };
    replace_numbered(path, next_serial(), options, fill)?;

    Ok(())
}

/// То же, что `replace`, но если отметка файла к самой замене уже не `stamp`, он остаётся как есть.
pub fn replace_unchanged(
    path: &Path,
    stamp: Option<FileStamp>,
    backups: Option<&Path>,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> Result<(), WriteError> {
    let options = ReplaceOptions {
        overwrite_read_only: false,
        is_public: false,
        backups,
        encoding: None,
        expected: Some(stamp),
    };

    replace_numbered(path, next_serial(), options, fill).map(drop)
}

/// Заменяет файл `path` новым, доступным только владельцу, какие бы права ни были у прежнего.
/// Возвращает новый файл: он заперт, пока открыт.
pub fn replace_private(
    path: &Path,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<File> {
    let temporary = temporary_path(path, next_serial())?;
    let file = create_temporary(&temporary, false)?;
    let result = (|| {
        file.try_lock()?;
        write_text(&file, fill)?;
        file.sync_all()?;

        move_over(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }

    result.map(|()| file)
}

#[derive(Clone, Copy)]
struct ReplaceOptions<'a> {
    overwrite_read_only: bool,
    /// Новый файл получает обычные права, а не только для владельца.
    is_public: bool,
    /// Куда класть прежнее содержимое файла, пока он переписывается на месте.
    backups: Option<&'a Path>,
    /// Кодировка текста, если она известна: по байтам её угадывают не всегда.
    encoding: Option<FileEncoding>,
    /// Отметка, с которой файл прочитан: `Some(None)` - его не было. `None` - не сверяется.
    expected: Option<Option<FileStamp>>,
}

/// У каждой записи своё имя временного файла, поэтому одновременные записи одного файла друг другу
/// не мешают.
fn next_serial() -> u64 {
    SERIAL.fetch_add(1, Ordering::Relaxed)
}

/// Длиннее имя файла не бывает: предел почти всех файловых систем, в байтах.
pub(crate) const MAX_NAME_LEN: usize = 255;

/// Имя временного файла для записи `target`: рядом с ним. От длинного имени остаётся начало, чтобы
/// вместе с добавкой оно не вышло за `MAX_NAME_LEN`.
fn temporary_path(target: &Path, serial: u64) -> io::Result<PathBuf> {
    let own_name = target.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let suffix = format!(".{}.{serial}{TEMPORARY}", std::process::id());
    let mut name = OsString::from(".");
    let max_len = MAX_NAME_LEN - name.len() - suffix.len();
    match own_name.len() <= max_len {
        true => name.push(own_name),
        false => {
            let own_name = own_name.to_string_lossy();
            name.push(&own_name[..own_name.floor_char_boundary(max_len)]);
        }
    }
    name.push(suffix);

    Ok(target.with_file_name(name))
}

/// Удаляет из каталога `directory` временные файлы процессов, которые оборвались посреди записи.
/// Каталог просматривается раз за запуск.
fn remove_abandoned(directory: &Path) {
    static CHECKED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    let mut checked_directories = CHECKED.lock().unwrap_or_else(PoisonError::into_inner);
    if !checked_directories.insert(directory.to_owned()) {
        return;
    }
    drop(checked_directories);
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        let is_abandoned = |process| !crate::platform::is_process_alive(process);
        if writer_of(&entry.file_name()).is_some_and(is_abandoned) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Создаёт временный файл: с обычными правами, если `is_public`, иначе только для владельца. Чужой
/// файл с таким именем не затирается.
fn create_temporary(temporary: &Path, is_public: bool) -> io::Result<File> {
    if let Some(directory) = temporary.parent() {
        remove_abandoned(directory);
    }
    let result = match is_public {
        true => File::create_new(temporary),
        false => crate::infra::util::create_private(temporary),
    };

    result.map_err(|error| in_file(temporary, &error))
}

/// Ошибка с именем файла `path`, в котором она случилась.
fn in_file(path: &Path, error: &io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

fn write_text(file: &File, fill: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> io::Result<()> {
    let mut writer = BufWriter::new(file);
    fill(&mut writer)?;

    writer.flush()
}

/// Переименовывает записанный файл `temporary` поверх `target`.
fn move_over(temporary: &Path, target: &Path) -> io::Result<()> {
    fs::rename(temporary, target)?;
    // Каталог сбрасывается на диск, чтобы сохранилось новое имя файла. Не всякая файловая система
    // это умеет, но файл уже заменён, поэтому ошибка только пишется в журнал.
    if let Some(directory) = target.parent()
        && let Err(error) = File::open(directory).and_then(|directory| directory.sync_all())
    {
        log!(
            "каталог {} не сброшен на диск: {error}",
            directory.display()
        );
    }

    Ok(())
}

/// Сколько ссылок подряд можно пройти на пути к файлу; столько же допускает Linux.
const MAX_LINKS: usize = 40;

/// Файл, в который нужно писать по пути `path`. Символические ссылки раскрываются, чтобы запись не
/// подменила саму ссылку. Если цепочка ссылок ведёт к несуществующему файлу, создаётся он.
fn link_target(path: &Path) -> io::Result<PathBuf> {
    let mut path = path.to_owned();
    for _ in 0..MAX_LINKS {
        if let Ok(real_path) = fs::canonicalize(&path) {
            return Ok(real_path);
        }
        match fs::read_link(&path) {
            Ok(target) => path = path.parent().unwrap_or(Path::new("")).join(target),
            Err(_) => return Ok(path),
        }
    }

    fs::canonicalize(&path)
}

/// Что пропадёт, если заменить файл переименованием.
enum Loss {
    HardLink,
    Attributes(io::Error),
}

/// Передаёт файлу `file`, который заменит `target` с метаданными `metadata`, его владельца, права и
/// атрибуты. Ошибка - что при замене пропадёт.
fn keep_attributes(target: &Path, metadata: &fs::Metadata, file: &File) -> Result<(), Loss> {
    if crate::platform::has_other_names(metadata) {
        return Err(Loss::HardLink);
    }

    crate::platform::copy_attributes(target, metadata, file).map_err(Loss::Attributes)
}

/// Заменяет файл `path`; `serial` - номер записи в имени временного файла.
fn replace_numbered(
    path: &Path,
    serial: u64,
    options: ReplaceOptions,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> Result<FileStamp, WriteError> {
    let target = link_target(path)?;
    if !options.overwrite_read_only && crate::platform::is_read_only(&target) {
        return Err(WriteError::ReadOnly);
    }
    let metadata = fs::metadata(&target).ok();
    let open_target = || {
        let metadata = metadata.as_ref()?;

        crate::platform::open_in_place(&target, metadata, options.overwrite_read_only).ok()
    };
    let mut temporary = temporary_path(&target, serial)?;
    let is_public = options.is_public && metadata.is_none();
    // Файл, который остаётся только переписать на месте: в его каталоге временного не создать.
    let mut target_file = None;
    let file = match create_temporary(&temporary, is_public) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            let Some((opened_file, backups)) = open_target().zip(options.backups) else {
                return Err(error.into());
            };
            target_file = Some(opened_file);
            crate::platform::ensure_private_dir(backups)?;
            temporary = temporary_path(&backups.join(crate::infra::util::name(&target)), serial)?;

            create_temporary(&temporary, false)
        }
        result => result,
    }?;
    let mut keeps_temporary = false;
    let result: Result<FileStamp, WriteError> = (|| {
        write_text(&file, fill)?;
        if target_file.is_none()
            && let Some(metadata) = &metadata
            && let Err(loss) = keep_attributes(&target, metadata, &file)
        {
            target_file = open_target();
            if target_file.is_none() {
                // Сам файл не открыть, но каталог может разрешать замену.
                let name = target.display();
                match loss {
                    Loss::HardLink => log!("{name}: жёсткая ссылка разрывается заменой"),
                    Loss::Attributes(error) => {
                        log!("{name}: владелец или атрибуты не сохранены: {error}");
                    }
                }
                file.set_permissions(metadata.permissions())?;
            }
        }
        file.sync_all()?;
        // Сверка стоит вплотную к замене: запись другой программы между ними не затирается.
        if let Some(expected) = options.expected
            && stamp(path)? != expected
        {
            return Err(WriteError::Changed);
        }
        if let Some(target_file) = &target_file {
            let result = rewrite(target_file, &target, &temporary, options);
            keeps_temporary = matches!(result, Err(RewriteError::Spoiled(_)));
            result.map_err(io::Error::from)?;
            let _ = fs::remove_file(&temporary);
            let number = crate::platform::file_number(target_file);

            return Ok(FileStamp::of(&target_file.metadata()?, number));
        }
        let stamp = FileStamp::of(&file.metadata()?, crate::platform::file_number(&file));
        move_over(&temporary, &target)?;

        Ok(stamp)
    })();
    if result.is_err() && !keeps_temporary {
        let _ = fs::remove_file(&temporary);
    }

    result
}

/// Почему файл не переписан на месте.
#[derive(Debug)]
enum RewriteError {
    /// В файле прежнее содержимое.
    Restored(io::Error),
    /// Прежнее содержимое не вернулось: оно в резервной копии, а новое - во временном файле. Их пути
    /// - в тексте ошибки.
    Spoiled(io::Error),
}

impl From<RewriteError> for io::Error {
    fn from(error: RewriteError) -> Self {
        match error {
            RewriteError::Restored(error) | RewriteError::Spoiled(error) => error,
        }
    }
}

/// Открытый файл, содержимое которого заменяется целиком.
trait OpenedFile {
    fn content(&mut self) -> io::Result<Vec<u8>>;
    fn set_content(&mut self, content: &[u8]) -> io::Result<()>;
}

impl OpenedFile for &File {
    fn content(&mut self) -> io::Result<Vec<u8>> {
        let mut content = Vec::new();
        self.read_to_end(&mut content)?;

        Ok(content)
    }

    fn set_content(&mut self, content: &[u8]) -> io::Result<()> {
        self.seek(SeekFrom::Start(0))?;
        self.write_all(content)?;
        self.set_len(content.len() as u64)?;

        self.sync_all()
    }
}

/// Переписывает файл `target`, открытый как `file`, содержимым файла `temporary`. Пока идёт запись,
/// прежнее содержимое лежит в каталоге `options.backups`; при ошибке оно возвращается в файл.
fn rewrite(
    mut file: impl OpenedFile,
    target: &Path,
    temporary: &Path,
    options: ReplaceOptions,
) -> Result<(), RewriteError> {
    let mut prepare = || {
        let (old_content, new_content) = (file.content()?, fs::read(temporary)?);
        let backups = (options.backups).ok_or(io::Error::other(Failure::from(UiText::NoHome)))?;
        // Прежнее содержимое бывает и в другой кодировке, если её только что сменили: UTF-8 видно
        // по самим байтам.
        let is_utf8 = !old_content.contains(&0) && std::str::from_utf8(&old_content).is_ok();
        let encoding = options.encoding.filter(|_| !is_utf8);
        let backup = HeldCopy::create(backups, target, encoding, |writer| {
            writer.write_all(&old_content)
        })
        .map_err(|error| in_file(backups, &error))?;

        Ok((old_content, new_content, backup))
    };
    let (old_content, new_content, backup) = prepare().map_err(RewriteError::Restored)?;
    let Err(error) = file.set_content(&new_content) else {
        backup.remove();

        return Ok(());
    };
    if let Err(restore_error) = file.set_content(&old_content) {
        log!(
            "прежнее содержимое {} не возвращено: {restore_error}",
            target.display()
        );
        // Имя временного файла сделало бы его брошенным, когда процесс кончится.
        let kept_text = temporary.with_extension("pepe-new");
        let new_text = match fs::rename(temporary, &kept_text) {
            Ok(()) => &kept_text,
            Err(_) => temporary,
        };
        let text = Phrase::FileSpoiled {
            old_text: shown(visible_path(backup.path())),
            new_text: shown(visible_path(new_text)),
        };

        return Err(RewriteError::Spoiled(io::Error::other(Failure::new(
            text, error,
        ))));
    }
    backup.remove();

    Err(RewriteError::Restored(error))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use pepe_core::{Buffer, Command, Editor};

    use super::*;
    use crate::config::settings::RulesChange;
    use crate::lang::file_languages::FileRule;
    use crate::session::rescue_files;
    use crate::text::t;

    const OPTIONS: ReplaceOptions = ReplaceOptions {
        overwrite_read_only: false,
        is_public: false,
        backups: None,
        encoding: None,
        expected: None,
    };

    /// Файл сменился, пока писался временный: он остаётся как есть.
    #[test]
    fn file_changed_while_the_new_text_is_written_is_kept() {
        let directory = crate::infra::util::TempDir::new("save-changed");
        let path = directory.join("a");
        fs::write(&path, "раз").unwrap();
        let stamp = stamp(&path).unwrap();
        let result = replace_unchanged(&path, stamp, None, |writer| {
            fs::write(&path, "чужое")?;

            writer.write_all(b"new")
        });
        assert!(matches!(result, Err(WriteError::Changed)), "{result:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "чужое");
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        let new_stamp = super::stamp(&path).unwrap();
        replace_unchanged(&path, new_stamp, None, |writer| writer.write_all(b"new")).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    }

    fn options(backups: &Path) -> ReplaceOptions<'_> {
        ReplaceOptions {
            backups: Some(backups),
            ..OPTIONS
        }
    }

    /// Снимок файла `path` с добавленным в начало восклицательным знаком.
    fn edited(path: &Path) -> Snapshot {
        let mut editor = Editor::new(Buffer::open(path).unwrap());
        editor.apply(Command::Type("!".into()));

        editor.take_snapshot()
    }

    fn names(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();

        names
    }

    #[test]
    fn file_replaced_at_the_same_time_and_size_has_another_stamp() {
        let dir = crate::infra::util::TempDir::new("stamp-replaced");
        let (path, other) = (dir.join("a"), dir.join("b"));
        for path in [&path, &other] {
            fs::write(path, "раз").unwrap();
        }
        let old_stamp = stamp(&path).unwrap().unwrap();
        let file = File::options().write(true).open(&other).unwrap();
        file.set_modified(old_stamp.modified.unwrap()).unwrap();
        fs::rename(&other, &path).unwrap();
        let new_stamp = stamp(&path).unwrap().unwrap();
        assert_eq!(new_stamp != old_stamp, old_stamp.number.is_some());
        // Файл, переехавший на другой диск, остаётся собой.
        let moved_stamp = FileStamp {
            number: old_stamp
                .number
                .map(|(disk, number)| (disk + 1, number + 1)),
            ..old_stamp
        };
        assert_eq!(moved_stamp, old_stamp);
    }

    #[test]
    fn missing_file_is_told_from_an_unknown_one() {
        let dir = crate::infra::util::TempDir::new("stamp-missing");
        fs::write(dir.join("a"), "").unwrap();
        assert_eq!(stamp(&dir.join("нет")).unwrap(), None);
        assert_eq!(stamp(&dir.join("a/нет")).unwrap(), None);
        assert!(stamp(&dir.join("x".repeat(300))).is_err());
    }

    #[test]
    fn settings_are_written_over_the_template() {
        let dir = crate::infra::util::TempDir::new("tune");
        let path = dir.join("settings.conf");
        let values = [
            ("theme".to_owned(), Some("forest".to_owned())),
            ("key.edit.duplicate".to_owned(), Some("Alt+D".to_owned())),
        ];
        let new_text =
            write_settings(&SettingsWrite::values(path.clone(), values.into()), None).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), new_text);
        let (settings, problems) = settings::parse(&new_text);
        assert_eq!(
            (settings.theme_name.as_str(), problems),
            ("forest", Vec::new())
        );
        assert!(
            settings
                .keymap
                .is_changed(pepe_ui::keys::KeyAction::EditDuplicate)
        );
        let reset_values = [("key.edit.duplicate".to_owned(), None)];
        let new_text = write_settings(
            &SettingsWrite::values(path.clone(), reset_values.into()),
            None,
        )
        .unwrap();
        assert!(!new_text.contains("key.edit.duplicate ="));
        assert_eq!(settings::parse(&new_text).0.theme_name, "forest");
    }

    #[test]
    fn project_settings_file_appears_with_the_first_value() {
        let dir = crate::infra::util::TempDir::new("project-settings");
        let write = |old: &[&str], new: &[&str]| {
            let [old, new] = [old, new].map(|it| it.iter().map(|it| FileRule::parse(it)).collect());

            SettingsWrite {
                file: settings::project_file(&dir),
                scope: SettingsScope::Project,
                values: Vec::new(),
                rules: Some(RulesChange { old, new }),
            }
        };
        write_settings(&write(&[], &[]), None).unwrap();
        assert!(!dir.join(settings::PROJECT_DIRECTORY).exists());
        let text = write_settings(&write(&[], &["*.a -> php"]), None).unwrap();
        assert_eq!(settings::read(&settings::project_file(&dir)).unwrap(), text);
        let (project, problems) = settings::parse_project(&text);
        assert_eq!((project.file_rules.len(), problems), (1, Vec::new()));
        let text = write_settings(&write(&["*.a -> php"], &[]), None).unwrap();
        assert_eq!(settings::parse_project(&text).0, Default::default());
    }

    /// Пока окно правило добавляло и переставляло, другая программа дописала и убрала своё.
    #[test]
    fn rules_of_another_window_are_kept() {
        let dir = crate::infra::util::TempDir::new("rules-together");
        let path = dir.join("settings.conf");
        let rules = |names: &str| -> Vec<FileRule> {
            let rule = |name: char| FileRule::parse(&format!("*.{name} -> php"));

            names.chars().map(rule).collect()
        };
        let written = |current: &str, old: &str, new: &str| {
            let lines = current
                .chars()
                .map(|name| format!("file_language = *.{name}->php # {name}\n"));
            fs::write(&path, lines.collect::<String>()).unwrap();
            let (old, new) = (rules(old), rules(new));
            let write = SettingsWrite {
                rules: Some(RulesChange { old, new }),
                ..SettingsWrite::values(path.clone(), Vec::new())
            };
            let text = write_settings(&write, None).unwrap();
            let rules = settings::parse(&text).0.file_rules;

            rules
                .iter()
                .map(|rule| &rule.pattern[2..])
                .collect::<String>()
        };
        assert_eq!(written("ab", "ab", "bac"), "bac");
        assert_eq!(written("axb", "ab", "abc"), "axbc", "чужое на своём месте");
        assert_eq!(written("xab", "ab", "b"), "xb");
        assert_eq!(written("b", "ab", "abc"), "bc", "убранное не возвращается");
        assert_eq!(written("abc", "ab", "abc"), "abc", "одинаковое не двоится");
    }

    #[test]
    fn settings_written_at_the_same_time_are_all_kept() {
        let dir = crate::infra::util::TempDir::new("tune-together");
        let path = dir.join("settings.conf");
        std::thread::scope(|scope| {
            for number in 0..8 {
                let path = &path;
                scope.spawn(move || {
                    let values = [(format!("server.s{number}"), Some("x".to_owned()))];
                    write_settings(&SettingsWrite::values(path.clone(), values.into()), None)
                        .unwrap();
                });
            }
        });
        let text = fs::read_to_string(&path).unwrap();
        for number in 0..8 {
            assert!(text.contains(&format!("server.s{number} = x")), "{text}");
        }
    }

    #[test]
    fn symlink_is_written_through_and_a_removed_file_is_recreated() {
        let directory = crate::infra::util::TempDir::new("save-link");
        let (target, link) = (directory.join("цель.txt"), directory.join("ссылка.txt"));
        fs::write(&target, "текст").unwrap();
        crate::platform::symlink(&target, &link).unwrap();
        write(&edited(&link), false, None, None).unwrap();
        let target_text = fs::read_to_string(&target).unwrap();
        let is_link = fs::symlink_metadata(&link).unwrap().is_symlink();
        let snapshot = edited(&target);
        fs::remove_file(&link).unwrap();
        fs::remove_file(&target).unwrap();
        write(&snapshot, false, None, None).unwrap();
        let recreated = fs::read_to_string(&target).unwrap();

        assert_eq!((target_text.as_str(), is_link), ("!текст", true));
        assert_eq!(recreated, "!!текст");
    }

    #[test]
    fn dangling_symlink_gets_its_target_written() {
        let directory = crate::infra::util::TempDir::new("save-dangling");
        let link = directory.join("ссылка.txt");
        crate::platform::symlink("цель.txt", &link).unwrap();
        replace(&link, None, |output| output.write_all("текст".as_bytes())).unwrap();
        let target_text = fs::read_to_string(directory.join("цель.txt")).unwrap();
        let is_link = fs::symlink_metadata(&link).unwrap().is_symlink();

        assert_eq!((target_text.as_str(), is_link), ("текст", true));
    }

    #[test]
    fn chain_of_dangling_symlinks_gets_its_last_target_written() {
        let directory = crate::infra::util::TempDir::new("save-chain");
        let link = |name: &str| directory.join(name);
        crate::platform::symlink("б", link("а")).unwrap();
        crate::platform::symlink("директория/../в", link("б")).unwrap();
        fs::create_dir(link("директория")).unwrap();
        replace(&link("а"), None, |output| {
            output.write_all("текст".as_bytes())
        })
        .unwrap();
        let is_link = |name| fs::symlink_metadata(link(name)).unwrap().is_symlink();
        assert_eq!(
            (is_link("а"), is_link("б"), is_link("в")),
            (true, true, false)
        );
        assert_eq!(fs::read_to_string(link("в")).unwrap(), "текст");
        // Ссылки, замкнутые в круг, не ведут к файлу и остаются ссылками.
        crate::platform::symlink("к", link("г")).unwrap();
        crate::platform::symlink("г", link("к")).unwrap();
        assert!(replace(&link("г"), None, |output| output.write_all(b"x")).is_err());
        assert_eq!((is_link("г"), is_link("к")), (true, true));
    }

    /// Запись прежнего процесса оборвалась: следующая запись в каталог убирает её временный файл.
    #[test]
    fn temporary_file_of_a_dead_process_is_removed() {
        let dir = crate::infra::util::TempDir::new("save-abandoned");
        let temporary = |process| dir.join(format!(".a.txt.{process}.7{TEMPORARY}"));
        let (abandoned, living) = (temporary(i32::MAX as u32), temporary(std::process::id()));
        let others = [living, dir.join(".pepe-save"), dir.join("свой.pepe-save")];
        for file in others.iter().chain([&abandoned]) {
            fs::write(file, "").unwrap();
        }
        let snapshot = Buffer::decoded(&dir.join("a.txt"), b"x", None).snapshot();
        write(&snapshot, false, None, None).unwrap();
        assert!(!abandoned.exists());
        assert!(others.iter().all(|file| file.exists()));
        // Свой файл пользователя с таким окончанием временным не считается.
        let is_temporary = others.map(|file| is_temporary(file.file_name().unwrap()));
        assert_eq!(is_temporary, [true, false, false]);
        let name = crate::platform::os_string(b".\xff.1.2.pepe-save".into());
        assert!(super::is_temporary(&name));
    }

    /// Имя вместе с добавкой временного файла не помещается в предел файловой системы.
    #[test]
    fn file_with_the_longest_name_is_saved() {
        let dir = crate::infra::util::TempDir::new("save-long-name");
        for name in ["ж".repeat(MAX_NAME_LEN / 2), "a".repeat(MAX_NAME_LEN)] {
            let path = dir.join(name);
            fs::write(&path, "1").unwrap();
            replace(&path, None, |file| file.write_all(b"2")).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), "2");
        }
        assert_eq!(names(&dir).len(), 2);
    }

    #[test]
    fn foreign_temporary_file_is_not_overwritten() {
        let directory = crate::infra::util::TempDir::new("save-foreign");
        let path = directory.join("файл.txt");
        let temporary = directory.join(format!(".файл.txt.{}.7.pepe-save", std::process::id()));
        fs::write(&path, "текст").unwrap();
        fs::write(&temporary, "чужое").unwrap();
        let result = replace_numbered(&path, 7, OPTIONS, |writer| writer.write_all(b"new"));
        let texts = (
            fs::read_to_string(&path).unwrap(),
            fs::read_to_string(&temporary).unwrap(),
        );

        assert_eq!(
            result.map_err(|error| io::Error::from(error).kind()),
            Err(io::ErrorKind::AlreadyExists)
        );
        assert!(is_temporary(temporary.file_name().unwrap()));
        assert_eq!(texts, ("текст".to_owned(), "чужое".to_owned()));
    }

    #[test]
    fn writes_of_one_file_do_not_share_a_temporary_file() {
        let directory = crate::infra::util::TempDir::new("save-shared");
        let path = directory.join("файл.txt");
        fs::write(&path, "текст").unwrap();
        let writers: Vec<_> = (0..4)
            .map(|_| {
                let path = path.clone();
                crate::infra::panics::spawn("тест записи", move || {
                    for _ in 0..20 {
                        replace(&path, None, |writer| writer.write_all(b"new")).unwrap();
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        let text = fs::read_to_string(&path).unwrap();
        let file_count = fs::read_dir(&directory).unwrap().count();

        assert!(!is_temporary(path.file_name().unwrap()));
        assert_eq!(text, "new");
        assert_eq!(file_count, 1);
    }

    #[test]
    fn read_only_file_is_replaced_only_when_asked_and_keeps_its_mode() {
        let directory = crate::infra::util::TempDir::new("save-read-only");
        let path = directory.join("файл.txt");
        let link = directory.join("ссылка.txt");
        fs::write(&path, "текст").unwrap();
        crate::platform::symlink(&path, &link).unwrap();
        let snapshot = edited(&link);
        crate::platform::set_mode(&path, 0o400).unwrap();
        assert!(matches!(
            write(&snapshot, false, None, None),
            Err(WriteError::ReadOnly)
        ));
        let error = replace(&link, None, |writer| writer.write_all(b"new")).unwrap_err();
        assert_eq!(error.to_string(), t(UiText::ReadOnlyFile));
        assert_eq!(fs::read_to_string(&path).unwrap(), "текст");
        write(&snapshot, true, None, None).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "!текст");
        assert_eq!(crate::platform::mode(&path).unwrap() & 0o777, 0o400);
        assert_eq!(names(&directory), ["ссылка.txt", "файл.txt"]);
    }

    #[test]
    fn hard_links_stay_together() {
        let directory = crate::infra::util::TempDir::new("save-hard-link");
        let backups = crate::infra::util::TempDir::new("save-hard-link-backups");
        let (path, hard_link) = (directory.join("а.txt"), directory.join("б.txt"));
        fs::write(&path, "длинный прежний текст").unwrap();
        fs::hard_link(&path, &hard_link).unwrap();
        crate::platform::set_mode(&path, 0o400).unwrap();
        let snapshot = edited(&path);
        assert!(matches!(
            write(&snapshot, false, None, None),
            Err(WriteError::ReadOnly)
        ));
        let refusal = write(&snapshot, true, None, None);
        let Err(WriteError::Io(refusal)) = refusal else {
            panic!("копии негде лежать: {refusal:?}");
        };
        assert_eq!(refusal.to_string(), t(UiText::NoHome));
        assert_eq!(
            fs::read_to_string(&hard_link).unwrap(),
            "длинный прежний текст"
        );
        let new_stamp = write(&snapshot, true, None, Some(&backups)).unwrap();
        assert_eq!(
            fs::read_to_string(&hard_link).unwrap(),
            "!длинный прежний текст"
        );
        assert_eq!(stamp(&path).unwrap(), Some(new_stamp));
        assert_eq!(crate::platform::mode(&hard_link).unwrap() & 0o777, 0o400);
        crate::platform::set_mode(&path, 0o600).unwrap();
        replace(&path, Some(&backups), |writer| writer.write_all(b"new")).unwrap();
        assert_eq!(fs::read_to_string(&hard_link).unwrap(), "new");
        assert_eq!(names(&directory), ["а.txt", "б.txt"]);
        assert!(!backups.exists(), "опустевший каталог копий удалён");
    }

    /// Запись оборвалась на середине текста: прежний файл цел, временного не осталось, а вид ошибки
    /// виден. Так и для нового файла, и для жёсткой ссылки, которая переписывается на месте.
    #[test]
    fn interrupted_write_leaves_the_old_file_and_no_temporary_one() {
        let directory = crate::infra::util::TempDir::new("save-interrupted");
        let backups = directory.join("копии");
        let [plain, linked, hard_link, missing_file] =
            ["файл.txt", "ссылка.txt", "двойник.txt", "нет.txt"].map(|name| directory.join(name));
        fs::write(&plain, "прежний").unwrap();
        fs::write(&linked, "прежний").unwrap();
        fs::hard_link(&linked, &hard_link).unwrap();
        for path in [&plain, &linked, &missing_file] {
            for kind in [io::ErrorKind::StorageFull, io::ErrorKind::Other] {
                // Начало текста уже ушло из буфера в файл.
                let error = replace(path, Some(&backups), |writer| {
                    writer.write_all(&[b'x'; 64 << 10])?;

                    Err(kind.into())
                });
                assert_eq!(error.map_err(|error| error.kind()), Err(kind));
            }
        }
        for path in [&plain, &linked, &hard_link] {
            assert_eq!(fs::read_to_string(path).unwrap(), "прежний");
        }
        assert_eq!(names(&directory), ["двойник.txt", "ссылка.txt", "файл.txt"]);
    }

    /// Предел размера файла изображает полный диск.
    #[test]
    fn full_disk_leaves_the_old_file_and_no_temporary_one() {
        let name = "files::disk::save::tests::full_disk_leaves_the_old_file_and_no_temporary_one";
        if !crate::infra::util::is_rerun("trap '' XFSZ; ulimit -f 16; exec", name) {
            return;
        }
        let directory = crate::infra::util::TempDir::new("save-full");
        let path = directory.join("файл.txt");
        fs::write(&path, "прежний").unwrap();
        let result = replace(&path, None, |writer| writer.write_all(&[b'x'; 64 << 10]));
        let refusal = result.map_err(|error| error.kind());
        assert_eq!(refusal, Err(io::ErrorKind::FileTooLarge));
        assert_eq!(fs::read_to_string(&path).unwrap(), "прежний");
        assert_eq!(names(&directory), ["файл.txt"]);
    }

    /// Предел размера файла изображает полный диск.
    #[test]
    fn text_that_does_not_fit_in_place_leaves_the_old_one() {
        let name = "files::disk::save::tests::text_that_does_not_fit_in_place_leaves_the_old_one";
        if !crate::infra::util::is_rerun("trap '' XFSZ; ulimit -f 16; exec", name) {
            return;
        }
        let directory = crate::infra::util::TempDir::new("save-in-place-full");
        let (path, backups) = (directory.join("файл.txt"), directory.join("копии"));
        fs::write(&path, "текст").unwrap();
        let file = (File::options().read(true).write(true).open(&path)).unwrap();
        // Исполняемый файл теста больше предела.
        let new_text = std::env::current_exe().unwrap();
        let result = rewrite(&file, &path, &new_text, options(&backups));
        assert!(
            matches!(result, Err(RewriteError::Restored(_))),
            "{result:?}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "текст");
        assert!(!backups.exists());
    }

    /// Файл, в который больше ничего не записать.
    struct BrokenFile;

    impl OpenedFile for BrokenFile {
        fn content(&mut self) -> io::Result<Vec<u8>> {
            Ok("прежний".into())
        }

        fn set_content(&mut self, _: &[u8]) -> io::Result<()> {
            Err(io::Error::other("диск сломан"))
        }
    }

    #[test]
    fn both_texts_stay_when_the_old_one_is_not_restored() {
        let directory = crate::infra::util::TempDir::new("save-spoiled");
        let (path, backups) = (directory.join("файл.txt"), directory.join("копии"));
        let temporary = temporary_path(&path, 7).unwrap();
        assert!(is_temporary(temporary.file_name().unwrap()));
        fs::write(&temporary, "новый").unwrap();
        let result = rewrite(BrokenFile, &path, &temporary, options(&backups));
        let Err(RewriteError::Spoiled(error)) = result else {
            panic!("{result:?}");
        };
        let rescued_files = rescue_files::read(&backups, rescue_files::decode_file);
        let [backup] = &rescued_files.files[..] else {
            panic!("{rescued_files:?}");
        };
        assert_eq!((&backup.path, &*backup.text), (&path, "прежний"));
        // Имя уже не временное: новый текст не уберут вместе с файлами кончившегося процесса.
        let new_text = temporary.with_extension("pepe-new");
        assert!(new_text.exists() && !is_temporary(new_text.file_name().unwrap()));
        for copy_path in [&backup.copy, &new_text] {
            let path_text = copy_path.display().to_string();
            assert!(error.to_string().contains(&path_text), "{error}");
        }
    }

    /// Каталог закрыт для записи, и временного файла в нём не создать.
    #[test]
    fn file_in_a_closed_directory_is_rewritten_in_place() {
        if !crate::platform::permissions_are_enforced() {
            return;
        }
        let directory = crate::infra::util::TempDir::new("save-locked");
        let backups = directory.join("копии");
        let closed = directory.join("закрыт");
        fs::create_dir(&closed).unwrap();
        let path = closed.join("файл.txt");
        fs::write(&path, "длинный прежний текст").unwrap();
        crate::platform::set_mode(&path, 0o644).unwrap();
        let snapshot = edited(&path);
        crate::platform::set_mode(&closed, 0o555).unwrap();
        let without_backups = write(&snapshot, false, None, None);
        let old_text = fs::read_to_string(&path).unwrap();
        let write_result = write(&snapshot, false, None, Some(&backups));
        let new_text = fs::read_to_string(&path).unwrap();
        let file_names = (names(&closed), names(&backups));
        let missing_result = replace(&closed.join("новый"), Some(&backups), |_| Ok(()));
        crate::platform::set_mode(&closed, 0o755).unwrap();

        assert!(without_backups.is_err());
        assert_eq!(old_text, "длинный прежний текст");
        assert_eq!(write_result.unwrap(), stamp(&path).unwrap().unwrap());
        assert_eq!(new_text, "!длинный прежний текст");
        assert_eq!(file_names, (vec!["файл.txt".to_owned()], Vec::new()));
        assert!(
            missing_result.is_err(),
            "нового файла в закрытом каталоге не создать"
        );
    }

    #[test]
    fn new_file_gets_the_usual_mode_and_a_private_one_does_not() {
        let directory = crate::infra::util::TempDir::new("save-new-mode");
        let path = directory.join("файл.txt");
        fs::write(&path, "текст").unwrap();
        let usual_mode = crate::platform::mode(&path).unwrap();
        let snapshot = edited(&path);
        fs::remove_file(&path).unwrap();
        write(&snapshot, false, None, None).unwrap();
        assert_eq!(crate::platform::mode(&path).unwrap(), usual_mode);
        fs::remove_file(&path).unwrap();
        replace(&path, None, |writer| writer.write_all(b"new")).unwrap();
        assert_eq!(crate::platform::mode(&path).unwrap() & 0o777, 0o600);
    }
}
