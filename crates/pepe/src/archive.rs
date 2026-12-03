//! Архивы во вкладке: список содержимого и распаковка в папку рядом. zip и tar (с gzip)
//! читаются сами; tar.xz, tar.bz2, tar.zst - через системный `tar`; 7z и rar - только
//! распаковка программами `7z` и `unrar`, если они стоят.

use std::{
    fs::{self, File},
    io::{BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Сколько файлов архива показывается в списке.
const SHOWN: usize = 20_000;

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

/// Содержимое архива: файлы (путь внутри, размер) и сколько их всего.
pub struct Listing {
    /// Путь файла в архиве и подпись его размера.
    pub entries: Vec<(String, String)>,
    pub count: usize,
    pub size: u64,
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

/// Список содержимого: вызывать не из UI-потока. `Err` - текст, почему предпросмотра нет.
pub fn list(path: &Path, format: Format) -> Result<Listing, String> {
    let mut entries = Vec::new();
    let mut add = |name: String, size: u64, dir: bool| {
        if !dir {
            entries.push((name, size));
        }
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
                add(name, entry.size(), entry.is_dir());
            }
        }
        Format::Tar | Format::TarGz => {
            let file = BufReader::new(File::open(path).map_err(|error| error.to_string())?);
            let reader: Box<dyn Read> = match format {
                Format::TarGz => Box::new(flate2::read::GzDecoder::new(file)),
                _ => Box::new(file),
            };
            let mut tar = tar::Archive::new(reader);
            for entry in tar.entries().map_err(|error| error.to_string())? {
                let entry = entry.map_err(|error| error.to_string())?;
                let name = entry.path().map_err(|error| error.to_string())?;
                let dir = entry.header().entry_type().is_dir();
                add(
                    name.to_string_lossy().into_owned(),
                    entry.header().size().unwrap_or(0),
                    dir,
                );
            }
        }
        Format::TarOther => {
            let listed = Command::new("tar")
                .arg("-tvf")
                .arg(path)
                .stderr(Stdio::piped())
                .output()
                .map_err(|error| format!("tar: {error}"))?;
            if !listed.status.success() {
                let error = String::from_utf8_lossy(&listed.stderr);
                return Err(error
                    .lines()
                    .next()
                    .unwrap_or("tar не прочитал архив")
                    .to_owned());
            }
            // `-rw-r--r-- user/group 1234 2024-01-01 12:00 путь`
            for line in String::from_utf8_lossy(&listed.stdout).lines() {
                let parts: Vec<&str> = line
                    .splitn(6, char::is_whitespace)
                    .filter(|part| !part.is_empty())
                    .collect();
                let size = parts.get(2).and_then(|size| size.parse().ok()).unwrap_or(0);
                let name = line
                    .split_whitespace()
                    .skip(5)
                    .collect::<Vec<_>>()
                    .join(" ");
                add(name, size, line.starts_with('d'));
            }
        }
        Format::Gz => return Err("сжатый файл, не архив: распаковка даст один файл".into()),
        Format::SevenZ => return Err("архивы 7z читаются только распаковкой".into()),
        Format::Rar => return Err("архивы RAR читаются только распаковкой".into()),
    }
    let (count, size) = (entries.len(), entries.iter().map(|(_, size)| size).sum());
    entries.sort();
    entries.truncate(SHOWN);
    let entries = (entries.into_iter())
        .map(|(name, bytes)| (name, self::size(bytes)))
        .collect();

    Ok(Listing {
        entries,
        count,
        size,
    })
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
    let stem = if stem.is_empty() { "архив" } else { stem };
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

/// Распаковывает архив в `target`: вызывать не из UI-потока.
pub fn extract(path: &Path, format: Format, target: &Path) -> Result<(), String> {
    let text = |error: std::io::Error| error.to_string();
    let run = |program: &str, args: &[&std::ffi::OsStr]| {
        let done = Command::new(program)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => format!("нет программы {program}"),
                _ => format!("{program}: {error}"),
            })?;
        match done.status.success() {
            true => Ok(()),
            false => Err(String::from_utf8_lossy(&done.stderr)
                .lines()
                .next()
                .unwrap_or(program)
                .to_owned()),
        }
    };
    if format != Format::Gz {
        fs::create_dir_all(target).map_err(text)?;
    }
    match format {
        Format::Zip => {
            let file = BufReader::new(File::open(path).map_err(text)?);
            let mut zip = zip::ZipArchive::new(file).map_err(|error| error.to_string())?;
            // Пути, уходящие за папку (`../`), архив не распаковывает.
            zip.extract(target).map_err(|error| error.to_string())
        }
        Format::Tar | Format::TarGz => {
            let file = BufReader::new(File::open(path).map_err(text)?);
            let reader: Box<dyn Read> = match format {
                Format::TarGz => Box::new(flate2::read::GzDecoder::new(file)),
                _ => Box::new(file),
            };
            tar::Archive::new(reader).unpack(target).map_err(text)
        }
        Format::TarOther => run(
            "tar",
            &[
                "-xf".as_ref(),
                path.as_os_str(),
                "-C".as_ref(),
                target.as_os_str(),
            ],
        ),
        Format::Gz => {
            let file = BufReader::new(File::open(path).map_err(text)?);
            let mut out = File::create(target).map_err(text)?;
            std::io::copy(&mut flate2::read::GzDecoder::new(file), &mut out)
                .map(|_| ())
                .map_err(text)
        }
        Format::SevenZ => {
            let out = format!("-o{}", target.display());
            run(
                "7z",
                &["x".as_ref(), "-y".as_ref(), path.as_os_str(), out.as_ref()],
            )
            .map_err(|error| format!("{error} (пакет p7zip-full)"))
        }
        Format::Rar => run(
            "unrar",
            &[
                "x".as_ref(),
                "-o-".as_ref(),
                path.as_os_str(),
                target.as_os_str(),
            ],
        )
        .map_err(|error| format!("{error} (пакет unrar)")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_like_a_file_manager() {
        assert_eq!(size(512), "512 Б");
        assert_eq!(size(1536), "1.5 КБ");
        assert_eq!(size(56 << 20), "56.0 МБ");
    }

    #[test]
    fn zip_and_tar_gz_are_listed_and_extracted_next_to_the_archive() {
        let place = std::env::temp_dir().join(format!("pepe-archive-{}", std::process::id()));
        let _ = fs::remove_dir_all(&place);
        fs::create_dir_all(&place).unwrap();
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
        let _ = fs::remove_dir_all(&place);
    }
}
