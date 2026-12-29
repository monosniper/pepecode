//! Список изменений версий текстом Markdown - для вкладки.

use pepe_lib::updates::changelog::Release;
use pepe_ui::text::{Phrase, shown};

/// Заголовок `title`, а под ним версии `releases` с их изменениями.
pub(super) fn markdown(title: &str, releases: &[Release]) -> String {
    let mut text = format!("# {title}\n");
    for release in releases {
        let heading = match release.date {
            Some(date) => Phrase::VersionOf(shown(&release.number), date).to_string(),
            None => release.number.clone(),
        };
        text += &format!("\n## {heading}\n\n");
        for change in &release.changes {
            text += &format!("- {change}\n");
        }
    }

    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_headings_with_their_changes() {
        let release = |number: &str, date| Release {
            number: number.into(),
            date,
            changes: vec!["Одно".into(), "Другое".into()],
        };
        let releases = [
            release("1.0.1", None),
            release("1.0.0", Some((2026, 12, 21))),
        ];
        assert_eq!(
            markdown("Что нового", &releases),
            "# Что нового\n\n## 1.0.1\n\n- Одно\n- Другое\n\n\
             ## Версия 1.0.0 от 21 декабря 2026\n\n- Одно\n- Другое\n"
        );
    }
}
