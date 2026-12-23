//! Архивы во вкладке: список содержимого и распаковка в папку рядом. zip, tar и tar.gz редактор
//! читает сам, а tar.xz, tar.bz2 и tar.zst разжимают системные `xz`, `bzip2` и `zstd`. 7z и rar
//! только распаковываются, программами `7z` и `unrar`, если они установлены. Пределы размера, числа
//! файлов и сжатия отсекают архив-бомбу до записи на диск.

use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

use flate2::bufread::GzDecoder;

use super::program_error;
use crate::infra::process;
use crate::text::{Phrase, UiText, t};

/// Срок распаковки системной программой.
const UNPACK_TIMEOUT: Duration = Duration::from_secs(600);

/// Сколько файлов архива показывается в списке.
const MAX_LISTED_FILES: usize = 20_000;

/// Предел распакованного размера архива, байт.
const MAX_UNPACKED_SIZE: u64 = 16 << 30;
/// Предел числа файлов и папок в архиве.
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
    fn of(path: &Path) -> Result<Self, String> {
        let packed_size = fs::metadata(path).map_err(|error| error.to_string())?.len();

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
    fn add(&mut self, size: u64) -> Result<(), String> {
        self.files += 1;
        self.size = self.size.saturating_add(size);
        if self.files > MAX_ENTRIES {
            return Err(Phrase::ArchiveFiles(MAX_ENTRIES).to_string());
        }
        if self.size > self.budget {
            let limit = crate::infra::util::size(self.budget);
            return Err(Phrase::ArchiveOver(&limit).to_string());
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

/// Разжатый поток tar `path`. Сжатый xz, bzip2 или zstd разжимает системная программа: она
/// возвращается вторым значением, и после чтения её завершает `stop_unpacker`.
fn tar_stream(path: &Path, format: Format) -> Result<(Box<dyn Read>, Option<Child>), String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    match format {
        Format::TarGz => Ok((Box::new(GzMembers::new(BufReader::new(file))), None)),
        Format::TarOther => {
            let mut unpacker = Command::new(unpack_program(path))
                .arg("-dc")
                .stdin(file)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|error| format!("{}: {error}", unpack_program(path)))?;
            match unpacker.stdout.take() {
                Some(output) => Ok((Box::new(output), Some(unpacker))),
                None => {
                    stop_unpacker(Some(unpacker));
                    Err(t(UiText::NoUnpackOutput).into())
                }
            }
        }
        _ => Ok((Box::new(BufReader::new(file)), None)),
    }
}

fn stop_unpacker(unpacker: Option<Child>) {
    if let Some(mut unpacker) = unpacker {
        let _ = unpacker.kill();
        let _ = unpacker.wait();
    }
}

/// Отдаёт каждую запись tar `path` в `handle_entry`, пока та не вернёт ошибку. При `is_raw`
/// служебные записи не разбираются, и их размер виден до чтения в память.
fn walk_tar(
    path: &Path,
    format: Format,
    is_raw: bool,
    mut handle_entry: impl FnMut(tar::Entry<'_, Box<dyn Read>>) -> Result<(), String>,
) -> Result<(), String> {
    let (reader, unpacker) = tar_stream(path, format)?;
    let mut tar = tar::Archive::new(reader);
    let result = tar
        .entries()
        .map_err(|error| error.to_string())
        .and_then(|entries| {
            for entry in entries.raw(is_raw) {
                handle_entry(entry.map_err(|error| error.to_string())?)?;
            }
            Ok(())
        });
    drop(tar);
    stop_unpacker(unpacker);

    result
}

/// Проверяет tar до чтения списка и распаковки: служебные записи должны быть не длиннее
/// `MAX_HEADER_SIZE`, а файлы и байты - укладываться в пределы.
fn check_tar_limits(path: &Path, format: Format) -> Result<(), String> {
    let (mut counts, mut header_count) = (ArchiveCounts::of(path)?, 0);
    walk_tar(path, format, true, |entry| {
        let header = entry.header();
        let kind = header.entry_type();
        let is_service = kind.is_gnu_longname()
            || kind.is_gnu_longlink()
            || kind.is_pax_local_extensions()
            || kind.is_pax_global_extensions();
        if !is_service {
            return counts.add(header.size().unwrap_or(0));
        }
        header_count += 1;
        match (header.entry_size().unwrap_or(u64::MAX), header_count) {
            (size, _) if size > MAX_HEADER_SIZE => Err(t(UiText::ArchiveHugeHeader).into()),
            (_, count) if count > MAX_ENTRIES => Err(Phrase::ArchiveFiles(MAX_ENTRIES).to_string()),
            _ => Ok(()),
        }
    })
}

/// Список содержимого архива. Вызывать не из UI-потока. `Err` - объяснение, почему списка нет.
pub fn list(path: &Path, format: Format) -> Result<ArchiveContents, String> {
    let mut counts = ArchiveCounts::of(path)?;
    let mut entries = Vec::new();
    let mut add_entry = |name: String, size: u64, is_directory: bool| {
        counts.add(size)?;
        if !is_directory {
            entries.push((name, size));
        }
        Ok::<(), String>(())
    };
    match format {
        Format::Zip => {
            let file = File::open(path).map_err(|error| error.to_string())?;
            let mut zip =
                zip::ZipArchive::new(BufReader::new(file)).map_err(|error| error.to_string())?;
            for index in 0..zip.len() {
                let entry = zip.by_index_raw(index).map_err(|error| error.to_string())?;
                let name = entry
                    .name()
                    .map_err(|error| error.to_string())?
                    .into_owned();
                add_entry(name, entry.size(), entry.is_dir())?;
            }
        }
        Format::Tar | Format::TarGz | Format::TarOther => {
            check_tar_limits(path, format)?;
            walk_tar(path, format, false, |entry| {
                let name = entry.path().map_err(|error| error.to_string())?;
                let is_directory = entry.header().entry_type().is_dir();
                add_entry(
                    name.to_string_lossy().into_owned(),
                    entry.size(),
                    is_directory,
                )
            })?;
        }
        Format::Gz => return Err(t(UiText::GzNotArchive).into()),
        Format::SevenZ => return Err(t(UiText::SevenZOnlyUnpack).into()),
        Format::Rar => return Err(t(UiText::RarOnlyUnpack).into()),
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

/// Папка для распаковки: лежит рядом с архивом и зовётся его именем без расширения. Если имя
/// занято, к нему добавляется номер: `-2`, `-3`...
pub fn target(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lowercase_name = name.to_ascii_lowercase();
    let endings = [".tar.gz", ".tar.xz", ".tar.bz2", ".tar.zst"];
    let stem_length = endings
        .iter()
        .find(|ending| lowercase_name.ends_with(*ending))
        .map_or_else(
            || name.rfind('.').unwrap_or(name.len()),
            |ending| name.len() - ending.len(),
        );
    let stem = &name[..stem_length];
    let parent = path.parent().unwrap_or(Path::new("."));
    let stem = if stem.is_empty() {
        t(UiText::ArchiveStem)
    } else {
        stem
    };
    let mut target = parent.join(stem);
    let mut number = 2;
    // `exists` не увидел бы висячую ссылку, а имя она занимает.
    while target.symlink_metadata().is_ok() {
        target = parent.join(format!("{stem}-{number}"));
        number += 1;
    }

    target
}

/// Имя папки из `target` для кнопки распаковки. Обращается к диску, вызывать не из UI-потока.
pub fn target_name(path: &Path) -> String {
    let target = target(path);

    target
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Распаковывает архив в папку `target` (у `.gz` - в файл), которую создаёт сама. При ошибке
/// `target` удаляется со всем распакованным, чтобы следующая попытка заняла то же имя. Вызывать
/// не из UI-потока. Возвращает, сколько записей архива пропущено: их пути выходят за папку.
pub fn extract(path: &Path, format: Format, target: &Path) -> Result<usize, String> {
    let creation = match format {
        Format::Gz => File::create_new(target).map(drop),
        _ => fs::create_dir(target),
    };
    creation.map_err(|error| error.to_string())?;
    let result = unpack(path, format, target);
    if result.is_err() {
        let _ = match format {
            Format::Gz => fs::remove_file(target),
            _ => fs::remove_dir_all(target),
        };
    }

    result
}

/// Размеры файлов из списка, который напечатала программа: числа после `key` в начале строки.
fn sizes<'a>(listing: &'a str, key: &'a str) -> impl Iterator<Item = u64> + 'a {
    (listing.lines())
        .filter_map(move |line| line.trim_start().strip_prefix(key)?.trim().parse().ok())
}

/// Первая непустая строка вывода ошибок программы `program`, а без неё - имя программы.
fn first_error_line<'a>(error_output: &'a str, program: &'a str) -> &'a str {
    let mut lines = error_output.lines().map(str::trim);

    lines.find(|line| !line.is_empty()).unwrap_or(program)
}

fn unpack(path: &Path, format: Format, target: &Path) -> Result<usize, String> {
    let error_text = |error: std::io::Error| error.to_string();
    let run_program = |(program, package): (&str, &str), arguments: &[&std::ffi::OsStr]| {
        let output = process::run(program, arguments, None, None, UNPACK_TIMEOUT)
            .map_err(|error| program_error(error, program, package))?;
        match output.success {
            true => Ok(output.output),
            false => Err(first_error_line(&output.error_output, program).to_owned()),
        }
    };
    let mut counts = ArchiveCounts::of(path)?;
    let mut skipped_count = 0;
    match format {
        Format::Zip => {
            let file = BufReader::new(File::open(path).map_err(error_text)?);
            let mut zip = zip::ZipArchive::new(file).map_err(|error| error.to_string())?;
            for index in 0..zip.len() {
                let entry = zip.by_index_raw(index).map_err(|error| error.to_string())?;
                counts.add(entry.size())?;
            }
            // Библиотека сама отказывает файлам длиннее заявленного размера и путям, которые
            // выходят за папку (`../`).
            zip.extract(target).map_err(|error| error.to_string())?;
        }
        Format::Tar | Format::TarGz | Format::TarOther => {
            check_tar_limits(path, format)?;
            let target = target.canonicalize().map_err(error_text)?;
            walk_tar(path, format, false, |mut entry| {
                counts.add(entry.size())?;
                let is_unpacked = entry.unpack_in(&target).map_err(error_text)?;
                skipped_count += usize::from(!is_unpacked);

                Ok(())
            })?;
        }
        Format::Gz => gunzip(path, target, &mut counts)?,
        Format::SevenZ => {
            let run_7z =
                |arguments: &[&std::ffi::OsStr]| run_program(("7z", "p7zip-full"), arguments);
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
            let run_unrar =
                |arguments: &[&std::ffi::OsStr]| run_program(("unrar", "unrar"), arguments);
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

/// Разжимает `.gz` в файл `target` и останавливается, если вышло больше предела `counts`.
fn gunzip(path: &Path, target: &Path, counts: &mut ArchiveCounts) -> Result<(), String> {
    let error_text = |error: std::io::Error| error.to_string();
    let file = BufReader::new(File::open(path).map_err(error_text)?);
    let mut out = File::create(target).map_err(error_text)?;
    let mut decompressed = GzMembers::new(file).take(counts.budget + 1);
    let unpacked_size = std::io::copy(&mut decompressed, &mut out).map_err(error_text)?;

    counts.add(unpacked_size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_is_named_only_for_a_missing_program() {
        let name = "viewers::archive::tests::package_is_named_only_for_a_missing_program";
        let programs = crate::infra::util::TempDir::new("unpack-programs");
        let fake = programs.join("7z");
        fs::write(
            &fake,
            "#!/bin/sh\nprintf '\\nархив повреждён\\n' >&2\nexit 2\n",
        )
        .unwrap();
        crate::platform::set_mode(&fake, 0o755).unwrap();
        let prefix = format!("PATH={}", programs.display());
        if !crate::infra::util::is_rerun(&prefix, name) {
            return;
        }
        let archive = programs.join("a.7z");
        fs::write(&archive, "не архив").unwrap();
        let error = |format| unpack(&archive, format, &programs.join("out")).unwrap_err();
        assert_eq!(error(Format::SevenZ), "архив повреждён");
        let package = "(пакет unrar)";
        assert!(error(Format::Rar).contains(package));
        // Программа есть, но не запускается: пакет ставить незачем.
        let broken = PathBuf::from(std::env::var_os("PATH").unwrap()).join("unrar");
        fs::write(&broken, "#!/нет/оболочки\n").unwrap();
        crate::platform::set_mode(&broken, 0o755).unwrap();
        assert!(!error(Format::Rar).contains(package));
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
        let mut bytes = Vec::new();
        for &(name, kind, size, data_size) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_path(name).unwrap();
            header.set_entry_type(kind);
            header.set_size(size);
            header.set_mode(0o644);
            header.set_cksum();
            bytes.extend_from_slice(header.as_bytes());
            bytes.resize(bytes.len() + data_size.div_ceil(512) * 512, 0);
        }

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
            "после распаковки больше 10 Б: похоже на архив-бомбу"
        );
        let mut counts = ArchiveCounts::with_budget(u64::MAX);
        let outcome = (0..=MAX_ENTRIES).try_for_each(|_| counts.add(0));
        assert_eq!(
            outcome.unwrap_err(),
            format!("в архиве больше {MAX_ENTRIES} файлов")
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
        let list_error = list(&archive, Format::Tar).err().unwrap_or_default();
        let extraction = extract(&archive, Format::Tar, &target);

        assert!(
            list_error.ends_with("похоже на архив-бомбу"),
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
        let header_error = list(&archive, Format::Tar).err();
        assert_eq!(header_error.as_deref(), Some(t(UiText::ArchiveHugeHeader)));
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
        assert!(!target.exists());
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

    #[test]
    fn every_part_of_a_glued_gz_is_unpacked() {
        let directory = crate::infra::util::TempDir::new("gz-parts");
        let gz_member = |bytes: &[u8]| {
            let mut encoder = flate2::write::GzEncoder::new(Vec::new(), Default::default());
            std::io::Write::write_all(&mut encoder, bytes).unwrap();
            encoder.finish().unwrap()
        };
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
        assert_eq!(list(&archive, Format::TarGz).unwrap().count, 2);
    }

    #[test]
    fn sizes_are_read_from_7z_and_unrar_lists() {
        let listing_7z = "Path = a.7z\nType = 7z\nPhysical Size = 300\n\n----------\n\
            Path = a.txt\nSize = 1000\nPacked Size = 20\n\nPath = b\nSize = 0\nFolder = +\n";
        assert_eq!(sizes(listing_7z, "Size = ").collect::<Vec<_>>(), [1000, 0]);
        let listing_rar = "Archive: a.rar\n\n        Name: a.txt\n        Type: File\n        \
            Size: 1000\n Packed size: 20\n";
        assert_eq!(sizes(listing_rar, "Size: ").collect::<Vec<_>>(), [1000]);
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
        let Ok(mut xz) = Command::new("xz")
            .args(["-c"])
            .stdin(Stdio::piped())
            .stdout(File::create(&archive).unwrap())
            .spawn()
        else {
            return eprintln!("нет системного xz: тест пропущен");
        };
        std::io::Write::write_all(&mut xz.stdin.take().unwrap(), &tar_bytes).unwrap();
        assert!(xz.wait().unwrap().success());
        let contents = list(&archive, Format::TarOther);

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
        // zip с файлом в папке.
        let zip_archive = directory.join("код.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zip_archive).unwrap());
        writer
            .start_file("src/a.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut writer, b"hello").unwrap();
        writer.finish().unwrap();
        assert_eq!(format(&zip_archive), Some(Format::Zip));
        let contents = list(&zip_archive, Format::Zip).unwrap();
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
        assert_eq!(list(&tar_archive, Format::TarGz).unwrap().count, 1);
        let target = super::target(&tar_archive);
        assert_eq!(target, directory.join("data"));
        extract(&tar_archive, Format::TarGz, &target).unwrap();
        assert_eq!(fs::read_to_string(target.join("b.txt")).unwrap(), "abc");
        assert_eq!(format(Path::new("a.rar")), Some(Format::Rar));
        assert!(list(Path::new("a.rar"), Format::Rar).is_err());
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
        let programs = std::env::temp_dir().join("pepe-7z-outside-utf8");
        if !crate::infra::util::is_rerun(&format!("PATH={}:$PATH", programs.display()), name) {
            return;
        }
        fs::create_dir_all(&programs).unwrap();
        let script = "#!/bin/sh\n[ \"$1\" = x ] && : > \"${4#-o}/готово\"; exit 0\n";
        fs::write(programs.join("7z"), script).unwrap();
        crate::platform::set_mode(&programs.join("7z"), 0o755).unwrap();
        let directory = crate::infra::util::TempDir::new("7z");
        let archive = directory.join("a.7z");
        fs::write(&archive, "архив").unwrap();
        let target = directory.join(crate::platform::os_str(b"\xff"));
        extract(&archive, Format::SevenZ, &target).unwrap();
        assert!(target.join("готово").exists());
        fs::remove_dir_all(&programs).unwrap();
    }
}
