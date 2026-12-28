//! Окружение редактора: внешние программы и файлы, без которых не работают его функции, и команды
//! их установки в Ubuntu и Debian. Языковой сервер ставится способом из его записи в реестре,
//! грамматика - скриптом редактора.

use std::{
    fmt,
    path::{Path, PathBuf},
};

use crate::lang::syntax::Language;
use crate::lsp::registry::ServerEntry;
use crate::text::{Phrase, UiText, t};
use crate::vcs::lfs;

/// Что именно нужно: программа, языковой сервер или грамматика подсветки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Program,
    Server,
    Grammar,
}

/// Программа или файл, от которых зависит функция редактора.
#[derive(Clone, Debug, PartialEq)]
pub struct Requirement {
    /// Имя программы или грамматики.
    pub name: String,
    pub kind: Kind,
    pub purpose: RequirementPurpose,
    /// Модули языков, которым он нужен; пусто - нужен любому проекту.
    pub modules: Vec<usize>,
    /// Где найден; `None` - не найден.
    pub path: Option<PathBuf>,
    /// Команда установки.
    pub install: String,
}

/// Функция редактора, которой что-то нужно.
#[derive(Clone, Debug, PartialEq)]
pub enum RequirementPurpose {
    Feature(UiText),
    /// Языковой сервер языков с этими названиями.
    Server(String),
    /// Подсветка языка с этим названием.
    Highlight(&'static str),
}

impl fmt::Display for RequirementPurpose {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        match self {
            RequirementPurpose::Feature(text) => out.write_str(t(*text)),
            RequirementPurpose::Server(titles) => Phrase::ServerFor(titles).fmt(out),
            RequirementPurpose::Highlight(title) => Phrase::HighlightFor(title).fmt(out),
        }
    }
}

/// Программы, которые ищутся в PATH: имя, функция, системный пакет.
const PROGRAMS: [(&str, UiText, &str); 12] = [
    ("git", UiText::UseGit, "git"),
    (lfs::PROGRAM, UiText::UseLfs, "git-lfs"),
    ("ffmpeg", UiText::UseVideo, "ffmpeg"),
    ("ffprobe", UiText::UseVideo, "ffmpeg"),
    ("tar", UiText::UseTar, "tar"),
    ("xz", UiText::UseXz, "xz-utils"),
    ("bzip2", UiText::UseBzip2, "bzip2"),
    ("zstd", UiText::UseZstd, "zstd"),
    ("7z", UiText::UseSevenZ, "p7zip-full"),
    ("unrar", UiText::UseRar, "unrar"),
    ("curl", UiText::UseCurl, "curl"),
    (
        crate::vcs::tokens::PROGRAM,
        UiText::UseKeyring,
        "libsecret-tools",
    ),
];
const CLAUDE: &str = "npm install -g @anthropic-ai/claude-code";
/// node и npm ставятся одним системным пакетом.
const NODE: [&str; 2] = ["node", "npm"];
const NODE_PACKAGE: &str = "nodejs npm";
/// Программы Rust: системного пакета, который подошёл бы, у них нет.
const RUST: [&str; 2] = ["cargo", "rustup"];
/// Системный пакет Ubuntu и Debian с программой `program`.
pub fn package(program: &str) -> Option<&'static str> {
    let row = PROGRAMS.iter().find(|(name, ..)| *name == program);

    match row {
        Some(&(.., package)) => Some(package),
        None => NODE.contains(&program).then_some(NODE_PACKAGE),
    }
}

pub fn apt(package: &str) -> String {
    Phrase::InstallPackage(&package).to_string()
}

/// Собирает всё, что нужно редактору, и отмечает, что из этого найдено. `claude` - команда чата из
/// настроек, `git_lfs` - путь программы `git-lfs` из настроек (пустой - искать её), `servers` - записи реестра языковых серверов, `find_program` ищет программу, а
/// `find_grammar` - грамматику по имени, `is_executable` проверяет, можно ли запустить файл,
/// `file_exists` - есть ли он, `data` - каталог данных редактора с серверами и грамматиками.
pub fn check_environment(
    (claude, git_lfs): (&str, &str),
    servers: &[ServerEntry],
    find_program: impl Fn(&str) -> Option<PathBuf>,
    is_executable: impl Fn(&Path) -> bool,
    file_exists: impl Fn(&Path) -> bool,
    find_grammar: impl Fn(&str) -> Option<PathBuf>,
    data: &Path,
) -> Vec<Requirement> {
    let module = |name: &str| {
        Language::MODULES
            .iter()
            .position(|candidate| *candidate == name)
    };
    let requirement =
        |name: &str, purpose: UiText, modules: &[&str], path, install: &str| Requirement {
            name: name.to_owned(),
            kind: Kind::Program,
            purpose: RequirementPurpose::Feature(purpose),
            modules: modules.iter().filter_map(|name| module(name)).collect(),
            path,
            install: install.to_owned(),
        };
    let mut requirements: Vec<Requirement> = (PROGRAMS.iter())
        .map(|&(name, purpose, package)| {
            let path = match git_lfs {
                path if name == lfs::PROGRAM && !path.is_empty() => {
                    Some(PathBuf::from(path)).filter(|path| is_executable(path))
                }
                _ => find_program(name),
            };

            requirement(name, purpose, &[], path, &apt(package))
        })
        .collect();
    let chat_program = claude.split_whitespace().next().unwrap_or("claude");
    let chat_path = match chat_program.contains('/') {
        true => Some(PathBuf::from(chat_program)).filter(|path| is_executable(path)),
        false => find_program(chat_program),
    };
    requirements.push(requirement(
        chat_program,
        UiText::UseClaude,
        &[],
        chat_path,
        CLAUDE,
    ));
    // node и npm нужны тем языкам, чьи серверы ставит npm.
    let npm_modules: Vec<usize> = (servers.iter())
        .filter(|entry| entry.install.tools().contains(&NODE[0]))
        .flat_map(|entry| entry.modules.iter().copied())
        .collect();
    for name in NODE {
        requirements.push(Requirement {
            modules: npm_modules.clone(),
            ..requirement(
                name,
                UiText::UseNode,
                &[],
                find_program(name),
                &apt(NODE_PACKAGE),
            )
        });
    }
    // Программы Rust нужны только серверам, которые ими ставятся.
    for name in RUST {
        let served = (servers.iter()).filter(|entry| entry.install.tools().contains(&name));
        let modules: Vec<usize> = served
            .flat_map(|entry| entry.modules.iter().copied())
            .collect();
        if !modules.is_empty() {
            requirements.push(Requirement {
                modules,
                ..requirement(
                    name,
                    UiText::UseRust,
                    &[],
                    find_program(name),
                    super::requirements::RUST_SETUP,
                )
            });
        }
    }
    let home = crate::platform::home().unwrap_or_default();
    let servers_dir = data.join("servers");
    for entry in servers {
        let dir = entry.dir(&servers_dir);
        let path = entry
            .located(&dir, &home, &find_program, &is_executable, &file_exists)
            .ok()
            .map(|command| {
                let server_file = command
                    .iter()
                    .find(|word| Path::new(word).starts_with(&dir));

                PathBuf::from(server_file.unwrap_or(&command[0]))
            });
        requirements.push(Requirement {
            name: entry.name.clone(),
            kind: Kind::Server,
            purpose: RequirementPurpose::Server(entry.titles()),
            modules: entry.modules.clone(),
            path,
            install: entry.install_command(&servers_dir),
        });
    }
    for (name, languages) in Language::grammars() {
        requirements.push(Requirement {
            name: name.to_owned(),
            kind: Kind::Grammar,
            purpose: RequirementPurpose::Highlight(languages[0].title()),
            modules: languages.iter().map(|language| language.module()).collect(),
            path: find_grammar(name),
            install: "tools/grammars.py".into(),
        });
    }

    requirements
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(program_names: &[&str]) -> Vec<Requirement> {
        let present_programs: Vec<String> = program_names
            .iter()
            .map(|name| (*name).to_owned())
            .collect();
        let find_program = |name: &str| {
            present_programs
                .contains(&name.to_owned())
                .then(|| PathBuf::from("/usr/bin").join(name))
        };
        let file_exists = |_: &Path| false;
        let find_grammar =
            |name: &str| (name == "php").then(|| PathBuf::from("/d/grammars/php.so"));

        let servers =
            crate::lsp::registry::entries(&crate::config::settings::Settings::default().servers);

        check_environment(
            ("claude --x", ""),
            &servers,
            find_program,
            file_exists,
            file_exists,
            find_grammar,
            Path::new("/d"),
        )
    }

    #[test]
    fn purpose_names_the_feature_or_the_languages() {
        let requirements = listed(&[]);
        let purpose = |name: &str| {
            let requirement = requirements.iter().find(|it| it.name == name);

            requirement.unwrap().purpose.to_string()
        };
        assert_eq!(purpose("git"), t(UiText::UseGit));
        assert_eq!(purpose("PHPantom"), Phrase::ServerFor(&"PHP").to_string());
        assert_eq!(purpose("php"), Phrase::HighlightFor(&"PHP").to_string());
    }

    #[test]
    fn survey_finds_what_is_there_and_tells_how_to_install_the_rest() {
        let requirements = listed(&["git"]);
        let requirement = |name: &str| {
            requirements
                .iter()
                .find(|requirement| requirement.name == name)
                .unwrap()
        };
        assert_eq!(requirement("git").path, Some(PathBuf::from("/usr/bin/git")));
        assert_eq!(requirement("ffmpeg").path, None);
        assert_eq!(requirement("ffmpeg").install, "sudo apt install ffmpeg");
        assert_eq!(requirement("claude").path, None);
        assert!(requirement("PHPantom").install.contains("sha256sum -c"));
        assert!(
            requirement("PHPantom")
                .install
                .contains("/d/servers/PHPantom/1.1.0")
        );
        assert_eq!(
            requirement("PHPantom").purpose,
            RequirementPurpose::Server("PHP".into())
        );
        assert_eq!(
            requirement("rust-analyzer").install,
            "rustup component add rust-analyzer"
        );
        assert_eq!(requirement("node").modules, [1, 2]);
        assert_eq!(
            requirement("php").path,
            Some(PathBuf::from("/d/grammars/php.so"))
        );
        assert_eq!(requirement("rust").path, None);
        // Грамматика HTML нужна ещё и шаблонам Twig.
        let twig = Language::MODULES.iter().position(|name| *name == "twig");
        assert!(requirement("html").modules.contains(&twig.unwrap()));
        let complete = listed(&[
            "git",
            "git-lfs",
            "ffmpeg",
            "ffprobe",
            "tar",
            "xz",
            "bzip2",
            "zstd",
            "7z",
            "unrar",
            "curl",
            "secret-tool",
            "claude",
            "node",
            "npm",
            "rustup",
            "phpantom_lsp",
        ]);
        let phpantom = complete
            .iter()
            .find(|requirement| requirement.name == "PHPantom")
            .unwrap();
        assert_eq!(phpantom.path, Some(PathBuf::from("/usr/bin/phpantom_lsp")));
        let mut programs = complete
            .iter()
            .filter(|requirement| requirement.kind == Kind::Program);
        assert!(programs.all(|requirement| requirement.path.is_some()));
        // Встроенные серверы ставит rustup, но не cargo.
        assert_eq!(requirement("rustup").path, None);
        assert!(!requirements.iter().any(|it| it.name == "cargo"));
    }

    #[test]
    fn package_and_program_come_from_the_survey_tables() {
        assert_eq!(package("ffprobe"), Some("ffmpeg"));
        assert_eq!(package("npm"), Some("nodejs npm"));
        assert_eq!(package("rust-analyzer"), None);
        let requirements = listed(&[]);
        let ffprobe = requirements
            .iter()
            .find(|requirement| requirement.name == "ffprobe")
            .unwrap();
        assert_eq!(ffprobe.install, "sudo apt install ffmpeg");
    }
    #[test]
    fn program_from_the_settings_must_be_executable() {
        let path_of = |git_lfs: &str| {
            let requirements = check_environment(
                ("claude", git_lfs),
                &[],
                |name| Some(Path::new("/usr/bin").join(name)),
                |path| path == Path::new("/opt/git-lfs"),
                |_| false,
                |_| None,
                Path::new("/d"),
            );
            let requirement = requirements.into_iter().find(|it| it.name == "git-lfs");

            requirement.unwrap().path
        };
        assert_eq!(path_of(""), Some("/usr/bin/git-lfs".into()));
        assert_eq!(path_of("/opt/git-lfs"), Some("/opt/git-lfs".into()));
        assert_eq!(path_of("/opt/нет"), None);
    }
}
