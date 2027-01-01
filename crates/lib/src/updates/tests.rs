//! Проверка, загрузка и установка версии настоящими файлами, замками и процессами. Выпуски лежат в
//! каталоге теста, `curl` берёт их по адресам `file://`; подписаны они тестовым ключом. После
//! каждого отказа прежняя версия обязана запускаться.

use std::{
    cell::RefCell,
    fs,
    io::Read,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{
        Barrier,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use flate2::write::GzEncoder;

use super::{
    Description, Installation, Source, UpdateError, Version, changelog::Release, download::refusal,
};
use crate::{
    infra::{
        failure::Failure,
        process,
        util::{TempDir, write_program},
    },
    platform::{self, shell::quoted},
    text::Phrase,
};

/// Тестовая пара ключей: выпусков ею не подписывают.
const TEST_KEY: &str = include_str!("test_keys/test-only.key");
const TEST_PUBLIC_KEY: &str = include_str!("test_keys/test-only.pub");
/// Другая тестовая пара: её подпись для первой чужая.
const OTHER_KEY: &str = include_str!("test_keys/other-only.key");

const OLD: &str = "1.0.0-beta.1";
const NEW: &str = "1.0.0-beta.2";

/// Архив и описание версии `version` в каталоге `releases`, подписанное ключом `key`.
struct FakeRelease<'a> {
    version: &'a str,
    /// Сценарий оболочки вместо программы.
    program: String,
    key: &'a str,
}

impl FakeRelease<'_> {
    fn new(version: &str) -> FakeRelease<'_> {
        FakeRelease {
            version,
            program: format!("echo 'pepe {version} (0123abc)'"),
            key: TEST_KEY,
        }
    }

    fn publish(&self, releases: &Path) {
        let name = format!("pepe-{}", self.version);
        let source = releases.join(&name);
        fs::create_dir_all(source.join("grammars")).unwrap();
        write_program(&source.join("pepe"), &self.program);
        fs::write(source.join("grammars/rust.so"), self.version).unwrap();
        let archive = releases.join(format!("{name}.tar.gz"));
        let tar = Command::new("tar")
            .arg("czf")
            .args([&archive, Path::new("-C"), releases, Path::new(&name)])
            .status();
        assert!(tar.unwrap().success());
        fs::remove_dir_all(source).unwrap();
        self.describe(releases, &archive);
    }

    fn describe(&self, releases: &Path, archive: &Path) {
        let sum = platform::sha256(archive, process::LOCAL_TIMEOUT).unwrap();
        let json = serde_json::json!({
            "version": self.version,
            "url": url(archive),
            "size": fs::metadata(archive).unwrap().len(),
            "sha256": sum,
            "releases": [
                {"version": self.version, "date": "2026-12-22", "changes": ["Новое", "Ещё"]},
                {"version": OLD, "date": "2026-12-21", "changes": ["Старое"]},
            ],
        });
        self.sign(releases, json.to_string().as_bytes());
    }

    /// Подписывает `json` и кладёт его описанием последнего выпуска.
    fn sign(&self, releases: &Path, json: &[u8]) {
        let key = minisign::SecretKeyBox::from_string(self.key).unwrap();
        let key = key.into_unencrypted_secret_key().unwrap();
        let signature = minisign::sign(None, &key, json, Some("тест"), None).unwrap();
        fs::write(releases.join("latest.json"), json).unwrap();
        fs::write(releases.join("latest.json.minisig"), signature.to_string()).unwrap();
    }
}

fn url(path: &Path) -> String {
    format!("file://{}", path.display())
}

fn version(number: &str) -> Version {
    Version::parse(number).unwrap()
}

fn find_program(name: &str) -> Option<PathBuf> {
    process::tool(name, Path::new("/nonexistent"))
}

/// Домашний каталог, где стоит версия `OLD` и на неё ведёт команда, и каталог выпусков.
struct Home {
    dir: TempDir,
    installation: Installation,
}

impl Home {
    fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let versions = dir.join("share/pepe/versions");
        for directory in [&versions.join(OLD), &dir.join("bin"), &dir.join("releases")] {
            fs::create_dir_all(directory).unwrap();
        }
        let program = versions.join(OLD).join("pepe");
        write_program(&program, &format!("echo 'pepe {OLD}'"));
        let link = dir.join("bin/pepe");
        platform::symlink(&program, &link).unwrap();
        let installation = Installation::of_program(&program, link).unwrap();

        Home { dir, installation }
    }

    fn releases(&self) -> PathBuf {
        self.dir.join("releases")
    }

    fn versions(&self) -> PathBuf {
        self.installation.versions().to_owned()
    }

    fn source(&self) -> Source {
        Source {
            url: url(&self.releases().join("latest.json")),
            public_key: TEST_PUBLIC_KEY.into(),
        }
    }

    fn latest(&self) -> Result<Description, UpdateError> {
        self.source().latest(&find_program)
    }

    fn download(&self, description: &Description) -> Result<PathBuf, UpdateError> {
        self.installation
            .download(description, &find_program, &|_| {}, &|| true)
    }

    fn update(&self) -> Result<(), UpdateError> {
        let description = self.latest()?;
        let archive = self.download(&description)?;

        self.installation.install(&description.version, &archive)
    }

    /// Что печатает команда `pepe`.
    fn command_output(&self) -> String {
        let link = self.installation.link();

        process::call(link, &["--version"], None, None, process::LOCAL_TIMEOUT).unwrap()
    }

    /// Имена в каталоге версий, кроме замка.
    fn names(&self) -> Vec<String> {
        let mut names = self.installation.entries();
        names.retain(|name| name != ".lock");
        names.sort();

        names
    }

    /// Стоит и запускается прежняя версия, от неудачи ничего не осталось.
    fn assert_untouched(&self) {
        assert_eq!(self.command_output(), format!("pepe {OLD}\n"));
        assert_eq!(self.names(), [OLD]);
    }
}

#[test]
fn new_version_is_checked_downloaded_and_installed() {
    let home = Home::new("update");
    FakeRelease::new(NEW).publish(&home.releases());
    let description = home.latest().unwrap();
    assert_eq!(description.version, version(NEW));
    let releases: Vec<&Release> = description.releases_after(&version(OLD)).collect();
    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].changes, ["Новое", "Ещё"]);
    assert_eq!(releases[0].date, Some((2026, 12, 22)));

    let reported = RefCell::new(Vec::new());
    let report = |size| reported.borrow_mut().push(size);
    let archive = (home.installation)
        .download(&description, &find_program, &report, &|| true)
        .unwrap();
    assert_eq!(reported.borrow().last(), Some(&description.size));
    home.installation
        .install(&description.version, &archive)
        .unwrap();
    assert_eq!(home.command_output(), format!("pepe {NEW} (0123abc)\n"));
    assert_eq!(home.installation.linked_version(), Some(version(NEW)));
    assert_eq!(home.names(), [OLD, NEW], "прежняя остаётся");
    let grammar = home.versions().join(NEW).join("grammars/rust.so");
    assert_eq!(fs::read_to_string(grammar).unwrap(), NEW);
    assert_eq!(fs::read_dir(home.dir.join("bin")).unwrap().count(), 1);
}

#[test]
fn foreign_signature_and_changed_description_are_refused() {
    let home = Home::new("update-signature");
    let foreign = FakeRelease {
        key: OTHER_KEY,
        ..FakeRelease::new(NEW)
    };
    foreign.publish(&home.releases());
    assert_eq!(home.latest(), Err(UpdateError::BadSignature));
    FakeRelease::new(NEW).publish(&home.releases());
    let file = home.releases().join("latest.json");
    let json = fs::read_to_string(&file).unwrap();
    fs::write(&file, json.replace(NEW, "1.0.0-beta.3")).unwrap();
    assert_eq!(home.latest(), Err(UpdateError::BadSignature));
    fs::write(home.releases().join("latest.json.minisig"), "не подпись").unwrap();
    assert_eq!(home.latest(), Err(UpdateError::BadSignature));
    FakeRelease::new(NEW).sign(&home.releases(), b"{\"version\": \"1\"}");
    assert_eq!(home.latest(), Err(UpdateError::BadDescription));
    home.assert_untouched();
}

#[test]
fn without_a_key_or_curl_nothing_is_asked() {
    let home = Home::new("update-no-curl");
    FakeRelease::new(NEW).publish(&home.releases());
    let source = Source {
        public_key: String::new(),
        ..home.source()
    };
    let ask_count = AtomicUsize::new(0);
    let find_nothing = |_: &str| {
        ask_count.fetch_add(1, Ordering::Relaxed);
        None
    };
    assert_eq!(
        source.latest(&find_nothing),
        Err(UpdateError::NotConfigured)
    );
    assert_eq!(ask_count.load(Ordering::Relaxed), 0);
    assert_eq!(
        home.source().latest(&find_nothing),
        Err(UpdateError::NoCurl)
    );
    let description = home.latest().unwrap();
    let result = (home.installation).download(&description, &find_nothing, &|_| {}, &|| true);
    assert_eq!(result, Err(UpdateError::NoCurl));
    home.assert_untouched();
}

#[test]
fn missing_connection_names_the_host() {
    let source = Source {
        url: "http://127.0.0.1:1/latest.json".into(),
        public_key: TEST_PUBLIC_KEY.into(),
    };
    let error = source.latest(&find_program).unwrap_err();
    assert_eq!(error, UpdateError::NoConnection("127.0.0.1:1".into()));
    assert_eq!(Failure::from(error).to_string(), "нет связи с 127.0.0.1:1");
}

#[test]
fn damaged_archive_is_refused() {
    let home = Home::new("update-damaged");
    FakeRelease::new(NEW).publish(&home.releases());
    let archive = home.releases().join(format!("pepe-{NEW}.tar.gz"));
    let bytes = fs::read(&archive).unwrap();
    let mut changed = bytes.clone();
    changed[bytes.len() / 2] ^= 1;
    let cut = &bytes[..bytes.len() / 2];
    for damaged in [&changed[..], cut, &[&bytes[..], b"x"].concat()] {
        fs::write(&archive, damaged).unwrap();
        assert_eq!(home.update(), Err(UpdateError::BadArchive));
        home.assert_untouched();
    }
    // Описание верное, а внутри не версия.
    fs::write(&archive, "не архив").unwrap();
    FakeRelease::new(NEW).describe(&home.releases(), &archive);
    assert!(matches!(home.update(), Err(UpdateError::Other(_))));
    home.assert_untouched();
}

#[test]
fn version_that_does_not_start_is_refused() {
    let home = Home::new("update-broken");
    for program in ["exit 1", "echo 'pepe 9.9.9'", "echo", "echo pepe"] {
        let release = FakeRelease {
            program: program.into(),
            ..FakeRelease::new(NEW)
        };
        release.publish(&home.releases());
        let error = home.update().unwrap_err();
        assert!(matches!(error, UpdateError::DoesNotStart(_)), "{error:?}");
        home.assert_untouched();
    }
}

#[test]
fn older_and_the_same_version_do_not_replace_the_linked_one() {
    let home = Home::new("update-older");
    for number in ["0.9.0", OLD] {
        FakeRelease::new(number).publish(&home.releases());
        let description = home.latest().unwrap();
        assert_eq!(description.releases_after(&version(OLD)).count(), 0);
        let archive = home.download(&description).unwrap();
        (home.installation)
            .install(&description.version, &archive)
            .unwrap();
        home.assert_untouched();
    }
}

/// `curl`, который выполняет `script`, где `$2` - файл загрузки.
fn write_curl(home: &Home, script: &str) -> impl Fn(&str) -> Option<PathBuf> + use<> {
    let curl = home.dir.join("curl");
    write_program(
        &curl,
        &format!("while [ \"$1\" != -o ]; do shift; done\n{script}"),
    );

    move |_: &str| Some(curl.clone())
}

/// `curl` держит канал открытым, пока жив он или его потомок, а не завершённый пишет в канал сам:
/// конец пустого канала означает, что завершена вся группа.
#[test]
fn cancelled_download_ends_the_program() {
    let home = Home::new("update-cancelled");
    FakeRelease::new(NEW).publish(&home.releases());
    let description = home.latest().unwrap();
    let pipe = home.dir.join("pipe");
    crate::platform::fifo(&pipe).unwrap();
    let script = format!(
        "printf x > \"$2\"; exec 3> {}; sleep 60; echo дожил >&3",
        quoted(&pipe.to_string_lossy())
    );
    let slow_curl = write_curl(&home, &script);
    let opened_pipe = RefCell::new(None);
    // Канал открывается, когда его открыл и `curl`: к отмене загрузка уже идёт.
    let cancel = || {
        *opened_pipe.borrow_mut() = Some(fs::File::open(&pipe).unwrap());
        false
    };
    let result = (home.installation).download(&description, &slow_curl, &|_| {}, &cancel);
    assert_eq!(result, Err(UpdateError::Cancelled));
    let mut written = String::new();
    let mut pipe = opened_pipe.take().unwrap();
    pipe.read_to_string(&mut written).unwrap();
    assert_eq!(written, "", "curl не завершён");
    home.assert_untouched();
}

/// Загрузка обрывается сама, и когда лишнее пришло сразу, и когда ответ не кончается. `curl`, который
/// не оборвали, вышел бы с кодом 7, и отказ был бы другим.
#[test]
fn answer_larger_than_described_is_cut_off() {
    let home = Home::new("update-large");
    FakeRelease::new(NEW).publish(&home.releases());
    let described = home.latest().unwrap();
    let empty = Description {
        size: 0,
        ..described.clone()
    };
    for (description, output) in [
        (&empty, "printf x"),
        (&described, "head -c 5000000 /dev/zero"),
    ] {
        let slow_curl = write_curl(&home, &format!("{output} > \"$2\"; sleep 60; exit 7"));
        let result = (home.installation).download(description, &slow_curl, &|_| {}, &|| true);
        assert_eq!(result, Err(UpdateError::BadArchive), "{output}");
        home.assert_untouched();
    }
}

fn curl_failure(message: &str) -> Failure {
    Failure::new(Phrase::ProgramFailed("curl".into()), message)
}

#[test]
fn interrupted_download_can_be_repeated() {
    let home = Home::new("update-interrupted");
    FakeRelease::new(NEW).publish(&home.releases());
    let description = home.latest().unwrap();
    let curl = home.dir.join("curl");
    for (code, error) in [
        (28, UpdateError::NoConnection(String::new())),
        (56, UpdateError::NoConnection(String::new())),
        (23, UpdateError::Other(curl_failure("404"))),
        (22, UpdateError::Other(curl_failure("404"))),
    ] {
        write_program(&curl, &format!("echo 404 >&2; exit {code}"));
        let find_curl = |_: &str| Some(curl.clone());
        let result = (home.installation).download(&description, &find_curl, &|_| {}, &|| true);
        assert_eq!(result, Err(error), "{code}");
        home.assert_untouched();
    }
    home.update().unwrap();
    assert_eq!(home.command_output(), format!("pepe {NEW} (0123abc)\n"));
}

/// Каталог пользователя - ссылка: команда записана через неё, а программа запущена по настоящему
/// пути.
#[test]
fn command_through_a_linked_home_leads_to_the_version() {
    let home = Home::new("update-linked-home");
    let linked_home = home.dir.join("linked");
    std::os::unix::fs::symlink(home.versions(), &linked_home).unwrap();
    let program = linked_home.join(OLD).join("pepe");
    home.installation.point_link_at(&program).unwrap();
    assert_eq!(home.installation.linked_version(), Some(version(OLD)));
}

/// Команда, которая ведёт не на программу версии из каталога версий, версии не называет.
#[test]
fn command_of_another_program_has_no_version() {
    let home = Home::new("update-foreign-link");
    let is_version = || home.installation.linked_version().is_some();
    assert!(is_version());
    let other_directory = home.dir.join(OLD);
    for program in [
        home.versions().join(OLD).join("other"),
        other_directory.join("pepe"),
        home.versions().join("latest/pepe"),
    ] {
        home.installation.point_link_at(&program).unwrap();
        assert!(!is_version(), "{}", program.display());
    }
}

#[test]
fn source_build_shares_the_name_of_the_editor() {
    assert_eq!(Installation::of_running_program(), None);
    assert_eq!(super::app_id(), "pepe");
}

#[test]
fn full_disk_is_noticed_before_the_download() {
    let home = Home::new("update-full-disk");
    FakeRelease::new(NEW).publish(&home.releases());
    let description = Description {
        size: 1 << 60,
        ..home.latest().unwrap()
    };
    assert_eq!(home.download(&description), Err(UpdateError::NoSpace));
    home.assert_untouched();
}

#[test]
fn closed_folder_of_versions_is_reported() {
    if !platform::permissions_are_enforced() {
        return;
    }
    let home = Home::new("update-no-access");
    FakeRelease::new(NEW).publish(&home.releases());
    platform::set_mode(&home.versions(), 0o500).unwrap();
    let result = home.update();
    platform::set_mode(&home.versions(), 0o700).unwrap();
    assert!(
        matches!(result, Err(UpdateError::NoAccess(_))),
        "{result:?}"
    );
    home.assert_untouched();
}

#[test]
fn ready_version_is_used_and_a_broken_one_replaced() {
    let home = Home::new("update-ready");
    let directory = home.versions().join(NEW);
    fs::create_dir(&directory).unwrap();
    fs::write(directory.join("pepe"), "").unwrap();
    FakeRelease::new(NEW).publish(&home.releases());
    home.update().unwrap();
    assert_eq!(home.command_output(), format!("pepe {NEW} (0123abc)\n"));

    // Команду вернули на прежнюю версию, а готовая новая осталась.
    fs::write(directory.join("метка"), "").unwrap();
    let old_program = home.versions().join(OLD).join("pepe");
    home.installation.point_link_at(&old_program).unwrap();
    home.update().unwrap();
    assert_eq!(home.command_output(), format!("pepe {NEW} (0123abc)\n"));
    assert!(directory.join("метка").exists());
}

#[test]
fn simultaneous_installations_go_one_by_one() {
    let home = Home::new("update-twice");
    // Программа считает свои пробные запуски и не терпит двух сразу.
    let (running, count) = (home.dir.join("running"), home.dir.join("count"));
    let overlap = home.dir.join("overlap");
    let program = format!(
        "mkdir {running} || {{ echo x > {overlap}; exit 1; }}; echo x >> {count}; sleep 0.3; rmdir {running}; \
         echo 'pepe {NEW}'",
        running = quoted(&running.to_string_lossy()),
        count = quoted(&count.to_string_lossy()),
        overlap = quoted(&overlap.to_string_lossy())
    );
    let release = FakeRelease {
        program,
        ..FakeRelease::new(NEW)
    };
    release.publish(&home.releases());
    let description = home.latest().unwrap();
    let archives = ["first", "second"].map(|name| {
        let directory = home.dir.join(name);
        fs::create_dir(&directory).unwrap();
        let archive = directory.join("pepe.tar.gz");
        fs::copy(home.releases().join(format!("pepe-{NEW}.tar.gz")), &archive).unwrap();

        archive
    });
    let start = Barrier::new(archives.len());
    thread::scope(|scope| {
        for archive in &archives {
            let install = || {
                start.wait();

                (home.installation).install(&description.version, archive)
            };
            scope.spawn(move || install().unwrap());
        }
    });
    assert!(!overlap.exists(), "запуски наложились");
    // Вторая установка дождалась первой и нашла версию готовой.
    assert_eq!(fs::read_to_string(&count).unwrap(), "x\n");
    assert_eq!(home.names(), [OLD, NEW]);
}

/// Процесс версии: копия `sleep`. Завершается вместе с тестом, чем бы тот ни кончился.
struct OpenWindow(Child);

impl OpenWindow {
    fn new(program: &Path) -> Self {
        // Программа, одна на многие команды (busybox), узнаёт свою по нулевому аргументу.
        let process = Command::new(program).arg0("sleep").arg("60").spawn();

        Self(process.unwrap())
    }
}

impl Drop for OpenWindow {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn archive_with_a_link_is_refused() {
    let home = Home::new("update-link");
    let outside = home.dir.join("чужое");
    fs::create_dir(&outside).unwrap();
    // Установка убирает директорию архива целиком.
    let download = home.dir.join("загрузка");
    fs::create_dir(&download).unwrap();
    let path = download.join("link.tar.gz");
    let encoder = GzEncoder::new(fs::File::create(&path).unwrap(), Default::default());
    let mut archive = tar::Builder::new(encoder);
    let mut link = tar::Header::new_gnu();
    link.set_entry_type(tar::EntryType::Symlink);
    link.set_size(0);
    archive
        .append_link(&mut link, "pepe/link", &outside)
        .unwrap();
    let mut file = tar::Header::new_gnu();
    file.set_size(1);
    file.set_mode(0o644);
    archive
        .append_data(&mut file, "pepe/link/a", &b"x"[..])
        .unwrap();
    archive.into_inner().unwrap().finish().unwrap();
    let result = (home.installation).install(&version(NEW), &path);
    assert_eq!(result, Err(UpdateError::BadArchive));
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    home.assert_untouched();
}

#[test]
fn refusal_of_curl_is_a_missing_connection_only_without_one() {
    let refusal = |code| refusal(code, "шаг\ncurl: причина\n", "https://узел/a");
    let reason = || UpdateError::Other(curl_failure("curl: причина"));
    for code in [3, 22, 23, 35, 37, 51, 58, 60, 77] {
        assert_eq!(refusal(Some(code)), reason(), "{code}");
    }
    for code in [5, 6, 7, 18, 28, 52, 55, 56] {
        assert_eq!(
            refusal(Some(code)),
            UpdateError::NoConnection("узел".into())
        );
    }
    assert_eq!(refusal(Some(63)), UpdateError::BadArchive);
    let killed = Failure::from(refusal(None)).to_string();
    assert!(killed.contains("прервана"), "{killed}");
}

#[test]
fn versions_of_open_windows_are_kept() {
    let home = Home::new("update-old-window");
    let old = home.versions().join("0.9.0");
    for directory in [
        &old,
        &home.versions().join("0.8.0"),
        &home.versions().join("заметки"),
    ] {
        fs::create_dir(directory).unwrap();
    }
    // Копирует другой процесс - по той же причине, что в `write_executable`.
    let copied = Command::new("cp")
        .args([find_program("sleep").unwrap(), old.join("pepe")])
        .status();
    assert!(copied.unwrap().success());
    let window = OpenWindow::new(&old.join("pepe"));
    FakeRelease::new(NEW).publish(&home.releases());
    home.update().unwrap();
    assert_eq!(home.names(), ["0.9.0", OLD, NEW, "заметки"]);
    drop(window);
    FakeRelease::new("1.0.0").publish(&home.releases());
    home.update().unwrap();
    assert_eq!(
        home.names(),
        ["1.0.0", NEW, "заметки"],
        "нынешняя и предыдущая"
    );
}

#[test]
fn abandoned_downloads_are_removed() {
    let home = Home::new("update-abandoned");
    // Номер больше любого, что даёт система: номер завершённого процесса мог бы достаться новому.
    let ended = i32::MAX.unsigned_abs();
    let directory = |process: u32| {
        home.versions()
            .join(format!(".{OLD}.0.{process}.pepe-update"))
    };
    for process in [ended, 1] {
        fs::create_dir(directory(process)).unwrap();
    }
    FakeRelease::new(NEW).publish(&home.releases());
    home.update().unwrap();
    assert!(!directory(ended).exists());
    assert!(directory(1).exists(), "этот процесс жив");
}

#[test]
fn only_a_link_into_the_versions_is_moved() {
    let home = Home::new("update-link-outside-versions");
    FakeRelease::new(NEW).publish(&home.releases());
    let foreign = home.dir.join("target/release/pepe");
    fs::create_dir_all(foreign.parent().unwrap()).unwrap();
    write_program(&foreign, "echo своя");
    let link = home.installation.link();
    fs::remove_file(link).unwrap();
    assert_eq!(home.update(), Err(UpdateError::NotInstalled));
    platform::symlink(&foreign, link).unwrap();
    assert_eq!(home.update(), Err(UpdateError::NotInstalled));
    assert_eq!(fs::read_link(link).unwrap(), foreign);
    assert_eq!(home.names(), [OLD]);
}

#[test]
fn installation_is_known_by_the_place_of_the_program() {
    let link = PathBuf::from("/home/u/.local/bin/pepe");
    let of_program = |path: &str| Installation::of_program(Path::new(path), link.clone());
    let installation = of_program("/data/pepe/versions/1.0.0/pepe").unwrap();
    assert_eq!(installation.versions(), Path::new("/data/pepe/versions"));
    assert_eq!(of_program("/src/target/release/pepe"), None);
    assert_eq!(of_program("/data/pepe/versions/latest/pepe"), None);
    assert_eq!(of_program("/data/other/1.0.0/pepe"), None);
}

#[test]
fn variable_changes_the_address_but_not_the_key() {
    let name = "updates::tests::variable_changes_the_address_but_not_the_key";
    if !crate::infra::util::is_rerun("PEPE_UPDATE_URL=http://localhost/x.json", name) {
        return;
    }
    let source = Source::of_releases();
    assert_eq!(source.url, "http://localhost/x.json");
    assert_eq!(source.public_key, super::public_key::PUBLIC_KEY);
}

#[test]
fn empty_variable_is_the_same_as_none() {
    let name = "updates::tests::empty_variable_is_the_same_as_none";
    let is_rerun = |prefix| crate::infra::util::is_rerun(prefix, name);
    if !is_rerun("PEPE_UPDATE_URL=") {
        assert!(!is_rerun("unset PEPE_UPDATE_URL;"));
        return;
    }
    let url = Source::of_releases().url;
    let latest = "https://github.com/monosniper/pepecode/releases/latest/download/latest.json";
    assert_eq!(url, latest);
}

/// Описание больше предела - не испорченный архив, а незапустившийся `curl` - не обрыв связи.
#[test]
fn refusal_to_fetch_the_description_names_its_reason() {
    let home = Home::new("update-description");
    let curl = home.dir.join("curl");
    let fetch = || {
        let source = Source {
            url: "https://узел/latest.json".into(),
            public_key: "ключ".into(),
        };

        source.fetch(&|_| Some(curl.clone())).unwrap_err()
    };
    write_program(&curl, "exit 63");
    assert_eq!(fetch(), UpdateError::BadDescription);
    write_program(&curl, "exit 6");
    assert_eq!(fetch(), UpdateError::NoConnection("узел".into()));
    fs::remove_file(&curl).unwrap();
    assert!(matches!(fetch(), UpdateError::Other(_)));
}

#[test]
fn system_errors_become_reasons() {
    use std::io::{Error, ErrorKind};

    let reason = |kind: ErrorKind| UpdateError::from(Error::from(kind));
    assert_eq!(reason(ErrorKind::StorageFull), UpdateError::NoSpace);
    assert_eq!(reason(ErrorKind::QuotaExceeded), UpdateError::NoSpace);
    assert!(matches!(
        reason(ErrorKind::PermissionDenied),
        UpdateError::NoAccess(_)
    ));
    assert!(matches!(
        reason(ErrorKind::ReadOnlyFilesystem),
        UpdateError::NoAccess(_)
    ));
    assert!(matches!(
        reason(ErrorKind::BrokenPipe),
        UpdateError::Other(_)
    ));
}

/// Описание, собранное сценарием выпуска, редактор читает.
#[test]
fn description_of_the_release_script_is_read() {
    let home = Home::new("update-script");
    let releases = home.releases();
    let (archive, changelog) = (releases.join("a.tar.gz"), releases.join("CHANGELOG.md"));
    fs::write(&archive, "архив").unwrap();
    fs::write(
        &changelog,
        format!("## {NEW} - 2026-12-22\n- Одно,\n  длинное\n"),
    )
    .unwrap();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/release.py");
    let output = Command::new("python3")
        .args([script, "describe", NEW])
        .args([&archive, &PathBuf::from("https://localhost/a"), &changelog])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    FakeRelease::new(NEW).sign(&releases, &output.stdout);
    let description = home.latest().unwrap();
    assert_eq!(description.url, "https://localhost/a");
    assert_eq!(description.size, "архив".len() as u64);
    assert_eq!(description.version.to_string(), NEW);
    let sum = crate::platform::sha256(&archive, Duration::from_secs(10)).unwrap();
    assert_eq!(description.sha256, sum);
    let release = &description.releases[0];
    assert_eq!(
        (&*release.number, release.date),
        (NEW, Some((2026, 12, 22)))
    );
    assert_eq!(description.releases[0].changes, ["Одно, длинное"]);
}
