//! Список изменений `CHANGELOG.md`: раздел `## <номер> - <год>-<месяц>-<день>` на каждую версию,
//! новые сверху, в разделе - пункты `- ...`, важное сверху. У версии, которую ещё не выпустили,
//! даты нет.

/// Список изменений всех версий до этой, как он лежит в исходниках.
pub const CHANGELOG: &str = include_str!("../../../../CHANGELOG.md");

/// Год, месяц и день.
pub type Date = (u16, u8, u8);

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub number: String,
    pub date: Option<Date>,
    pub changes: Vec<String>,
}

/// Дата вида `2026-12-21`.
pub fn parse_date(text: &str) -> Option<Date> {
    let mut parts = text.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    let date: Date = (year.parse().ok()?, month.parse().ok()?, day.parse().ok()?);
    let is_valid = (1..=12).contains(&date.1) && (1..=31).contains(&date.2);

    (is_valid && parts.next().is_none()).then_some(date)
}

/// Разделы версий по порядку. Продолжение пункта - строка с отступом под ним.
pub fn parse(text: &str) -> Vec<Release> {
    let mut releases: Vec<Release> = Vec::new();
    for line in text.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            let (number, date) = title.split_once(" - ").unwrap_or((title, ""));
            releases.push(Release {
                number: number.trim().into(),
                date: parse_date(date.trim()),
                changes: Vec::new(),
            });
            continue;
        }
        let Some(release) = releases.last_mut() else {
            continue;
        };
        if let Some(change) = line.strip_prefix("- ") {
            release.changes.push(change.trim().into());
        } else if line.starts_with("  ")
            && let Some(change) = release.changes.last_mut()
        {
            *change += " ";
            *change += line.trim();
        }
    }

    releases
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_are_versions_with_their_changes() {
        let text = "# Список\n- вне разделов\n\n## 1.0.0\n- Первое,\n  длинное\n- Второе\n\n\
                    Прочий текст.\n## 0.9.0 - 2026-12-21\n  без пункта\n- Старое\n";
        let release = |number: &str, date, changes: &[&str]| Release {
            number: number.into(),
            date,
            changes: changes.iter().map(|&change| change.into()).collect(),
        };
        assert_eq!(
            parse(text),
            [
                release("1.0.0", None, &["Первое, длинное", "Второе"]),
                release("0.9.0", Some((2026, 12, 21)), &["Старое"]),
            ]
        );
    }

    #[test]
    fn date_is_a_year_a_month_and_a_day() {
        assert_eq!(parse_date("2026-02-03"), Some((2026, 2, 3)));
        for text in [
            "",
            "2026",
            "2026-13-01",
            "2026-12-32",
            "2026-00-01",
            "2026-01-00",
        ] {
            assert_eq!(parse_date(text), None, "{text}");
        }
        assert_eq!(parse_date("2026-12-21-1"), None);
    }
}
