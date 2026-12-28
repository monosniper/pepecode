//! Определяет по итогу проверки окружения (`environment`), чего не хватает действию редактора, и
//! ставит недостающее: системный пакет - командой, которую даёт реализация системы (`package_installer`), грамматики - через
//! `tools/grammars.py`.

use std::{collections::HashSet, ffi::OsString, path::PathBuf, time::Duration};

use super::{
    environment::{self, Kind, Requirement},
    install_hint, package_installer, package_of, system_package,
};
use crate::{
    infra::process::ProcessOutput,
    lang::{grammars, syntax::Language},
    lsp::registry::{self, Install, ServerOverride},
    text::{Phrase, UiText, t},
};

/// Страница установки Claude Code.
pub const CLAUDE_SETUP: &str = "https://docs.claude.com/en/docs/claude-code/setup";

/// Страница установки cargo и rustup.
pub const RUST_SETUP: &str = "https://rustup.rs";

/// Действие, которому чего-то не хватает.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Purpose {
    /// Открыть архив с этим расширением.
    Archive(&'static str),
    Video,
    Git,
    /// Скачать файлы Git LFS.
    Lfs,
    Download,
    /// Запустить языковой сервер языка с этим названием.
    Server(&'static str),
    Highlight(&'static str),
    Chat,
}

#[derive(Debug, PartialEq)]
pub enum InstallResult {
    Done,
    Failed(String),
    /// Поставить можно только из терминала этой командой.
    Terminal(String),
}

/// Что можно поставить.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Installable {
    /// Программа `program` из системного пакета `package`.
    Package {
        program: &'static str,
        package: &'static str,
    },
    /// Программа, которую средствами системы не поставить: редактор только говорит, что она нужна.
    Program(&'static str),
    /// Языковой сервер с именем из проверки окружения; его ставит редактор.
    Server(&'static str),
    /// Грамматика подсветки `<имя>.so`: ставит `tools/grammars.py`.
    Grammar(&'static str),
    /// Claude Code: редактор только показывает ссылку на инструкцию.
    Claude,
    /// `cargo` или `rustup`: тоже только ссылка.
    Rust(&'static str),
}

impl Installable {
    /// Страница с инструкцией, если редактор поставить это не может.
    pub fn setup_page(self) -> Option<&'static str> {
        match self {
            Installable::Claude => Some(CLAUDE_SETUP),
            Installable::Rust(_) => Some(RUST_SETUP),
            Installable::Package { .. }
            | Installable::Program(_)
            | Installable::Server(_)
            | Installable::Grammar(_) => None,
        }
    }

    /// Ставит ли это сам редактор.
    pub fn is_installed_by_editor(self) -> bool {
        self.setup_page().is_none() && !matches!(self, Installable::Program(_))
    }
}

/// Чего не хватает действию. По этому значению запоминается отказ пользователя от установки.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MissingRequirement {
    pub installable: Installable,
    pub purpose: Purpose,
}

impl MissingRequirement {
    /// Заголовок окошка: "Для <действия> нужен <что>".
    pub fn title(self) -> String {
        let MissingRequirement {
            installable,
            purpose,
        } = self;
        let name_text = match installable {
            Installable::Package { program, .. } => program.to_owned(),
            Installable::Server(name) => name.into(),
            Installable::Grammar(name) => Phrase::GrammarOf(&grammars::file_name(name)).to_string(),
            Installable::Claude => "Claude Code".into(),
            Installable::Program(program) | Installable::Rust(program) => program.into(),
        };

        Phrase::NeedFor {
            purpose: &purpose_text(purpose),
            subject: &name_text,
        }
        .to_string()
    }

    /// Команда или адрес и пояснение в окошке. `terminal` - команда, скопированная для запуска в
    /// терминале.
    pub fn dialog_text(self, terminal: Option<&str>) -> (String, &'static str) {
        let installable = self.installable;

        match (terminal, installable) {
            (Some(command), _) => (command.to_owned(), t(UiText::RunInTerminal)),
            (None, Installable::Package { package, .. }) => (
                Phrase::SystemPackage(&package).to_string(),
                t(UiText::PackageNote),
            ),
            (None, Installable::Program(program)) => {
                (install_hint(program, None), t(UiText::ManualInstallNote))
            }
            (None, Installable::Claude) => (CLAUDE_SETUP.into(), t(UiText::ClaudeSetupNote)),
            (None, Installable::Rust(_)) => (RUST_SETUP.into(), t(UiText::RustSetupNote)),
            (None, _) => (String::new(), t(UiText::OwnInstallNote)),
        }
    }
}

/// Как ставится программа `program`.
pub fn installable_program(program: &'static str) -> Installable {
    match package_of(program) {
        Some(package) => Installable::Package { program, package },
        None if environment::RUST.contains(&program) => Installable::Rust(program),
        None => Installable::Program(program),
    }
}

/// Не найдена ли программа `name` при проверке `requirements`.
pub fn is_missing(requirements: &[Requirement], name: &str) -> bool {
    (requirements.iter()).any(|requirement| requirement.name == name && requirement.path.is_none())
}

/// Имя грамматики языка `language`, если при проверке `requirements` её не нашли.
pub fn lacking_grammar(requirements: &[Requirement], language: Language) -> Option<&'static str> {
    let module = language.module();
    let missing_requirement = (requirements.iter())
        .filter(|requirement| requirement.kind == Kind::Grammar && requirement.path.is_none())
        .find(|requirement| requirement.modules.contains(&module))?;
    let names = Language::grammars().into_iter().map(|(name, _)| name);

    names
        .into_iter()
        .find(|name| *name == missing_requirement.name)
}

/// Первая программа из `programs`, которой не хватает для `purpose`; для чата проверяется команда
/// Claude из настроек.
pub fn first_missing(
    requirements: &[Requirement],
    programs: &[&'static str],
    purpose: Purpose,
    claude: &str,
) -> Option<MissingRequirement> {
    if matches!(purpose, Purpose::Chat) {
        let command = claude.split_whitespace().next();
        let installable = Installable::Claude;
        return is_missing(requirements, command.unwrap_or("claude")).then_some(
            MissingRequirement {
                installable,
                purpose,
            },
        );
    }
    programs.iter().find_map(|&program| {
        let installable = installable_program(program);

        is_missing(requirements, program).then_some(MissingRequirement {
            installable,
            purpose,
        })
    })
}

/// Сколько ждать установки пакета или сборки грамматик.
pub const PACKAGE_INSTALL_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Чего не хватает языковому серверу языка `language`: системного пакета, разрешения на установку
/// (`allowed` - имена разрешённых серверов) или программ для установки.
pub fn lacking_server(
    requirements: &[Requirement],
    language: Language,
    overrides: &[ServerOverride],
    allowed: &HashSet<&'static str>,
) -> Option<MissingRequirement> {
    let module = language.module();
    let entry =
        registry::entry(module, overrides).filter(|entry| entry.install != Install::Nothing)?;
    let is_missing = (requirements.iter()).any(|requirement| {
        requirement.kind == Kind::Server
            && requirement.path.is_none()
            && requirement.name == entry.name
            && requirement.modules.contains(&module)
    });
    if !is_missing {
        return None;
    }
    let (name, purpose) = (
        registry::interned(&entry.name),
        Purpose::Server(language.title()),
    );
    if let Install::Package(names) = &entry.install {
        let program = registry::interned(entry.program_word());
        let installable = match system_package(names) {
            Some(package) => Installable::Package {
                program,
                package: registry::interned(package),
            },
            None => Installable::Program(program),
        };
        return Some(MissingRequirement {
            installable,
            purpose,
        });
    }
    if !allowed.contains(name) {
        let installable = Installable::Server(name);
        return Some(MissingRequirement {
            installable,
            purpose,
        });
    }
    let purpose = match entry.install {
        Install::Download { .. } => Purpose::Download,
        _ => purpose,
    };

    first_missing(requirements, entry.install.tools(), purpose, "")
}

/// Отмечает `installable` найденным в `requirements` сразу после установки, не дожидаясь следующей
/// проверки.
pub fn mark_installed(requirements: &mut [Requirement], installable: Installable) {
    for requirement in requirements {
        let installed = match installable {
            Installable::Package { program, package } => {
                requirement.install == install_hint(program, Some(package))
            }
            Installable::Grammar(_) => requirement.kind == Kind::Grammar,
            Installable::Server(name) => requirement.name == name,
            Installable::Program(_) | Installable::Claude | Installable::Rust(_) => false,
        };
        if installed {
            requirement
                .path
                .get_or_insert_with(|| PathBuf::from(&requirement.name));
        }
    }
}

fn purpose_text(purpose: Purpose) -> String {
    match purpose {
        Purpose::Archive(extension) => Phrase::ForArchives(&extension).to_string(),
        Purpose::Video => t(UiText::ForVideo).into(),
        Purpose::Git => t(UiText::ForGit).into(),
        Purpose::Lfs => t(UiText::ForLfs).into(),
        Purpose::Download => t(UiText::ForDownload).into(),
        Purpose::Server(title) => Phrase::ForServer(&title).to_string(),
        Purpose::Highlight(title) => Phrase::ForHighlight(&title).to_string(),
        Purpose::Chat => t(UiText::ForChat).into(),
    }
}

/// Ставит `installable` (системный пакет или грамматики). Вызывать только из фонового потока.
pub fn install(installable: Installable) -> InstallResult {
    let home = crate::platform::home().unwrap_or_default();
    let tool = |name: &str| crate::infra::process::tool(name, &home);
    let (command, terminal): (Option<Vec<OsString>>, String) = match installable {
        Installable::Package { program, package } => (
            package_installer(package),
            install_hint(program, Some(package)),
        ),
        Installable::Program(program) => {
            return InstallResult::Failed(install_hint(program, None));
        }
        Installable::Grammar(_) => {
            let command = (tool("python3").zip(grammars_script()))
                .map(|(python, script)| vec![python.into(), script.into()]);
            (command, "tools/grammars.py".into())
        }
        Installable::Server(_) | Installable::Claude | Installable::Rust(_) => {
            return InstallResult::Done;
        }
    };
    let Some((program, arguments)) = command.as_deref().and_then(<[OsString]>::split_first) else {
        return InstallResult::Terminal(terminal);
    };
    let outcome =
        crate::infra::process::run(program, arguments, None, None, PACKAGE_INSTALL_TIMEOUT);

    install_result(outcome, matches!(installable, Installable::Package { .. }))
}

/// Итог установки по тому, чем кончилась её программа. Пакет (`is_package`) ставит система от имени
/// администратора: остановить её по сроку редактор не может.
fn install_result(outcome: Result<ProcessOutput, String>, is_package: bool) -> InstallResult {
    match outcome {
        Ok(result) if result.success => InstallResult::Done,
        Ok(result) => {
            let last_line = |text: &str| text.trim().lines().last().map(str::to_owned);
            let message = last_line(&result.error_output).or_else(|| last_line(&result.output));

            InstallResult::Failed(message.unwrap_or_else(|| match result.code {
                Some(code) => Phrase::ExitCode(code).to_string(),
                None => t(UiText::ProcessKilled).to_owned(),
            }))
        }
        Err(error) if is_package => {
            InstallResult::Failed(Phrase::InstallMayGoOn(&error).to_string())
        }
        Err(error) => InstallResult::Failed(error),
    }
}

/// Путь к `tools/grammars.py` в исходниках, из которых собран редактор: он запущен как
/// `<исходники>/target/<сборка>/pepe`.
fn grammars_script() -> Option<PathBuf> {
    let binary = std::env::current_exe().ok()?.canonicalize().ok()?;
    let script = binary.ancestors().nth(3)?.join("tools/grammars.py");

    script.is_file().then_some(script)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Средствами системы такую программу не поставить: об этом сказано вместо установки.
    #[test]
    fn program_without_a_package_is_only_named() {
        let program = installable_program("own-tool");
        assert_eq!(program, Installable::Program("own-tool"));
        assert!(!program.is_installed_by_editor());
        let hint = Phrase::InstallProgram(&"own-tool").to_string();
        let missing_requirement = MissingRequirement {
            installable: program,
            purpose: Purpose::Git,
        };
        assert_eq!(
            missing_requirement.dialog_text(None),
            (hint.clone(), t(UiText::ManualInstallNote))
        );
        assert_eq!(install(program), InstallResult::Failed(hint));
    }

    #[test]
    fn unstopped_installation_of_a_package_is_not_called_over() {
        let failed = |is_package| match install_result(Err("нет ответа".into()), is_package)
        {
            InstallResult::Failed(message) => message,
            other => panic!("{other:?}"),
        };
        assert_eq!(failed(false), "нет ответа");
        assert_eq!(
            failed(true),
            "нет ответа; установка могла продолжиться без редактора"
        );
    }

    /// Программа отказала молча или пояснила отказ в обычном выводе: причина всё равно есть.
    #[test]
    fn refusal_without_errors_is_explained() {
        let failed = |output: &str| {
            let result = ProcessOutput {
                success: false,
                code: Some(7),
                output: output.into(),
                error_output: " \n".into(),
            };

            match install_result(Ok(result), true) {
                InstallResult::Failed(message) => message,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(failed("раз\nнет места\n"), "нет места");
        assert_eq!(failed(""), Phrase::ExitCode(7).to_string());
    }

    /// Программы Rust системным пакетом не ставятся, но без них сервер не поставить.
    #[test]
    fn missing_cargo_is_told_before_the_installation() {
        let requirements = [Requirement {
            name: "cargo".into(),
            kind: Kind::Program,
            purpose: environment::RequirementPurpose::Feature(UiText::UseRust),
            modules: Vec::new(),
            path: None,
            install: RUST_SETUP.into(),
        }];
        let purpose = Purpose::Server("Rust");
        let install = Install::parse("cargo own@1.0.0").unwrap();
        let missing_requirement =
            first_missing(&requirements, install.tools(), purpose, "").unwrap();
        assert_eq!(missing_requirement.installable, Installable::Rust("cargo"));
        assert_eq!(
            missing_requirement.installable.setup_page(),
            Some(RUST_SETUP)
        );
        assert_eq!(first_missing(&[], install.tools(), purpose, ""), None);
    }
}
