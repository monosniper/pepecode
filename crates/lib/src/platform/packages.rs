//! Как поставить программу средствами системы. Менеджер пакетов и имена его пакетов знает
//! реализация системы (`package_manager`, `package_of`, `install_command`).

use super::system;
use crate::text::{Phrase, shown};

/// Имя пакета у менеджера `manager`: у каждого оно своё.
#[derive(Clone, Debug, PartialEq)]
pub struct PackageName {
    pub manager: String,
    pub name: String,
}

/// Менеджер у имени из настроек: его выбрал пользователь для своей системы.
const ANY_MANAGER: &str = "any";

impl PackageName {
    /// Имя пакета в системе пользователя.
    pub fn of_this_system(name: &str) -> Self {
        PackageName {
            manager: ANY_MANAGER.into(),
            name: name.into(),
        }
    }
}

/// Пакет этой системы из имён `names`; `None` - у её менеджера такого нет, или нет самого менеджера.
pub fn system_package(names: &[PackageName]) -> Option<&str> {
    package_for(names, system::package_manager())
}

fn package_for<'a>(names: &'a [PackageName], manager: Option<&str>) -> Option<&'a str> {
    let manager = manager?;
    let package = (names.iter()).find(|it| [manager, ANY_MANAGER].contains(&it.manager.as_str()));

    package.map(|it| it.name.as_str())
}

/// Как поставить программу `program`: команда для терминала, которая ставит системный пакет
/// `package`, а если системе ставить нечем - подсказка без команды.
pub fn install_hint(program: &str, package: Option<&str>) -> String {
    let command = package.and_then(system::install_command);

    command.unwrap_or_else(|| Phrase::InstallProgram(shown(program)).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_is_chosen_by_the_manager_of_the_system() {
        let names = [
            PackageName {
                manager: "first".into(),
                name: "a".into(),
            },
            PackageName {
                manager: "second".into(),
                name: "b".into(),
            },
        ];
        assert_eq!(package_for(&names, Some("second")), Some("b"));
        assert_eq!(package_for(&names, Some("third")), None);
        assert_eq!(package_for(&names, None), None);
        let own = [PackageName::of_this_system("c")];
        assert_eq!(package_for(&own, Some("third")), Some("c"));
        assert_eq!(package_for(&own, None), None);
    }

    #[test]
    fn program_without_a_package_is_hinted_without_a_command() {
        let hint = install_hint("x", None);
        assert_eq!(hint, Phrase::InstallProgram("x".into()).to_string());
    }
}
