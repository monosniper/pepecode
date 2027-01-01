//! Подготовка языкового сервера к запуску: находит его или ставит в каталог серверов редактора
//! (`~/.local/share/pepe/servers`) и возвращает команду запуска. Здесь же составляется команда
//! установки для проверки окружения.

use pepe_core::visible_path;
use std::{
    env,
    ffi::OsStr,
    fs::{self, File, TryLockError},
    io::{self, ErrorKind},
    path::{Component, Path, PathBuf},
    process::Command,
    time::Duration,
};

use super::{ANY_SYSTEM, Build, Install, ServerEntry, VersionedPackage};
use crate::{
    infra::{failure::Failure, process::output_while_needed, util::unfinished_dir},
    lsp::Program,
    platform::{install_hint, shell, shell::quoted, system_package},
    text::{self, Phrase, shown, t},
};

/// Сколько ждать каждого шага установки языкового сервера.
const SERVER_INSTALL_STEP_TIMEOUT: Duration = Duration::from_secs(600);

/// Срок установки cargo: она собирает сервер из исходников.
const SERVER_BUILD_TIMEOUT: Duration = Duration::from_secs(2 * 60 * 60);

/// Срок скачивания. Остановившееся скачивание раньше обрывает сам curl, а медленному срок не
/// мешает.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(24 * 60 * 60);

/// Возвращает команду запуска сервера `entry`, а если его нет - сначала ставит в каталог серверов.
/// `root` - корень проекта, для которого нужен сервер. Установка, которая больше не нужна
/// (`is_needed`), прерывается, и ожидание чужой тоже. Вызывать только из фонового потока.
pub fn find_or_install(
    entry: &ServerEntry,
    root: &Path,
    is_needed: &dyn Fn() -> bool,
) -> Result<Program, Failure> {
    let home = crate::platform::home().ok_or(text::UiText::NoHome)?;
    let data = crate::platform::data().ok_or(text::UiText::NoHome)?;
    let find_program = |name: &str| crate::infra::process::tool(name, &home);

    let steps = Steps {
        find_program: &find_program,
        step_timeout: SERVER_INSTALL_STEP_TIMEOUT,
        is_needed,
    };

    prepare(entry, root, &home, &data.join("servers"), &steps)
}

/// Чем идёт установка.
struct Steps<'a> {
    find_program: &'a dyn Fn(&str) -> Option<PathBuf>,
    /// Срок каждого шага, кроме скачивания и сборки.
    step_timeout: Duration,
    /// Нужна ли ещё установка.
    is_needed: &'a dyn Fn() -> bool,
}

impl Steps<'_> {
    fn required_program(&self, name: &str) -> Result<PathBuf, Failure> {
        (self.find_program)(name).ok_or_else(|| Phrase::ServerNeeds(name.into()).into())
    }

    /// Запускает шаг установки.
    fn run(&self, program: &Path, arguments: &[&OsStr]) -> Result<String, Failure> {
        self.run_within(self.step_timeout, program, arguments)
    }

    fn run_within(
        &self,
        timeout: Duration,
        program: &Path,
        arguments: &[&OsStr],
    ) -> Result<String, Failure> {
        let mut command = Command::new(program);
        command.args(arguments);

        output_while_needed(command, timeout, self.is_needed)
    }
}

/// То же, что `find_or_install`, но с заданными каталогом серверов `servers` и шагами `steps`.
fn prepare(
    entry: &ServerEntry,
    root: &Path,
    home: &Path,
    servers: &Path,
    steps: &Steps,
) -> Result<Program, Failure> {
    let dir = entry.dir(servers);
    let locate = || {
        let is_executable = &crate::platform::is_executable;

        entry.located(
            &dir,
            home,
            steps.find_program,
            is_executable,
            &Path::is_file,
        )
    };
    // Установлен ли компонент rustup, по файлам не узнать: его прокси-программа есть и без него.
    let always_installs = matches!(entry.install, Install::Rustup(_));
    if locate().is_err() || always_installs {
        // Несколько языков и окон могут одновременно ставить один сервер в один каталог. Такие
        // установки идут по очереди, и вторая находит уже готовый сервер. Разные серверы друг друга
        // не ждут.
        let lock = lock_server(servers, &entry.name, steps.is_needed);
        if !(steps.is_needed)() {
            return Err(text::UiText::ProcessKilled.into());
        }
        let _lock =
            lock.inspect_err(|error| log!("{}: установка без блокировки: {error}", entry.name));
        if locate().is_err() || always_installs {
            install(&entry.install, root, servers, &dir, steps)
                .map_err(|failure| failure.of(Phrase::ServerNotInstalled(shown(&entry.name))))?;
        }
    }

    locate()
}

/// Ждёт, пока другие потоки и окна закончат ставить сервер `name`, и запирает его установку. Замок
/// снимается вместе с закрытым файлом. Ждать перестаёт, когда сервер больше не нужен (`is_needed`).
fn lock_server(servers: &Path, name: &str, is_needed: &dyn Fn() -> bool) -> io::Result<File> {
    fs::create_dir_all(servers)?;
    // Имя сервера бывает из настроек: имени файла из него не сложить.
    let hash = crate::infra::dirs::stable_hash(name.as_bytes());
    let mut options = File::options();
    let file = (options.create(true).truncate(false).write(true))
        .open(servers.join(format!(".{hash:016x}.lock")))?;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if is_needed() => {
                std::thread::sleep(LOCK_CHECK_INTERVAL);
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// Как часто проверяется, свободен ли замок установки.
const LOCK_CHECK_INTERVAL: Duration = Duration::from_millis(100);

/// Конец имени каталога, в котором готовятся файлы сервера.
const UNFINISHED: &str = ".pepe-install";

/// Ставит сервер способом `install` в каталог `dir` внутри каталога серверов `servers`. Файлы
/// готовятся в соседнем каталоге, который переименовывается целиком, поэтому прерванная установка
/// не похожа на готовый сервер.
fn install(
    install: &Install,
    root: &Path,
    servers: &Path,
    dir: &Path,
    steps: &Steps,
) -> Result<(), Failure> {
    match install {
        Install::Nothing | Install::Package(_) => return Ok(()),
        Install::Rustup(component) => return add_component(component, root, steps),
        Install::Download { .. } | Install::Npm(_) | Install::Cargo(_) => {}
    }
    // Прежний каталог удаляется, поэтому он обязан лежать внутри каталога серверов.
    let mut relative_parts = dir
        .strip_prefix(servers)
        .into_iter()
        .flat_map(Path::components);
    let name = (dir.file_name())
        .filter(|_| relative_parts.all(|part| matches!(part, Component::Normal(_))))
        .filter(|_| {
            dir.strip_prefix(servers)
                .is_ok_and(|relative| relative != Path::new(""))
        })
        .ok_or_else(|| Phrase::BadServerFolder(shown(visible_path(dir))))?;
    let unfinished = unfinished_dir(&dir.with_file_name(name), UNFINISHED)?;
    let result = install_files(install, &unfinished, steps).and_then(|()| {
        fs::rename(&unfinished, dir)
            .or_else(|error| match error.kind() {
                ErrorKind::DirectoryNotEmpty | ErrorKind::AlreadyExists => {
                    fs::remove_dir_all(dir)?;
                    fs::rename(&unfinished, dir)
                }
                _ => Err(error),
            })
            .map_err(Failure::from)
    });
    if result.is_err() {
        let _ = fs::remove_dir_all(&unfinished);
    }

    result
}

/// Сборка из `builds` для системы `system`; сборка из настроек подходит любой.
fn build_for<'a>(builds: &'a [Build], system: Option<&str>) -> Option<&'a Build> {
    builds
        .iter()
        .find(|build| build.system == ANY_SYSTEM || Some(build.system.as_str()) == system)
}

/// Скачивает или собирает файлы сервера в новый каталог `dir`.
fn install_files(install: &Install, dir: &Path, steps: &Steps) -> Result<(), Failure> {
    let required_program = |name: &str| steps.required_program(name);
    let create_dir = |dir: &Path| fs::create_dir_all(dir).map_err(Failure::from);
    match install {
        Install::Nothing | Install::Package(_) | Install::Rustup(_) => Ok(()),
        Install::Download { builds, .. } => {
            let build =
                build_for(builds, crate::platform::SYSTEM).ok_or(text::UiText::NoBuildForSystem)?;
            let (curl, tar) = (required_program("curl")?, required_program("tar")?);
            create_dir(dir)?;
            let archive = dir.join("server.tar.gz");
            // curl не показывает ход скачивания, но сообщает причину ошибки. Медленное скачивание
            // не прерывается, пока идёт хоть килобайт в секунду.
            let download = [
                "-sSfL".as_ref(),
                "--speed-limit".as_ref(),
                "1024".as_ref(),
                "--speed-time".as_ref(),
                "60".as_ref(),
                "-o".as_ref(),
                archive.as_ref(),
                build.url.as_ref(),
            ];
            steps
                .run_within(DOWNLOAD_TIMEOUT, &curl, &download)
                .map_err(|failure| failure.of(text::UiText::ArchiveNotDownloaded))?;
            let sum = crate::platform::sha256(&archive, steps.step_timeout)?;
            if !sum.eq_ignore_ascii_case(&build.sha256) {
                return Err(text::UiText::ChecksumMismatch.into());
            }
            let unpack = [
                "xzf".as_ref(),
                archive.as_ref(),
                "-C".as_ref(),
                dir.as_ref(),
            ];
            steps.run(&tar, &unpack)?;

            fs::remove_file(&archive).map_err(Failure::from)
        }
        Install::Npm(packages) => {
            let node = required_program("node")?;
            let npm = required_program("npm")?;
            create_dir(dir)?;
            // npm запускает node по имени, поэтому каталог найденного node ставится в начало PATH.
            let node_dir = node.parent().unwrap_or(Path::new("/"));
            let old_path = env::var_os("PATH").unwrap_or_default();
            let new_path = env::join_paths(
                [node_dir.to_owned()]
                    .into_iter()
                    .chain(env::split_paths(&old_path)),
            );
            let mut command = Command::new(npm);
            command
                .env(
                    "PATH",
                    new_path.map_err(|error| Failure::new(text::UiText::SystemError, error))?,
                )
                .args(["install", "--no-audit", "--no-fund", "--prefix"])
                .arg(dir)
                .args(packages.iter().map(ToString::to_string));

            output_while_needed(command, steps.step_timeout, steps.is_needed).map(drop)
        }
        Install::Cargo(VersionedPackage { name, version }) => {
            let cargo = required_program("cargo")?;
            create_dir(dir)?;
            let arguments: [&OsStr; 7] = [
                "install".as_ref(),
                "--root".as_ref(),
                dir.as_ref(),
                "--version".as_ref(),
                version.as_ref(),
                name.as_ref(),
                "--locked".as_ref(),
            ];

            (steps.run_within(SERVER_BUILD_TIMEOUT, &cargo, &arguments)).map(drop)
        }
    }
}

/// Ставит компонент rustup в набор инструментов, который действует в корне проекта `root`.
fn add_component(component: &str, root: &Path, steps: &Steps) -> Result<(), Failure> {
    let rustup = steps.required_program("rustup")?;
    let run = |arguments: &[&str]| {
        let mut command = Command::new(&rustup);
        command.args(arguments).current_dir(root);

        output_while_needed(command, steps.step_timeout, steps.is_needed)
    };
    let installed = run(&["component", "list", "--installed"])?;
    // В списке за именем компонента стоит система: `rust-analyzer-x86_64-unknown-linux-gnu`.
    let system = format!("-{}", env::consts::ARCH);
    let is_component = |line: &str| {
        let name = line.split_whitespace().next().unwrap_or_default();

        (name.strip_prefix(component))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(&system))
    };
    if installed.lines().any(is_component) {
        return Ok(());
    }

    run(&["component", "add", component]).map(drop)
}

impl ServerEntry {
    /// Команда, которой сервер можно поставить из терминала, а если её нет - подсказка; `servers` -
    /// каталог серверов.
    pub fn install_command(&self, servers: &Path) -> String {
        let dir = self.dir(servers);
        let or_hint =
            |command: Option<String>| command.unwrap_or_else(|| install_hint(&self.name, None));
        match &self.install {
            Install::Nothing => self.command.clone(),
            Install::Package(names) => install_hint(&self.program_word(), system_package(names)),
            Install::Download { builds, .. } => {
                let Some(build) = build_for(builds, crate::platform::SYSTEM) else {
                    return t(text::UiText::NoBuildForSystem).into();
                };

                or_hint(shell::unpack_archive_command(
                    &dir,
                    &build.url,
                    &build.sha256,
                ))
            }
            Install::Npm(packages) => {
                let packages: Vec<String> = packages
                    .iter()
                    .map(|package| quoted(&package.to_string()))
                    .collect();

                or_hint(shell::build_directory_command(&dir, |place| {
                    format!("npm install --prefix {place} {}", packages.join(" "))
                }))
            }
            Install::Cargo(VersionedPackage { name, version }) => format!(
                "cargo install --root {} --version {} {} --locked",
                quoted(&dir.to_string_lossy()),
                quoted(version),
                quoted(name)
            ),
            Install::Rustup(component) => format!("rustup component add {}", quoted(component)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
        time::Instant,
    };

    use super::*;
    use crate::infra::process::call;
    use crate::infra::util::{TempDir, write_program};
    use crate::platform::PackageName;

    /// `prepare` установки, которую никто не отменяет.
    fn prepared(
        entry: &ServerEntry,
        root: &Path,
        home: &Path,
        servers: &Path,
        find_program: &dyn Fn(&str) -> Option<PathBuf>,
    ) -> Result<Program, Failure> {
        let steps = Steps {
            find_program,
            step_timeout: SERVER_INSTALL_STEP_TIMEOUT,
            is_needed: &|| true,
        };

        prepare(entry, root, home, servers, &steps)
    }

    /// Каталог для подставных программ и функция поиска, которая сначала находит их, а потом
    /// настоящие программы из PATH.
    fn bench(name: &str) -> (TempDir, impl Fn(&str) -> Option<PathBuf>) {
        let dir = TempDir::new(name);
        fs::create_dir_all(dir.join("bin")).unwrap();
        let bin = dir.join("bin");
        let find_program = move |name: &str| {
            let fake = bin.join(name);
            match fake.is_file() {
                true => Some(fake),
                false => crate::infra::process::tool(name, Path::new("/nonexistent")),
            }
        };

        (dir, find_program)
    }

    fn package(name: &str) -> Install {
        Install::Package(vec![PackageName::of_this_system(name)])
    }

    fn entry(command: &str, install: Install) -> ServerEntry {
        ServerEntry {
            name: "own".into(),
            modules: Vec::new(),
            command: command.into(),
            install,
            review: None,
        }
    }

    fn npm_install(packages: &[&str]) -> Install {
        let packages = packages
            .iter()
            .map(|package| VersionedPackage::parse(package).unwrap());

        Install::Npm(packages.collect())
    }

    fn cargo_install(package: &str) -> Install {
        Install::Cargo(VersionedPackage::parse(package).unwrap())
    }

    fn words(command: Program) -> Vec<String> {
        command
            .iter()
            .map(|word| word.to_string_lossy().into())
            .collect()
    }

    #[test]
    fn download_fetches_checks_the_sum_and_unpacks() {
        let (dir, find_program) = bench("download");
        let source = dir.join("source");
        fs::create_dir_all(&source).unwrap();
        write_program(&source.join("own-lsp"), "true");
        let archive = dir.join("own.tar.gz");
        let tar_arguments = [
            "czf".as_ref(),
            archive.as_os_str(),
            "-C".as_ref(),
            source.as_os_str(),
            "own-lsp".as_ref(),
        ];
        call(
            "tar",
            &tar_arguments,
            None,
            None,
            SERVER_INSTALL_STEP_TIMEOUT,
        )
        .unwrap();
        // Подставной curl копирует готовый архив по пути из ключа `-o`.
        let script = format!(
            "while [ \"$1\" != -o ]; do shift; done; cp {} \"$2\"",
            quoted(&archive.to_string_lossy())
        );
        write_program(&dir.join("bin/curl"), &script);
        let sum = crate::platform::sha256(&archive, SERVER_INSTALL_STEP_TIMEOUT).unwrap();
        let build = |sha256: &str| Install::Download {
            version: "1.0".into(),
            builds: vec![Build {
                system: crate::platform::SYSTEM.unwrap().into(),
                url: "https://example.invalid/own.tar.gz".into(),
                sha256: sha256.into(),
            }],
        };
        let servers = dir.join("servers");
        let with_wrong_sum = entry("{dir}/own-lsp --stdio", build("00"));
        let error = prepared(&with_wrong_sum, &dir, &dir, &servers, &find_program).unwrap_err();
        assert!(
            error
                .full_text()
                .contains(t(text::UiText::ChecksumMismatch))
        );
        let with_right_sum = entry("{dir}/own-lsp --stdio", build(&sum));
        let command = prepared(&with_right_sum, &dir, &dir, &servers, &find_program).unwrap();
        let binary = with_right_sum.dir(&servers).join("own-lsp");
        assert_eq!(
            words(command),
            [binary.display().to_string(), "--stdio".into()]
        );
        assert!(!binary.with_file_name("server.tar.gz").exists());
    }

    /// Способ установки: сборка под эту систему по адресу `url`.
    fn download(url: &str, sha256: &str) -> Install {
        Install::Download {
            version: "1.0".into(),
            builds: vec![Build {
                system: crate::platform::SYSTEM.unwrap().into(),
                url: url.into(),
                sha256: sha256.into(),
            }],
        }
    }

    /// Собирает в каталоге `dir` архив `own.tar.gz` с сервером `own-lsp`; возвращает его адрес и
    /// SHA-256.
    fn packed(dir: &Path) -> (String, String) {
        write_program(&dir.join("own-lsp"), "true");
        let archive = dir.join("own.tar.gz");
        let pack = ["czf".as_ref(), archive.as_os_str(), "-C".as_ref()];
        let pack = [&pack[..], &[dir.as_os_str(), "own-lsp".as_ref()]].concat();
        call("tar", &pack, None, None, SERVER_INSTALL_STEP_TIMEOUT).unwrap();
        let sum = crate::platform::sha256(&archive, SERVER_INSTALL_STEP_TIMEOUT).unwrap();

        (crate::lsp::uri(&archive).as_str().to_owned(), sum)
    }

    #[test]
    fn build_from_the_settings_suits_any_system() {
        let builds = |install| match install {
            Install::Download { builds, .. } => builds,
            other => panic!("не сборка: {other:?}"),
        };
        let own = builds(Install::parse("download https://x/a.tar.gz 00 1.0").unwrap());
        let builtin = builds(
            super::super::entry(
                0,
                &vec![Default::default(); crate::lang::syntax::Language::MODULES.len()],
            )
            .unwrap()
            .install,
        );
        let system = builtin[0].system.as_str();
        assert_eq!(build_for(&own, None), own.first());
        assert_eq!(build_for(&own, Some(system)), own.first());
        assert_eq!(build_for(&builtin, None), None);
        assert_eq!(build_for(&builtin, Some("другая")), None);
        assert_eq!(build_for(&builtin, Some(system)), builtin.first());
    }

    /// Программа, убитая посреди записи, не оставляет после себя сервер, похожий на готовый, а
    /// следующая установка доводит дело до конца - даже если каталог сервера уже занят.
    #[test]
    fn interrupted_install_is_not_a_ready_server() {
        let (dir, find_program) = bench("interrupted");
        let (url, sum) = packed(&dir);
        let bin = dir.join("bin");
        let crash_mark = dir.join("died");
        let crash_once = format!(
            "[ -e {0} ] || {{ touch {0}; mkdir -p",
            quoted(&crash_mark.to_string_lossy())
        );
        let real_tar = crate::infra::process::tool("tar", Path::new("/nonexistent")).unwrap();
        let tar = format!(
            "{crash_once} \"$4\"; echo half > \"$4/own-lsp\"; kill -9 $$; }}; exec {} \"$@\"",
            quoted(&real_tar.to_string_lossy())
        );
        write_program(&bin.join("tar"), &tar);
        write_program(&bin.join("node"), "true");
        let npm = format!(
            "while [ \"$1\" != --prefix ]; do shift; done; {crash_once} \"$2\"; \
             echo half > \"$2/own-lsp\"; kill -9 $$; }}; echo whole > \"$2/own-lsp\"; \
             chmod +x \"$2/own-lsp\""
        );
        write_program(&bin.join("npm"), &npm);
        for (install, folder) in [
            (download(&url, &sum), "download"),
            (npm_install(&["own@2.0.0"]), "npm"),
        ] {
            let _ = fs::remove_file(&crash_mark);
            let server = entry("{dir}/own-lsp", install);
            let servers = dir.join("servers").join(folder);
            assert!(prepared(&server, &dir, &dir, &servers, &find_program).is_err());
            let binary = server.dir(&servers).join("own-lsp");
            assert!(!binary.exists());
            fs::create_dir_all(binary.parent().unwrap().join("прежнее")).unwrap();
            prepared(&server, &dir, &dir, &servers, &find_program).unwrap();
            let whole_text = match folder {
                "npm" => "whole\n".into(),
                _ => fs::read_to_string(dir.join("own-lsp")).unwrap(),
            };
            assert_eq!(fs::read_to_string(&binary).unwrap(), whole_text);
            let installed = fs::read_dir(binary.parent().unwrap().parent().unwrap()).unwrap();
            assert_eq!(installed.count(), 1);
        }
    }

    /// Сборка оставила вместо каталога файл: переименовать его нельзя, и прежнее не удаляется.
    #[test]
    fn failed_rename_tells_its_reason_and_keeps_the_old_folder() {
        let (dir, find_program) = bench("rename");
        write_program(&dir.join("bin/cargo"), "rm -r \"$3\"; echo x > \"$3\"");
        let servers = dir.join("servers");
        let server = entry("{dir}/own-lsp", cargo_install("own@1.0.0"));
        let old_file = server.dir(&servers).join("прежнее");
        fs::create_dir_all(old_file.parent().unwrap()).unwrap();
        fs::write(&old_file, "").unwrap();
        let error = prepared(&server, &dir, &dir, &servers, &find_program).unwrap_err();
        let reason = fs::File::create(&servers).unwrap_err().to_string();
        assert!(error.full_text().contains(&reason), "{error}");
        assert!(old_file.exists());
    }

    /// Имя сервера из настроек не может увести удаление прежнего каталога за пределы каталога
    /// серверов.
    #[test]
    fn folder_outside_the_servers_is_not_replaced() {
        let (dir, find_program) = bench("outside");
        let install_script = "mkdir -p \"$3\"; echo > \"$3/own-lsp\"; chmod +x \"$3/own-lsp\"";
        write_program(&dir.join("bin/cargo"), install_script);
        fs::write(dir.join("kept"), "").unwrap();
        let servers = dir.join("servers");
        let outside = dir.join("снаружи").display().to_string();
        for name in ["..", "../x", "a/../../x", &outside] {
            let mut server = entry("{dir}/own-lsp", cargo_install("own@1.0.0"));
            server.name = name.into();
            let error = prepared(&server, &dir, &dir, &servers, &find_program).unwrap_err();
            let reason = Phrase::BadServerFolder(shown(server.dir(&servers).display())).to_string();
            assert!(error.full_text().contains(&reason), "{error}");
        }
        let mut names: Vec<_> = (fs::read_dir(&dir).unwrap())
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["bin", "kept", "servers"]);
    }

    /// Другое окно - другой процесс: установку одного сервера оно ждёт на замке файла.
    #[test]
    fn install_waits_for_the_lock_of_another_window() {
        let (dir, find_program) = bench("locked");
        let count = dir.join("count");
        let script = format!(
            "echo x >> {}; mkdir -p \"$3\"; echo > \"$3/own-lsp\"; chmod +x \"$3/own-lsp\"",
            quoted(&count.to_string_lossy())
        );
        write_program(&dir.join("bin/cargo"), &script);
        let servers = dir.join("servers");
        let server = entry("{dir}/own-lsp", cargo_install("own@1.0.0"));
        let foreign_lock = lock_server(&servers, &server.name, &|| true).unwrap();
        let attempt_count = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            let install = scope.spawn(|| {
                // Нужен ли ещё сервер, спрашивают после каждой неудачной попытки взять замок.
                let steps = Steps {
                    find_program: &|name| find_program(name),
                    step_timeout: SERVER_INSTALL_STEP_TIMEOUT,
                    is_needed: &|| {
                        attempt_count.fetch_add(1, Ordering::Relaxed);

                        true
                    },
                };

                prepare(&server, &dir, &dir, &servers, &steps)
            });
            let started_at = Instant::now();
            while attempt_count.load(Ordering::Relaxed) < 2 {
                assert!(!install.is_finished(), "установка не ждёт замка");
                let is_in_time = started_at.elapsed() < Duration::from_secs(20);
                assert!(is_in_time, "установка не пробует взять замок");
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(!count.exists());
            // Пока ждали, сервер поставило другое окно.
            fs::create_dir_all(server.dir(&servers)).unwrap();
            write_program(&server.dir(&servers).join("own-lsp"), "true");
            drop(foreign_lock);
            assert!(install.join().unwrap().is_ok());
        });
        assert!(!count.exists(), "второй раз сервер не ставится");
    }

    /// Архив на медленном канале скачивается дольше любого разумного срока.
    #[test]
    fn download_is_limited_by_its_speed_and_not_by_time() {
        let (dir, find_program) = bench("speed");
        let arguments = dir.join("arguments");
        let script = format!(
            "echo \"$@\" > {}; sleep 0.3; echo 'нет сети' >&2; exit 7",
            quoted(&arguments.to_string_lossy())
        );
        write_program(&dir.join("bin/curl"), &script);
        let server = entry("{dir}/own-lsp", download("https://x/a.tar.gz", "00"));
        // Срок прочих шагов скачивание не обрывает: причину называет сам curl.
        let steps = Steps {
            find_program: &find_program,
            step_timeout: Duration::from_millis(50),
            is_needed: &|| true,
        };
        let error = prepare(&server, &dir, &dir, &dir.join("servers"), &steps).unwrap_err();
        assert!(error.full_text().contains("нет сети"), "{error:?}");
        let arguments = fs::read_to_string(&arguments).unwrap();
        assert!(
            arguments.contains("--speed-limit 1024 --speed-time 60"),
            "{arguments}"
        );
        let sets_time_limit = |argument: &str| {
            let is_short = argument.starts_with('-') && !argument.starts_with("--");

            argument.starts_with("--max-time") || is_short && argument.contains('m')
        };
        assert!(
            !arguments.split_whitespace().any(sets_time_limit),
            "{arguments}"
        );
    }

    /// Сборка из исходников идёт дольше прочих шагов, и их срок её не обрывает.
    #[test]
    fn build_by_cargo_outlives_the_limit_of_other_steps() {
        let (dir, _) = bench("build");
        let bin = dir.join("bin");
        let servers = dir.join("servers");
        let server = entry("{dir}/bin/slow", cargo_install("slow@1.0.0"));
        // Каталог установки - третье слово: `install --root <каталог>`.
        let script = "sleep 0.3; mkdir -p \"$3/bin\"; printf '#!/bin/sh\\n' > \"$3/bin/slow\"; chmod +x \"$3/bin/slow\"";
        write_program(&bin.join("cargo"), script);
        let steps = Steps {
            find_program: &|name| tool_in(&bin, name),
            step_timeout: Duration::from_millis(50),
            is_needed: &|| true,
        };
        prepare(&server, &dir, &dir, &servers, &steps).unwrap();
    }

    #[test]
    fn failed_download_tells_the_reason() {
        let (dir, find_program) = bench("refused");
        let absent_url = crate::lsp::uri(&dir.join("absent.tar.gz"));
        let server = entry("{dir}/own-lsp", download(absent_url.as_str(), "00"));
        let error = prepared(&server, &dir, &dir, &dir.join("servers"), &find_program).unwrap_err();
        assert!(error.full_text().contains("curl: (37)"), "{error}");
        assert!(
            error
                .full_text()
                .contains(t(text::UiText::ArchiveNotDownloaded)),
            "{error}"
        );
    }

    #[test]
    fn checksum_is_compared_in_any_letter_case() {
        let (dir, find_program) = bench("checksum");
        let (url, sum) = packed(&dir);
        let server = entry("{dir}/own-lsp", download(&url, &sum.to_uppercase()));
        prepared(&server, &dir, &dir, &dir.join("servers"), &find_program).unwrap();
    }

    /// Пока ставится один сервер, проверка компонента rustup для другого не ждёт.
    #[test]
    fn install_of_one_server_does_not_hold_another() {
        let (dir, _) = bench("parallel");
        let bin = dir.join("bin");
        let (started_mark, finish_mark) = (dir.join("started"), dir.join("finish"));
        // Срок у цикла свой: если быстрая установка ждёт медленную, тест падает, а не зависает.
        let slow_script = format!(
            "touch {}; for step in $(seq 1200); do [ ! -e {} ] || exit 0; sleep 0.05; done",
            quoted(&started_mark.to_string_lossy()),
            quoted(&finish_mark.to_string_lossy())
        );
        write_program(&bin.join("cargo"), &slow_script);
        write_program(&bin.join("rustup"), "echo own-analyzer");
        write_program(&bin.join("own-analyzer"), "true");
        let mut slow_server = entry("{dir}/slow", cargo_install("slow@1.0.0"));
        slow_server.name = "slow".into();
        let quick_server = entry("own-analyzer", Install::Rustup("own-analyzer".into()));
        let servers = dir.join("servers");
        std::thread::scope(|scope| {
            let slow_install = scope.spawn(|| {
                prepared(&slow_server, &dir, &dir, &servers, &|name| {
                    tool_in(&bin, name)
                })
            });
            while !started_mark.exists() {
                assert!(
                    !slow_install.is_finished(),
                    "медленная установка не началась"
                );
                std::thread::yield_now();
            }
            let result = prepared(&quick_server, &dir, &dir, &servers, &|name| {
                tool_in(&bin, name)
            });
            let is_slow_finished = slow_install.is_finished();
            fs::write(&finish_mark, "").unwrap();
            assert!(result.is_ok(), "{result:?}");
            assert!(!is_slow_finished, "быстрая ждала медленную");
        });
    }

    /// Отменённая установка прерывает идущий шаг, а та, что ждёт чужую, перестаёт ждать.
    #[test]
    fn unneeded_install_neither_runs_nor_waits() {
        let (dir, _) = bench("unneeded");
        let bin = dir.join("bin");
        let started_mark = dir.join("started");
        let script = format!(
            "touch {}; exec sleep 60",
            quoted(&started_mark.to_string_lossy())
        );
        write_program(&bin.join("cargo"), &script);
        let server = entry("{dir}/slow", cargo_install("slow@1.0.0"));
        let servers = dir.join("servers");
        let is_needed = AtomicBool::new(true);
        let is_second_needed = AtomicBool::new(true);
        let install = |is_needed: &AtomicBool| {
            let steps = Steps {
                find_program: &|name| tool_in(&bin, name),
                step_timeout: SERVER_INSTALL_STEP_TIMEOUT,
                is_needed: &|| is_needed.load(Ordering::Relaxed),
            };

            prepare(&server, &dir, &dir, &servers, &steps)
        };
        let started_at = Instant::now();
        std::thread::scope(|scope| {
            let running = scope.spawn(|| install(&is_needed));
            while !started_mark.exists() {
                assert!(!running.is_finished(), "установка не началась");
                std::thread::sleep(Duration::from_millis(5));
            }
            let waiting = scope.spawn(|| install(&is_second_needed));
            is_second_needed.store(false, Ordering::Relaxed);
            assert!(waiting.join().unwrap().is_err());
            assert!(!running.is_finished(), "чужая установка идёт дальше");
            is_needed.store(false, Ordering::Relaxed);
            assert!(running.join().unwrap().is_err());
        });
        assert!(started_at.elapsed() < Duration::from_secs(30));
        let leftovers = fs::read_dir(server.dir(&servers).parent().unwrap());
        let leftovers = leftovers
            .into_iter()
            .flatten()
            .flatten()
            .filter(|it| it.path().is_dir());
        assert_eq!(leftovers.count(), 0, "недоделанный каталог убран");
    }

    /// Программа `name` в каталоге `bin`.
    fn tool_in(bin: &Path, name: &str) -> Option<PathBuf> {
        Some(bin.join(name)).filter(|file| file.is_file())
    }

    /// Команда установки работает в оболочке без правки, даже с пробелом в пути и особыми знаками в
    /// адресе.
    #[test]
    fn install_command_runs_with_spaces_and_signs() {
        let (dir, _) = bench("команда с пробелом");
        let (_, sum) = packed(&dir);
        let odd_archive = dir.join("own.tar.gz?a=1&b='2'");
        fs::rename(dir.join("own.tar.gz"), &odd_archive).unwrap();
        write_program(&dir.join("bin/curl"), "cp \"$3\" \"$2\"");
        let server = entry(
            "{dir}/own-lsp",
            download(&odd_archive.to_string_lossy(), &sum),
        );
        let servers = dir.join("servers");
        let command = server.install_command(&servers);
        let command = format!(
            "PATH={}:$PATH; {command}",
            quoted(&dir.join("bin").to_string_lossy())
        );
        let install = || {
            call(
                "sh",
                &["-c", &command],
                None,
                None,
                SERVER_INSTALL_STEP_TIMEOUT,
            )
        };
        write_program(&dir.join("bin/sha256sum"), "exit 1");
        assert!(install().is_err());
        assert!(!server.dir(&servers).exists(), "прерванная установка");
        fs::remove_file(dir.join("bin/sha256sum")).unwrap();
        install().unwrap();
        assert!(server.dir(&servers).join("own-lsp").is_file());
        let npm = entry("x", npm_install(&["@own/a@1.0.0"]));
        let npm_dir = npm.dir(Path::new("/мой d"));
        assert_eq!(
            npm.install_command(Path::new("/мой d")),
            format!(
                "rm -rf '{0}.part' && npm install --prefix '{0}.part' @own/a@1.0.0 && \
                 rm -rf '{0}' && mv '{0}.part' '{0}'",
                npm_dir.display()
            )
        );
    }

    #[test]
    fn npm_installs_packages_into_the_server_folder() {
        let (dir, find_program) = bench("npm");
        let bin = dir.join("bin");
        write_program(&bin.join("node"), "true");
        let script = "while [ \"$1\" != --prefix ]; do shift; done; \
                      mkdir -p \"$2/node_modules/own\" && echo \"$3 $4\" > \"$2/node_modules/own/cli.js\"";
        write_program(&bin.join("npm"), script);
        let server = entry(
            "node {dir}/node_modules/own/cli.js --stdio",
            npm_install(&["own@1.0.0", "typescript@6.0.3"]),
        );
        let servers = dir.join("servers");
        let command = prepared(&server, &dir, &dir, &servers, &find_program).unwrap();
        let installed_script = server.dir(&servers).join("node_modules/own/cli.js");
        let node = bin.join("node").display().to_string();
        assert_eq!(
            words(command),
            [
                node,
                installed_script.display().to_string(),
                "--stdio".into()
            ]
        );
        assert_eq!(
            fs::read_to_string(&installed_script).unwrap(),
            "own@1.0.0 typescript@6.0.3\n"
        );
    }

    #[test]
    fn cargo_installs_the_crate_under_its_root() {
        let (dir, find_program) = bench("cargo");
        let script = "mkdir -p \"$3/bin\" && echo \"$4 $5\" > \"$3/bin/$6\" && \
                      chmod +x \"$3/bin/$6\"";
        write_program(&dir.join("bin/cargo"), script);
        let servers = dir.join("servers");
        // Другая версия ставится в свой каталог, а не берётся прежняя.
        for version in ["1.0.0", "1.1.0"] {
            let server = entry(
                "{dir}/bin/own-lsp",
                cargo_install(&format!("own-lsp@{version}")),
            );
            let command = prepared(&server, &dir, &dir, &servers, &find_program).unwrap();
            let binary = server.dir(&servers).join("bin/own-lsp");
            assert_eq!(words(command), [binary.display().to_string()]);
            assert_eq!(
                fs::read_to_string(&binary).unwrap(),
                format!("--version {version}\n")
            );
        }
    }

    #[test]
    fn rustup_adds_the_component_once() {
        let (dir, find_program) = bench("rustup");
        let bin = dir.join("bin");
        let added_components = dir.join("added");
        let script = format!(
            "case \"$2\" in list) cat {added_components} 2>/dev/null || true;; add) echo \"$3 (installed)\" >> {added_components};; esac",
            added_components = quoted(&added_components.to_string_lossy())
        );
        write_program(&bin.join("rustup"), &script);
        write_program(&bin.join("own-analyzer"), "true");
        let server = entry("own-analyzer", Install::Rustup("own-analyzer".into()));
        let servers = dir.join("servers");
        let command = prepared(&server, &dir, &dir, &servers, &find_program).unwrap();
        assert_eq!(
            words(command),
            [bin.join("own-analyzer").display().to_string()]
        );
        prepared(&server, &dir, &dir, &servers, &find_program).unwrap();
        let components = fs::read_to_string(&added_components).unwrap();
        assert_eq!(components.lines().count(), 1);
        // Компонент с тем же началом имени - другой.
        let others = format!(
            "own-analyzer-preview-{}-x\nown-analyzer2\n",
            env::consts::ARCH
        );
        fs::write(&added_components, others).unwrap();
        prepared(&server, &dir, &dir, &servers, &find_program).unwrap();
        let components = fs::read_to_string(&added_components).unwrap();
        assert_eq!(components.lines().count(), 3);
        let installed = format!("own-analyzer-{}-unknown-linux-gnu\n", env::consts::ARCH);
        fs::write(&added_components, installed).unwrap();
        prepared(&server, &dir, &dir, &servers, &find_program).unwrap();
        let components = fs::read_to_string(&added_components).unwrap();
        assert_eq!(components.lines().count(), 1);
    }

    /// Набор инструментов rustup выбирает по каталогу, из которого запущен.
    #[test]
    fn rustup_runs_in_the_project_root() {
        let (dir, find_program) = bench("rustup-root");
        let (bin, root) = (dir.join("bin"), dir.join("project"));
        fs::create_dir(&root).unwrap();
        let places = dir.join("places");
        write_program(
            &bin.join("rustup"),
            &format!("pwd >> {}", quoted(&places.to_string_lossy())),
        );
        write_program(&bin.join("own-analyzer"), "true");
        let server = entry("own-analyzer", Install::Rustup("own-analyzer".into()));
        prepared(&server, &root, &dir, &dir.join("servers"), &find_program).unwrap();
        let root = fs::canonicalize(&root).unwrap();
        // Список компонентов и установка.
        let expected_places = format!("{0}\n{0}\n", root.display());
        assert_eq!(fs::read_to_string(&places).unwrap(), expected_places);
    }

    #[test]
    fn package_and_plain_command_install_nothing_and_name_the_missing_program() {
        let (dir, find_program) = bench("package");
        let servers = dir.join("servers");
        let server = entry("own-absent-lsp", package("own-pkg"));
        let error = prepared(&server, &dir, &dir, &servers, &find_program).unwrap_err();
        assert_eq!(error, Phrase::NoProgram("own-absent-lsp".into()).into());
        write_program(&dir.join("bin/own-absent-lsp"), "true");
        assert!(prepared(&server, &dir, &dir, &servers, &find_program).is_ok());
        let without_tools = entry("{dir}/x", cargo_install("x@1.0.0"));
        let tool_error = prepared(&without_tools, &dir, &dir, &servers, &|_| None).unwrap_err();
        assert!(
            tool_error
                .full_text()
                .contains(&Phrase::ServerNeeds("cargo".into()).to_string())
        );
    }

    #[test]
    fn install_command_tells_each_way() {
        let servers = Path::new("/d/servers");
        let npm = entry("x", npm_install(&["a@1.0.0", "b@2.0.0"]));
        assert_eq!(
            npm.install_command(servers),
            format!(
                "rm -rf {0}.part && npm install --prefix {0}.part a@1.0.0 b@2.0.0 && \
                 rm -rf {0} && mv {0}.part {0}",
                npm.dir(servers).display()
            )
        );
        let own_crate = entry("x", cargo_install("own-lsp@1.0.0"));
        assert_eq!(
            own_crate.install_command(servers),
            format!(
                "cargo install --root {} --version 1.0.0 own-lsp --locked",
                own_crate.dir(servers).display()
            )
        );
        let apt = entry("x", package("clangd"));
        assert_eq!(apt.install_command(servers), "sudo apt install clangd");
        let php = super::super::entry(
            0,
            &vec![Default::default(); crate::lang::syntax::Language::MODULES.len()],
        )
        .unwrap();
        let line = php.install_command(servers);
        let dir = php.dir(servers).display().to_string();
        assert!(
            line.contains("sha256sum -c") && line.contains(&dir),
            "{line}"
        );
    }
}
