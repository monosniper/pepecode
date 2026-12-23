//! Версии редактора: какая запущена, что в них изменилось, какая выпущена последней, загрузка и
//! установка. Всё, что ходит в сеть и на диск, вызывается из фонового потока.

pub mod app_version;
pub mod changelog;
mod description;
mod download;
mod error;
mod installation;
pub mod local_time;
mod public_key;
#[cfg(test)]
mod tests;

pub use description::{Description, SignedDescription, Source};
pub use error::UpdateError;
pub use installation::Installation;
/// Номер версии: сравнивается по правилам SemVer.
pub use semver::Version;

/// Отделена ли сборка из исходников от установленной версии: свой каталог состояния, своё имя окна и
/// пометка в его заголовке. Каталоги разводятся в день, когда рядом появляется выпущенная версия:
/// раньше сборка открылась бы без прежних сеансов.
const IS_SOURCE_BUILD_SEPARATE: bool = false;

/// Имя, под которым редактор хранит состояние и показывает окно: оно же - имя ярлыка.
pub fn app_id() -> &'static str {
    match IS_SOURCE_BUILD_SEPARATE && Installation::of_running_program().is_none() {
        true => "pepe-dev",
        false => "pepe",
    }
}
