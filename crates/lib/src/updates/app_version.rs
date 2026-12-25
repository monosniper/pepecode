//! Версия запущенного редактора.

use std::fmt;

use super::changelog::{self, Date};

#[derive(Clone, Debug, PartialEq)]
pub struct AppVersion {
    pub number: String,
    /// Коммит сборки; `None` - при сборке он не задан.
    pub commit: Option<String>,
    /// День выпуска; `None` - версия ещё не выпущена.
    pub release_date: Option<Date>,
}

impl AppVersion {
    /// Версия этой сборки. Коммит задаёт переменная `PEPE_COMMIT` при сборке, день выпуска -
    /// список изменений.
    pub fn current() -> Self {
        let commit = option_env!("PEPE_COMMIT").unwrap_or_default();

        Self::of(env!("CARGO_PKG_VERSION"), commit, changelog::CHANGELOG)
    }

    /// Версия `number`, собранная из коммита `commit` (пусто - не задан), со списком изменений
    /// `changelog`.
    fn of(number: &str, commit: &str, changelog: &str) -> Self {
        let releases = changelog::parse(changelog);
        let release = releases.iter().find(|release| release.number == number);

        AppVersion {
            number: number.into(),
            commit: (!commit.is_empty()).then(|| commit.into()),
            release_date: release.and_then(|release| release.date),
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
    fn day_of_release_is_taken_from_the_section_of_the_version() {
        let changelog = "## 1.1.0 - 2026-12-23\n- а\n## 1.0.0 - 2026-12-21\n- б\n## 0.9.0\n- в\n";
        let version = |number, commit| AppVersion::of(number, commit, changelog);
        assert_eq!(version("1.0.0", "").release_date, Some((2026, 12, 21)));
        assert_eq!(version("0.9.0", "").release_date, None);
        assert_eq!(version("2.0.0", "").release_date, None);
        assert_eq!(version("1.0.0", "").commit, None);
        assert_eq!(version("1.0.0", "0123abc").commit, Some("0123abc".into()));
    }

    #[test]
    fn commit_follows_the_number() {
        let version = AppVersion {
            number: "1.0.0-beta.1".into(),
            commit: None,
            release_date: None,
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
        assert_eq!(first.date, AppVersion::current().release_date);
        assert!(releases.iter().all(|release| !release.changes.is_empty()));
    }
}
