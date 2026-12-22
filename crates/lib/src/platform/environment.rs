//! Окружение редактора: внешние программы и файлы, без которых не работают его функции, и как
//! их поставить в Ubuntu и Debian; языковые серверы - способом их записи реестра, грамматики -
//! своим способом редактора.

use std::path::{Path, PathBuf};

use crate::lang::syntax::Language;
use crate::lsp::registry::ServerEntry;
use crate::text::{Phrase, UiText, t};

/// Что это: программа, языковой сервер или грамматика подсветки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Program,
    Server,
    Grammar,
}

/// Программа или файл, нужные функции редактора.
#[derive(Clone, Debug, PartialEq)]
pub struct Requirement {
    /// Имя программы или грамматики.
    pub name: String,
    pub kind: Kind,
    /// Для какой функции.
    pub purpose: String,
    /// Модули языков, ради которых он нужен; пусто - нужен любому проекту.
    pub modules: Vec<usize>,
    /// Где найден; `None` - не найден.
    pub found: Option<PathBuf>,
    /// Как поставить: команда.
    pub install: String,
}

/// Программы из PATH: имя, функция, системный пакет.
const PROGRAMS: [(&str, UiText, &str); 10] = [
    ("git", UiText::UseGit, "git"),
    ("ffmpeg", UiText::UseVideo, "ffmpeg"),
    ("ffprobe", UiText::UseVideo, "ffmpeg"),
    ("tar", UiText::UseTar, "tar"),
    ("xz", UiText::UseXz, "xz-utils"),
    ("bzip2", UiText::UseBzip2, "bzip2"),
    ("zstd", UiText::UseZstd, "zstd"),
    ("7z", UiText::UseSevenZ, "p7zip-full"),
    ("unrar", UiText::UseRar, "unrar"),
    ("curl", UiText::UseCurl, "curl"),
];
const CLAUDE: &str = "npm install -g @anthropic-ai/claude-code";
/// node и npm - один системный пакет на двоих.
const NODE: [&str; 2] = ["node", "npm"];
const NODE_PACKAGE: &str = "nodejs npm";
/// Системный пакет Ubuntu и Debian с программой `program`.
pub fn package(program: &str) -> Option<&'static str> {
    let listed = PROGRAMS.iter().find(|(name, ..)| *name == program);

    match listed {
        Some(&(.., package)) => Some(package),
        None => NODE.contains(&program).then_some(NODE_PACKAGE),
    }
}

/// Имя программы из проверки окружения на всё время работы.
pub fn program(name: &str) -> Option<&'static str> {
    let programs = PROGRAMS.iter().map(|(name, ..)| *name);

    programs.chain(NODE).find(|known| *known == name)
}

/// Команда установки системного пакета `package`.
pub fn apt(package: &str) -> String {
    Phrase::InstallPackage(&package).to_string()
}

/// Собирает, что нужно редактору и что из этого есть. `claude` - команда чата из настроек,
/// `servers` - записи реестра языковых серверов, `style` ищет программу по имени, `has` - есть
/// ли файл, `data` - каталог данных редактора (серверы и грамматики).
pub fn check_environment(
    claude: &str,
    servers: &[ServerEntry],
    style: impl Fn(&str) -> Option<PathBuf>,
    has: impl Fn(&Path) -> bool,
    grammar: impl Fn(&str) -> Option<PathBuf>,
    data: &Path,
) -> Vec<Requirement> {
    let module = |name: &str| Language::MODULES.iter().position(|known| *known == name);
    let requirement =
        |name: &str, purpose: String, modules: &[&str], found, install: &str| Requirement {
            name: name.to_owned(),
            kind: Kind::Program,
            purpose,
            modules: modules.iter().filter_map(|name| module(name)).collect(),
            found,
            install: install.to_owned(),
        };
    let file = |path: PathBuf| Some(path).filter(|path| has(path));
    let mut requirements: Vec<Requirement> = (PROGRAMS.iter())
        .map(|&(name, purpose, package)| {
            requirement(name, t(purpose).into(), &[], style(name), &apt(package))
        })
        .collect();
    let chat = claude.split_whitespace().next().unwrap_or("claude");
    let chat_found = match chat.contains('/') {
        true => file(PathBuf::from(chat)),
        false => style(chat),
    };
    requirements.push(requirement(
        chat,
        t(UiText::UseClaude).into(),
        &[],
        chat_found,
        CLAUDE,
    ));
    // node и npm нужны языкам серверов, которые ставит npm.
    let scripts: Vec<usize> = (servers.iter())
        .filter(|entry| entry.install.tools().contains(&NODE[0]))
        .flat_map(|entry| entry.modules.iter().copied())
        .collect();
    for name in NODE {
        requirements.push(Requirement {
            modules: scripts.clone(),
            ..requirement(
                name,
                t(UiText::UseNode).into(),
                &[],
                style(name),
                &apt(NODE_PACKAGE),
            )
        });
    }
    let home = crate::platform::home().unwrap_or_default();
    let place = data.join("servers");
    for entry in servers {
        let dir = entry.dir(&place);
        let found = entry
            .located(&dir, &home, &style, &has)
            .ok()
            .map(|command| {
                let inside = command
                    .iter()
                    .find(|word| Path::new(word).starts_with(&dir));

                PathBuf::from(inside.unwrap_or(&command[0]))
            });
        requirements.push(Requirement {
            name: entry.name.clone(),
            kind: Kind::Server,
            purpose: Phrase::ServerFor(&entry.titles()).to_string(),
            modules: entry.modules.clone(),
            found,
            install: entry.install_command(&place),
        });
    }
    for (name, languages) in Language::grammars() {
        requirements.push(Requirement {
            name: name.to_owned(),
            kind: Kind::Grammar,
            purpose: Phrase::HighlightFor(&languages[0].title()).to_string(),
            modules: languages.iter().map(|language| language.module()).collect(),
            found: grammar(name),
            install: "tools/grammars.py".into(),
        });
    }

    requirements
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(present: &[&str]) -> Vec<Requirement> {
        let present: Vec<String> = present.iter().map(|name| (*name).to_owned()).collect();
        let style = |name: &str| {
            present
                .contains(&name.to_owned())
                .then(|| PathBuf::from("/usr/bin").join(name))
        };
        let has = |_: &Path| false;
        let grammar = |name: &str| (name == "php").then(|| PathBuf::from("/d/grammars/php.so"));

        let servers =
            crate::lsp::registry::entries(&crate::config::settings::Settings::default().servers);

        check_environment("claude --x", &servers, style, has, grammar, Path::new("/d"))
    }

    #[test]
    fn survey_finds_what_is_there_and_tells_how_to_install_the_rest() {
        let requirements = listed(&["git"]);
        let get = |name: &str| {
            requirements
                .iter()
                .find(|requirement| requirement.name == name)
                .unwrap()
        };
        assert_eq!(get("git").found, Some(PathBuf::from("/usr/bin/git")));
        assert_eq!(get("ffmpeg").found, None);
        assert_eq!(get("ffmpeg").install, "sudo apt install ffmpeg");
        assert_eq!(get("claude").found, None);
        assert!(get("PHPantom").install.contains("sha256sum -c"));
        assert!(
            get("PHPantom")
                .install
                .contains("/d/servers/PHPantom/1.1.0")
        );
        assert_eq!(
            get("PHPantom").purpose,
            Phrase::ServerFor(&"PHP").to_string()
        );
        assert_eq!(
            get("rust-analyzer").install,
            "rustup component add rust-analyzer"
        );
        assert_eq!(get("node").modules, [1, 2]);
        assert_eq!(get("php").found, Some(PathBuf::from("/d/grammars/php.so")));
        assert_eq!(get("rust").found, None);
        // Грамматика HTML нужна и шаблонам Twig.
        let twig = Language::MODULES.iter().position(|name| *name == "twig");
        assert!(get("html").modules.contains(&twig.unwrap()));
        let full = listed(&[
            "git",
            "ffmpeg",
            "ffprobe",
            "tar",
            "xz",
            "bzip2",
            "zstd",
            "7z",
            "unrar",
            "curl",
            "claude",
            "node",
            "npm",
            "phpantom_lsp",
        ]);
        let phpantom = full
            .iter()
            .find(|requirement| requirement.name == "PHPantom")
            .unwrap();
        assert_eq!(phpantom.found, Some(PathBuf::from("/usr/bin/phpantom_lsp")));
        let mut programs = full
            .iter()
            .filter(|requirement| requirement.kind == Kind::Program);
        assert!(programs.all(|requirement| requirement.found.is_some()));
    }

    #[test]
    fn package_and_program_come_from_the_survey_tables() {
        assert_eq!(package("ffprobe"), Some("ffmpeg"));
        assert_eq!(package("npm"), Some("nodejs npm"));
        assert_eq!(package("rust-analyzer"), None);
        assert_eq!(program(&String::from("unrar")), Some("unrar"));
        assert_eq!(program("nothing"), None);
        let requirements = listed(&[]);
        let ffmpeg = requirements
            .iter()
            .find(|requirement| requirement.name == "ffprobe")
            .unwrap();
        assert_eq!(ffmpeg.install, "sudo apt install ffmpeg");
    }
}
