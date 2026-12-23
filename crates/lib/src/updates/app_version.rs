//! Версия запущенного редактора.

use std::fmt;

use super::changelog::{self, Date};

#[derive(Clone, Debug, PartialEq)]
pub struct AppVersion {
    pub number: String,
    /// Коммит сборки; `None` - при сборке он не задан.
    pub commit: Option<String>,
    /// День выпуска; `None` - версия ещё не выпущена.
    pub released: Option<Date>,
}

impl AppVersion {
    /// Версия этой сборки. Коммит задаёт переменная `PEPE_COMMIT` при сборке, день выпуска -
    /// список изменений.
    pub fn current() -> Self {
        let number = env!("CARGO_PKG_VERSION");
        let releases = changelog::parse(changelog::CHANGELOG);
        let release = releases.iter().find(|release| release.number == number);

        AppVersion {
            number: number.into(),
            commit: option_env!("PEPE_COMMIT")
                .filter(|commit| !commit.is_empty())
                .map(Into::into),
            released: release.and_then(|release| release.date),
        }
    }
}

/// Номер, а за ним коммит в скобках, если он известен.
impl fmt::Display for AppVersion {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        out.write_str(&self.number)?;
        match &self.commit {
            Some(commit) => write!(out, " ({commit})"),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_follows_the_number() {
        let version = AppVersion {
            number: "1.0.0-beta.1".into(),
            commit: None,
            released: None,
        };
        assert_eq!(version.to_string(), "1.0.0-beta.1");
        let commit = Some("0123abc".into());
        let version = AppVersion { commit, ..version };
        assert_eq!(version.to_string(), "1.0.0-beta.1 (0123abc)");
    }

    /// У каждой сборки есть раздел в списке изменений, и он верхний.
    #[test]
    fn changelog_starts_with_the_current_version() {
        let releases = changelog::parse(changelog::CHANGELOG);
        let first = releases.first().expect("список изменений пуст");
        assert_eq!(first.number, AppVersion::current().number);
        assert_eq!(first.date, AppVersion::current().released);
        assert!(releases.iter().all(|release| !release.changes.is_empty()));
    }
}
