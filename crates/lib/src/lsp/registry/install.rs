//! Подготовка сервера записи реестра: находит его или ставит способом записи в каталог
//! серверов редактора (`~/.local/share/pepe/servers`) и даёт команду запуска; команда
//! установки для проверки окружения.

use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::Duration,
};

use super::{Install, ServerEntry};
use crate::infra::process::call;
use crate::lsp::Program;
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

/// `provide` с каталогом серверов `servers` и поиском программ `style`.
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
        // Языки одного сервера ставят его в один каталог: установки идут по одной, вторая
        // находит готовый.
        static INSTALLING: Mutex<()> = Mutex::new(());
        let _installing = INSTALLING.lock().unwrap_or_else(PoisonError::into_inner);
        if ready().is_err() || checked {
            install(&entry.install, &dir, style).map_err(|why| {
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

/// Ставит сервер способом `install` в каталог `dir`.
fn install(
    install: &Install,
    dir: &Path,
    style: &dyn Fn(&str) -> Option<PathBuf>,
) -> Result<(), String> {
    let required_program =
        |name: &str| style(name).ok_or_else(|| Phrase::ServerNeeds(&name).to_string());
    let run = |program: &Path, arguments: &[&OsStr]| {
        call(program, arguments, None, None, SERVER_INSTALL_STEP_TIMEOUT)
            .map_err(|output| last_line(&output))
    };
    let made = |dir: &Path| fs::create_dir_all(dir).map_err(|error| error.to_string());
    match install {
        Install::Nothing | Install::Package(_) => Ok(()),
        Install::Download { builds, .. } => {
            let system = crate::platform::SYSTEM;
            let build = (builds.iter())
                .find(|build| Some(build.system.as_str()) == system)
                .ok_or(t(text::UiText::NoBuildForSystem))?;
            let (curl, tar) = (required_program("curl")?, required_program("tar")?);
            made(dir)?;
            let archive = dir.join("server.tar.gz");
            let fetched = run(
                &curl,
                &[
                    "-sfL".as_ref(),
                    "-m".as_ref(),
                    "300".as_ref(),
                    "-o".as_ref(),
                    archive.as_ref(),
                    build.url.as_ref(),
                ],
            )
            .and_then(|_| {
                match crate::platform::sha256(&archive, SERVER_INSTALL_STEP_TIMEOUT)?
                    == build.sha256
                {
                    true => Ok(()),
                    false => Err(t(text::UiText::ChecksumMismatch).into()),
                }
            })
            .and_then(|()| {
                let unpack = [
                    "xzf".as_ref(),
                    archive.as_ref(),
                    "-C".as_ref(),
                    dir.as_ref(),
                ];
                run(&tar, &unpack).map(drop)
            });
            let _ = fs::remove_file(&archive);

            fetched
        }
        Install::Npm(packages) => {
            let node = required_program("node")?;
            let npm = required_program("npm")?;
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
            let packages = packages.iter().map(OsStr::new);
            let install: Vec<&OsStr> = install.into_iter().chain(packages).collect();

            run(Path::new("env"), &install).map(drop)
        }
        Install::Cargo(name) => {
            let cargo = required_program("cargo")?;
            let root: [&OsStr; 4] = [
                "install".as_ref(),
                "--root".as_ref(),
                dir.as_ref(),
                name.as_ref(),
            ];

            run(&cargo, &root).map(drop)
        }
        Install::Rustup(component) => {
            let rustup = required_program("rustup")?;
            let listed = run(
                &rustup,
                &["component", "list", "--installed"].map(OsStr::new),
            )?;
            if listed
                .lines()
                .any(|line| line.trim().starts_with(component.as_str()))
            {
                return Ok(());
            }

            run(&rustup, &["component", "add", component].map(OsStr::new)).map(drop)
        }
    }
}

/// Последняя строка вывода неудавшейся установки: в ней причина.
fn last_line(output: &str) -> String {
    let last = output.trim().lines().last();

    last.unwrap_or(t(text::UiText::NoExplanation)).to_owned()
}

impl ServerEntry {
    /// Как поставить сервер руками: команда для терминала. `servers` - каталог серверов.
    pub fn install_command(&self, servers: &Path) -> String {
        let place = self.dir(servers);
        let place = place.display();
        match &self.install {
            Install::Nothing => self.command.clone(),
            Install::Package(package) => format!("sudo apt install {package}"),
            Install::Download { builds, .. } => {
                let system = crate::platform::SYSTEM;
                let Some(build) = builds
                    .iter()
                    .find(|build| Some(build.system.as_str()) == system)
                else {
                    return t(text::UiText::NoBuildForSystem).into();
                };
                let (url, sum) = (&build.url, &build.sha256);

                format!(
                    "mkdir -p {place} && cd {place} && curl -sfLo p.tar.gz {url} && \
                     echo '{sum}  p.tar.gz' | sha256sum -c && tar xzf p.tar.gz && rm p.tar.gz"
                )
            }
            Install::Npm(packages) => {
                format!("npm install --prefix {place} {}", packages.join(" "))
            }
            Install::Cargo(name) => format!("cargo install --root {place} {name}"),
            Install::Rustup(component) => format!("rustup component add {component}"),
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

    #[test]
    fn npm_installs_packages_into_the_server_folder() {
        let (place, style) = bench("npm");
        let bin = place.join("bin");
        fake(&bin, "node", "true");
        let script = "while [ \"$1\" != --prefix ]; do shift; done; \
                      mkdir -p \"$2/node_modules/own\" && touch \"$2/node_modules/own/cli.js\"";
        fake(&bin, "npm", script);
        let own = entry(
            "node {dir}/node_modules/own/cli.js --stdio",
            Install::Npm(vec!["own".into(), "typescript".into()]),
        );
        let servers = place.join("servers");
        let command = prepare(&own, &place, &servers, &style).unwrap();
        let script = servers.join("own/node_modules/own/cli.js");
        let node = bin.join("node").display().to_string();
        assert_eq!(
            words(command),
            [node, script.display().to_string(), "--stdio".into()]
        );
    }

    #[test]
    fn cargo_installs_the_crate_under_its_root() {
        let (place, style) = bench("cargo");
        let script = "mkdir -p \"$3/bin\" && echo > \"$3/bin/$4\"";
        fake(&place.join("bin"), "cargo", script);
        let own = entry("{dir}/bin/own-lsp", Install::Cargo("own-lsp".into()));
        let servers = place.join("servers");
        let command = prepare(&own, &place, &servers, &style).unwrap();
        let binary = servers.join("own/bin/own-lsp").display().to_string();
        assert_eq!(words(command), [binary]);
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
        let without = entry("{dir}/x", Install::Cargo("x".into()));
        let failed = prepare(&without, &place, &servers, &|_| None).unwrap_err();
        assert!(failed.contains(&Phrase::ServerNeeds(&"cargo").to_string()));
    }

    #[test]
    fn install_command_tells_each_way() {
        let servers = Path::new("/d/servers");
        let npm = entry("x", Install::Npm(vec!["a".into(), "b".into()]));
        assert_eq!(
            npm.install_command(servers),
            "npm install --prefix /d/servers/own a b"
        );
        let apt = entry("x", Install::Package("clangd".into()));
        assert_eq!(apt.install_command(servers), "sudo apt install clangd");
        let php = super::super::entry(0, &vec![Default::default(); 26]).unwrap();
        let line = php.install_command(servers);
        assert!(line.contains("sha256sum -c") && line.contains("/d/servers/PHPantom/1.1.0"));
    }
}
