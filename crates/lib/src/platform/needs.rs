//! Чего не хватает действию редактора по итогу проверки окружения (`environment`) и как это
//! поставить: системный пакет - `pkexec apt install`, грамматики - `tools/grammars.py`.

use std::{collections::HashSet, ffi::OsString, path::PathBuf, time::Duration};

use super::environment::{self, Kind, Requirement};
use crate::{
    lang::syntax::Language,
    lsp::registry::{self, Custom, Install},
    text::{Phrase, UiText, t},
};

/// Страница установки Claude Code.
pub const CLAUDE_SETUP: &str = "https://docs.claude.com/en/docs/claude-code/setup";

/// Для какого действия.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Purpose {
    /// Архивы с расширением.
    Archive(&'static str),
    Video,
    Git,
    /// Скачать языковой сервер.
    Download,
    /// Языковой сервер языка с этим названием.
    Server(&'static str),
    Highlight(&'static str),
    Chat,
}

/// Итог установки.
#[derive(Debug, PartialEq)]
pub enum Installed {
    Done,
    Failed(String),
    /// Поставить можно только из терминала: эта команда.
    Terminal(String),
}

/// Что поставить.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Missing {
    /// Программа `program` из системного пакета `package`.
    Package {
        program: &'static str,
        package: &'static str,
    },
    /// Языковой сервер с именем из проверки окружения: ставит редактор.
    Server(&'static str),
    /// Грамматика подсветки `<имя>.so`: ставит `tools/grammars.py`.
    Grammar(&'static str),
    /// Claude Code: только ссылка на установку.
    Claude,
}

/// Чего не хватает действию; отменённое помнится по нему.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Lack {
    pub missing: Missing,
    pub purpose: Purpose,
}

impl Lack {
    /// "Для <действия> нужен <что>".
    pub fn title(self) -> String {
        let Lack { missing, purpose } = self;
        let what = match missing {
            Missing::Package { program, .. } => program.to_owned(),
            Missing::Server(name) => name.into(),
            Missing::Grammar(name) => Phrase::GrammarOf(&name).to_string(),
            Missing::Claude => "Claude Code".into(),
        };

        Phrase::NeedFor {
            purpose: &purpose_text(purpose),
            what: &what,
        }
        .to_string()
    }

    /// Имя и пояснение окошка; `terminal` - команда установки скопирована для терминала.
    pub fn advice(self, terminal: Option<&str>) -> (String, &'static str) {
        let missing = self.missing;

        match (terminal, missing) {
            (Some(command), _) => (command.to_owned(), t(UiText::RunInTerminal)),
            (None, Missing::Package { package, .. }) => (
                Phrase::AptPackage(&package).to_string(),
                t(UiText::PackageNote),
            ),
            (None, Missing::Claude) => (CLAUDE_SETUP.into(), t(UiText::ClaudeSetupNote)),
            (None, _) => (String::new(), t(UiText::OwnInstallNote)),
        }
    }
}

/// Нет ли программы `name` по итогу проверки `needs`.
fn lacks(needs: &[Requirement], name: &str) -> bool {
    (needs.iter()).any(|need| need.name == name && need.found.is_none())
}

/// Имя грамматики языка `language`, которой нет по итогу проверки `needs`.
pub fn lacking_grammar(needs: &[Requirement], language: Language) -> Option<&'static str> {
    let module = language.module();
    let missing = (needs.iter())
        .filter(|need| need.kind == Kind::Grammar && need.found.is_none())
        .find(|need| need.modules.contains(&module))?;
    let names = Language::grammars().into_iter().map(|(name, _)| name);

    names.into_iter().find(|name| *name == missing.name)
}

/// Первая недостающая из программ `programs` для `purpose`; у чата - команда Claude из настроек.
pub fn lacking(
    needs: &[Requirement],
    programs: &[&'static str],
    purpose: Purpose,
    claude: &str,
) -> Option<Lack> {
    if matches!(purpose, Purpose::Chat) {
        let command = claude.split_whitespace().next();
        let missing = Missing::Claude;
        return lacks(needs, command.unwrap_or("claude")).then_some(Lack { missing, purpose });
    }
    programs.iter().find_map(|&program| {
        let package = environment::package(program)?;
        let program = environment::program(program).unwrap_or_default();
        let missing = Missing::Package { program, package };

        lacks(needs, program).then_some(Lack { missing, purpose })
    })
}

/// Срок установки пакета или сборки грамматик.
pub const INSTALL: Duration = Duration::from_secs(30 * 60);

/// Чего недостаёт языковому серверу языка `language`: системного пакета, разрешения ставить
/// (`allowed` - имена разрешённых) или инструментов установки.
pub fn lacking_server(
    needs: &[Requirement],
    language: Language,
    custom: &[Custom],
    allowed: &HashSet<&'static str>,
) -> Option<Lack> {
    let module = language.module();
    let entry =
        registry::entry(module, custom).filter(|entry| entry.install != Install::Nothing)?;
    let missing = (needs.iter()).any(|need| {
        need.kind == Kind::Server
            && need.found.is_none()
            && need.name == entry.name
            && need.modules.contains(&module)
    });
    if !missing {
        return None;
    }
    let (name, purpose) = (
        registry::interned(&entry.name),
        Purpose::Server(language.title()),
    );
    if let Install::Package(package) = &entry.install {
        let program = entry.command.split_whitespace().next().unwrap_or_default();
        let missing = Missing::Package {
            program: registry::interned(program),
            package: registry::interned(package),
        };
        return Some(Lack { missing, purpose });
    }
    if !allowed.contains(name) {
        let missing = Missing::Server(name);
        return Some(Lack { missing, purpose });
    }
    let purpose = match entry.install {
        Install::Download { .. } => Purpose::Download,
        _ => purpose,
    };

    lacking(needs, entry.install.tools(), purpose, "")
}

/// Поставлено `missing`: в итоге проверки `needs` оно найдено до следующей проверки.
pub fn found(needs: &mut [Requirement], missing: Missing) {
    for need in needs {
        let installed = match missing {
            Missing::Package { package, .. } => need.install == environment::apt(package),
            Missing::Grammar(_) => need.kind == Kind::Grammar,
            Missing::Server(name) => need.name == name,
            Missing::Claude => false,
        };
        if installed {
            need.found.get_or_insert_with(|| PathBuf::from(&need.name));
        }
    }
}

fn purpose_text(purpose: Purpose) -> String {
    match purpose {
        Purpose::Archive(extension) => Phrase::ForArchives(&extension).to_string(),
        Purpose::Video => t(UiText::ForVideo).into(),
        Purpose::Git => t(UiText::ForGit).into(),
        Purpose::Download => t(UiText::ForDownload).into(),
        Purpose::Server(title) => Phrase::ForServer(&title).to_string(),
        Purpose::Highlight(title) => Phrase::ForHighlight(&title).to_string(),
        Purpose::Chat => t(UiText::ForChat).into(),
    }
}

/// Ставит `missing` (системный пакет или грамматики); вызывать из фонового потока.
pub fn install(missing: Missing) -> Installed {
    let home = crate::platform::home().unwrap_or_default();
    let tool = |name: &str| crate::infra::process::tool(name, &home);
    let (command, terminal): (Option<Vec<OsString>>, String) = match missing {
        Missing::Package { package, .. } => {
            let words = ["apt", "install", "-y"]
                .into_iter()
                .chain(package.split(' '));
            let command = tool("pkexec").map(|pkexec| {
                let words = words.map(OsString::from);
                std::iter::once(pkexec.into()).chain(words).collect()
            });
            (command, format!("sudo apt install {package}"))
        }
        Missing::Grammar(_) => {
            let command = (tool("python3").zip(grammars_script()))
                .map(|(python, script)| vec![python.into(), script.into()]);
            (command, "tools/grammars.py".into())
        }
        Missing::Server(_) | Missing::Claude => return Installed::Done,
    };
    let Some((program, arguments)) = command.as_deref().and_then(<[OsString]>::split_first) else {
        return Installed::Terminal(terminal);
    };
    match crate::infra::process::run(program, arguments, None, None, INSTALL) {
        Ok(ran) if ran.success => Installed::Done,
        Ok(ran) => {
            let said = ran.failed.trim().lines().last().unwrap_or_default();
            Installed::Failed(said.to_owned())
        }
        Err(error) => Installed::Failed(error),
    }
}

/// `tools/grammars.py` исходников, из которых собран редактор: `<исходники>/target/<сборка>/pepe`.
fn grammars_script() -> Option<PathBuf> {
    let binary = std::env::current_exe().ok()?.canonicalize().ok()?;
    let script = binary.ancestors().nth(3)?.join("tools/grammars.py");

    script.is_file().then_some(script)
}
