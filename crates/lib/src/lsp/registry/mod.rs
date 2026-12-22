//! Реестр языковых серверов: язык -> сервер -> команда запуска -> способ установки. Встроенные
//! записи (`builtin`) - значения по умолчанию; настройки `server.<модуль>` переопределяют
//! запись языка или дают сервер языку без него. Запуск, установка (`install`) и проверка
//! окружения знают о сервере только данные его записи.

mod install;

use std::{
    ffi::OsString,
    fmt,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use serde_json::{Value, json};

pub use install::find_or_install;

use crate::lang::syntax::Language;
use crate::lsp::Program;
use crate::text::{self, Phrase, t};

/// Как ставится сервер.
#[derive(Clone, Debug, PartialEq)]
pub enum Install {
    /// Не ставится: программа команды ищется в PATH или по пути.
    Nothing,
    /// Архив `.tar.gz` готовой сборки под эту систему распаковывается в каталог сервера
    /// `<имя>/<версия>` после проверки SHA-256.
    Download { version: String, builds: Vec<Build> },
    /// Пакеты npm в каталог сервера `<имя>/<версии>` (`npm install --prefix`).
    Npm(Vec<VersionedPackage>),
    /// Крейт в каталог сервера `<имя>/<версия>` (`cargo install --root`).
    Cargo(VersionedPackage),
    /// Компонент rustup; своей версии у него нет - она та же, что у набора инструментов Rust.
    Rustup(String),
    /// Системный пакет: ставится из окошка "не хватает программы". Его версию выбирает
    /// дистрибутив.
    Package(String),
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

    /// Разбирает `имя@версия`; диапазон (`^1`), метка (`latest`) и неполная версия - не версия.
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

/// Три числа через точку, за ними может идти метка выпуска или сборки: `1.2.3`, `1.2.3-rc.1`.
fn is_exact_version(version: &str) -> bool {
    let end = version.find(['-', '+']).unwrap_or(version.len());
    let (numbers, label) = version.split_at(end);
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let is_label_char = |sign: char| sign.is_ascii_alphanumeric() || ".-+".contains(sign);

    numbers.split('.').count() == 3
        && numbers.split('.').all(is_number)
        && label.len() != 1
        && label.chars().all(is_label_char)
}

/// Готовая сборка под систему `system` (`platform::SYSTEM`): адрес и SHA-256 архива.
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
    /// Программа и аргументы через пробел; `{dir}` - каталог сервера в каталоге серверов,
    /// программа `{dir}/<путь>` берётся из PATH по имени файла, если она там есть.
    pub command: String,
    pub install: Install,
    /// Настройки `initialize` для чужого кода в окне просмотра.
    pub review: Option<Value>,
}

/// Своя запись языка из настроек; пустое поле - как во встроенной. Своя команда без своей
/// установки ничего не ставит.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServerOverride {
    pub command: String,
    pub install: Option<Install>,
    pub name: String,
}

/// Встроенные записи.
fn builtin() -> Vec<ServerEntry> {
    let modules = |names: &[&str]| names.iter().filter_map(|name| module(name)).collect();

    vec![
        ServerEntry {
            name: "PHPantom".into(),
            modules: modules(&["php"]),
            command: "{dir}/phpantom_lsp".into(),
            install: Install::Download {
                version: "1.1.0".into(),
                builds: vec![Build {
                    system: "x86_64-linux".into(),
                    url: "https://github.com/PHPantom-dev/phpantom_lsp/releases/download/1.1.0/phpantom_lsp-x86_64-unknown-linux-gnu.tar.gz".into(),
                    sha256: "f374e72ebd51d5e991bb0e7e395ec3a49b3dc75f101e69e4743f908515e9d7e7".into(),
                }],
            },
            review: None,
        },
        ServerEntry {
            name: "typescript-language-server".into(),
            modules: modules(&["javascript", "typescript"]),
            command: "node {dir}/node_modules/typescript-language-server/lib/cli.mjs --stdio"
                .into(),
            // Серверу нужен `tsserver.js`: в typescript 7 его нет.
            install: Install::Npm(vec![
                VersionedPackage::new("typescript-language-server", "6.1.0"),
                VersionedPackage::new("typescript", "6.0.3"),
            ]),
            review: None,
        },
        ServerEntry {
            name: "rust-analyzer".into(),
            modules: modules(&["rust"]),
            command: "rust-analyzer".into(),
            install: Install::Rustup("rust-analyzer".into()),
            // Чужой код: без сценариев сборки и процедурных макросов.
            review: Some(json!({
                "cargo": {"buildScripts": {"enable": false}},
                "procMacro": {"enable": false},
                "checkOnSave": false,
            })),
        },
    ]
}

/// Номер модуля языка по имени.
pub fn module(name: &str) -> Option<usize> {
    Language::MODULES.iter().position(|known| *known == name)
}

/// Запись сервера модуля `module` с настройками `custom`; `None` - у языка сервера нет.
pub fn entry(module: usize, custom: &[ServerOverride]) -> Option<ServerEntry> {
    let own = &custom[module];
    let builtin = builtin()
        .into_iter()
        .find(|entry| entry.modules.contains(&module));
    if *own == ServerOverride::default() {
        return builtin.map(|mut entry| {
            entry
                .modules
                .retain(|&other| custom[other] == ServerOverride::default());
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
    if !own.command.is_empty() {
        entry.command = own.command.clone();
        entry.install = Install::Nothing;
    }
    if let Some(install) = &own.install {
        entry.install = install.clone();
    }
    if !own.name.is_empty() {
        entry.name = own.name.clone();
    }

    Some(entry).filter(|entry| !entry.command.trim().is_empty())
}

/// Записи серверов всех языков, каждая один раз.
pub fn entries(custom: &[ServerOverride]) -> Vec<ServerEntry> {
    let mut all: Vec<ServerEntry> = Vec::new();
    for module in 0..Language::MODULES.len() {
        if let Some(entry) = entry(module, custom).filter(|entry| !all.contains(entry)) {
            all.push(entry);
        }
    }

    all
}

/// Есть ли у модуля `module` языковой сервер; у остальных - только подсветка.
pub fn has_server(module: usize, custom: &[ServerOverride]) -> bool {
    entry(module, custom).is_some()
}

/// Имя на всё время работы: имена серверов и пакетов из настроек живут до выхода, одно имя
/// хранится один раз.
pub fn interned(name: &str) -> &'static str {
    static NAMES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = names.iter().find(|known| **known == name) {
        return known;
    }
    let name: &'static str = Box::leak(name.into());
    names.push(name);

    name
}

impl Install {
    /// Разбирает способ установки из настроек: `download <адрес> <sha256> <версия>`,
    /// `npm <пакет>@<версия> ...`, `cargo <крейт>@<версия>`, `rustup <компонент>`,
    /// `package <пакет>`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let own = |word: &&str| (*word).to_owned();
        let versioned = |word: &&str| {
            VersionedPackage::parse(word)
                .ok_or_else(|| Phrase::ServerPackageNeedsVersion(word).to_string())
        };

        Ok(match words.as_slice() {
            ["download", url, sha256, version] => Self::Download {
                version: own(version),
                builds: vec![Build {
                    system: crate::platform::SYSTEM.unwrap_or_default().into(),
                    url: own(url),
                    sha256: own(sha256),
                }],
            },
            ["npm", packages @ ..] if !packages.is_empty() => {
                Self::Npm(packages.iter().map(versioned).collect::<Result<_, _>>()?)
            }
            ["cargo", name] => Self::Cargo(versioned(name)?),
            ["rustup", name] => Self::Rustup(own(name)),
            ["package", name] => Self::Package(own(name)),
            _ => return Err(Phrase::BadServerInstall(&text).to_string()),
        })
    }

    /// Программы, без которых установка не пройдёт.
    pub fn tools(&self) -> &'static [&'static str] {
        match self {
            Self::Download { .. } => &["curl"],
            Self::Npm(_) => &["node", "npm"],
            Self::Cargo(_) => &["cargo"],
            Self::Rustup(_) => &["rustup"],
            Self::Nothing | Self::Package(_) => &[],
        }
    }
}

impl ServerEntry {
    /// Каталог сервера в каталоге серверов `servers`; смена версии меняет каталог.
    pub fn dir(&self, servers: &Path) -> PathBuf {
        let dir = servers.join(&self.name);

        match &self.install {
            Install::Download { version, .. } => dir.join(version),
            Install::Npm(packages) => {
                let versions: Vec<&str> = packages.iter().map(|it| it.version.as_str()).collect();

                dir.join(versions.join("_"))
            }
            Install::Cargo(package) => dir.join(&package.version),
            Install::Nothing | Install::Rustup(_) | Install::Package(_) => dir,
        }
    }

    /// Названия языков записи через запятую.
    pub fn titles(&self) -> String {
        let titles: Vec<&str> = (self.modules.iter())
            .map(|&module| Language::TABLE[module].0.title())
            .collect();

        titles.join(", ")
    }

    /// Готовая команда запуска, если программа и файлы каталога сервера `dir` на месте:
    /// `style` ищет программу по имени, `has` - есть ли файл. Иначе - чего нет.
    pub fn located(
        &self,
        dir: &Path,
        home: &Path,
        style: &dyn Fn(&str) -> Option<PathBuf>,
        has: &dyn Fn(&Path) -> bool,
    ) -> Result<Program, String> {
        let text = crate::infra::dirs::expand_home(&self.command, home);
        let mut words = text.split_whitespace();
        let first = words.next().ok_or(t(text::UiText::EmptyServerCommand))?;
        let program = match first.strip_prefix("{dir}/") {
            Some(inside) => {
                let name = Path::new(inside).file_name().and_then(|name| name.to_str());
                let placed = PathBuf::from(expand_dir(first, dir));
                name.and_then(style)
                    .or(Some(placed).filter(|path| has(path)))
            }
            None if first.contains('/') => {
                Some(PathBuf::from(first)).filter(|path| path.is_relative() || has(path))
            }
            None => style(first),
        };
        let program = program.ok_or_else(|| Phrase::NoProgram(&first).to_string())?;
        let mut command = vec![program.into_os_string()];
        for word in words {
            let placed = expand_dir(word, dir);
            if word.contains("{dir}") && !has(Path::new(&placed)) {
                return Err(Phrase::NoProgram(&Path::new(&placed).display()).to_string());
            }
            command.push(placed);
        }

        Ok(command)
    }
}

/// Слово команды с каталогом сервера вместо `{dir}`.
fn expand_dir(word: &str, dir: &Path) -> OsString {
    let mut placed = OsString::new();
    for (index, part) in word.split("{dir}").enumerate() {
        if index > 0 {
            placed.push(dir);
        }
        placed.push(part);
    }

    placed
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(entry(module("python").unwrap(), &custom), None);
        assert_eq!(entries(&custom).len(), 3);
        assert!(has_server(module("rust").unwrap(), &custom));
        assert!(!has_server(module("json").unwrap(), &custom));
    }

    #[test]
    fn settings_override_a_builtin_entry_or_add_a_server() {
        let mut custom = custom();
        let javascript = module("javascript").unwrap();
        custom[javascript].command = "deno lsp".into();
        let own = entry(javascript, &custom).unwrap();
        assert_eq!(
            (own.command.as_str(), &own.install),
            ("deno lsp", &Install::Nothing)
        );
        assert_eq!(own.modules, [javascript]);
        // TypeScript остаётся со встроенным сервером, без JavaScript.
        let typescript = entry(module("typescript").unwrap(), &custom).unwrap();
        assert_eq!(typescript.modules, [module("typescript").unwrap()]);
        assert_eq!(entries(&custom).len(), 4);

        let rust = module("rust").unwrap();
        let own_crate = Install::Cargo(VersionedPackage::new("ra", "0.3.1"));
        custom[rust].install = Some(own_crate.clone());
        let rust = entry(rust, &custom).unwrap();
        assert_eq!(rust.command, "rust-analyzer");
        assert_eq!(rust.install, own_crate);
        assert!(rust.review.is_some());

        let python = module("python").unwrap();
        custom[python] = ServerOverride {
            command: "pylsp".into(),
            install: Some(Install::Package("python3-pylsp".into())),
            name: "pylsp".into(),
        };
        let python = entry(python, &custom).unwrap();
        assert_eq!(python.install, Install::Package("python3-pylsp".into()));
        assert_eq!(python.name, "pylsp");
        // Установка без команды языку без встроенного сервера его не даёт.
        let go = module("go").unwrap();
        custom[go].install = Some(Install::Npm(vec![VersionedPackage::new("x", "1.0.0")]));
        assert_eq!(entry(go, &custom), None);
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
        assert_eq!(
            parse("package clangd"),
            Ok(Install::Package("clangd".into()))
        );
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
            let hint = Err(Phrase::ServerPackageNeedsVersion(&package).to_string());
            assert_eq!(Install::parse(&format!("npm b@1.0.0 {package}")), hint);
            assert_eq!(Install::parse(&format!("cargo {package}")), hint);
        }
        let download = "download https://x/a.tar.gz 00";
        let hint = Err(Phrase::BadServerInstall(&download).to_string());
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
        assert_eq!(folder("cargo a@1.0.0"), Path::new("/s/own/1.0.0"));
        assert_eq!(
            folder("npm a@1.0.0 b@2.0.0"),
            Path::new("/s/own/1.0.0_2.0.0")
        );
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
        let nowhere = |_: &str| None;
        let path = |name: &str| Some(PathBuf::from("/bin").join(name));
        let all = |_: &Path| true;
        let none = |_: &Path| false;
        let words = |command: Program| -> Vec<String> {
            command
                .iter()
                .map(|word| word.to_string_lossy().into())
                .collect()
        };
        let placed = entry("{dir}/bin/x --stdio").located(dir, home, &nowhere, &all);
        assert_eq!(words(placed.unwrap()), ["/d/s/x/bin/x", "--stdio"]);
        let listed = entry("{dir}/bin/x").located(dir, home, &path, &none);
        assert_eq!(words(listed.unwrap()), ["/bin/x"]);
        assert!(
            entry("{dir}/x")
                .located(dir, home, &nowhere, &none)
                .is_err()
        );
        let script = entry("node {dir}/cli.js ~/conf").located(dir, home, &path, &all);
        assert_eq!(
            words(script.unwrap()),
            ["/bin/node", "/d/s/x/cli.js", "/h/conf"]
        );
        assert!(
            entry("node {dir}/cli.js")
                .located(dir, home, &path, &none)
                .is_err()
        );
        assert!(entry("node").located(dir, home, &nowhere, &all).is_err());
        assert!(entry(" ").located(dir, home, &path, &all).is_err());
    }

    #[test]
    fn interned_names_are_kept_once() {
        let name = String::from("own-server");
        assert!(std::ptr::eq(interned(&name), interned("own-server")));
    }
}
