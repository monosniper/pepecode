//! Версии редактора: какая запущена, что в них изменилось, какая выпущена последней, загрузка и
//! установка. Всё, что ходит в сеть и на диск, вызывается из фонового потока.

pub mod app_version;
pub mod changelog;
mod description;
mod download;
mod error;
mod installation;
mod public_key;
#[cfg(test)]
mod tests;

pub use description::{Description, Source};
pub use error::UpdateError;
pub use installation::Installation;
/// Номер версии: сравнивается по правилам SemVer.
pub use semver::Version;
