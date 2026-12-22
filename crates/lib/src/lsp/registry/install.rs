//! Подготовка сервера записи реестра: находит его или ставит способом записи в каталог
//! серверов редактора (`~/.local/share/pepe/servers`) и даёт команду запуска; команда
//! установки для проверки окружения.

use std::{
    collections::BTreeMap,
    env,
    ffi::{OsStr, OsString},
    fs,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use super::{Install, ServerEntry, VersionedPackage};
use crate::infra::process::{call, quoted};
use crate::lsp::Program;
use crate::platform::environment;
use crate::text::{self, Phrase, t};

/// Сколько ждать каждого шага установки языкового сервера.
const SERVER_INSTALL_STEP_TIMEOUT: Duration = Duration::from_secs(600);

/// Команда запуска сервера записи `entry`: найденного или поставленного в каталог серверов.
/// Вызывать из фонового потока.
pub fn find_or_install(entry: &ServerEntry) -> Result<Program, String> {
    let home = crate::platform::home().ok_or(t(text::UiText::NoHome))?;
    let data = crate::platform::data().ok_or(t(text::UiText::NoHome))?;
    let style = |name: &str| crate::infra::process::tool(name, &home);

    prepare(entry, &home, &data.join("servers"), &style)
}

/// `find_or_install` с каталогом серверов `servers` и поиском программ `style`.
fn prepare(
    entry: &ServerEntry,
    home: &Path,
    servers: &Path,
    style: &dyn Fn(&str) -> Option<PathBuf>,
) -> Result<Program, String> {
    let dir = entry.dir(servers);
    let ready = || entry.located(&dir, home, style, &|path: &Path| path.is_file());
    // Компонент rustup не виден по файлам: его прокси на месте и без него.
    let checked = matches!(entry.install, Install::Rustup(_));
    if ready().is_err() || checked {
        // Языки одного сервера ставят его в один каталог: его установки идут по одной, вторая
        // находит готовый. Разные серверы друг друга не ждут.
        static INSTALLING: Mutex<BTreeMap<PathBuf, Arc<Mutex<()>>>> = Mutex::new(BTreeMap::new());
        let own = {
            let mut installing = INSTALLING.lock().unwrap_or_else(PoisonError::into_inner);

            Arc::clone(installing.entry(servers.join(&entry.name)).or_default())
        };
        let _installing = own.lock().unwrap_or_else(PoisonError::into_inner);
        if ready().is_err() || checked {
            install(&entry.install, servers, &dir, style).map_err(|why| {
                Phrase::ServerNotInstalled {
                    name: &entry.name,
                    why: &why,
                }
                .to_string()
            })?;
        }
    }

    ready()
}

/// Запускает шаг установки; отказ - последней строкой вывода.
fn run(program: &Path, arguments: &[&OsStr]) -> Result<String, String> {
    call(program, arguments, None, None, SERVER_INSTALL_STEP_TIMEOUT)
        .map_err(|output| last_line(&output))
}

fn required_program(
    name: &str,
    style: &dyn Fn(&str) -> Option<PathBuf>,
) -> Result<PathBuf, String> {
    style(name).ok_or_else(|| Phrase::ServerNeeds(&name).to_string())
}

/// Ставит сервер способом `install`; свои файлы он получает в каталоге `dir` каталога серверов
/// `servers`. Ставится он рядом и встаёт на место целиком: оборванная установка не похожа на
/// готовый сервер.
fn install(
    install: &Install,
    servers: &Path,
    dir: &Path,
    style: &dyn Fn(&str) -> Option<PathBuf>,
) -> Result<(), String> {
    match install {
        Install::Nothing | Install::Package(_) => return Ok(()),
        Install::Rustup(component) => return add_component(component, style),
        Install::Download { .. } | Install::Npm(_) | Install::Cargo(_) => {}
    }
    // Прежний каталог удаляется: он обязан лежать внутри каталога серверов.
    let mut inside = dir
        .strip_prefix(servers)
        .into_iter()
        .flat_map(Path::components);
    let name = (dir.file_name())
        .filter(|_| inside.all(|part| matches!(part, Component::Normal(_))))
        .filter(|_| {
            dir.strip_prefix(servers)
                .is_ok_and(|inside| inside != Path::new(""))
        })
        .ok_or_else(|| Phrase::BadServerFolder(&dir.display()).to_string())?;
    let mut unfinished = OsString::from(".");
    unfinished.push(name);
    unfinished.push(format!(".{}.pepe-install", std::process::id()));
    let unfinished = dir.with_file_name(unfinished);
    let installed = install_files(install, &unfinished, style).and_then(|()| {
        fs::rename(&unfinished, dir)
            .or_else(|_| {
                fs::remove_dir_all(dir)?;
                fs::rename(&unfinished, dir)
            })
            .map_err(|error| error.to_string())
    });
    if installed.is_err() {
        let _ = fs::remove_dir_all(&unfinished);
    }

    installed
}

/// Скачивает или собирает файлы сервера в новый каталог `dir`.
fn install_files(
    install: &Install,
    dir: &Path,
    style: &dyn Fn(&str) -> Option<PathBuf>,
) -> Result<(), String> {
    let required_program = |name: &str| required_program(name, style);
    let made = |dir: &Path| fs::create_dir_all(dir).map_err(|error| error.to_string());
    match install {
        Install::Nothing | Install::Package(_) | Install::Rustup(_) => Ok(()),
        Install::Download { builds, .. } => {
            let system = crate::platform::SYSTEM;
            let build = (builds.iter())
                .find(|build| Some(build.system.as_str()) == system)
                .ok_or(t(text::UiText::NoBuildForSystem))?;
            let (curl, tar) = (required_program("curl")?, required_program("tar")?);
            made(dir)?;
            let archive = dir.join("server.tar.gz");
            // Без хода скачивания, но с причиной отказа.
            let download = [
                "-sSfL".as_ref(),
                "-m".as_ref(),
                "300".as_ref(),
                "-o".as_ref(),
                archive.as_ref(),
                build.url.as_ref(),
            ];
            run(&curl, &download).map_err(|why| Phrase::DownloadFailed(&why).to_string())?;
            let sum = crate::platform::sha256(&archive, SERVER_INSTALL_STEP_TIMEOUT)?;
            if !sum.eq_ignore_ascii_case(&build.sha256) {
                return Err(t(text::UiText::ChecksumMismatch).into());
            }
            let unpack = [
                "xzf".as_ref(),
                archive.as_ref(),
                "-C".as_ref(),
                dir.as_ref(),
            ];
            run(&tar, &unpack)?;

            fs::remove_file(&archive).map_err(|error| error.to_string())
        }
        Install::Npm(packages) => {
            let node = required_program("node")?;
            let npm = required_program("npm")?;
            made(dir)?;
            // npm запускает node по имени: каталог найденного node встаёт в начало PATH.
            let bin = node.parent().unwrap_or(Path::new("/"));
            let path = env::var_os("PATH").unwrap_or_default();
            let path = env::join_paths([bin.to_owned()].into_iter().chain(env::split_paths(&path)));
            let mut variable = OsString::from("PATH=");
            variable.push(path.map_err(|error| error.to_string())?);
            let install: [&OsStr; 7] = [
                variable.as_ref(),
                npm.as_ref(),
                "install".as_ref(),
                "--no-audit".as_ref(),
                "--no-fund".as_ref(),
                "--prefix".as_ref(),
                dir.as_ref(),
            ];
            let packages: Vec<String> = packages.iter().map(ToString::to_string).collect();
            let packages = packages.iter().map(OsStr::new);
            let install: Vec<&OsStr> = install.into_iter().chain(packages).collect();

            run(Path::new("env"), &install).map(drop)
        }
        Install::Cargo(VersionedPackage { name, version }) => {
            let cargo = required_program("cargo")?;
            made(dir)?;
            let install: [&OsStr; 6] = [
                "install".as_ref(),
                "--root".as_ref(),
                dir.as_ref(),
                "--version".as_ref(),
                version.as_ref(),
                name.as_ref(),
            ];

            run(&cargo, &install).map(drop)
        }
    }
}

/// Добавляет компонент rustup, если его нет.
fn add_component(component: &str, style: &dyn Fn(&str) -> Option<PathBuf>) -> Result<(), String> {
    let rustup = required_program("rustup", style)?;
    let listed = run(
        &rustup,
        &["component", "list", "--installed"].map(OsStr::new),
    )?;
    if listed
        .lines()
        .any(|line| line.trim().starts_with(component))
    {
        return Ok(());
    }

    run(&rustup, &["component", "add", component].map(OsStr::new)).map(drop)
}

/// Последняя строка вывода неудавшейся установки: в ней причина.
fn last_line(output: &str) -> String {
    let last = output.trim().lines().last();

    last.unwrap_or(t(text::UiText::NoExplanation)).to_owned()
}

impl ServerEntry {
    /// Как поставить сервер руками: команда для терминала. `servers` - каталог серверов.
    pub fn install_command(&self, servers: &Path) -> String {
        let place = quoted(&self.dir(servers).to_string_lossy());
        match &self.install {
            Install::Nothing => self.command.clone(),
            Install::Package(package) => environment::apt(&quoted(package)),
            Install::Download { builds, .. } => {
                let system = crate::platform::SYSTEM;
                let Some(build) = builds
                    .iter()
                    .find(|build| Some(build.system.as_str()) == system)
                else {
                    return t(text::UiText::NoBuildForSystem).into();
                };

                Phrase::InstallArchive {
                    place: &place,
                    url: &quoted(&build.url),
                    sum: &quoted(&format!("{}  p.tar.gz", build.sha256)),
                }
                .to_string()
            }
            Install::Npm(packages) => {
                let packages: Vec<String> = packages
                    .iter()
                    .map(|package| quoted(&package.to_string()))
                    .collect();

                Phrase::InstallNpm {
                    place: &place,
                    packages: &packages.join(" "),
                }
                .to_string()
            }
            Install::Cargo(VersionedPackage { name, version }) => Phrase::InstallCargo {
                place: &place,
                name: &quoted(name),
                version: &quoted(version),
            }
            .to_string(),
            Install::Rustup(component) => Phrase::InstallRustup(&quoted(component)).to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::util::TempDir;
    use crate::lsp::registry::Build;

    /// Подставная программа `name` в `bin`: сценарий оболочки.
    fn fake(bin: &Path, name: &str, script: &str) {
        let file = bin.join(name);
        fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
        crate::platform::set_mode(&file, 0o755).unwrap();
    }

    /// Каталог с подставными программами и поиск: сначала они, потом настоящие из PATH.
    fn bench(name: &str) -> (TempDir, impl Fn(&str) -> Option<PathBuf>) {
        let place = TempDir::new(name);
        fs::create_dir_all(place.join("bin")).unwrap();
        let bin = place.join("bin");
        let style = move |name: &str| {
            let fake = bin.join(name);
            match fake.is_file() {
                true => Some(fake),
                false => crate::infra::process::tool(name, Path::new("/nonexistent")),
            }
        };

        (place, style)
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
            .map(|it| VersionedPackage::parse(it).unwrap());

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
        let (place, style) = bench("download");
        let source = place.join("source");
        fs::create_dir_all(&source).unwrap();
        fake(&source, "own-lsp", "true");
        let archive = place.join("own.tar.gz");
        let pack = [
            "czf".as_ref(),
            archive.as_os_str(),
            "-C".as_ref(),
            source.as_os_str(),
            "own-lsp".as_ref(),
        ];
        call("tar", &pack, None, None, SERVER_INSTALL_STEP_TIMEOUT).unwrap();
        // Подставной curl кладёт готовый архив туда, куда его просят (-o).
        let script = format!(
            "while [ \"$1\" != -o ]; do shift; done; cp {} \"$2\"",
            archive.display()
        );
        fake(&place.join("bin"), "curl", &script);
        let sum = crate::platform::sha256(&archive, SERVER_INSTALL_STEP_TIMEOUT).unwrap();
        let build = |sha256: &str| Install::Download {
            version: "1.0".into(),
            builds: vec![Build {
                system: crate::platform::SYSTEM.unwrap().into(),
                url: "https://example.invalid/own.tar.gz".into(),
                sha256: sha256.into(),
            }],
        };
        let servers = place.join("servers");
        let wrong = entry("{dir}/own-lsp --stdio", build("00"));
        let failed = prepare(&wrong, &place, &servers, &style).unwrap_err();
        assert!(failed.contains(t(text::UiText::ChecksumMismatch)));
        let right = entry("{dir}/own-lsp --stdio", build(&sum));
        let command = prepare(&right, &place, &servers, &style).unwrap();
        let binary = servers.join("own/1.0/own-lsp");
        assert_eq!(
            words(command),
            [binary.display().to_string(), "--stdio".into()]
        );
        assert!(!servers.join("own/1.0/server.tar.gz").exists());
    }

    /// Сборка под эту систему по адресу `url`.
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

    /// Архив `own.tar.gz` каталога `place` с сервером `own-lsp`: его адрес и SHA-256.
    fn packed(place: &Path) -> (String, String) {
        fake(place, "own-lsp", "true");
        let archive = place.join("own.tar.gz");
        let pack = ["czf".as_ref(), archive.as_os_str(), "-C".as_ref()];
        let pack = [&pack[..], &[place.as_os_str(), "own-lsp".as_ref()]].concat();
        call("tar", &pack, None, None, SERVER_INSTALL_STEP_TIMEOUT).unwrap();
        let sum = crate::platform::sha256(&archive, SERVER_INSTALL_STEP_TIMEOUT).unwrap();

        (format!("file://{}", archive.display()), sum)
    }

    /// Программа, убитая посреди записи, не оставляет сервера, похожего на готовый; следующая
    /// установка доводит дело до конца. Дважды: каталог сервера бывает и занят.
    #[test]
    fn interrupted_install_is_not_a_ready_server() {
        let (place, style) = bench("interrupted");
        let (url, sum) = packed(&place);
        let bin = place.join("bin");
        let died = place.join("died");
        let once = format!("[ -e {0} ] || {{ touch {0}; mkdir -p", died.display());
        let real = crate::infra::process::tool("tar", Path::new("/nonexistent")).unwrap();
        let tar = format!(
            "{once} \"$4\"; echo half > \"$4/own-lsp\"; kill -9 $$; }}; exec {} \"$@\"",
            real.display()
        );
        fake(&bin, "tar", &tar);
        fake(&bin, "node", "true");
        let npm = format!(
            "while [ \"$1\" != --prefix ]; do shift; done; {once} \"$2\"; \
             echo half > \"$2/own-lsp\"; kill -9 $$; }}; echo whole > \"$2/own-lsp\""
        );
        fake(&bin, "npm", &npm);
        for (install, folder) in [
            (download(&url, &sum), "own/1.0"),
            (npm_install(&["own@2.0.0"]), "own/2.0.0"),
        ] {
            let _ = fs::remove_file(&died);
            let own = entry("{dir}/own-lsp", install);
            let servers = place.join("servers").join(folder.replace('/', "-"));
            assert!(prepare(&own, &place, &servers, &style).is_err());
            let binary = servers.join(folder).join("own-lsp");
            assert!(!binary.exists());
            fs::create_dir_all(binary.parent().unwrap().join("прежнее")).unwrap();
            prepare(&own, &place, &servers, &style).unwrap();
            assert_ne!(fs::read_to_string(&binary).unwrap(), "half\n");
            let around = fs::read_dir(binary.parent().unwrap().parent().unwrap()).unwrap();
            assert_eq!(around.count(), 1);
        }
    }

    /// Имя сервера из настроек не уводит удаление прежнего каталога из каталога серверов.
    #[test]
    fn folder_outside_the_servers_is_not_replaced() {
        let (place, style) = bench("outside");
        fake(&place.join("bin"), "cargo", "true");
        fs::write(place.join("kept"), "").unwrap();
        for name in ["..", ".", "../x"] {
            let mut own = entry("{dir}/own-lsp", cargo_install("own@1.0.0"));
            own.name = name.into();
            assert!(prepare(&own, &place, &place.join("servers"), &style).is_err());
        }
        assert!(place.join("kept").exists());
    }

    #[test]
    fn failed_download_tells_the_reason() {
        let (place, style) = bench("refused");
        let absent = format!("file://{}", place.join("absent.tar.gz").display());
        let own = entry("{dir}/own-lsp", download(&absent, "00"));
        let failed = prepare(&own, &place, &place.join("servers"), &style).unwrap_err();
        assert!(failed.contains("curl: (37)"), "{failed}");
        assert!(
            failed.contains(&Phrase::DownloadFailed(&"").to_string()),
            "{failed}"
        );
    }

    #[test]
    fn checksum_is_compared_in_any_letter_case() {
        let (place, style) = bench("checksum");
        let (url, sum) = packed(&place);
        let own = entry("{dir}/own-lsp", download(&url, &sum.to_uppercase()));
        prepare(&own, &place, &place.join("servers"), &style).unwrap();
    }

    /// Пока ставится один сервер, компонент rustup другого проверяется без ожидания.
    #[test]
    fn install_of_one_server_does_not_hold_another() {
        let (place, _) = bench("parallel");
        let bin = place.join("bin");
        let (started, finish) = (place.join("started"), place.join("finish"));
        let slow = format!(
            "touch {}; while [ ! -e {} ]; do sleep 0.05; done",
            started.display(),
            finish.display()
        );
        fake(&bin, "cargo", &slow);
        fake(&bin, "rustup", "echo own-analyzer");
        fake(&bin, "own-analyzer", "true");
        let mut slow = entry("{dir}/slow", cargo_install("slow@1.0.0"));
        slow.name = "slow".into();
        let quick = entry("own-analyzer", Install::Rustup("own-analyzer".into()));
        let servers = place.join("servers");
        let (done, ready) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| prepare(&slow, &place, &servers, &|name| tool_in(&bin, name)));
            while !started.exists() {
                std::thread::sleep(Duration::from_millis(10));
            }
            scope.spawn(|| {
                let found = prepare(&quick, &place, &servers, &|name| tool_in(&bin, name));
                let _ = done.send(found.is_ok());
            });
            let found = ready.recv_timeout(Duration::from_secs(5));
            fs::write(&finish, "").unwrap();
            assert_eq!(found, Ok(true));
        });
    }

    /// Программа `name` в каталоге `bin`.
    fn tool_in(bin: &Path, name: &str) -> Option<PathBuf> {
        Some(bin.join(name)).filter(|file| file.is_file())
    }

    /// Команда установки исполняется оболочкой как есть: пробел в пути и знаки в адресе.
    #[test]
    fn install_command_runs_with_spaces_and_signs() {
        let (place, _) = bench("команда с пробелом");
        let (_, sum) = packed(&place);
        let odd = place.join("own.tar.gz?a=1&b='2'");
        fs::rename(place.join("own.tar.gz"), &odd).unwrap();
        fake(&place.join("bin"), "curl", "cp \"$3\" \"$2\"");
        let own = entry("{dir}/own-lsp", download(&odd.to_string_lossy(), &sum));
        let servers = place.join("servers");
        let command = own.install_command(&servers);
        let command = format!(
            "PATH={}:$PATH; {command}",
            quoted(&place.join("bin").to_string_lossy())
        );
        call(
            "sh",
            &["-c", &command],
            None,
            None,
            SERVER_INSTALL_STEP_TIMEOUT,
        )
        .unwrap();
        assert!(servers.join("own/1.0/own-lsp").is_file());
        let npm = entry("x", npm_install(&["@own/a@1.0.0"]));
        assert_eq!(
            npm.install_command(Path::new("/мой d")),
            "npm install --prefix '/мой d/own/1.0.0' @own/a@1.0.0"
        );
    }

    #[test]
    fn npm_installs_packages_into_the_server_folder() {
        let (place, style) = bench("npm");
        let bin = place.join("bin");
        fake(&bin, "node", "true");
        let script = "while [ \"$1\" != --prefix ]; do shift; done; \
                      mkdir -p \"$2/node_modules/own\" && echo \"$3 $4\" > \"$2/node_modules/own/cli.js\"";
        fake(&bin, "npm", script);
        let own = entry(
            "node {dir}/node_modules/own/cli.js --stdio",
            npm_install(&["own@1.0.0", "typescript@6.0.3"]),
        );
        let servers = place.join("servers");
        let command = prepare(&own, &place, &servers, &style).unwrap();
        let script = servers.join("own/1.0.0_6.0.3/node_modules/own/cli.js");
        let node = bin.join("node").display().to_string();
        assert_eq!(
            words(command),
            [node, script.display().to_string(), "--stdio".into()]
        );
        assert_eq!(
            fs::read_to_string(&script).unwrap(),
            "own@1.0.0 typescript@6.0.3\n"
        );
    }

    #[test]
    fn cargo_installs_the_crate_under_its_root() {
        let (place, style) = bench("cargo");
        let script = "mkdir -p \"$3/bin\" && echo \"$4 $5\" > \"$3/bin/$6\"";
        fake(&place.join("bin"), "cargo", script);
        let servers = place.join("servers");
        // Другая версия ставится в свой каталог, а не берётся прежняя.
        for version in ["1.0.0", "1.1.0"] {
            let own = entry(
                "{dir}/bin/own-lsp",
                cargo_install(&format!("own-lsp@{version}")),
            );
            let command = prepare(&own, &place, &servers, &style).unwrap();
            let binary = servers.join("own").join(version).join("bin/own-lsp");
            assert_eq!(words(command), [binary.display().to_string()]);
            assert_eq!(
                fs::read_to_string(&binary).unwrap(),
                format!("--version {version}\n")
            );
        }
    }

    #[test]
    fn rustup_adds_the_component_once() {
        let (place, style) = bench("rustup");
        let bin = place.join("bin");
        let added = place.join("added");
        let script = format!(
            "case \"$2\" in list) cat {added} 2>/dev/null || true;; add) echo \"$3 (installed)\" >> {added};; esac",
            added = added.display()
        );
        fake(&bin, "rustup", &script);
        fake(&bin, "own-analyzer", "true");
        let own = entry("own-analyzer", Install::Rustup("own-analyzer".into()));
        let servers = place.join("servers");
        let command = prepare(&own, &place, &servers, &style).unwrap();
        assert_eq!(
            words(command),
            [bin.join("own-analyzer").display().to_string()]
        );
        prepare(&own, &place, &servers, &style).unwrap();
        let listed = fs::read_to_string(&added).unwrap();
        assert_eq!(listed.lines().count(), 1);
    }

    #[test]
    fn package_and_plain_command_install_nothing_and_name_the_missing_program() {
        let (place, style) = bench("package");
        let servers = place.join("servers");
        let own = entry("own-absent-lsp", Install::Package("own-pkg".into()));
        let missing = prepare(&own, &place, &servers, &style).unwrap_err();
        assert_eq!(missing, Phrase::NoProgram(&"own-absent-lsp").to_string());
        fake(&place.join("bin"), "own-absent-lsp", "true");
        assert!(prepare(&own, &place, &servers, &style).is_ok());
        let without = entry("{dir}/x", cargo_install("x@1.0.0"));
        let failed = prepare(&without, &place, &servers, &|_| None).unwrap_err();
        assert!(failed.contains(&Phrase::ServerNeeds(&"cargo").to_string()));
    }

    #[test]
    fn install_command_tells_each_way() {
        let servers = Path::new("/d/servers");
        let npm = entry("x", npm_install(&["a@1.0.0", "b@2.0.0"]));
        assert_eq!(
            npm.install_command(servers),
            "npm install --prefix /d/servers/own/1.0.0_2.0.0 a@1.0.0 b@2.0.0"
        );
        let own_crate = entry("x", cargo_install("own-lsp@1.0.0"));
        assert_eq!(
            own_crate.install_command(servers),
            "cargo install --root /d/servers/own/1.0.0 --version 1.0.0 own-lsp"
        );
        let apt = entry("x", Install::Package("clangd".into()));
        assert_eq!(apt.install_command(servers), "sudo apt install clangd");
        let php = super::super::entry(0, &vec![Default::default(); 26]).unwrap();
        let line = php.install_command(servers);
        assert!(line.contains("sha256sum -c") && line.contains("/d/servers/PHPantom/1.1.0"));
    }
}
