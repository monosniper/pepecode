//! Архивы во вкладке: список содержимого и распаковка в директорию рядом. zip, tar и tar.gz редактор
//! читает сам, а tar.xz, tar.bz2 и tar.zst разжимают системные `xz`, `bzip2` и `zstd`. 7z и rar
//! только распаковываются, программами `7z` и `unrar`, если они установлены. Пределы размера, числа
//! файлов и сжатия отсекают архив-бомбу до записи на диск.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read},
    path::{Component, Path, PathBuf},
    process::{Child, Stdio},
    time::Duration,
};

use flate2::bufread::GzDecoder;

use super::program_error;
use crate::{
    infra::{
        failure::{Failure, not_started},
        process,
        process_log::ProcessLog,
        util::unfinished_dir,
    },
    platform,
    text::{Phrase, UiText, shown, t},
};

/// Срок распаковки системной программой.
const UNPACK_TIMEOUT: Duration = Duration::from_secs(600);

/// Сколько файлов архива показывается в списке.
const MAX_LISTED_FILES: usize = 20_000;

/// Предел распакованного размера архива, байт.
const MAX_UNPACKED_SIZE: u64 = 16 << 30;
/// Предел числа файлов и директорий в архиве.
const MAX_ENTRIES: usize = 200_000;
/// Архив, который разжимается больше чем во столько раз, считается архивом-бомбой, если
/// распакованное больше `MIN_RATIO_CHECK_SIZE` байт.
const MAX_COMPRESSION_RATIO: u64 = 200;
const MIN_RATIO_CHECK_SIZE: u64 = 256 << 20;
/// Предел служебной записи tar (длинное имя, заголовок pax), байт: такая запись читается в память.
const MAX_HEADER_SIZE: u64 = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Zip,
    Tar,
    TarGz,
    /// tar, сжатый xz, bzip2 или zstd: его разжимает системная программа.
    TarOther,
    Gz,
    SevenZ,
    Rar,
}

/// Содержимое архива; в `entries` не больше `MAX_LISTED_FILES` файлов, `count` и `size` - число и
/// размер всех.
#[derive(Debug)]
pub struct ArchiveContents {
    /// Путь файла в архиве и подпись его размера.
    pub entries: Vec<(String, String)>,
    pub count: usize,
    pub size: u64,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::Tar => "TAR",
            Self::TarGz => "TAR.GZ",
            Self::TarOther => "TAR",
            Self::Gz => "GZIP",
            Self::SevenZ => "7Z",
            Self::Rar => "RAR",
        }
    }
}

/// Программа, распаковывающая сжатый tar `path` по его расширению.
fn unpack_program(path: &Path) -> &'static str {
    let name = path.to_string_lossy().to_ascii_lowercase();
    match () {
        _ if name.ends_with(".xz") || name.ends_with(".txz") => "xz",
        _ if name.ends_with(".zst") || name.ends_with(".tzst") => "zstd",
        _ => "bzip2",
    }
}

/// Внешняя программа, без которой архив `path` формата `format` не прочесть или не распаковать, и
/// расширение таких архивов; `None` - программа не нужна.
pub fn program(path: &Path, format: Format) -> Option<(&'static str, &'static str)> {
    match format {
        Format::TarOther => Some(match unpack_program(path) {
            "xz" => ("xz", ".tar.xz"),
            "zstd" => ("zstd", ".tar.zst"),
            _ => ("bzip2", ".tar.bz2"),
        }),
        Format::SevenZ => Some(("7z", ".7z")),
        Format::Rar => Some(("unrar", ".rar")),
        _ => None,
    }
}

/// Формат архива по имени файла; `None` - не архив.
pub fn format(path: &Path) -> Option<Format> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let has_ending = |endings: &[&str]| endings.iter().any(|ending| name.ends_with(ending));

    Some(match () {
        _ if has_ending(&[".zip", ".jar", ".war", ".apk", ".whl", ".nupkg", ".xpi"]) => Format::Zip,
        _ if has_ending(&[".tar.gz", ".tgz"]) => Format::TarGz,
        _ if has_ending(&[
            ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tbz", ".tar.zst", ".tzst",
        ]) =>
        {
            Format::TarOther
        }
        _ if has_ending(&[".tar"]) => Format::Tar,
        _ if has_ending(&[".gz"]) => Format::Gz,
        _ if has_ending(&[".7z"]) => Format::SevenZ,
        _ if has_ending(&[".rar"]) => Format::Rar,
        _ => return None,
    })
}

/// Считает файлы и байты архива и сверяет их с пределами.
struct ArchiveCounts {
    /// Сколько байт архив может дать при распаковке.
    budget: u64,
    files: usize,
    size: u64,
}

impl ArchiveCounts {
    fn of(path: &Path) -> Result<Self, Failure> {
        let packed_size = fs::metadata(path)?.len();

        Ok(Self::with_budget(budget(packed_size)))
    }

    fn with_budget(budget: u64) -> Self {
        Self {
            budget,
            files: 0,
            size: 0,
        }
    }

    /// Учитывает ещё один файл в `size` байт; `Err` - архив вышел за пределы.
    fn add(&mut self, size: u64) -> Result<(), Failure> {
        self.files += 1;
        self.size = self.size.saturating_add(size);
        if self.files > MAX_ENTRIES {
            return Err(Phrase::ArchiveFiles(MAX_ENTRIES).into());
        }
        if self.size > self.budget {
            let limit = crate::infra::util::size(self.budget);
            return Err(Phrase::ArchiveOver(shown(limit)).into());
        }

        Ok(())
    }
}

/// Сколько байт может дать при распаковке архив в `packed_size` байт.
fn budget(packed_size: u64) -> u64 {
    packed_size
        .saturating_mul(MAX_COMPRESSION_RATIO)
        .clamp(MIN_RATIO_CHECK_SIZE, MAX_UNPACKED_SIZE)
}

/// Поток, чтение которого обрывается ошибкой, когда читать дальше незачем.
struct NeededReader<'a> {
    reader: Box<dyn Read>,
    is_needed: &'a dyn Fn() -> bool,
}

impl Read for NeededReader<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        match (self.is_needed)() {
            true => self.reader.read(bytes),
            false => Err(io::ErrorKind::Other.into()),
        }
    }
}

/// Первый байт каждой части `.gz`.
const GZ_MAGIC: u8 = 0x1f;

/// Разжимает `.gz` из одной или нескольких частей подряд (`cat a.gz b.gz`, `bgzip`). Всё, что идёт
/// после последней части, например нули, пропускается, как в `gzip`.
struct GzMembers<R>(Option<GzDecoder<R>>);

impl<R: BufRead> GzMembers<R> {
    fn new(input: R) -> Self {
        Self(Some(GzDecoder::new(input)))
    }
}

impl<R: BufRead> Read for GzMembers<R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        while let Some(member) = &mut self.0 {
            let read = member.read(bytes)?;
            if read > 0 || bytes.is_empty() {
                return Ok(read);
            }
            if member.get_mut().fill_buf()?.first() != Some(&GZ_MAGIC) {
                break;
            }
            self.0 = self
                .0
                .take()
                .map(|member| GzDecoder::new(member.into_inner()));
        }

        Ok(0)
    }
}

/// Программа, которая разжимает архив.
struct Unpacker {
    process: Child,
    process_log: Option<ProcessLog>,
}

/// Разжатый поток tar `path`. Сжатый xz, bzip2 или zstd разжимает системная программа: она
/// возвращается вторым значением, и после чтения её итог узнаёт `finish_unpacker`.
fn tar_stream(path: &Path, format: Format) -> Result<(Box<dyn Read>, Option<Unpacker>), Failure> {
    let file = File::open(path)?;
    match format {
        Format::TarGz => Ok((Box::new(GzMembers::new(BufReader::new(file))), None)),
        Format::TarOther => {
            let mut command = process::command(unpack_program(path));
            command.arg("-dc");
            let process_log = ProcessLog::start(&command);
            let mut process = command
                .stdin(file)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|error| not_started(unpack_program(path), error))?;
            let output = process.stdout.take();
            let unpacker = Unpacker {
                process,
                process_log,
            };
            match output {
                Some(output) => Ok((Box::new(output), Some(unpacker))),
                None => {
                    stop_unpacker(Some(unpacker));
                    Err(UiText::NoUnpackOutput.into())
                }
            }
        }
        _ => Ok((Box::new(BufReader::new(file)), None)),
    }
}

fn stop_unpacker(unpacker: Option<Unpacker>) {
    if let Some(mut unpacker) = unpacker {
        let _ = unpacker.process.kill();
        let _ = unpacker.process.wait();
        (unpacker.process_log.into_iter()).for_each(ProcessLog::stopped);
    }
}

/// Дочитывает вывод `output` программы, разжимавшей `path`, и узнаёт её итог: у повреждённого
/// архива tar бывает целым только до места обрыва. `Err` - программа сообщила об ошибке.
fn finish_unpacker(path: &Path, output: impl Read, unpacker: Unpacker) -> Result<(), Failure> {
    /// Столько байт после конца tar дочитывается; архив с большим хвостом считается целым.
    const MAX_TAIL: u64 = 64 << 20;
    /// Код `xz`: были предупреждения, но не ошибки.
    const XZ_WARNING: i32 = 2;
    let mut unpacker = unpacker;
    let read_tail = io::copy(&mut output.take(MAX_TAIL), &mut io::sink());
    if read_tail.is_ok_and(|size| size == MAX_TAIL) {
        stop_unpacker(Some(unpacker));
        return Ok(());
    }
    let mut error_output = String::new();
    if let Some(stderr) = unpacker.process.stderr.take() {
        let _ = stderr
            .take(MAX_HEADER_SIZE)
            .read_to_string(&mut error_output);
    }
    let status = (unpacker.process.wait())?;
    if let Some(process_log) = unpacker.process_log {
        process_log.exited(status);
    }
    let program = unpack_program(path);
    let is_warning = program == "xz" && status.code() == Some(XZ_WARNING);
    match status.success() || is_warning {
        true => Ok(()),
        false => Err(Failure::new(
            Phrase::ProgramFailed(shown(program)),
            first_error_line(&error_output, program),
        )),
    }
}

/// Отдаёт каждую запись tar `path` в `handle_entry`, пока та не вернёт ошибку. При `is_raw`
/// служебные записи не разбираются, и их размер виден до чтения в память. Чтение обрывается, когда
/// `is_needed` отвечает `false`.
fn walk_tar<'a>(
    (path, format): (&Path, Format),
    is_raw: bool,
    is_needed: &'a dyn Fn() -> bool,
    mut handle_entry: impl FnMut(tar::Entry<'_, NeededReader<'a>>) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let (reader, unpacker) = tar_stream(path, format)?;
    let mut tar = tar::Archive::new(NeededReader { reader, is_needed });
    // Отказ `handle_entry` и ошибка чтения различаются: в первой виноват не разжимавший.
    let mut read_error = None;
    let result = tar.entries().map_err(Failure::from).and_then(|entries| {
        for entry in entries.raw(is_raw) {
            match entry {
                Ok(entry) => handle_entry(entry)?,
                Err(error) => {
                    read_error = Some(Failure::from(error));
                    break;
                }
            }
        }
        Ok(())
    });
    let output = tar.into_inner();
    let Some(unpacker) = unpacker else {
        return result.and(read_error.map_or(Ok(()), Err));
    };
    if result.is_err() {
        drop(output);
        stop_unpacker(Some(unpacker));

        return result;
    }

    finish_unpacker(path, output, unpacker).and(read_error.map_or(Ok(()), Err))
}

/// Сверяет записи tar с пределами: служебные должны быть не длиннее `MAX_HEADER_SIZE`, а файлы и
/// байты - укладываться в `ArchiveCounts`.
struct TarLimits {
    counts: ArchiveCounts,
    service_count: usize,
}

impl TarLimits {
    fn of(path: &Path) -> Result<Self, Failure> {
        Ok(Self {
            counts: ArchiveCounts::of(path)?,
            service_count: 0,
        })
    }

    /// Учитывает запись с заголовком `header`. Возвращает, служебная ли она.
    fn check(&mut self, header: &tar::Header) -> Result<bool, Failure> {
        let kind = header.entry_type();
        let is_service = kind.is_gnu_longname()
            || kind.is_gnu_longlink()
            || kind.is_pax_local_extensions()
            || kind.is_pax_global_extensions();
        if !is_service {
            self.counts.add(header.size().unwrap_or(0))?;

            return Ok(false);
        }
        self.service_count += 1;
        match (header.entry_size().unwrap_or(u64::MAX), self.service_count) {
            (size, _) if size > MAX_HEADER_SIZE => Err(UiText::ArchiveHugeHeader.into()),
            (_, count) if count > MAX_ENTRIES => Err(Phrase::ArchiveFiles(MAX_ENTRIES).into()),
            _ => Ok(true),
        }
    }
}

/// Проверяет tar до распаковки, пока на диск ничего не записано.
fn check_tar_limits(path: &Path, format: Format) -> Result<(), Failure> {
    let mut limits = TarLimits::of(path)?;
    walk_tar((path, format), true, &|| true, |entry| {
        limits.check(entry.header()).map(drop)
    })
}

/// Файлы tar `path`: имя и размер. Архив разжимается один раз, поэтому пределы проверяются по
/// ходу, а длинные имена из служебных записей собираются здесь же.
fn list_tar(
    path: &Path,
    format: Format,
    is_needed: &dyn Fn() -> bool,
) -> Result<Vec<(String, u64)>, Failure> {
    let mut limits = TarLimits::of(path)?;
    let mut entries = Vec::new();
    // Имена следующей записи из служебных записей GNU и pax.
    let (mut gnu_name, mut pax_name) = (None::<Vec<u8>>, None::<Vec<u8>>);
    walk_tar((path, format), true, is_needed, |mut entry| {
        let kind = entry.header().entry_type();
        let is_service = limits.check(entry.header())?;
        if kind.is_gnu_longname() || kind.is_pax_local_extensions() {
            let mut content = Vec::new();
            (entry.read_to_end(&mut content))?;
            match kind.is_gnu_longname() {
                true => {
                    content.truncate(
                        content
                            .iter()
                            .position(|&byte| byte == 0)
                            .unwrap_or(content.len()),
                    );
                    gnu_name = Some(content);
                }
                false => pax_name = pax_path(&content),
            }
        }
        if is_service {
            return Ok(());
        }
        let header_name = entry.header().path_bytes().into_owned();
        let name = (gnu_name.take().or(pax_name.take())).unwrap_or(header_name);
        pax_name = None;
        if !kind.is_dir() {
            let size = entry.header().size().unwrap_or(0);
            entries.push((String::from_utf8_lossy(&name).into_owned(), size));
        }

        Ok(())
    })?;

    Ok(entries)
}

/// Путь файла из записи pax `content`.
fn pax_path(content: &[u8]) -> Option<Vec<u8>> {
    let mut fields = tar::PaxExtensions::new(content).flatten();
    let path = fields.find(|field| field.key_bytes() == b"path")?;

    Some(path.value_bytes().to_owned())
}

/// Список содержимого архива. Вызывать не из UI-потока: сжатый tar для этого разжимается весь, и
/// чтение обрывается, когда `is_needed` отвечает `false`. `Err` - объяснение, почему списка нет.
pub fn list(
    path: &Path,
    format: Format,
    is_needed: &dyn Fn() -> bool,
) -> Result<ArchiveContents, Failure> {
    let mut entries = Vec::new();
    match format {
        Format::Zip => {
            let mut counts = ArchiveCounts::of(path)?;
            let file = File::open(path)?;
            let mut zip = zip::ZipArchive::new(BufReader::new(file)).map_err(zip_failure)?;
            for index in 0..zip.len() {
                let entry = zip.by_index_raw(index).map_err(zip_failure)?;
                let name = entry.name().map_err(zip_failure)?.into_owned();
                counts.add(entry.size())?;
                if !entry.is_dir() {
                    entries.push((name, entry.size()));
                }
            }
        }
        Format::Tar | Format::TarGz | Format::TarOther => {
            entries = list_tar(path, format, is_needed)?;
        }
        Format::Gz => return Err(UiText::GzNotArchive.into()),
        Format::SevenZ => return Err(UiText::SevenZOnlyUnpack.into()),
        Format::Rar => return Err(UiText::RarOnlyUnpack.into()),
    }
    let (count, size) = (entries.len(), entries.iter().map(|(_, size)| size).sum());
    entries.sort();
    entries.truncate(MAX_LISTED_FILES);
    let entries = (entries.into_iter())
        .map(|(name, size)| (name, crate::infra::util::size(size)))
        .collect();

    Ok(ArchiveContents {
        entries,
        count,
        size,
    })
}

/// Директория для распаковки: лежит рядом с архивом и зовётся его именем без расширения. Если имя
/// занято, к нему добавляется номер: `-2`, `-3`...
pub fn target(path: &Path) -> PathBuf {
    // Имя бывает не в UTF-8: его байты остаются прежними.
    let name = platform::bytes(path.file_name().unwrap_or_default());
    let lowercase_name = name.to_ascii_lowercase();
    let endings = [".tar.gz", ".tar.xz", ".tar.bz2", ".tar.zst"];
    let stem_length = endings
        .iter()
        .find(|ending| lowercase_name.ends_with(ending.as_bytes()))
        .map_or_else(
            || (name.iter().rposition(|&byte| byte == b'.')).unwrap_or(name.len()),
            |ending| name.len() - ending.len(),
        );
    let stem = &name[..stem_length];
    let parent = path.parent().unwrap_or(Path::new("."));
    let stem = match stem.is_empty() {
        true => OsString::from(t(UiText::ArchiveStem)),
        false => platform::os_string(stem.to_vec()),
    };
    let mut target = parent.join(&stem);
    let mut number = 2;
    // `exists` не увидел бы висячую ссылку, а имя она занимает.
    while target.symlink_metadata().is_ok() {
        let mut numbered_name = stem.clone();
        numbered_name.push(format!("-{number}"));
        target = parent.join(numbered_name);
        number += 1;
    }

    target
}

/// Имя директории из `target` для кнопки распаковки. Обращается к диску, вызывать не из UI-потока.
pub fn target_name(path: &Path) -> String {
    crate::infra::util::name(&target(path))
}

/// Конец имени, под которым архив распаковывается.
const UNFINISHED: &str = ".pepe-unpack";

fn zip_failure(error: zip::result::ZipError) -> Failure {
    match error {
        zip::result::ZipError::Io(error) => error.into(),
        error => Failure::new(UiText::ArchiveUnreadable, error),
    }
}

/// Распаковывает архив в директорию `target` (у `.gz` - в файл), которую создаёт сама. Готовится
/// она под соседним именем, поэтому оборванная распаковка за готовую не сойдёт. Вызывать не из
/// UI-потока. Возвращает, сколько записей tar пропущено: их пути
/// выходят за директорию; ZIP с такой записью не распаковывается вовсе.
pub fn extract(path: &Path, format: Format, target: &Path) -> Result<usize, Failure> {
    let unfinished = unfinished_dir(target, UNFINISHED)?;
    let creation = match format {
        Format::Gz => File::create_new(&unfinished).map(drop),
        _ => fs::create_dir(&unfinished),
    };
    creation?;
    let result = unpack(path, format, &unfinished).and_then(|skipped_count| {
        crate::platform::rename_new(&unfinished, target)?;

        Ok(skipped_count)
    });
    if result.is_err() {
        let removal = match format {
            Format::Gz => fs::remove_file(&unfinished),
            _ => fs::remove_dir_all(&unfinished),
        };
        if let Err(error) = removal {
            log!(
                "распакованное в {} не удалено: {error}",
                unfinished.display()
            );
        }
    }

    result
}

/// Размеры файлов из списка, который напечатала программа: числа после `key` в начале строки.
/// Размер, которого программа не назвала, считается больше любого предела.
fn sizes<'a>(listing: &'a str, key: &'a str) -> impl Iterator<Item = u64> + 'a {
    (listing.lines())
        .filter_map(move |line| line.trim_start().strip_prefix(key))
        .map(|size| size.trim().parse().unwrap_or(u64::MAX))
}

/// Первая непустая строка вывода ошибок программы `program`, а без неё - имя программы.
fn first_error_line<'a>(error_output: &'a str, program: &'a str) -> &'a str {
    let mut lines = error_output.lines().map(str::trim);

    lines.find(|line| !line.is_empty()).unwrap_or(program)
}

fn unpack(path: &Path, format: Format, target: &Path) -> Result<usize, Failure> {
    let run_program = |program: &str, arguments: &[&std::ffi::OsStr]| {
        let output = process::run(program, arguments, None, None, UNPACK_TIMEOUT)
            .map_err(|error| program_error(error, program))?;
        match output.success {
            true => Ok(output.output),
            false => Err(Failure::new(
                Phrase::ProgramFailed(program.into()),
                first_error_line(&output.error_output, program),
            )),
        }
    };
    let mut counts = ArchiveCounts::of(path)?;
    let mut skipped_count = 0;
    match format {
        Format::Zip => {
            let file = BufReader::new(File::open(path)?);
            let mut zip = zip::ZipArchive::new(file).map_err(zip_failure)?;
            for index in 0..zip.len() {
                let entry = zip.by_index_raw(index).map_err(zip_failure)?;
                counts.add(entry.size())?;
            }
            // Библиотека сама отказывает файлам длиннее заявленного размера и путям, которые
            // выходят за директорию (`../`).
            zip.extract(target).map_err(zip_failure)?;
        }
        Format::Tar | Format::TarGz | Format::TarOther => {
            check_tar_limits(path, format)?;
            let target = target.canonicalize()?;
            // Права каталогов, открытых на время распаковки. Вложенный каталог больше внешнего.
            let mut closed_directories = BTreeMap::new();
            walk_tar((path, format), false, &|| true, |mut entry| {
                counts.add(entry.size())?;
                let is_unpacked = entry.unpack_in(&target)?;
                skipped_count += usize::from(!is_unpacked);
                if is_unpacked && entry.header().entry_type().is_dir() {
                    let name = entry.path()?.into_owned();
                    let (directory, closed_mode) = open_directory(&target, &name)?;
                    // Каталог бывает записан дважды: действуют права последней записи.
                    match closed_mode {
                        Some(mode) => _ = closed_directories.insert(directory, mode),
                        None => _ = closed_directories.remove(&directory),
                    }
                }

                Ok(())
            })?;
            // Вложенный каталог закрывается раньше внешнего.
            for (directory, mode) in closed_directories.iter().rev() {
                crate::platform::set_mode(directory, *mode)?;
            }
        }
        Format::Gz => gunzip(path, target, &mut counts)?,
        Format::SevenZ => {
            let run_7z = |arguments: &[&std::ffi::OsStr]| run_program("7z", arguments);
            let listing = run_7z(&["l".as_ref(), "-slt".as_ref(), path.as_os_str()])?;
            sizes(&listing, "Size = ").try_for_each(|size| counts.add(size))?;
            let mut directory_option = std::ffi::OsString::from("-o");
            directory_option.push(target);
            run_7z(&[
                "x".as_ref(),
                "-y".as_ref(),
                path.as_os_str(),
                directory_option.as_ref(),
            ])?;
        }
        Format::Rar => {
            let run_unrar = |arguments: &[&std::ffi::OsStr]| run_program("unrar", arguments);
            let listing = run_unrar(&["lt".as_ref(), "-p-".as_ref(), path.as_os_str()])?;
            sizes(&listing, "Size: ").try_for_each(|size| counts.add(size))?;
            let arguments = ["x", "-o-", "-p-"].map(std::ffi::OsStr::new);
            let arguments: Vec<_> = arguments
                .into_iter()
                .chain([path.as_os_str(), target.as_os_str()])
                .collect();
            run_unrar(&arguments)?;
        }
    }

    Ok(skipped_count)
}

/// Разрешает владельцу писать в распакованный каталог `name` директории `target`, иначе вложенные
/// в него записи не создать. Возвращает путь каталога и его права из архива, если писать в него
/// они не дают.
fn open_directory(target: &Path, name: &Path) -> std::io::Result<(PathBuf, Option<u32>)> {
    const OWNER: u32 = 0o700;
    let inside = (name.components()).filter(|part| matches!(part, Component::Normal(_)));
    let directory = target.join(inside.collect::<PathBuf>());
    if !fs::symlink_metadata(&directory)?.is_dir() {
        return Ok((directory, None));
    }
    let mode = crate::platform::mode(&directory)? & 0o7777;
    if mode & OWNER == OWNER {
        return Ok((directory, None));
    }
    crate::platform::set_mode(&directory, mode | OWNER)?;

    Ok((directory, Some(mode)))
}

/// Разжимает `.gz` в файл `target` и останавливается, если вышло больше предела `counts`.
fn gunzip(path: &Path, target: &Path, counts: &mut ArchiveCounts) -> Result<(), Failure> {
    let file = BufReader::new(File::open(path)?);
    let mut out = File::create(target)?;
    let mut decompressed = GzMembers::new(file).take(counts.budget + 1);
    let unpacked_size = std::io::copy(&mut decompressed, &mut out)?;

    counts.add(unpacked_size)
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;
    use crate::infra::util::{write_executable, write_program};

    #[test]
    fn package_is_named_only_for_a_missing_program() {
        let name = "viewers::archive::tests::package_is_named_only_for_a_missing_program";
        let programs = crate::infra::util::TempDir::new("unpack-programs");
        write_program(
            &programs.join("7z"),
            "printf '\\nархив повреждён\\n' >&2\nexit 2",
        );
        // Пакет называют только там, где есть чем его поставить.
        write_program(&programs.join("apt"), "exit 1");
        let prefix = format!("PATH={}", programs.display());
        if !crate::infra::util::is_rerun(&prefix, name) {
            return;
        }
        let archive = programs.join("a.7z");
        fs::write(&archive, "не архив").unwrap();
        let error = |format| unpack(&archive, format, &programs.join("out")).unwrap_err();
        assert_eq!(
            error(Format::SevenZ),
            Failure::new(Phrase::ProgramFailed("7z".into()), "архив повреждён")
        );
        let package = "(пакет unrar)";
        assert!(error(Format::Rar).to_string().contains(package));
        // Программа есть, но не запускается: пакет ставить незачем.
        let broken = PathBuf::from(std::env::var_os("PATH").unwrap()).join("unrar");
        write_executable(&broken, "#!/нет/оболочки\n");
        assert!(!error(Format::Rar).to_string().contains(package));
    }

    #[test]
    fn error_of_a_program_is_its_first_line_with_text() {
        assert_eq!(first_error_line("\nERROR: x\n", "7z"), "ERROR: x");
        assert_eq!(first_error_line("", "7z"), "7z");
    }

    #[test]
    fn failed_unpack_leaves_no_empty_folder() {
        let directory = crate::infra::util::TempDir::new("unpack");
        let archive = directory.join("broken.zip");
        fs::write(&archive, "не архив").unwrap();
        let target = directory.join("broken");
        let is_failed = extract(&archive, Format::Zip, &target).is_err();
        let is_target_left = target.exists();

        assert!(is_failed);
        assert!(!is_target_left);
    }

    /// Собирает tar из записей: имя, вид, заявленный размер и настоящая длина данных из нулей.
    fn tar_of(entries: &[(&str, tar::EntryType, u64, usize)]) -> Vec<u8> {
        entries
            .iter()
            .flat_map(|&entry| tar_entry(entry, 0o644))
            .collect()
    }

    /// Запись tar: имя, вид, заявленный размер и сколько байтов лежит за заголовком; `mode` -
    /// права.
    fn tar_entry(
        (name, kind, size, data_size): (&str, tar::EntryType, u64, usize),
        mode: u32,
    ) -> Vec<u8> {
        let mut header = tar::Header::new_gnu();
        header.set_path(name).unwrap();
        header.set_entry_type(kind);
        header.set_size(size);
        header.set_mode(mode);
        header.set_cksum();
        let mut bytes = header.as_bytes().to_vec();
        bytes.resize(bytes.len() + data_size.div_ceil(512) * 512, 0);

        bytes
    }

    #[test]
    fn budget_follows_the_packed_size_between_the_limits() {
        assert_eq!(budget(1), MIN_RATIO_CHECK_SIZE);
        assert_eq!(budget(10 << 20), (10 << 20) * MAX_COMPRESSION_RATIO);
        assert_eq!(budget(1 << 30), MAX_UNPACKED_SIZE);
        let mut counts = ArchiveCounts::with_budget(10);
        assert!(counts.add(10).is_ok());
        assert_eq!(
            counts.add(1).unwrap_err(),
            Phrase::ArchiveOver("10 Б".into()).into()
        );
        let mut counts = ArchiveCounts::with_budget(u64::MAX);
        let outcome = (0..=MAX_ENTRIES).try_for_each(|_| counts.add(0));
        assert_eq!(
            outcome.unwrap_err(),
            Phrase::ArchiveFiles(MAX_ENTRIES).into()
        );
    }

    #[test]
    fn tar_declaring_too_much_is_refused_before_writing() {
        let directory = crate::infra::util::TempDir::new("bomb");
        let archive = directory.join("bomb.tar");
        let file = tar::EntryType::Regular;
        fs::write(
            &archive,
            tar_of(&[("a.txt", file, MAX_UNPACKED_SIZE + 1, 0)]),
        )
        .unwrap();
        let target = directory.join("bomb");
        let list_error = list(&archive, Format::Tar, &|| true).err().unwrap();
        let extraction = extract(&archive, Format::Tar, &target);

        assert!(
            list_error.to_string().ends_with("похоже на архив-бомбу"),
            "{list_error}"
        );
        assert_eq!(extraction.err(), Some(list_error));
        assert!(!target.exists());
        // Длинное имя читается в память, поэтому отказ должен прийти до чтения.
        let long_name = tar::EntryType::GNULongName;
        fs::write(
            &archive,
            tar_of(&[("././@LongLink", long_name, MAX_HEADER_SIZE + 1, 0)]),
        )
        .unwrap();
        let header_error = list(&archive, Format::Tar, &|| true).err();
        assert_eq!(header_error, Some(UiText::ArchiveHugeHeader.into()));
    }

    #[test]
    fn failed_unpack_removes_what_was_unpacked() {
        let directory = crate::infra::util::TempDir::new("partial");
        let archive = directory.join("partial.tar");
        let file = tar::EntryType::Regular;
        // Второй файл лежит внутри первого, поэтому распаковка завершается ошибкой после первого.
        let entries = [("a", file, 3, 3), ("a/b", file, 3, 3)];
        fs::write(&archive, tar_of(&entries)).unwrap();
        let target = directory.join("partial");
        let is_failed = extract(&archive, Format::Tar, &target).is_err();

        assert!(is_failed);
        let names = fs::read_dir(&*directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name());
        assert_eq!(names.collect::<Vec<_>>(), ["partial.tar"], "остатков нет");
    }

    #[test]
    fn gz_stops_at_the_limit() {
        let directory = crate::infra::util::TempDir::new("gzbomb");
        let archive = directory.join("zeros.gz");
        let mut encoder =
            flate2::write::GzEncoder::new(File::create(&archive).unwrap(), Default::default());
        std::io::Write::write_all(&mut encoder, &[0; 4096]).unwrap();
        encoder.finish().unwrap();
        let target = directory.join("zeros");
        let outcome = gunzip(&archive, &target, &mut ArchiveCounts::with_budget(1000));

        assert!(outcome.is_err());
        assert_eq!(fs::metadata(&target).unwrap().len(), 1001);
        assert!(gunzip(&archive, &target, &mut ArchiveCounts::with_budget(4096)).is_ok());
    }

    fn gz_member(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), Default::default());
        std::io::Write::write_all(&mut encoder, bytes).unwrap();

        encoder.finish().unwrap()
    }

    #[test]
    fn every_part_of_a_glued_gz_is_unpacked() {
        let directory = crate::infra::util::TempDir::new("gz-parts");
        let archive = directory.join("a.gz");
        let target = directory.join("a");
        // Последняя часть `bgzip` пуста; за ней бывают нули до края блока.
        let members = [
            gz_member(b"one "),
            gz_member(b""),
            gz_member(b"two"),
            gz_member(b""),
            vec![0; 512],
        ];
        fs::write(&archive, members.concat()).unwrap();
        extract(&archive, Format::Gz, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"one two");
        // tar, который начинается в одной части `.gz` и кончается в другой.
        let tar = tar_of(&[
            ("a", tar::EntryType::Regular, 3, 3),
            ("b", tar::EntryType::Regular, 3, 3),
        ]);
        let archive = directory.join("b.tar.gz");
        let (first_half, second_half) = tar.split_at(700);
        fs::write(
            &archive,
            [gz_member(first_half), gz_member(second_half)].concat(),
        )
        .unwrap();
        assert_eq!(list(&archive, Format::TarGz, &|| true).unwrap().count, 2);
    }

    /// Вкладку закрыли: посреди большого файла чтение бросается, и программа распаковки тоже.
    #[test]
    fn unneeded_list_is_not_read_to_the_end() {
        const SIZE: u64 = 32 << 20;
        let directory = crate::infra::util::TempDir::new("archive-unneeded");
        let tar = tar_of(&[("a", tar::EntryType::Regular, SIZE, SIZE as usize)]);
        for (name, format) in [("a.tar", Format::Tar), ("a.tar.gz", Format::TarGz)] {
            let archive = directory.join(name);
            let bytes = match format {
                Format::TarGz => gz_member(&tar),
                _ => tar.clone(),
            };
            fs::write(&archive, bytes).unwrap();
            let read_count = std::cell::Cell::new(0);
            let count_reads = |limit: usize| {
                read_count.set(0);

                list(&archive, format, &|| {
                    read_count.set(read_count.get() + 1);

                    read_count.get() <= limit
                })
            };
            assert_eq!(count_reads(usize::MAX).unwrap().count, 1);
            let all_reads = read_count.get();
            assert!(all_reads > 100, "{all_reads}");
            assert!(count_reads(10).is_err());
            assert!(read_count.get() < 20, "{}", read_count.get());
        }
    }

    #[test]
    fn sizes_are_read_from_7z_and_unrar_lists() {
        let listing_7z = "Path = a.7z\nType = 7z\nPhysical Size = 300\n\n----------\n\
            Path = a.txt\nSize = 1000\nPacked Size = 20\n\nPath = b\nSize = 0\nFolder = +\n";
        assert_eq!(sizes(listing_7z, "Size = ").collect::<Vec<_>>(), [1000, 0]);
        let listing_rar = "Archive: a.rar\n\n        Name: a.txt\n        Type: File\n        \
            Size: 1000\n Packed size: 20\n";
        assert_eq!(sizes(listing_rar, "Size: ").collect::<Vec<_>>(), [1000]);
        let unknown = "Path = a\nSize =\u{20}\nPath = b\nSize = ?\n";
        assert_eq!(
            sizes(unknown, "Size = ").collect::<Vec<_>>(),
            [u64::MAX, u64::MAX]
        );
        let mut counts = ArchiveCounts::with_budget(MAX_UNPACKED_SIZE);
        assert!(counts.add(u64::MAX).is_err());
    }

    #[test]
    fn failed_gz_leaves_no_cut_file() {
        let directory = crate::infra::util::TempDir::new("gunzip");
        let archive = directory.join("broken.txt.gz");
        fs::write(&archive, "не gzip").unwrap();
        let target = directory.join("broken.txt");
        let is_failed = extract(&archive, Format::Gz, &target).is_err();
        let is_target_left = target.exists();

        assert!(is_failed);
        assert!(!is_target_left);
    }

    #[test]
    fn target_drops_the_archive_extension_in_any_case() {
        let directory = Path::new("/нет-такого-каталога");
        assert_eq!(
            target(&directory.join("Data.TAR.GZ")),
            directory.join("Data")
        );
        assert_eq!(target(&directory.join("a.b.zip")), directory.join("a.b"));
        assert_eq!(target(&directory.join("README")), directory.join("README"));
        assert_eq!(target(&directory.join(".zip")), directory.join("архив"));
        let named = |bytes: &[u8]| directory.join(platform::os_str(bytes).unwrap());
        assert_eq!(target(&named(b"\xe0\xf0\xf5.zip")), named(b"\xe0\xf0\xf5"));
        // Занятое имя получает номер, и байты его тоже прежние.
        let directory = crate::infra::util::TempDir::new("archive-odd-name");
        let named = |bytes: &[u8]| directory.join(platform::os_str(bytes).unwrap());
        fs::create_dir(named(b"\xe0\xf0\xf5")).unwrap();
        assert_eq!(
            target(&named(b"\xe0\xf0\xf5.zip")),
            named(b"\xe0\xf0\xf5-2")
        );
    }

    #[test]
    fn tar_xz_is_listed_through_xz_with_names_and_sizes_intact() {
        let directory = crate::infra::util::TempDir::new("tarxz");
        let mut tar_bytes = Vec::new();
        let mut tar = tar::Builder::new(&mut tar_bytes);
        let mut header = tar::Header::new_gnu();
        header.set_size(1536);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, "a  b.txt", &[0u8; 1536][..])
            .unwrap();
        tar.into_inner().unwrap();
        let archive = directory.join("data.tar.xz");
        fs::write(&archive, xz_of(&tar_bytes)).unwrap();
        let contents = list(&archive, Format::TarOther, &|| true);

        assert_eq!(format(&archive), Some(Format::TarOther));
        let contents = contents.unwrap();
        assert_eq!(
            contents.entries,
            [("a  b.txt".to_owned(), "1.5 КБ".to_owned())]
        );
        assert_eq!(contents.size, 1536);
        let target = directory.join("data");
        extract(&archive, Format::TarOther, &target).unwrap();
        assert_eq!(fs::metadata(target.join("a  b.txt")).unwrap().len(), 1536);
    }

    #[test]
    fn zip_and_tar_gz_are_listed_and_extracted_next_to_the_archive() {
        let directory = crate::infra::util::TempDir::new("archive");
        // zip с файлом в директории.
        let zip_archive = directory.join("код.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zip_archive).unwrap());
        writer
            .start_file("src/a.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut writer, b"hello").unwrap();
        writer.finish().unwrap();
        assert_eq!(format(&zip_archive), Some(Format::Zip));
        let contents = list(&zip_archive, Format::Zip, &|| true).unwrap();
        assert_eq!(
            contents.entries,
            [("src/a.txt".to_owned(), "5 Б".to_owned())]
        );
        let target = target(&zip_archive);
        assert_eq!(target, directory.join("код"));
        extract(&zip_archive, Format::Zip, &target).unwrap();
        assert_eq!(
            fs::read_to_string(target.join("src/a.txt")).unwrap(),
            "hello"
        );
        // Занятое имя - со вторым номером.
        assert_eq!(super::target(&zip_archive), directory.join("код-2"));
        // tar.gz.
        let tar_archive = directory.join("data.tar.gz");
        let encoder =
            flate2::write::GzEncoder::new(File::create(&tar_archive).unwrap(), Default::default());
        let mut tar = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(3);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, "b.txt", &b"abc"[..]).unwrap();
        tar.into_inner().unwrap().finish().unwrap();
        assert_eq!(format(&tar_archive), Some(Format::TarGz));
        assert_eq!(
            list(&tar_archive, Format::TarGz, &|| true).unwrap().count,
            1
        );
        let target = super::target(&tar_archive);
        assert_eq!(target, directory.join("data"));
        extract(&tar_archive, Format::TarGz, &target).unwrap();
        assert_eq!(fs::read_to_string(target.join("b.txt")).unwrap(), "abc");
        let rar_archive = directory.join("a.rar");
        fs::write(&rar_archive, "Rar!").unwrap();
        assert_eq!(format(&rar_archive), Some(Format::Rar));
        let error = list(&rar_archive, Format::Rar, &|| true).unwrap_err();
        assert_eq!(error, UiText::RarOnlyUnpack.into());
    }

    /// `bytes`, сжатые системным xz: он нужен тестам.
    fn xz_of(bytes: &[u8]) -> Vec<u8> {
        let mut xz = std::process::Command::new("xz")
            .args(["-c", "--block-size=4096"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("тесту нужна программа xz");
        let mut input = xz.stdin.take().unwrap();
        thread::scope(|scope| {
            scope.spawn(move || std::io::Write::write_all(&mut input, bytes).unwrap());
            let mut packed = Vec::new();
            (xz.stdout.take().unwrap().read_to_end(&mut packed)).unwrap();
            assert!(xz.wait().unwrap().success());

            packed
        })
    }

    #[test]
    fn damaged_tar_xz_is_an_error_and_not_a_shorter_list() {
        let directory = crate::infra::util::TempDir::new("tarxz-damaged");
        let archive = directory.join("a.tar.xz");
        let one_file = tar_of(&[("a", tar::EntryType::Regular, 3, 3)]);
        // Два нулевых блока кончают tar раньше, чем сжатый поток.
        let packed = xz_of(&[one_file, vec![0; 64 << 10]].concat());
        fs::write(&archive, &packed).unwrap();
        assert_eq!(list(&archive, Format::TarOther, &|| true).unwrap().count, 1);
        fs::write(&archive, &packed[..packed.len() - 20]).unwrap();
        let error = list(&archive, Format::TarOther, &|| true).unwrap_err();
        assert!(error.to_string().contains("xz"), "{error}");
        let target = directory.join("a");
        assert!(extract(&archive, Format::TarOther, &target).is_err());
        assert!(!target.exists());
    }

    #[test]
    fn long_names_of_both_kinds_are_listed_whole() {
        let directory = crate::infra::util::TempDir::new("tar-names");
        let archive = directory.join("a.tar");
        let (gnu_name, pax_name) = ("g".repeat(150), format!("{}/x", "p".repeat(90)));
        let mut tar = tar::Builder::new(File::create(&archive).unwrap());
        let mut header = tar::Header::new_gnu();
        header.set_size(1);
        header.set_mode(0o644);
        tar.append_data(&mut header, &gnu_name, &b"1"[..]).unwrap();
        tar.append_pax_extensions([("path", pax_name.as_bytes())])
            .unwrap();
        tar.append_data(&mut header, "короткое", &b"2"[..]).unwrap();
        tar.append_data(&mut header, "last", &b"3"[..]).unwrap();
        tar.into_inner().unwrap();
        let contents = list(&archive, Format::Tar, &|| true).unwrap();
        let names: Vec<_> = contents.entries.iter().map(|entry| &*entry.0).collect();
        assert_eq!(names, [&*gnu_name, "last", &pax_name]);
    }

    /// `git archive` кладёт в начало запись `pax_global_header` со своим коммитом. На диск она не
    /// распаковывается, и в списке её нет.
    #[test]
    fn global_header_is_not_a_file() {
        let directory = crate::infra::util::TempDir::new("tar-global");
        let archive = directory.join("a.tar");
        let comment = b"52 comment=0123456789012345678901234567890123456789\n";
        let mut tar = tar::Builder::new(File::create(&archive).unwrap());
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(tar::EntryType::XGlobalHeader);
        header.set_size(comment.len() as u64);
        header.set_mode(0o666);
        tar.append_data(&mut header, "pax_global_header", &comment[..])
            .unwrap();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(1);
        tar.append_data(&mut header, "a", &b"1"[..]).unwrap();
        tar.into_inner().unwrap();
        let contents = list(&archive, Format::Tar, &|| true).unwrap();
        let names: Vec<_> = contents.entries.iter().map(|entry| &*entry.0).collect();
        assert_eq!(names, ["a"]);
        let target = directory.join("target");
        assert_eq!(extract(&archive, Format::Tar, &target), Ok(0));
        assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
    }

    /// Каталог, закрытый для записи, стоит в архиве раньше своих файлов: он закрывается после них.
    #[test]
    fn closed_folder_gets_its_files() {
        if !crate::platform::permissions_are_enforced() {
            return;
        }
        let directory = crate::infra::util::TempDir::new("tar-closed");
        let archive = directory.join("a.tar");
        let mut bytes = Vec::new();
        for (name, kind, mode) in [
            ("d", tar::EntryType::Directory, 0o555),
            ("d/e", tar::EntryType::Directory, 0o500),
            ("d/e/a", tar::EntryType::Regular, 0o444),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_path(name).unwrap();
            header.set_entry_type(kind);
            header.set_size(0);
            header.set_mode(mode);
            header.set_cksum();
            bytes.extend_from_slice(header.as_bytes());
        }
        fs::write(&archive, bytes).unwrap();
        let target = directory.join("out");
        let result = extract(&archive, Format::Tar, &target);
        let modes = ["d", "d/e"].map(|name| crate::platform::mode(&target.join(name)));
        for name in ["d", "d/e"] {
            // Закрытый каталог не удалить вместе с временным.
            let _ = crate::platform::set_mode(&target.join(name), 0o700);
        }
        assert_eq!(result, Ok(0));
        assert!(target.join("d/e/a").exists());
        assert_eq!(modes.map(|mode| mode.unwrap() & 0o777), [0o555, 0o500]);
    }

    #[test]
    fn entries_outside_the_folder_are_skipped_and_counted() {
        let directory = crate::infra::util::TempDir::new("tar-outside");
        let archive = directory.join("a.tar");
        let mut bytes = tar_of(&[("a", tar::EntryType::Regular, 0, 0)]);
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..4].copy_from_slice(b"../x");
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(0);
        header.set_mode(0o644);
        header.set_cksum();
        bytes.extend_from_slice(header.as_bytes());
        fs::write(&archive, bytes).unwrap();
        let target = directory.join("out");
        assert_eq!(extract(&archive, Format::Tar, &target), Ok(1));
        assert!(target.join("a").exists() && !directory.join("x").exists());
    }

    #[test]
    fn name_of_a_dangling_link_is_taken() {
        let directory = crate::infra::util::TempDir::new("target-link");
        crate::platform::symlink("нет", directory.join("a")).unwrap();
        assert_eq!(target(&directory.join("a.zip")), directory.join("a-2"));
    }

    /// Подставная программа 7z распаковывает туда, куда велит ключ `-o`.
    #[test]
    fn folder_outside_utf8_reaches_the_program() {
        let name = "viewers::archive::tests::folder_outside_utf8_reaches_the_program";
        let programs = crate::infra::util::TempDir::new("7z-programs");
        let script = "[ \"$1\" = x ] && : > \"${4#-o}/готово\"; exit 0";
        write_program(&programs.join("7z"), script);
        if !crate::infra::util::is_rerun(&format!("PATH={}:$PATH", programs.display()), name) {
            return;
        }
        let directory = crate::infra::util::TempDir::new("7z");
        let archive = directory.join("a.7z");
        fs::write(&archive, "архив").unwrap();
        let target = directory.join(crate::platform::os_str(b"\xff").unwrap());
        extract(&archive, Format::SevenZ, &target).unwrap();
        assert!(target.join("готово").exists());
    }

    /// Каталог записан дважды, как в дописанном архиве: права у него от последней записи.
    #[test]
    fn repeated_folder_takes_the_mode_of_its_last_entry() {
        let directory = crate::infra::util::TempDir::new("tar-repeated");
        let folder_with_modes = |modes: [u32; 2]| {
            let archive = directory.join("a.tar");
            let folder = tar::EntryType::Directory;
            let bytes = modes
                .map(|mode| tar_entry(("d", folder, 0, 0), mode))
                .concat();
            fs::write(&archive, bytes).unwrap();
            let target = directory.join(format!("{:o}", modes[1]));
            assert_eq!(extract(&archive, Format::Tar, &target), Ok(0));
            let mode = crate::platform::mode(&target.join("d")).unwrap() & 0o777;
            // Закрытый каталог не удалить вместе с временным.
            crate::platform::set_mode(&target.join("d"), 0o700).unwrap();

            mode
        };
        assert_eq!(folder_with_modes([0o555, 0o755]), 0o755);
        assert_eq!(folder_with_modes([0o755, 0o500]), 0o500);
    }

    /// Пока архив распаковывается, под именем итога ничего нет: оборванная распаковка его не
    /// займёт.
    #[test]
    fn target_appears_only_when_it_is_whole() {
        let name = "viewers::archive::tests::target_appears_only_when_it_is_whole";
        let programs = crate::infra::util::TempDir::new("unpack-whole-programs");
        // Программа распаковки отказывает, если место итога уже занято.
        let script = "[ \"$1\" = x ] || exit 0\n\
            [ ! -e \"$(dirname \"$3\")/итог\" ] && : > \"${4#-o}/готово\"";
        write_program(&programs.join("7z"), script);
        if !crate::infra::util::is_rerun(&format!("PATH={}:$PATH", programs.display()), name) {
            return;
        }
        let directory = crate::infra::util::TempDir::new("unpack-whole");
        let archive = directory.join("a.7z");
        fs::write(&archive, "архив").unwrap();
        let target = directory.join("итог");
        assert_eq!(extract(&archive, Format::SevenZ, &target), Ok(0));
        assert!(target.join("готово").exists());
        assert_eq!(
            fs::read_dir(&*directory).unwrap().count(),
            2,
            "остатков нет"
        );
    }
}
