//! Определяет по итогу проверки окружения (`environment`), чего не хватает действию редактора, и
//! ставит системные пакеты - командой, которую даёт реализация системы (`package_installer`).

use std::{ffi::OsString, path::PathBuf, time::Duration};

use super::{
    environment::{self, Kind, Requirement},
    install_hint, package_installer, package_of, system_package,
};
use crate::{
    infra::{failure::Failure, process::ProcessOutput},
    lang::syntax::Language,
    lsp::registry::{self, Install, ServerOverride},
    text::{Phrase, UiText, Wording, shown, t},
};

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
}

#[derive(Debug, PartialEq)]
pub enum InstallResult {
    Done,
    Failed(Failure),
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
    /// `cargo` или `rustup`: редактор только показывает ссылку на инструкцию.
    Rust(&'static str),
}

impl Installable {
    /// Программа, которую это ставит.
    pub fn program(self) -> &'static str {
        match self {
            Installable::Package { program, .. }
            | Installable::Program(program)
            | Installable::Rust(program) => program,
        }
    }

    /// Страница с инструкцией, если редактор поставить это не может.
    pub fn setup_page(self) -> Option<&'static str> {
        match self {
            Installable::Rust(_) => Some(RUST_SETUP),
            Installable::Package { .. } | Installable::Program(_) => None,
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

        Phrase::NeedFor {
            purpose: purpose_text(purpose).into(),
            subject: installable.program().into(),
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
                Phrase::SystemPackage(shown(package)).to_string(),
                t(UiText::PackageNote),
            ),
            (None, Installable::Program(program)) => {
                (install_hint(program, None), t(UiText::ManualInstallNote))
            }
            (None, Installable::Rust(_)) => (RUST_SETUP.into(), t(UiText::RustSetupNote)),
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

/// Первая программа из `programs`, которой не хватает для `purpose`.
pub fn first_missing(
    requirements: &[Requirement],
    programs: &[&'static str],
    purpose: Purpose,
) -> Option<MissingRequirement> {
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

/// Чего не хватает языковому серверу языка `language`: системного пакета или программ, которыми его
/// ставит редактор. Сам сервер редактор ставит без вопроса.
pub fn lacking_server(
    requirements: &[Requirement],
    language: Language,
    overrides: &[ServerOverride],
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
    let purpose = Purpose::Server(language.title());
    if let Install::Package(names) = &entry.install {
        let program = registry::interned(&entry.program_word());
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
    let purpose = match entry.install {
        Install::Download { .. } => Purpose::Download,
        _ => purpose,
    };

    first_missing(requirements, entry.install.tools(), purpose)
}

/// Отмечает `installable` найденным в `requirements` сразу после установки, не дожидаясь следующей
/// проверки.
pub fn mark_installed(requirements: &mut [Requirement], installable: Installable) {
    for requirement in requirements {
        let installed = match installable {
            Installable::Package { program, package } => {
                requirement.install == install_hint(program, Some(package))
            }
            Installable::Program(_) | Installable::Rust(_) => false,
        };
        if installed {
            requirement
                .path
                .get_or_insert_with(|| PathBuf::from(&requirement.name));
        }
    }
}

fn purpose_text(purpose: Purpose) -> Wording {
    match purpose {
        Purpose::Archive(extension) => Phrase::ForArchives(extension.into()).into(),
        Purpose::Video => UiText::ForVideo.into(),
        Purpose::Git => UiText::ForGit.into(),
        Purpose::Lfs => UiText::ForLfs.into(),
        Purpose::Download => UiText::ForDownload.into(),
        Purpose::Server(title) => Phrase::ForServer(title.into()).into(),
    }
}

/// Ставит `installable`, если это системный пакет. Вызывать только из фонового потока.
pub fn install(installable: Installable) -> InstallResult {
    let (command, terminal) = match installable {
        Installable::Package { program, package } => (
            package_installer(package),
            install_hint(program, Some(package)),
        ),
        Installable::Program(program) => {
            return InstallResult::Failed(Phrase::InstallProgram(program.into()).into());
        }
        Installable::Rust(_) => return InstallResult::Done,
    };
    let Some((program, arguments)) = command.as_deref().and_then(<[OsString]>::split_first) else {
        return InstallResult::Terminal(terminal);
    };
    let outcome =
        crate::infra::process::run(program, arguments, None, None, PACKAGE_INSTALL_TIMEOUT);

    package_result(outcome)
}

/// Итог установки пакета. Его ставит система от имени администратора: остановить её по сроку
/// редактор не может.
fn package_result(outcome: Result<ProcessOutput, Failure>) -> InstallResult {
    let is_stopped = outcome.is_err();
    match installer_result(outcome) {
        Ok(()) => InstallResult::Done,
        Err(Failure { text, detail }) if is_stopped => InstallResult::Failed(Failure {
            text: Phrase::InstallMayGoOn(text.into()).into(),
            detail,
        }),
        Err(failure) => InstallResult::Failed(failure),
    }
}

/// Чем кончилась программа установки; причина её отказа - последняя строка вывода.
pub(crate) fn installer_result(outcome: Result<ProcessOutput, Failure>) -> Result<(), Failure> {
    let result = outcome?;
    if result.success {
        return Ok(());
    }
    let last_line = |text: &str| text.trim().lines().last().map(str::to_owned);
    let message = last_line(&result.error_output).or_else(|| last_line(&result.output));
    let text: Wording = match result.code {
        Some(code) => Phrase::ExitCode(code).into(),
        None => UiText::ProcessKilled.into(),
    };

    Err(Failure::new(text, message.unwrap_or_default()))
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
        let hint = Phrase::InstallProgram("own-tool".into());
        let missing_requirement = MissingRequirement {
            installable: program,
            purpose: Purpose::Git,
        };
        assert_eq!(
            missing_requirement.dialog_text(None),
            (hint.to_string(), t(UiText::ManualInstallNote))
        );
        assert_eq!(install(program), InstallResult::Failed(hint.into()));
    }

    #[test]
    fn unstopped_installation_of_a_package_is_not_called_over() {
        let outcome = || Err(Phrase::NoAnswerIn("1".into()).into());
        let failure = installer_result(outcome()).unwrap_err();
        assert_eq!(failure.to_string(), "нет ответа за 1 с");
        let InstallResult::Failed(failure) = package_result(outcome()) else {
            panic!("установка не остановлена");
        };
        assert_eq!(
            failure.to_string(),
            "нет ответа за 1 с; установка могла продолжиться без редактора"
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

            match package_result(Ok(result)) {
                InstallResult::Failed(failure) => failure,
                other => panic!("{other:?}"),
            }
        };
        let text = Phrase::ExitCode(7);
        assert_eq!(
            failed("раз\nнет места\n"),
            Failure::new(text.clone(), "нет места")
        );
        assert_eq!(failed(""), text.into());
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
        let missing_requirement = first_missing(&requirements, install.tools(), purpose).unwrap();
        assert_eq!(missing_requirement.installable, Installable::Rust("cargo"));
        assert_eq!(
            missing_requirement.installable.setup_page(),
            Some(RUST_SETUP)
        );
        assert_eq!(first_missing(&[], install.tools(), purpose), None);
    }
}
