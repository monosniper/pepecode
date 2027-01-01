//! Реестр языковых серверов: какой сервер обслуживает язык, как его запустить и как поставить.
//! Встроенные записи (`builtin`) действуют по умолчанию, а настройки `server.<модуль>`
//! переопределяют запись языка или дают сервер языку, у которого его нет. Запуск, установка
//! (`install`) и проверка окружения знают о сервере только то, что есть в записи.

mod install;

use pepe_core::visible_path;
use std::{
    ffi::OsString,
    fmt,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use serde_json::Value;

pub use install::find_or_install;

use crate::{
    infra::{dirs::expand_home, failure::Failure, util::quoted_words},
    lang::languages::{Language, SERVERS, ServerDescription, ServerInstall},
    lsp::Program,
    platform::PackageName,
    text::{self, Phrase, Wording, shown},
};

/// Как ставится сервер.
#[derive(Clone, Debug, PartialEq)]
pub enum Install {
    /// Ничего не ставить: программа команды ищется в PATH или по пути.
    Nothing,
    /// Скачать архив `.tar.gz` с готовой сборкой под эту систему, проверить SHA-256 и распаковать в
    /// каталог сервера `<имя>/<версия>`.
    Download { version: String, builds: Vec<Build> },
    /// Поставить пакеты npm в каталог сервера `<имя>/<версии>` (`npm install --prefix`).
    Npm(Vec<VersionedPackage>),
    /// Собрать крейт в каталог сервера `<имя>/<версия>` (`cargo install --root`).
    Cargo(VersionedPackage),
    /// Добавить компонент rustup. Своей версии у него нет: она та же, что у набора инструментов
    /// Rust.
    Rustup(String),
    /// Системный пакет, который ставится из окошка "не хватает программы": имена у разных
    /// менеджеров пакетов. Версию выбирает система.
    Package(Vec<PackageName>),
}

/// Пакет npm или крейт с точной версией; пишется `имя@версия`.
#[derive(Clone, Debug, PartialEq)]
pub struct VersionedPackage {
    pub name: String,
    pub version: String,
}

impl VersionedPackage {
    pub fn new(name: &str, version: &str) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
        }
    }

    /// Разбирает `имя@версия`. Диапазон (`^1`), метка (`latest`) и неполная версия не принимаются.
    fn parse(text: &str) -> Option<Self> {
        let (name, version) = text.rsplit_once('@')?;

        (!name.is_empty() && is_exact_version(version)).then(|| Self::new(name, version))
    }
}

impl fmt::Display for VersionedPackage {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}@{}", self.name, self.version)
    }
}

/// Состоит ли версия из трёх чисел через точку, за которыми может стоять метка выпуска или сборки:
/// `1.2.3`, `1.2.3-rc.1`.
fn is_exact_version(version: &str) -> bool {
    let end = version.find(['-', '+']).unwrap_or(version.len());
    let (numbers, label) = version.split_at(end);
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let is_label_char = |char: char| char.is_ascii_alphanumeric() || ".-+".contains(char);

    numbers.split('.').count() == 3
        && numbers.split('.').all(is_number)
        && label.len() != 1
        && label.chars().all(is_label_char)
}

/// Система сборки из настроек: архив выбрал пользователь, и он подходит любой.
const ANY_SYSTEM: &str = "any";

/// Готовая сборка под систему `system` (`platform::SYSTEM` или `ANY_SYSTEM`): адрес и SHA-256
/// архива.
#[derive(Clone, Debug, PartialEq)]
pub struct Build {
    pub system: String,
    pub url: String,
    pub sha256: String,
}

/// Запись реестра: сервер, его языки, команда и установка.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerEntry {
    /// Имя сервера: в окошке "не хватает программы", проверке окружения и каталоге серверов.
    pub name: String,
    /// Номера модулей языков (`Language::MODULES`).
    pub modules: Vec<usize>,
    /// Программа и аргументы через пробел. `{dir}` означает каталог сервера в каталоге серверов.
    /// Программа вида `{dir}/<путь>` берётся из PATH по имени файла, если она там есть.
    pub command: String,
    pub install: Install,
    /// Настройки `initialize` для окна просмотра, где открыт чужой код.
    pub review: Option<Value>,
}

/// Запись языка из настроек; пустое поле берётся из встроенной записи. Если задана команда, но не
/// способ установки, ничего не ставится.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServerOverride {
    pub command: String,
    pub install: Option<Install>,
    pub name: String,
}

/// Встроенные записи - из описаний языков.
fn builtin() -> Vec<ServerEntry> {
    let entry = |server: &ServerDescription| ServerEntry {
        name: server.name.into(),
        modules: server.languages.iter().map(|it| it.module()).collect(),
        command: server.command.into(),
        install: match server.install {
            ServerInstall::Nothing => Install::Nothing,
            ServerInstall::Command(install) => {
                Install::parse(install).expect("установка сервера в описании языка")
            }
            ServerInstall::Package(names) => Install::Package(
                (names.iter())
                    .map(|&(manager, name)| PackageName {
                        manager: manager.into(),
                        name: name.into(),
                    })
                    .collect(),
            ),
            ServerInstall::Builds { version, builds } => Install::Download {
                version: version.into(),
                builds: (builds.iter())
                    .map(|&(system, url, sha256)| Build {
                        system: system.into(),
                        url: url.into(),
                        sha256: sha256.into(),
                    })
                    .collect(),
            },
        },
        review: (server.review).map(|review| {
            serde_json::from_str(review).expect("настройки просмотра в описании языка")
        }),
    };

    SERVERS.iter().map(entry).collect()
}

/// Номер модуля языка по имени.
pub fn module(name: &str) -> Option<usize> {
    Language::MODULES
        .iter()
        .position(|candidate| *candidate == name)
}

/// Запись сервера для модуля языка `module` с учётом настроек `overrides`; `None` - у языка сервера
/// нет.
pub fn entry(module: usize, overrides: &[ServerOverride]) -> Option<ServerEntry> {
    let server_override = &overrides[module];
    let builtin = builtin()
        .into_iter()
        .find(|entry| entry.modules.contains(&module));
    if *server_override == ServerOverride::default() {
        return builtin.map(|mut entry| {
            entry
                .modules
                .retain(|&other| overrides[other] == ServerOverride::default());
            entry
        });
    }
    let mut entry = builtin.unwrap_or_else(|| ServerEntry {
        name: Language::MODULES[module].into(),
        modules: Vec::new(),
        command: String::new(),
        install: Install::Nothing,
        review: None,
    });
    entry.modules = vec![module];
    if !server_override.command.is_empty() {
        entry.command = server_override.command.clone();
        entry.install = Install::Nothing;
    }
    if let Some(install) = &server_override.install {
        entry.install = install.clone();
    }
    if !server_override.name.is_empty() {
        entry.name = server_override.name.clone();
    }

    Some(entry).filter(|entry| !entry.command.trim().is_empty())
}

/// Записи серверов всех языков, каждая один раз.
pub fn entries(overrides: &[ServerOverride]) -> Vec<ServerEntry> {
    let mut entries: Vec<ServerEntry> = Vec::new();
    for module in 0..Language::MODULES.len() {
        if let Some(entry) = entry(module, overrides).filter(|entry| !entries.contains(entry)) {
            entries.push(entry);
        }
    }

    entries
}

/// Есть ли у модуля `module` языковой сервер. Для остальных языков доступна только подсветка.
pub fn has_server(module: usize, overrides: &[ServerOverride]) -> bool {
    entry(module, overrides).is_some()
}

/// Копия `name`, живущая до выхода из редактора. Каждое имя хранится один раз.
pub fn interned(name: &str) -> &'static str {
    static NAMES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(existing) = names.iter().find(|existing| **existing == name) {
        return existing;
    }
    let name: &'static str = Box::leak(name.into());
    names.push(name);

    name
}

impl Install {
    /// Разбирает способ установки из настроек: `download <адрес> <sha256> <версия>`,
    /// `npm <пакет>@<версия> ...`, `cargo <крейт>@<версия>`, `rustup <компонент>`,
    /// `package <пакет>`.
    pub fn parse(text: &str) -> Result<Self, Wording> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let to_string = |word: &&str| (*word).to_owned();
        let versioned = |word: &&str| {
            VersionedPackage::parse(word)
                .ok_or_else(|| Phrase::ServerPackageNeedsVersion(shown(word)))
        };

        Ok(match words.as_slice() {
            ["download", url, sha256, version] => Self::Download {
                version: to_string(version),
                builds: vec![Build {
                    system: ANY_SYSTEM.into(),
                    url: to_string(url),
                    sha256: to_string(sha256),
                }],
            },
            ["npm", packages @ ..] if !packages.is_empty() => {
                Self::Npm(packages.iter().map(versioned).collect::<Result<_, _>>()?)
            }
            ["cargo", name] => Self::Cargo(versioned(name)?),
            ["rustup", name] => Self::Rustup(to_string(name)),
            ["package", name] => Self::Package(vec![PackageName::of_this_system(name)]),
            _ => return Err(Phrase::BadServerInstall(text.into()).into()),
        })
    }

    /// Программы, без которых установка не пройдёт.
    pub fn tools(&self) -> &'static [&'static str] {
        match self {
            Self::Download { .. } => &["curl", "tar"],
            Self::Npm(_) => &["node", "npm"],
            Self::Cargo(_) => &["cargo"],
            Self::Rustup(_) => &["rustup"],
            Self::Nothing | Self::Package(_) => &[],
        }
    }
}

impl ServerEntry {
    /// Каталог сервера внутри каталога серверов `servers`. У каждой версии он свой, а у установки
    /// из настроек - ещё и у каждого источника: версии разных пакетов совпадают.
    pub fn dir(&self, servers: &Path) -> PathBuf {
        let dir = servers.join(&self.name);
        let version = match &self.install {
            Install::Download { version, .. } => version.clone(),
            Install::Npm(packages) => {
                let versions: Vec<&str> = packages.iter().map(|it| it.version.as_str()).collect();

                versions.join("_")
            }
            Install::Cargo(package) => package.version.clone(),
            Install::Nothing | Install::Rustup(_) | Install::Package(_) => return dir,
        };
        let is_builtin =
            (builtin().iter()).any(|it| it.name == self.name && it.install == self.install);
        if is_builtin {
            return dir.join(version);
        }
        let source = match &self.install {
            Install::Download { builds, .. } => builds.iter().fold(String::new(), |text, build| {
                format!("{text} {} {}", build.url, build.sha256)
            }),
            Install::Npm(packages) => (packages.iter()).fold("npm".to_owned(), |text, package| {
                format!("{text} {package}")
            }),
            Install::Cargo(package) => format!("cargo {package}"),
            Install::Nothing | Install::Rustup(_) | Install::Package(_) => String::new(),
        };
        let hash = crate::infra::dirs::stable_hash(source.as_bytes()) as u32;

        dir.join(format!("{version}-{hash:08x}"))
    }

    /// Названия языков записи через запятую.
    pub fn titles(&self) -> String {
        let titles: Vec<&str> = (self.modules.iter())
            .map(|&module| Language::TABLE[module].0.title())
            .collect();

        titles.join(", ")
    }

    /// Программа команды запуска.
    pub fn program_word(&self) -> String {
        self.words().into_iter().next().unwrap_or_default()
    }

    /// Слова команды запуска. Слово с пробелом, например путь, записывают в кавычках.
    fn words(&self) -> Vec<String> {
        quoted_words(&self.command, "")
            .into_iter()
            .flatten()
            .collect()
    }

    /// Готовая команда запуска, если программа и файлы в каталоге сервера `dir` на месте; иначе
    /// ошибка называет недостающее. `find_program` ищет программу по имени, `is_executable`
    /// проверяет, что файл можно запустить, `file_exists` - что он есть. Программа по относительному
    /// пути не принимается: её подставил бы открытый проект.
    pub fn located(
        &self,
        dir: &Path,
        home: &Path,
        find_program: &dyn Fn(&str) -> Option<PathBuf>,
        is_executable: &dyn Fn(&Path) -> bool,
        file_exists: &dyn Fn(&Path) -> bool,
    ) -> Result<Program, Failure> {
        let words = self.words();
        let (program_word, arguments) = words
            .split_first()
            .ok_or(text::UiText::EmptyServerCommand)?;
        let program = match program_word.strip_prefix("{dir}/") {
            Some(relative_path) => {
                let name = Path::new(relative_path)
                    .file_name()
                    .and_then(|name| name.to_str());
                let path = PathBuf::from(expand_dir(program_word, dir));
                name.and_then(find_program)
                    .or(Some(path).filter(|path| is_executable(path)))
            }
            None if program_word.contains('/') => {
                Some(PathBuf::from(expand_home(program_word, home)))
                    .filter(|path| path.is_absolute() && is_executable(path))
            }
            None => find_program(program_word),
        };
        let program = program.ok_or_else(|| Phrase::NoProgram(shown(program_word)))?;
        let mut command = vec![program.into_os_string()];
        for word in arguments {
            let path = match word.contains("{dir}") {
                true => expand_dir(word, dir),
                false => expand_home(word, home),
            };
            if word.contains("{dir}") && !file_exists(Path::new(&path)) {
                return Err(Phrase::NoProgram(shown(visible_path(&path))).into());
            }
            command.push(path);
        }

        Ok(command)
    }
}

/// Подставляет в слово команды каталог сервера вместо `{dir}`.
fn expand_dir(word: &str, dir: &Path) -> OsString {
    let mut expanded_text = OsString::new();
    for (index, part) in word.split("{dir}").enumerate() {
        if index > 0 {
            expanded_text.push(dir);
        }
        expanded_text.push(part);
    }

    expanded_text
}

#[cfg(test)]
mod tests {
    fn package(name: &str) -> Install {
        Install::Package(vec![PackageName::of_this_system(name)])
    }

    use std::fs;

    use super::*;
    use crate::platform::{is_executable, set_mode};

    fn custom() -> Vec<ServerOverride> {
        vec![ServerOverride::default(); Language::MODULES.len()]
    }

    #[test]
    fn builtin_entries_serve_their_languages() {
        let custom = custom();
        let php = entry(module("php").unwrap(), &custom).unwrap();
        assert_eq!(php.name, "PHPantom");
        let script = entry(module("javascript").unwrap(), &custom).unwrap();
        assert_eq!(entry(module("typescript").unwrap(), &custom), Some(script));
        let Install::Download { version, builds } = &php.install else {
            panic!("{:?}", php.install);
        };
        assert_eq!((version.as_str(), builds.len()), ("1.1.0", 1));
        assert_eq!(builds[0].system, "x86_64-linux");
        let rust = entry(module("rust").unwrap(), &custom).unwrap();
        assert_eq!(rust.install, Install::Rustup("rust-analyzer".into()));
        // В чужом коде сервер ничего не запускает.
        let review = rust.review.unwrap();
        for pointer in [
            "/cargo/buildScripts/enable",
            "/procMacro/enable",
            "/checkOnSave",
        ] {
            assert_eq!(
                review.pointer(pointer),
                Some(&Value::Bool(false)),
                "{pointer}"
            );
        }
        assert_eq!(entry(module("python").unwrap(), &custom), None);
        assert_eq!(entries(&custom).len(), SERVERS.len());
        assert!(has_server(module("rust").unwrap(), &custom));
        assert!(!has_server(module("json").unwrap(), &custom));
    }

    #[test]
    fn settings_override_a_builtin_entry_or_add_a_server() {
        let mut custom = custom();
        let javascript = module("javascript").unwrap();
        custom[javascript].command = "deno lsp".into();
        let deno = entry(javascript, &custom).unwrap();
        assert_eq!(
            (deno.command.as_str(), &deno.install),
            ("deno lsp", &Install::Nothing)
        );
        assert_eq!(deno.modules, [javascript]);
        // TypeScript остаётся со встроенным сервером, но в его записи уже нет JavaScript.
        let typescript = entry(module("typescript").unwrap(), &custom).unwrap();
        assert_eq!(typescript.modules, [module("typescript").unwrap()]);
        assert_eq!(entries(&custom).len(), SERVERS.len() + 1);

        let rust = module("rust").unwrap();
        let cargo_install = Install::Cargo(VersionedPackage::new("ra", "0.3.1"));
        custom[rust].install = Some(cargo_install.clone());
        let rust = entry(rust, &custom).unwrap();
        assert_eq!(rust.command, "rust-analyzer");
        assert_eq!(rust.install, cargo_install);
        assert!(rust.review.is_some());

        let python = module("python").unwrap();
        custom[python] = ServerOverride {
            command: "pylsp".into(),
            install: Some(package("python3-pylsp")),
            name: "pylsp".into(),
        };
        let python = entry(python, &custom).unwrap();
        assert_eq!(python.install, package("python3-pylsp"));
        assert_eq!(python.name, "pylsp");
        // Одна установка без команды не даёт сервер языку, у которого нет встроенного.
        let go = module("go").unwrap();
        custom[go].install = Some(Install::Npm(vec![VersionedPackage::new("x", "1.0.0")]));
        assert_eq!(entry(go, &custom), None);
    }

    /// Путь с пробелом в команде сервера записывают в кавычках.
    #[test]
    fn quoted_path_is_one_word_of_the_server_command() {
        let mut server = entry(module("php").unwrap(), &custom()).unwrap();
        server.command = r#""/мои программы/lsp" --root '~/мой код' "{dir}/a b""#.into();
        assert_eq!(server.program_word(), "/мои программы/lsp");
        let command = server.located(
            Path::new("/серверы"),
            Path::new("/home/u"),
            &|_| None,
            &|path| path == Path::new("/мои программы/lsp"),
            &|path| path == Path::new("/серверы/a b"),
        );
        let words = [
            "/мои программы/lsp",
            "--root",
            "/home/u/мой код",
            "/серверы/a b",
        ];
        assert_eq!(command, Ok(words.map(OsString::from).into()));
    }

    #[test]
    fn install_is_parsed_from_its_words() {
        let parse = Install::parse;
        assert_eq!(
            parse("npm a@1.2.3 @own/b@2.0.0-rc.1"),
            Ok(Install::Npm(vec![
                VersionedPackage::new("a", "1.2.3"),
                VersionedPackage::new("@own/b", "2.0.0-rc.1")
            ]))
        );
        assert_eq!(
            parse("cargo taplo-cli@0.10.0"),
            Ok(Install::Cargo(VersionedPackage::new("taplo-cli", "0.10.0")))
        );
        assert_eq!(parse("rustup ra"), Ok(Install::Rustup("ra".into())));
        assert_eq!(parse("package clangd"), Ok(package("clangd")));
        let Ok(Install::Download { version, builds }) = parse("download https://x/a.tar.gz 00 2.0")
        else {
            panic!("download не разобран");
        };
        assert_eq!(
            (version.as_str(), builds[0].url.as_str()),
            ("2.0", "https://x/a.tar.gz")
        );
        assert!(parse("npm").is_err() && parse("pip x").is_err() && parse("").is_err());
    }

    #[test]
    fn install_without_an_exact_version_is_refused_with_a_hint() {
        for package in [
            "a",
            "@own/a",
            "a@",
            "@1.2.3",
            "a@latest",
            "a@^1.2.3",
            "a@1",
            "a@1.2",
            "a@1.2.x",
            "a@1.2.3-",
            "a@1.2.3/..",
        ] {
            let hint = Err(Phrase::ServerPackageNeedsVersion(shown(package)).into());
            assert_eq!(Install::parse(&format!("npm b@1.0.0 {package}")), hint);
            assert_eq!(Install::parse(&format!("cargo {package}")), hint);
        }
        let download = "download https://x/a.tar.gz 00";
        let hint = Err(Phrase::BadServerInstall(shown(download)).into());
        assert_eq!(Install::parse(download), hint);
    }

    #[test]
    fn server_folder_changes_with_any_version() {
        let folder = |install: &str| {
            let entry = ServerEntry {
                name: "own".into(),
                modules: Vec::new(),
                command: "own".into(),
                install: Install::parse(install).unwrap(),
                review: None,
            };

            entry.dir(Path::new("/s"))
        };
        let start = |folder: PathBuf| {
            folder
                .to_str()
                .unwrap()
                .rsplit_once('-')
                .unwrap()
                .0
                .to_owned()
        };
        assert_eq!(start(folder("cargo a@1.0.0")), "/s/own/1.0.0");
        // Версии разных пакетов совпадают, а программы в них разные.
        assert_ne!(folder("cargo a@1.0.0"), folder("cargo b@1.0.0"));
        assert_ne!(folder("cargo a@1.0.0"), folder("npm a@1.0.0"));
        assert_eq!(start(folder("npm a@1.0.0 b@2.0.0")), "/s/own/1.0.0_2.0.0");
        assert_ne!(folder("npm a@1.0.0 b@2.0.1"), folder("npm a@1.0.0 b@2.0.0"));
        assert_eq!(folder("rustup a"), Path::new("/s/own"));
    }

    #[test]
    fn command_is_located_in_path_or_in_the_server_folder() {
        let dir = Path::new("/d/s/x");
        let home = Path::new("/h");
        let entry = |command: &str| ServerEntry {
            name: "x".into(),
            modules: Vec::new(),
            command: command.into(),
            install: Install::Nothing,
            review: None,
        };
        let find_nothing = |_: &str| None;
        let find_in_bin = |name: &str| Some(PathBuf::from("/bin").join(name));
        let all_exist = |_: &Path| true;
        let none_exist = |_: &Path| false;
        let words = |command: Program| -> Vec<String> {
            command
                .iter()
                .map(|word| word.to_string_lossy().into())
                .collect()
        };
        let in_server_dir =
            entry("{dir}/bin/x --stdio").located(dir, home, &find_nothing, &all_exist, &all_exist);
        assert_eq!(words(in_server_dir.unwrap()), ["/d/s/x/bin/x", "--stdio"]);
        let in_path =
            entry("{dir}/bin/x").located(dir, home, &find_in_bin, &none_exist, &none_exist);
        assert_eq!(words(in_path.unwrap()), ["/bin/x"]);
        // Программа есть в обоих местах: поставленная пользователем важнее.
        let in_both = entry("{dir}/bin/x").located(dir, home, &find_in_bin, &all_exist, &all_exist);
        assert_eq!(words(in_both.unwrap()), ["/bin/x"]);
        assert!(
            entry("{dir}/x")
                .located(dir, home, &find_nothing, &none_exist, &none_exist)
                .is_err()
        );
        let script = entry("node {dir}/cli.js ~/conf").located(
            dir,
            home,
            &find_in_bin,
            &all_exist,
            &all_exist,
        );
        assert_eq!(
            words(script.unwrap()),
            ["/bin/node", "/d/s/x/cli.js", "/h/conf"]
        );
        assert!(
            entry("node {dir}/cli.js")
                .located(dir, home, &find_in_bin, &none_exist, &none_exist)
                .is_err()
        );
        assert!(
            entry("node")
                .located(dir, home, &find_nothing, &all_exist, &all_exist)
                .is_err()
        );
        assert!(
            entry(" ")
                .located(dir, home, &find_in_bin, &all_exist, &all_exist)
                .is_err()
        );
    }

    #[test]
    fn program_that_cannot_be_run_is_not_located() {
        let dir = crate::infra::util::TempDir::new("located");
        let (server, script) = (dir.join("server"), dir.join("cli.js"));
        fs::write(&server, "").unwrap();
        fs::write(&script, "").unwrap();
        let located = |command: &str| {
            let entry = ServerEntry {
                name: "x".into(),
                modules: Vec::new(),
                command: command.into(),
                install: Install::Nothing,
                review: None,
            };
            let find_program = |name: &str| (name == "node").then(|| server.clone());

            entry.located(&dir, &dir, &find_program, &is_executable, &Path::is_file)
        };
        for (mode, can_run) in [(0o644, false), (0o755, true)] {
            set_mode(&server, mode).unwrap();
            for command in ["{dir}/server", "~/server"] {
                let error = Phrase::NoProgram(shown(command)).into();
                let expected = match can_run {
                    true => Ok(vec![server.clone().into_os_string()]),
                    false => Err(error),
                };
                assert_eq!(located(command), expected, "{mode:o}");
            }
        }
        // Сценарию, который запускает другая программа, право запуска не нужно.
        assert!(located("node {dir}/cli.js").is_ok());
        let up = "../".repeat(std::env::current_dir().unwrap().components().count());
        let relative = format!("{up}{}", server.strip_prefix("/").unwrap().display());
        assert!(is_executable(Path::new(&relative)));
        for command in ["./server", &relative] {
            // Слова команды разделяет пробел, а он бывает и в пути каталога теста.
            let program = command.split(' ').next().unwrap();
            let error = Phrase::NoProgram(shown(program)).into();
            assert_eq!(located(command), Err(error));
        }
    }

    #[test]
    fn interned_names_are_kept_once() {
        let name = String::from("own-server");
        assert!(std::ptr::eq(interned(&name), interned("own-server")));
    }
}
