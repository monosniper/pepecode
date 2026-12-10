//! Окружение редактора: внешние программы и файлы, без которых не работают его функции, и как
//! их поставить в Ubuntu и Debian; языковые серверы и грамматики - своим способом редактора.

use std::path::{Path, PathBuf};

use crate::lang::syntax::Language;
use crate::text::{Phrase, Text, t};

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
const PROGRAMS: [(&str, Text, &str); 10] = [
    ("git", Text::UseGit, "git"),
    ("ffmpeg", Text::UseVideo, "ffmpeg"),
    ("ffprobe", Text::UseVideo, "ffmpeg"),
    ("tar", Text::UseTar, "tar"),
    ("xz", Text::UseXz, "xz-utils"),
    ("bzip2", Text::UseBzip2, "bzip2"),
    ("zstd", Text::UseZstd, "zstd"),
    ("7z", Text::UseSevenZ, "p7zip-full"),
    ("unrar", Text::UseRar, "unrar"),
    ("curl", Text::UseCurl, "curl"),
];
const CLAUDE: &str = "npm install -g @anthropic-ai/claude-code";
/// node и npm - один системный пакет на двоих.
const NODE: [&str; 2] = ["node", "npm"];
const NODE_PACKAGE: &str = "nodejs npm";
/// Языковые серверы: имя в проверке окружения.
const SERVERS: [&str; 3] = [
    "phpantom_lsp",
    "typescript-language-server",
    "rust-analyzer",
];

/// Системный пакет Ubuntu и Debian с программой `program`.
pub fn package(program: &str) -> Option<&'static str> {
    let listed = PROGRAMS.iter().find(|(name, ..)| *name == program);

    match listed {
        Some(&(.., package)) => Some(package),
        None => NODE.contains(&program).then_some(NODE_PACKAGE),
    }
}

/// Имя программы или сервера из проверки окружения на всё время работы.
pub fn program(name: &str) -> Option<&'static str> {
    let programs = PROGRAMS.iter().map(|(name, ..)| *name);

    (programs.chain(NODE).chain(SERVERS)).find(|known| *known == name)
}

/// Команда установки системного пакета `package`.
fn apt(package: &str) -> String {
    format!("sudo apt install {package}")
}

/// Собирает, что нужно редактору и что из этого есть. `claude` - команда чата из настроек,
/// `look` ищет программу по имени, `has` - есть ли файл, `data` - каталог данных редактора
/// (серверы и грамматики).
pub fn check_environment(
    claude: &str,
    look: impl Fn(&str) -> Option<PathBuf>,
    has: impl Fn(&Path) -> bool,
    data: &Path,
) -> Vec<Requirement> {
    let module = |name: &str| Language::MODULES.iter().position(|known| *known == name);
    let need = |name: &str, purpose: String, modules: &[&str], found, install: &str| Requirement {
        name: name.to_owned(),
        kind: Kind::Program,
        purpose,
        modules: modules.iter().filter_map(|name| module(name)).collect(),
        found,
        install: install.to_owned(),
    };
    let file = |path: PathBuf| Some(path).filter(|path| has(path));
    let mut needs: Vec<Requirement> = (PROGRAMS.iter())
        .map(|&(name, purpose, package)| {
            need(name, t(purpose).into(), &[], look(name), &apt(package))
        })
        .collect();
    let chat = claude.split_whitespace().next().unwrap_or("claude");
    let chat_found = match chat.contains('/') {
        true => file(PathBuf::from(chat)),
        false => look(chat),
    };
    needs.push(need(
        chat,
        t(Text::UseClaude).into(),
        &[],
        chat_found,
        CLAUDE,
    ));
    let scripts = ["javascript", "typescript"];
    for name in NODE {
        needs.push(need(
            name,
            t(Text::UseNode).into(),
            &scripts,
            look(name),
            &apt(NODE_PACKAGE),
        ));
    }
    let servers = data.join("servers");
    let phpantom = look("phpantom_lsp").or_else(|| file(servers.join(crate::lsp::PHPANTOM_BIN)));
    let typescript = file(servers.join(crate::lsp::TYPESCRIPT_SCRIPT));
    let server = |title: &str| Phrase::ServerFor(&title).to_string();
    let served = [
        need(
            SERVERS[0],
            server("PHP"),
            &["php"],
            phpantom,
            &phpantom_install(&servers),
        ),
        need(
            SERVERS[1],
            server("JavaScript, TypeScript"),
            &scripts,
            typescript,
            &format!(
                "npm install --prefix {} typescript-language-server typescript",
                servers.join("typescript").display()
            ),
        ),
        need(
            SERVERS[2],
            server("Rust"),
            &["rust"],
            look(SERVERS[2]),
            "rustup component add rust-analyzer",
        ),
    ];
    needs.extend(served.map(|need| Requirement {
        kind: Kind::Server,
        ..need
    }));
    let grammars = data.join("grammars");
    for (name, languages) in Language::grammars() {
        needs.push(Requirement {
            name: name.to_owned(),
            kind: Kind::Grammar,
            purpose: Phrase::HighlightFor(&languages[0].title()).to_string(),
            modules: languages.iter().map(|language| language.module()).collect(),
            found: file(grammars.join(format!("{name}.so"))),
            install: "tools/grammars.py".into(),
        });
    }

    needs
}

/// Команда установки PHPantom тем же способом, что у редактора: готовая сборка со сверкой
/// SHA-256 в каталог серверов.
fn phpantom_install(servers: &Path) -> String {
    let Some((url, sum)) = super::PHPANTOM else {
        return t(Text::NoBuildForSystem).into();
    };
    let place = servers.join("phpantom");
    let place = place.display();

    format!(
        "mkdir -p {place} && cd {place} && curl -sfLo p.tar.gz {url} && \
         echo '{sum}  p.tar.gz' | sha256sum -c && tar xzf p.tar.gz && rm p.tar.gz"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(present: &[&str]) -> Vec<Requirement> {
        let present: Vec<String> = present.iter().map(|name| (*name).to_owned()).collect();
        let look = |name: &str| {
            present
                .contains(&name.to_owned())
                .then(|| PathBuf::from("/usr/bin").join(name))
        };
        let has = |path: &Path| path.ends_with("grammars/php.so");

        check_environment("claude --x", look, has, Path::new("/d"))
    }

    #[test]
    fn survey_finds_what_is_there_and_tells_how_to_install_the_rest() {
        let needs = listed(&["git"]);
        let get = |name: &str| needs.iter().find(|need| need.name == name).unwrap();
        assert_eq!(get("git").found, Some(PathBuf::from("/usr/bin/git")));
        assert_eq!(get("ffmpeg").found, None);
        assert_eq!(get("ffmpeg").install, "sudo apt install ffmpeg");
        assert_eq!(get("claude").found, None);
        assert!(get("phpantom_lsp").install.contains("sha256sum -c"));
        assert!(get("phpantom_lsp").install.contains("/d/servers/phpantom"));
        assert_eq!(get("php").found, Some(PathBuf::from("/d/grammars/php.so")));
        assert_eq!(get("rust").found, None);
        // Грамматика HTML нужна и шаблонам Twig.
        let twig = Language::MODULES.iter().position(|name| *name == "twig");
        assert!(get("html").modules.contains(&twig.unwrap()));
        let full = listed(&[
            "git", "ffmpeg", "ffprobe", "tar", "xz", "bzip2", "zstd", "7z", "unrar", "curl",
            "claude", "node", "npm",
        ]);
        let mut programs = full.iter().filter(|need| need.kind == Kind::Program);
        assert!(programs.all(|need| need.found.is_some()));
    }

    #[test]
    fn package_and_program_come_from_the_survey_tables() {
        assert_eq!(package("ffprobe"), Some("ffmpeg"));
        assert_eq!(package("npm"), Some("nodejs npm"));
        assert_eq!(package("phpantom_lsp"), None);
        assert_eq!(
            program(&String::from("rust-analyzer")),
            Some("rust-analyzer")
        );
        assert_eq!(program("nothing"), None);
        let needs = listed(&[]);
        let ffmpeg = needs.iter().find(|need| need.name == "ffprobe").unwrap();
        assert_eq!(ffmpeg.install, "sudo apt install ffmpeg");
    }
}
