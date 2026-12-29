//! Раздел "О программе": версия редактора, состояние обновления, переключатель проверок, список
//! изменений и исходный код.

use pepe_lib::updates::app_version::AppVersion;
use pepe_ui::{
    draw::parts::{
        AboutControl, AboutRow, AboutStatus, AboutView, Control, SettingRow, UpdateButton,
        UpdateTone,
    },
    text::{Phrase, UiText, Wording, shown, t},
};

use super::{
    ScreenInputs,
    rows::{RowAction, row},
};
use crate::{
    exec::view::RunningVersion,
    layout::view::Favicon,
    updates::{
        msg::UpdatesMsg,
        view::{CheckTime, UpdateStatus, UpdateStatusView, megabytes},
    },
};

/// Адрес исходного кода и он же для показа.
pub(super) const SOURCE_URL: &str = "https://github.com/monosniper/pepecode";
const SOURCE_NAME: &str = "github.com/monosniper/pepecode";

/// Строки раздела по порядку: по ним ходит выбор и находится действие. Собранной из исходников
/// версии проверки не нужны, и переключателя у неё нет.
pub(super) fn rows(inputs: &ScreenInputs) -> Vec<SettingRow<RowAction>> {
    let status = inputs.views.read::<UpdateStatus>(&());
    let update_action = match status.and_then(update_msg) {
        Some(_) => RowAction::Update,
        None => RowAction::Nothing,
    };
    let link = || Control::Button(t(UiText::OpenButton).into());
    let mut rows = vec![row("", "", link(), update_action)];
    if status != Some(&UpdateStatusView::FromSources) {
        rows.push(row(
            t(UiText::CheckUpdates),
            t(UiText::CheckUpdatesNote),
            Control::Toggle(inputs.settings.check_updates),
            RowAction::CheckUpdates,
        ));
    }
    rows.push(row(
        t(UiText::WhatsNewHere),
        t(UiText::Changelog),
        link(),
        RowAction::Changelog,
    ));
    rows.push(row(
        t(UiText::SourceCode),
        SOURCE_NAME,
        link(),
        RowAction::SourceCode,
    ));

    rows
}

/// Что просит кнопка строки обновления; `None` - кнопки нет или она отключена.
pub(super) fn update_msg(status: &UpdateStatusView) -> Option<UpdatesMsg> {
    Some(match status {
        UpdateStatusView::NotChecked
        | UpdateStatusView::Latest(_)
        | UpdateStatusView::CheckFailed(_) => UpdatesMsg::Check,
        UpdateStatusView::Available { .. } | UpdateStatusView::UpdateFailed(_) => {
            UpdatesMsg::Update
        }
        UpdateStatusView::Downloading { .. } => UpdatesMsg::Cancel,
        UpdateStatusView::Ready { .. } => UpdatesMsg::Restart,
        UpdateStatusView::NotConfigured
        | UpdateStatusView::FromSources
        | UpdateStatusView::Checking
        | UpdateStatusView::Installing(_) => return None,
    })
}

fn check_time(checked: &CheckTime) -> String {
    match checked.time {
        None => t(UiText::LatestVersion).into(),
        Some(time) if checked.is_today => Phrase::CheckedToday(time.hour, time.minute).to_string(),
        Some(time) => {
            let (_, month, day) = time.date;

            Phrase::CheckedOn {
                month,
                day,
                hour: time.hour,
                minute: time.minute,
            }
            .to_string()
        }
    }
}

fn status(update: &UpdateStatusView) -> AboutStatus {
    let check = UpdateButton::secondary(t(UiText::CheckUpdatesButton));
    let cancel = UpdateButton::secondary(t(UiText::CancelDownload));
    let disabled = |button| UpdateButton {
        disabled: true,
        ..button
    };
    let (tone, text, button) = match update {
        UpdateStatusView::NotConfigured => (
            UpdateTone::Idle,
            Phrase::Capitalized(UiText::UpdatesNotConfigured.into()).to_string(),
            None,
        ),
        UpdateStatusView::FromSources => {
            (UpdateTone::Idle, t(UiText::BuiltFromSources).into(), None)
        }
        UpdateStatusView::NotChecked => (
            UpdateTone::Idle,
            t(UiText::UpdatesNotChecked).into(),
            Some(check),
        ),
        UpdateStatusView::Checking => (
            UpdateTone::Idle,
            t(UiText::CheckingUpdates).into(),
            Some(disabled(check)),
        ),
        UpdateStatusView::Latest(checked) => (UpdateTone::Done, check_time(checked), Some(check)),
        UpdateStatusView::CheckFailed(reason) => (
            UpdateTone::Failure,
            Wording::from(UiText::UpdateCheckFailed)
                .because(reason.clone())
                .to_string(),
            Some(UpdateButton::secondary(t(UiText::Repeat))),
        ),
        UpdateStatusView::Available { number, .. } => (
            UpdateTone::News,
            Phrase::VersionIsOut(shown(number)).to_string(),
            Some(UpdateButton::primary(t(UiText::Update))),
        ),
        UpdateStatusView::Downloading {
            number,
            downloaded_size,
            size,
        } => {
            let progress = Phrase::MegabytesOf {
                done: megabytes(*downloaded_size),
                total: megabytes(*size),
            };
            let text = format!("{}: {progress}", Phrase::DownloadOf(shown(number)));

            (UpdateTone::News, text, Some(cancel))
        }
        UpdateStatusView::Installing(number) => (
            UpdateTone::News,
            Phrase::InstallationOf(shown(number)).to_string(),
            Some(disabled(cancel)),
        ),
        UpdateStatusView::Ready { number, .. } => (
            UpdateTone::Done,
            Phrase::VersionInstalled(shown(number)).to_string(),
            Some(UpdateButton::primary(t(UiText::Restart))),
        ),
        UpdateStatusView::UpdateFailed(reason) => (
            UpdateTone::Failure,
            Wording::from(UiText::UpdateFailed)
                .because(reason.clone())
                .to_string(),
            Some(UpdateButton::primary(t(UiText::Repeat))),
        ),
    };
    let link = matches!(update, UpdateStatusView::Available { .. }).then(|| t(UiText::WhatsNew));

    AboutStatus {
        tone,
        text,
        link,
        button,
    }
}

/// Версия с днём выпуска, а у невыпущенной - с коммитом сборки.
fn version_line(version: &AppVersion, is_from_sources: bool) -> String {
    let number = match is_from_sources {
        true => format!("{} dev", version.number),
        false => version.number.clone(),
    };
    match (version.release_date, &version.commit) {
        (Some(date), _) if !is_from_sources => Phrase::VersionOf(shown(number), date).to_string(),
        (_, Some(commit)) => Phrase::VersionOfCommit(shown(number), shown(commit)).to_string(),
        (_, None) => Phrase::Capitalized(Phrase::Version(shown(number)).into()).to_string(),
    }
}

/// Раздел для показа. Его строки - те же `rows`.
pub(super) fn view(inputs: &ScreenInputs) -> AboutView {
    let update = inputs.views.read::<UpdateStatus>(&());
    let update = update.unwrap_or(&UpdateStatusView::NotConfigured);
    let is_from_sources = *update == UpdateStatusView::FromSources;
    let version = inputs.views.read::<RunningVersion>(&());
    let rows = rows(inputs).into_iter().skip(1).map(|row| AboutRow {
        control: match row.control {
            Control::Toggle(is_on) => AboutControl::Toggle(is_on),
            _ => AboutControl::Link(t(UiText::OpenButton).into()),
        },
        label: row.label,
        caption: row.caption,
    });

    AboutView {
        name: "PepeCode",
        version: version.map_or_else(String::new, |version| {
            version_line(version, is_from_sources)
        }),
        logo: (inputs.views.read::<Favicon>(&())).map(|icon| std::sync::Arc::clone(&icon.0)),
        status: status(update),
        rows: rows.collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_of_another_day_has_its_date() {
        let time = pepe_lib::updates::local_time::LocalTime::parse("1 2026-12-21 14:02");
        let line = |time, is_today| check_time(&CheckTime { time, is_today });
        assert_eq!(line(time, true), Phrase::CheckedToday(14, 2).to_string());
        assert_eq!(
            line(time, false),
            Phrase::CheckedOn {
                month: 12,
                day: 21,
                hour: 14,
                minute: 2,
            }
            .to_string()
        );
        assert_ne!(line(time, true), line(time, false));
        assert_eq!(line(None, true), t(UiText::LatestVersion));
    }

    #[test]
    fn released_version_has_its_day_and_a_built_one_its_commit() {
        let line = |release_date, commit: Option<&str>, is_from_sources| {
            let version = AppVersion {
                number: "1.0.0".into(),
                commit: commit.map(Into::into),
                release_date,
            };

            version_line(&version, is_from_sources)
        };
        let day = Some((2026, 12, 21));
        assert_eq!(
            line(day, Some("0123abc"), false),
            "Версия 1.0.0 от 21 декабря 2026"
        );
        assert_eq!(
            line(day, Some("0123abc"), true),
            "Версия 1.0.0 dev, коммит 0123abc"
        );
        assert_eq!(
            line(None, Some("0123abc"), false),
            "Версия 1.0.0, коммит 0123abc"
        );
        assert_eq!(line(None, None, false), "Версия 1.0.0");
        assert_eq!(line(day, None, true), "Версия 1.0.0 dev");
    }
}
