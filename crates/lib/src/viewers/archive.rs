//! Архивы во вкладке: список содержимого и распаковка в папку рядом. zip и tar (с gzip)
//! читаются сами; tar.xz, tar.bz2, tar.zst - разжатые системными `xz`, `bzip2`, `zstd`;
//! 7z и rar - только распаковка программами `7z` и `unrar`, если они стоят. Архив-бомба
//! отсекается пределами размера, числа файлов и сжатия до записи на диск.

use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

use flate2::bufread::GzDecoder;

use crate::infra::process;
use crate::text::{Phrase, UiText, t};

/// Срок распаковки системной программой.
const UNPACK: Duration = Duration::from_secs(600);

/// Сколько файлов архива показывается в списке.
const MAX_LISTED: usize = 20_000;

/// Предел распакованного размера архива, байт.
const MAX_UNPACKED_SIZE: u64 = 16 << 30;
/// Предел числа файлов и папок в архиве.
const MAX_ENTRIES: usize = 200_000;
/// Предел сжатия: распакованное больше сжатого в `MAX_COMPRESSION_RATIO` раз и больше `MIN_RATIO_CHECK_SIZE` байт - архив-бомба.
const MAX_COMPRESSION_RATIO: u64 = 200;
const MIN_RATIO_CHECK_SIZE: u64 = 256 << 20;
/// Предел служебной записи tar (длинное имя, заголовок pax), байт: она читается в память.
const MAX_HEADER_SIZE: u64 = 1 << 20;

/// Формат архива.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Zip,
    Tar,
    TarGz,
    /// tar, сжатый xz, bzip2 или zstd: через системный `tar`.
    TarOther,
    Gz,
    SevenZ,
    Rar,
}

/// Содержимое архива: файлы (путь внутри, размер) и сколько их всего.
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
fn unpacker(path: &Path) -> &'static str {
    let name = path.to_string_lossy().to_ascii_lowercase();
    match () {
        _ if name.ends_with(".xz") || name.ends_with(".txz") => "xz",
        _ if name.ends_with(".zst") || name.ends_with(".tzst") => "zstd",
        _ => "bzip2",
    }
}

/// Внешняя программа, без которой архив `path` формата `format` не читается или не
/// распаковывается, и расширение таких архивов; `None` - программа не нужна.
pub fn program(path: &Path, format: Format) -> Option<(&'static str, &'static str)> {
    match format {
        Format::TarOther => Some(match unpacker(path) {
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
    let ends = |tails: &[&str]| tails.iter().any(|tail| name.ends_with(tail));

    Some(match () {
        _ if ends(&[".zip", ".jar", ".war", ".apk", ".whl", ".nupkg", ".xpi"]) => Format::Zip,
        _ if ends(&[".tar.gz", ".tgz"]) => Format::TarGz,
        _ if ends(&[
            ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tbz", ".tar.zst", ".tzst",
        ]) =>
        {
            Format::TarOther
        }
        _ if ends(&[".tar"]) => Format::Tar,
        _ if ends(&[".gz"]) => Format::Gz,
        _ if ends(&[".7z"]) => Format::SevenZ,
        _ if ends(&[".rar"]) => Format::Rar,
        _ => return None,
    })
}

/// Счёт файлов и байт архива против пределов.
struct ArchiveCounts {
    /// Сколько байт архив может дать при распаковке.
    budget: u64,
    files: usize,
    size: u64,
}

impl ArchiveCounts {
    fn of(path: &Path) -> Result<Self, String> {
        let packed = fs::metadata(path).map_err(|error| error.to_string())?.len();

        Ok(Self::with_budget(budget(packed)))
    }

    fn with_budget(budget: u64) -> Self {
        Self {
            budget,
            files: 0,
            size: 0,
        }
    }

    /// Ещё один файл в `size` байт; сверх пределов - отказ.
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

/// Сколько байт может дать при распаковке архив в `packed` байт.
fn budget(packed: u64) -> u64 {
    packed
        .saturating_mul(MAX_COMPRESSION_RATIO)
        .clamp(MIN_RATIO_CHECK_SIZE, MAX_UNPACKED_SIZE)
}

/// Первый байт каждой части `.gz`.
const GZ_MAGIC: u8 = 0x1f;

/// Разжатый `.gz` из одной или нескольких частей подряд (`cat a.gz b.gz`, `bgzip`). Нули и
/// прочее после последней части пропускаются, как в `gzip`.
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
/// вторым значением, после чтения её завершает `finish`.
fn tar_stream(path: &Path, format: Format) -> Result<(Box<dyn Read>, Option<Child>), String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    match format {
        Format::TarGz => Ok((Box::new(GzMembers::new(BufReader::new(file))), None)),
        Format::TarOther => {
            let mut unpacker = Command::new(unpacker(path))
                .arg("-dc")
                .stdin(file)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|error| format!("{}: {error}", unpacker(path)))?;
            match unpacker.stdout.take() {
                Some(output) => Ok((Box::new(output), Some(unpacker))),
                None => {
                    finish(Some(unpacker));
                    Err(t(UiText::NoUnpackOutput).into())
                }
            }
        }
        _ => Ok((Box::new(BufReader::new(file)), None)),
    }
}

fn finish(unpacker: Option<Child>) {
    if let Some(mut unpacker) = unpacker {
        let _ = unpacker.kill();
        let _ = unpacker.wait();
    }
}

/// Проходит записи tar `path`, отдавая каждую в `each`, пока он не откажет. `raw` - без
/// разбора служебных записей: так их размер виден до чтения в память.
fn walk_tar(
    path: &Path,
    format: Format,
    raw: bool,
    mut each: impl FnMut(tar::Entry<'_, Box<dyn Read>>) -> Result<(), String>,
) -> Result<(), String> {
    let (reader, unpacker) = tar_stream(path, format)?;
    let mut tar = tar::Archive::new(reader);
    let walked = tar
        .entries()
        .map_err(|error| error.to_string())
        .and_then(|entries| {
            for entry in entries.raw(raw) {
                each(entry.map_err(|error| error.to_string())?)?;
            }
            Ok(())
        });
    drop(tar);
    finish(unpacker);

    walked
}

/// Проверка tar до чтения списка и распаковки: служебные записи не длиннее `MAX_HEADER_LINE`, а
/// файлов и байт - не больше пределов.
fn check_tar_limits(path: &Path, format: Format) -> Result<(), String> {
    let (mut tally, mut headers) = (ArchiveCounts::of(path)?, 0);
    walk_tar(path, format, true, |entry| {
        let header = entry.header();
        let kind = header.entry_type();
        let service = kind.is_gnu_longname()
            || kind.is_gnu_longlink()
            || kind.is_pax_local_extensions()
            || kind.is_pax_global_extensions();
        if !service {
            return tally.add(header.size().unwrap_or(0));
        }
        headers += 1;
        match (header.entry_size().unwrap_or(u64::MAX), headers) {
            (size, _) if size > MAX_HEADER_SIZE => Err(t(UiText::ArchiveHugeHeader).into()),
            (_, headers) if headers > MAX_ENTRIES => {
                Err(Phrase::ArchiveFiles(MAX_ENTRIES).to_string())
            }
            _ => Ok(()),
        }
    })
}

/// Список содержимого: вызывать не из UI-потока. `Err` - текст, почему предпросмотра нет.
pub fn list(path: &Path, format: Format) -> Result<ArchiveContents, String> {
    let mut tally = ArchiveCounts::of(path)?;
    let mut entries = Vec::new();
    let mut add = |name: String, size: u64, dir: bool| {
        tally.add(size)?;
        if !dir {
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
                add(name, entry.size(), entry.is_dir())?;
            }
        }
        Format::Tar | Format::TarGz | Format::TarOther => {
            check_tar_limits(path, format)?;
            walk_tar(path, format, false, |entry| {
                let name = entry.path().map_err(|error| error.to_string())?;
                let dir = entry.header().entry_type().is_dir();
                add(name.to_string_lossy().into_owned(), entry.size(), dir)
            })?;
        }
        Format::Gz => return Err(t(UiText::GzNotArchive).into()),
        Format::SevenZ => return Err(t(UiText::SevenZOnlyUnpack).into()),
        Format::Rar => return Err(t(UiText::RarOnlyUnpack).into()),
    }
    let (count, size) = (entries.len(), entries.iter().map(|(_, size)| size).sum());
    entries.sort();
    entries.truncate(MAX_LISTED);
    let entries = (entries.into_iter())
        .map(|(name, bytes)| (name, crate::infra::util::size(bytes)))
        .collect();

    Ok(ArchiveContents {
        entries,
        count,
        size,
    })
}

/// Папка для распаковки: рядом с архивом, по его имени без расширения; занятое имя - с `-2`...
pub fn target(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    let tails = [".tar.gz", ".tar.xz", ".tar.bz2", ".tar.zst"];
    let cut = tails
        .iter()
        .find(|tail| lower.ends_with(*tail))
        .map_or_else(
            || name.rfind('.').unwrap_or(name.len()),
            |tail| name.len() - tail.len(),
        );
    let stem = &name[..cut];
    let parent = path.parent().unwrap_or(Path::new("."));
    let stem = if stem.is_empty() {
        t(UiText::ArchiveStem)
    } else {
        stem
    };
    let mut target = parent.join(stem);
    let mut number = 2;
    while target.exists() {
        target = parent.join(format!("{stem}-{number}"));
        number += 1;
    }

    target
}

/// Имя из `target`: оно же на кнопке распаковки. Трогает диск: вызывать не из UI-потока.
pub fn target_name(path: &Path) -> String {
    let target = target(path);

    target
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Распаковывает архив в `target`: вызывать не из UI-потока. Папку (у `.gz` - файл) `target`
/// создаёт сама; после отказа она удаляется со всем распакованным: следующая попытка
/// распакует в то же имя.
pub fn extract(path: &Path, format: Format, target: &Path) -> Result<(), String> {
    let made = match format {
        Format::Gz => File::create_new(target).map(drop),
        _ => fs::create_dir(target),
    };
    made.map_err(|error| error.to_string())?;
    let unpacked = unpack(path, format, target);
    if unpacked.is_err() {
        let _ = match format {
            Format::Gz => fs::remove_file(target),
            _ => fs::remove_dir_all(target),
        };
    }

    unpacked
}

/// Размеры файлов из списка программы: числа после `key` в начале строки.
fn sizes<'a>(listed: &'a str, key: &'a str) -> impl Iterator<Item = u64> + 'a {
    (listed.lines())
        .filter_map(move |line| line.trim_start().strip_prefix(key)?.trim().parse().ok())
}

fn unpack(path: &Path, format: Format, target: &Path) -> Result<(), String> {
    let text = |error: std::io::Error| error.to_string();
    let run = |program: &str, args: &[&std::ffi::OsStr]| {
        let done = process::run(program, args, None, None, UNPACK)?;
        match done.success {
            true => Ok(done.output),
            false => Err(done
                .error_output
                .lines()
                .next()
                .unwrap_or(program)
                .to_owned()),
        }
    };
    let mut tally = ArchiveCounts::of(path)?;
    match format {
        Format::Zip => {
            let file = BufReader::new(File::open(path).map_err(text)?);
            let mut zip = zip::ZipArchive::new(file).map_err(|error| error.to_string())?;
            for index in 0..zip.len() {
                let entry = zip.by_index_raw(index).map_err(|error| error.to_string())?;
                tally.add(entry.size())?;
            }
            // Файл длиннее заявленного размера архив не распаковывает, как и пути, уходящие за
            // папку (`../`).
            zip.extract(target).map_err(|error| error.to_string())
        }
        Format::Tar | Format::TarGz | Format::TarOther => {
            check_tar_limits(path, format)?;
            let target = target.canonicalize().map_err(text)?;
            walk_tar(path, format, false, |mut entry| {
                tally.add(entry.size())?;
                entry.unpack_in(&target).map(drop).map_err(text)
            })
        }
        Format::Gz => gunzip(path, target, &mut tally),
        Format::SevenZ => {
            let seven = |args: &[&std::ffi::OsStr]| {
                run("7z", args).map_err(|error| missing_program_message(&error, "p7zip-full"))
            };
            let listed = seven(&["l".as_ref(), "-slt".as_ref(), path.as_os_str()])?;
            sizes(&listed, "Size = ").try_for_each(|size| tally.add(size))?;
            let out = format!("-o{}", target.display());
            seven(&["x".as_ref(), "-y".as_ref(), path.as_os_str(), out.as_ref()]).map(drop)
        }
        Format::Rar => {
            let rar = |args: &[&std::ffi::OsStr]| {
                run("unrar", args).map_err(|error| missing_program_message(&error, "unrar"))
            };
            let listed = rar(&["lt".as_ref(), "-p-".as_ref(), path.as_os_str()])?;
            sizes(&listed, "Size: ").try_for_each(|size| tally.add(size))?;
            let unpack = ["x", "-o-", "-p-"].map(std::ffi::OsStr::new);
            let unpack: Vec<_> = unpack
                .into_iter()
                .chain([path.as_os_str(), target.as_os_str()])
                .collect();
            rar(&unpack).map(drop)
        }
    }
}

/// Разжимает `.gz` в файл `target`, не дальше предела `tally`.
fn gunzip(path: &Path, target: &Path, tally: &mut ArchiveCounts) -> Result<(), String> {
    let text = |error: std::io::Error| error.to_string();
    let file = BufReader::new(File::open(path).map_err(text)?);
    let mut out = File::create(target).map_err(text)?;
    let mut unzipped = GzMembers::new(file).take(tally.budget + 1);
    let copied = std::io::copy(&mut unzipped, &mut out).map_err(text)?;

    tally.add(copied)
}

/// Отказ внешней программы с подсказкой, какой пакет её ставит.
fn missing_program_message(error: &str, package: &str) -> String {
    Phrase::NeedPackage {
        error: &error,
        package,
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_unpack_leaves_no_empty_folder() {
        let place = crate::infra::util::TempDir::new("unpack");
        let broken = place.join("broken.zip");
        fs::write(&broken, "не архив").unwrap();
        let target = place.join("broken");
        let failed = extract(&broken, Format::Zip, &target).is_err();
        let left = target.exists();

        assert!(failed);
        assert!(!left);
    }

    /// tar из записей: имя, вид и заявленный размер; данные - нули настоящей длины `data`.
    fn tar_of(entries: &[(&str, tar::EntryType, u64, usize)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for &(name, kind, size, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_path(name).unwrap();
            header.set_entry_type(kind);
            header.set_size(size);
            header.set_mode(0o644);
            header.set_cksum();
            bytes.extend_from_slice(header.as_bytes());
            bytes.resize(bytes.len() + data.div_ceil(512) * 512, 0);
        }

        bytes
    }

    #[test]
    fn budget_follows_the_packed_size_between_the_limits() {
        assert_eq!(budget(1), MIN_RATIO_CHECK_SIZE);
        assert_eq!(budget(10 << 20), (10 << 20) * MAX_COMPRESSION_RATIO);
        assert_eq!(budget(1 << 30), MAX_UNPACKED_SIZE);
        let mut tally = ArchiveCounts::with_budget(10);
        assert!(tally.add(10).is_ok());
        assert_eq!(
            tally.add(1).unwrap_err(),
            "после распаковки больше 10 Б: похоже на архив-бомбу"
        );
        let mut tally = ArchiveCounts::with_budget(u64::MAX);
        let counted = (0..=MAX_ENTRIES).try_for_each(|_| tally.add(0));
        assert_eq!(
            counted.unwrap_err(),
            format!("в архиве больше {MAX_ENTRIES} файлов")
        );
    }

    #[test]
    fn tar_declaring_too_much_is_refused_before_writing() {
        let place = crate::infra::util::TempDir::new("bomb");
        let bomb = place.join("bomb.tar");
        let file = tar::EntryType::Regular;
        fs::write(&bomb, tar_of(&[("a.txt", file, MAX_UNPACKED_SIZE + 1, 0)])).unwrap();
        let target = place.join("bomb");
        let listed = list(&bomb, Format::Tar).err().unwrap_or_default();
        let unpacked = extract(&bomb, Format::Tar, &target);

        assert!(listed.ends_with("похоже на архив-бомбу"), "{listed}");
        assert_eq!(unpacked.err(), Some(listed));
        assert!(!target.exists());
        // Длинное имя читается в память: больше предела - отказ до чтения.
        let long = tar::EntryType::GNULongName;
        fs::write(
            &bomb,
            tar_of(&[("././@LongLink", long, MAX_HEADER_SIZE + 1, 0)]),
        )
        .unwrap();
        let refused = list(&bomb, Format::Tar).err();
        assert_eq!(refused.as_deref(), Some(t(UiText::ArchiveHugeHeader)));
    }

    #[test]
    fn failed_unpack_removes_what_was_unpacked() {
        let place = crate::infra::util::TempDir::new("partial");
        let packed = place.join("partial.tar");
        let file = tar::EntryType::Regular;
        // Второй файл - внутри первого: распаковка завершается ошибкой после первого.
        let entries = [("a", file, 3, 3), ("a/b", file, 3, 3)];
        fs::write(&packed, tar_of(&entries)).unwrap();
        let target = place.join("partial");
        let failed = extract(&packed, Format::Tar, &target).is_err();

        assert!(failed);
        assert!(!target.exists());
    }

    #[test]
    fn gz_stops_at_the_limit() {
        let place = crate::infra::util::TempDir::new("gzbomb");
        let packed = place.join("zeros.gz");
        let mut gz =
            flate2::write::GzEncoder::new(File::create(&packed).unwrap(), Default::default());
        std::io::Write::write_all(&mut gz, &[0; 4096]).unwrap();
        gz.finish().unwrap();
        let target = place.join("zeros");
        let cut = gunzip(&packed, &target, &mut ArchiveCounts::with_budget(1000));

        assert!(cut.is_err());
        assert_eq!(fs::metadata(&target).unwrap().len(), 1001);
        assert!(gunzip(&packed, &target, &mut ArchiveCounts::with_budget(4096)).is_ok());
    }

    #[test]
    fn every_part_of_a_glued_gz_is_unpacked() {
        let place = crate::infra::util::TempDir::new("gz-parts");
        let part = |bytes: &[u8]| {
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), Default::default());
            std::io::Write::write_all(&mut gz, bytes).unwrap();
            gz.finish().unwrap()
        };
        let packed = place.join("a.gz");
        let target = place.join("a");
        // Последняя часть `bgzip` пуста; за ней бывают нули до края блока.
        let parts = [
            part(b"one "),
            part(b""),
            part(b"two"),
            part(b""),
            vec![0; 512],
        ];
        fs::write(&packed, parts.concat()).unwrap();
        extract(&packed, Format::Gz, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"one two");
        // tar, разрезанный между частями.
        let tar = tar_of(&[
            ("a", tar::EntryType::Regular, 3, 3),
            ("b", tar::EntryType::Regular, 3, 3),
        ]);
        let packed = place.join("b.tar.gz");
        let (head, tail) = tar.split_at(700);
        fs::write(&packed, [part(head), part(tail)].concat()).unwrap();
        assert_eq!(list(&packed, Format::TarGz).unwrap().count, 2);
    }

    #[test]
    fn sizes_are_read_from_7z_and_unrar_lists() {
        let seven = "Path = a.7z\nType = 7z\nPhysical Size = 300\n\n----------\n\
            Path = a.txt\nSize = 1000\nPacked Size = 20\n\nPath = b\nSize = 0\nFolder = +\n";
        assert_eq!(sizes(seven, "Size = ").collect::<Vec<_>>(), [1000, 0]);
        let rar = "Archive: a.rar\n\n        Name: a.txt\n        Type: File\n        \
            Size: 1000\n Packed size: 20\n";
        assert_eq!(sizes(rar, "Size: ").collect::<Vec<_>>(), [1000]);
    }

    #[test]
    fn failed_gz_leaves_no_cut_file() {
        let place = crate::infra::util::TempDir::new("gunzip");
        let broken = place.join("broken.txt.gz");
        fs::write(&broken, "не gzip").unwrap();
        let target = place.join("broken.txt");
        let failed = extract(&broken, Format::Gz, &target).is_err();
        let left = target.exists();

        assert!(failed);
        assert!(!left);
    }

    #[test]
    fn target_drops_the_archive_extension_in_any_case() {
        let place = Path::new("/нет-такого-каталога");
        assert_eq!(target(&place.join("Data.TAR.GZ")), place.join("Data"));
        assert_eq!(target(&place.join("a.b.zip")), place.join("a.b"));
        assert_eq!(target(&place.join("README")), place.join("README"));
        assert_eq!(target(&place.join(".zip")), place.join("архив"));
    }

    #[test]
    fn tar_xz_is_listed_through_xz_with_names_and_sizes_intact() {
        let place = crate::infra::util::TempDir::new("tarxz");
        let mut plain = Vec::new();
        let mut tar = tar::Builder::new(&mut plain);
        let mut header = tar::Header::new_gnu();
        header.set_size(1536);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, "a  b.txt", &[0u8; 1536][..])
            .unwrap();
        tar.into_inner().unwrap();
        let packed = place.join("data.tar.xz");
        let Ok(mut xz) = Command::new("xz")
            .args(["-c"])
            .stdin(Stdio::piped())
            .stdout(File::create(&packed).unwrap())
            .spawn()
        else {
            return eprintln!("нет системного xz: тест пропущен");
        };
        std::io::Write::write_all(&mut xz.stdin.take().unwrap(), &plain).unwrap();
        assert!(xz.wait().unwrap().success());
        let listed = list(&packed, Format::TarOther);

        assert_eq!(format(&packed), Some(Format::TarOther));
        let listed = listed.unwrap();
        assert_eq!(
            listed.entries,
            [("a  b.txt".to_owned(), "1.5 КБ".to_owned())]
        );
        assert_eq!(listed.size, 1536);
        let target = place.join("data");
        extract(&packed, Format::TarOther, &target).unwrap();
        assert_eq!(fs::metadata(target.join("a  b.txt")).unwrap().len(), 1536);
    }

    #[test]
    fn zip_and_tar_gz_are_listed_and_extracted_next_to_the_archive() {
        let place = crate::infra::util::TempDir::new("archive");
        // zip с файлом в папке.
        let zipped = place.join("код.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zipped).unwrap());
        writer
            .start_file("src/a.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut writer, b"hello").unwrap();
        writer.finish().unwrap();
        assert_eq!(format(&zipped), Some(Format::Zip));
        let listing = list(&zipped, Format::Zip).unwrap();
        assert_eq!(
            listing.entries,
            [("src/a.txt".to_owned(), "5 Б".to_owned())]
        );
        let target = target(&zipped);
        assert_eq!(target, place.join("код"));
        extract(&zipped, Format::Zip, &target).unwrap();
        assert_eq!(
            fs::read_to_string(target.join("src/a.txt")).unwrap(),
            "hello"
        );
        // Занятое имя - со вторым номером.
        assert_eq!(super::target(&zipped), place.join("код-2"));
        // tar.gz.
        let packed = place.join("data.tar.gz");
        let gz = flate2::write::GzEncoder::new(File::create(&packed).unwrap(), Default::default());
        let mut tar = tar::Builder::new(gz);
        let mut header = tar::Header::new_gnu();
        header.set_size(3);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, "b.txt", &b"abc"[..]).unwrap();
        tar.into_inner().unwrap().finish().unwrap();
        assert_eq!(format(&packed), Some(Format::TarGz));
        assert_eq!(list(&packed, Format::TarGz).unwrap().count, 1);
        let target = super::target(&packed);
        assert_eq!(target, place.join("data"));
        extract(&packed, Format::TarGz, &target).unwrap();
        assert_eq!(fs::read_to_string(target.join("b.txt")).unwrap(), "abc");
        assert_eq!(format(Path::new("a.rar")), Some(Format::Rar));
        assert!(list(Path::new("a.rar"), Format::Rar).is_err());
    }
}
