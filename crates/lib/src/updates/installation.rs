//! Установленные версии: каталог `versions`, в котором каждая лежит целиком в каталоге со своим
//! номером, и команда `pepe` - ссылка на программу одной из них.

use pepe_core::visible_path;
use std::{
    fs::{self, File, TryLockError},
    io,
    path::{Component, Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

use flate2::read::GzDecoder;
use semver::Version;

use super::{Description, UpdateError, download::download};
use crate::{
    infra::{failure::Failure, process},
    platform,
    text::{Phrase, shown},
};

/// Файл в каталоге версий: пока он заперт, другая установка ждёт. Замок пропадает вместе с
/// процессом.
const LOCK_FILE: &str = ".lock";

/// Конец имени каталога, в который качается и распаковывается версия.
const UNFINISHED: &str = ".pepe-update";

/// Программа в каталоге версии.
const PROGRAM: &str = "pepe";

/// Сколько ждать, пока кончится другая установка: сама она занимает секунды.
const LOCK_TIMEOUT: Duration = Duration::from_secs(60);
const LOCK_RETRY_DELAY: Duration = Duration::from_millis(100);

/// Срок пробного запуска новой версии.
const TRIAL_TIMEOUT: Duration = Duration::from_secs(20);
/// Файл, который ещё держит открытым чужой запуск, система не исполняет: попытка повторяется.
const TRIAL_COUNT: usize = 5;
const TRIAL_RETRY_DELAY: Duration = Duration::from_millis(100);

#[derive(Clone, Debug, PartialEq)]
pub struct Installation {
    /// Каталог версий.
    versions: PathBuf,
    /// Команда `pepe`: ссылка на программу версии.
    link: PathBuf,
}

impl Installation {
    /// Установка, из которой запущена эта программа; `None` - программа собрана из исходников и
    /// лежит не в каталоге версий.
    pub fn of_running_program() -> Option<Self> {
        let link = platform::user_programs()?.join(PROGRAM);

        Self::of_program(&std::env::current_exe().ok()?, link)
    }

    /// Каталог версий берётся от самой программы: у меню приложений и терминала `XDG_DATA_HOME`
    /// может различаться.
    pub(super) fn of_program(program: &Path, link: PathBuf) -> Option<Self> {
        let directory = program.parent()?;
        let versions = directory.parent()?;
        Version::parse(directory.file_name()?.to_str()?).ok()?;

        (versions.file_name()? == "versions").then(|| Installation {
            versions: versions.to_owned(),
            link,
        })
    }

    pub fn versions(&self) -> &Path {
        &self.versions
    }

    pub fn link(&self) -> &Path {
        &self.link
    }

    /// Версия, на которую ведёт команда `pepe`; `None` - команды нет, или она ведёт не в каталог
    /// версий.
    pub fn linked_version(&self) -> Option<Version> {
        let program = self.link.parent()?.join(fs::read_link(&self.link).ok()?);
        let directory = program.parent()?;
        let version = Version::parse(directory.file_name()?.to_str()?).ok()?;
        // Путь установщика может идти через ссылку (`/home` на `/var/home`), а путь запущенной
        // программы система уже раскрыла.
        let versions = directory.parent()?.canonicalize().ok()?;
        let is_own = versions == self.versions.canonicalize().ok()?;

        (program.file_name()? == PROGRAM && is_own).then_some(version)
    }

    fn directory_of(&self, version: &Version) -> PathBuf {
        self.versions.join(version.to_string())
    }

    /// Скачивает архив версии `description` и возвращает его путь; остальное - как у
    /// `download::download`. Архив лежит в своём каталоге: его удаляет `install`, а оставшийся от
    /// закрытого окна - следующая загрузка.
    pub fn download(
        &self,
        description: &Description,
        find_program: &dyn Fn(&str) -> Option<PathBuf>,
        report: &dyn Fn(u64),
        is_needed: &dyn Fn() -> bool,
    ) -> Result<PathBuf, UpdateError> {
        let directory = self.new_download_directory(&description.version)?;
        let archive = directory.join("pepe.tar.gz");
        let result = download(description, &archive, find_program, report, is_needed);
        if result.is_err() {
            let _ = fs::remove_dir_all(&directory);
        }

        result.map(|()| archive)
    }

    /// Создаёт пустой каталог, в который качается версия `version`. У каждой попытки он свой:
    /// отменённая удаляет за собой, когда новая уже идёт.
    fn new_download_directory(&self, version: &Version) -> Result<PathBuf, UpdateError> {
        self.remove_abandoned();
        static ATTEMPTS: AtomicU64 = AtomicU64::new(0);
        let attempt = ATTEMPTS.fetch_add(1, Ordering::Relaxed);
        let name = format!(".{version}.{attempt}.{}{UNFINISHED}", std::process::id());
        let directory = self.versions.join(name);
        remove_directory(&directory)?;
        fs::create_dir(&directory)?;

        Ok(directory)
    }

    /// Удаляет недокачанное процессами, которых уже нет.
    fn remove_abandoned(&self) {
        for name in self.entries() {
            let process = (name.strip_prefix('.'))
                .and_then(|name| name.strip_suffix(UNFINISHED)?.rsplit_once('.'))
                .and_then(|(_, process)| process.parse().ok());
            if process.is_some_and(|process| !platform::is_process_alive(process)) {
                let _ = fs::remove_dir_all(self.versions.join(name));
            }
        }
    }

    /// Имена в каталоге версий; не в UTF-8 здесь только чужие.
    pub(super) fn entries(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.versions).into_iter().flatten().flatten();

        entries
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect()
    }

    fn lock(&self) -> Result<File, UpdateError> {
        let path = self.versions.join(LOCK_FILE);
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        let started_at = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::WouldBlock) if started_at.elapsed() < LOCK_TIMEOUT => {
                    thread::sleep(LOCK_RETRY_DELAY);
                }
                Err(TryLockError::WouldBlock) => return Err(UpdateError::Busy),
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
        }
    }

    /// Ставит версию `version` из архива, который дал `download`, и переводит на неё команду
    /// `pepe`. Архив вместе с его каталогом удаляется при любом итоге. Прежняя версия цела при
    /// любом отказе. Версия старее той, на которую ведёт команда, не ставится: её успели обновить
    /// из другого окна.
    pub fn install(&self, version: &Version, archive: &Path) -> Result<(), UpdateError> {
        let result = self.install_from(version, archive);
        if let Some(directory) = archive.parent() {
            let _ = fs::remove_dir_all(directory);
        }

        result
    }

    fn install_from(&self, version: &Version, archive: &Path) -> Result<(), UpdateError> {
        let _lock = self.lock()?;
        let previous = self.linked_version().ok_or(UpdateError::NotInstalled)?;
        if previous >= *version {
            return Ok(());
        }
        let directory = self.directory_of(version);
        // Каталог мог остаться от прерванной установки: годится только тот, что запускается.
        if try_program(&directory, version).is_err() {
            let unpacked = archive.with_extension("unpacked");
            unpack(archive, &unpacked)?;
            try_program(&unpacked, version)?;
            remove_directory(&directory)?;
            fs::rename(&unpacked, &directory)?;
            sync_directory(&self.versions)?;
        }
        self.point_link_at(&directory.join(PROGRAM))?;
        self.remove_old(&[version, &previous]);

        Ok(())
    }

    /// Заменяет ссылку новой: команда `pepe` есть всегда.
    pub(super) fn point_link_at(&self, program: &Path) -> io::Result<()> {
        let temporary = self
            .link
            .with_file_name(format!(".{PROGRAM}.{}{UNFINISHED}", std::process::id()));
        let _ = fs::remove_file(&temporary);
        platform::symlink(program, &temporary)?;
        if let Err(error) = fs::rename(&temporary, &self.link) {
            let _ = fs::remove_file(&temporary);

            return Err(error);
        }

        self.link.parent().map_or(Ok(()), sync_directory)
    }

    /// Удаляет все версии, кроме `kept_versions` и тех, из которых запущено окно: оно берёт
    /// грамматики рядом со своей программой.
    fn remove_old(&self, kept_versions: &[&Version]) {
        let running_programs = platform::running_programs();
        for name in self.entries() {
            let directory = self.versions.join(&name);
            let is_old =
                Version::parse(&name).is_ok_and(|version| !kept_versions.contains(&&version));
            let is_running = || {
                running_programs
                    .iter()
                    .any(|program| program.starts_with(&directory))
            };
            if is_old
                && !is_running()
                && let Err(error) = fs::remove_dir_all(&directory)
            {
                log!("версия {name} не удалена: {error}");
            }
        }
    }
}

/// Удаляет каталог, если он есть.
fn remove_directory(directory: &Path) -> io::Result<()> {
    match fs::remove_dir_all(directory) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn sync_directory(directory: &Path) -> io::Result<()> {
    File::open(directory)?.sync_all()
}

/// Запускает программу из каталога версии `version`: она обязана назвать этот номер.
fn try_program(directory: &Path, version: &Version) -> Result<(), UpdateError> {
    let program = directory.join(PROGRAM);
    let run = || {
        let mut command = Command::new(&program);
        command.arg("--version");

        process::output_of(command, None, TRIAL_TIMEOUT)
    };
    let mut result = run();
    for _ in 1..TRIAL_COUNT {
        if result.is_ok() || !program.is_file() {
            break;
        }
        thread::sleep(TRIAL_RETRY_DELAY);
        result = run();
    }
    let output = result.map_err(UpdateError::DoesNotStart)?;
    let number = output.split_whitespace().nth(1).map(Version::parse);

    match number {
        Some(Ok(number)) if number == *version => Ok(()),
        _ => {
            let program = Phrase::ProgramFailed(shown(visible_path(&program)));

            Err(UpdateError::DoesNotStart(Failure::new(
                program,
                output.trim(),
            )))
        }
    }
}

/// Распаковывает архив версии в новый каталог `target` без общей директории архива и сбрасывает на диск
/// каждый файл и каталог: иначе после пропажи питания ссылка вела бы на пустой файл.
fn unpack(archive: &Path, target: &Path) -> Result<(), UpdateError> {
    remove_directory(target)?;
    fs::create_dir(target)?;
    let mut archive = tar::Archive::new(GzDecoder::new(File::open(archive)?));
    let mut directories = vec![target.to_owned()];
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        let mut parts = path.components();
        parts.next();
        let inner = parts.as_path();
        let is_inside = inner
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
        if !is_inside {
            return Err(UpdateError::BadArchive);
        }
        if inner == Path::new("") {
            continue;
        }
        let path = target.join(inner);
        if entry.header().entry_type().is_dir() {
            fs::create_dir_all(&path)?;
            directories.push(path);
            continue;
        }
        // Через ссылку следующая запись легла бы вне каталога версии.
        if !entry.header().entry_type().is_file() {
            return Err(UpdateError::BadArchive);
        }
        entry.unpack(&path)?;
        File::open(&path)?.sync_all()?;
    }

    directories
        .iter()
        .try_for_each(|directory| sync_directory(directory))
        .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::util::TempDir;

    /// Отменённая загрузка убирает за собой, когда новая той же версии уже идёт: у новой свой
    /// каталог.
    #[test]
    fn cancelled_attempt_does_not_touch_the_next_one() {
        let versions = TempDir::new("update-attempts");
        let installation = Installation {
            versions: versions.to_path_buf(),
            link: versions.join("pepe"),
        };
        let version = Version::new(1, 2, 3);
        let [cancelled, next] =
            [(), ()].map(|()| installation.new_download_directory(&version).unwrap());
        fs::remove_dir_all(&cancelled).unwrap();
        assert!(next.is_dir());
    }
}
