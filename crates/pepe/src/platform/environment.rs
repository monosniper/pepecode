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

/// Программы из PATH: имя, функция, команда установки.
const PROGRAMS: [(&str, Text, &str); 11] = [
    ("zenity", Text::UseFolders, "sudo apt install zenity"),
    ("xdg-open", Text::UseOutside, "sudo apt install xdg-utils"),
    ("gio", Text::UseTrash, "sudo apt install libglib2.0-bin"),
    ("git", Text::UseGit, "sudo apt install git"),
    ("ffmpeg", Text::UseVideo, "sudo apt install ffmpeg"),
    ("ffprobe", Text::UseVideo, "sudo apt install ffmpeg"),
    ("tar", Text::UseTar, "sudo apt install tar"),
    ("xz", Text::UseXz, "sudo apt install xz-utils"),
    ("7z", Text::UseSevenZ, "sudo apt install p7zip-full"),
    ("unrar", Text::UseRar, "sudo apt install unrar"),
    ("curl", Text::UseCurl, "sudo apt install curl"),
];
const CLAUDE: &str = "npm install -g @anthropic-ai/claude-code";
const NODE: &str = "sudo apt install nodejs npm";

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
        .map(|&(name, purpose, install)| need(name, t(purpose).into(), &[], look(name), install))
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
    for name in ["node", "npm"] {
        needs.push(need(
            name,
            t(Text::UseNode).into(),
            &scripts,
            look(name),
            NODE,
        ));
    }
    let servers = data.join("servers");
    let phpantom = look("phpantom_lsp").or_else(|| file(servers.join(crate::lsp::PHPANTOM_BIN)));
    let typescript = file(servers.join(crate::lsp::TYPESCRIPT_SCRIPT));
    let server = |title: &str| Phrase::ServerFor(&title).to_string();
    let served = [
        need(
            "phpantom_lsp",
            server("PHP"),
            &["php"],
            phpantom,
            &phpantom_install(&servers),
        ),
        need(
            "typescript-language-server",
            server("JavaScript, TypeScript"),
            &scripts,
            typescript,
            &format!(
                "npm install --prefix {} typescript-language-server typescript",
                servers.join("typescript").display()
            ),
        ),
        need(
            "rust-analyzer",
            server("Rust"),
            &["rust"],
            look("rust-analyzer"),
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

/// Сколько нужного проекту с модулями языков `used` не найдено; общее нужно всегда.
pub fn missing(needs: &[Requirement], used: &[usize]) -> usize {
    (needs.iter())
        .filter(|need| need.found.is_none())
        .filter(|need| need.modules.is_empty() || need.modules.iter().any(|m| used.contains(m)))
        .count()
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
        let needs = listed(&["zenity", "git"]);
        let get = |name: &str| needs.iter().find(|need| need.name == name).unwrap();
        assert_eq!(get("zenity").found, Some(PathBuf::from("/usr/bin/zenity")));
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
            "zenity", "xdg-open", "gio", "git", "ffmpeg", "ffprobe", "tar", "xz", "7z", "unrar",
            "curl", "claude", "node", "npm",
        ]);
        assert_eq!(missing(&full, &[]), 0);
    }

    #[test]
    fn missing_counts_common_needs_and_those_of_used_languages() {
        let all: Vec<&str> = PROGRAMS.iter().map(|(name, ..)| *name).collect();
        let needs = listed(&[all.as_slice(), &["claude", "node", "npm"]].concat());
        let php = Language::Php.module();
        let rust = Language::Rust.module();
        // Без языков проекта - всё общее на месте.
        assert_eq!(missing(&needs, &[]), 0);
        // PHP: нет сервера, грамматика есть.
        assert_eq!(missing(&needs, &[php]), 1);
        // Rust: нет сервера и грамматики.
        assert_eq!(missing(&needs, &[rust]), 2);
        let bare = listed(&[]);
        assert_eq!(missing(&bare, &[]), PROGRAMS.len() + 1);
    }
}
