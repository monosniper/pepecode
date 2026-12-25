//! Раздел "Подключения": карточка сервера GitLab. Узел берётся из настроек, а без него - из origin
//! проекта.

use pepe_lib::vcs::git;
use pepe_ui::{
    draw::parts::{
        ConnectionPart, ConnectionResult, ConnectionTone, ConnectionValue, ConnectionsView,
        Control, SettingRow, TokenView,
    },
    text::{Phrase, UiText, t},
};

use super::{
    msg::GitlabCheck,
    rows::{RowAction, row},
};
use crate::system::TokenStatus;

/// Что известно о подключении к GitLab.
pub(super) struct GitlabState<'a> {
    pub(super) host: Option<&'a str>,
    /// Узел записан в настройках, а не взят из origin.
    pub(super) is_stored: bool,
    /// Последняя проверка узла `host`; `None` - она ещё идёт.
    pub(super) check: Option<&'a GitlabCheck>,
}

impl GitlabState<'_> {
    fn has_token(&self) -> bool {
        let token = self.check.map(|check| &check.status.token);

        matches!(
            token,
            Some(TokenStatus::Valid { .. } | TokenStatus::Refused { .. })
        )
    }

    /// Отключать есть что: записанный узел или токен.
    fn can_disconnect(&self) -> bool {
        self.host.is_some() && (self.is_stored || self.has_token())
    }
}

/// Узел GitLab из адреса origin; GitHub - не GitLab.
pub(super) fn gitlab_of_origin(address: &str) -> Option<String> {
    let (host, _) = git::origin(address)?;

    (host != "github.com").then(|| host.to_owned())
}

/// Строки раздела по номерам `ConnectionPart`: по ним ходит выбор и находится действие.
pub(super) fn rows(state: &GitlabState) -> Vec<SettingRow<RowAction>> {
    let action = |part| match part {
        ConnectionPart::Address => RowAction::Gitlab,
        _ if state.host.is_none() => RowAction::Nothing,
        ConnectionPart::CheckAgain => RowAction::CheckGitlab,
        ConnectionPart::Token => RowAction::GitlabToken,
        ConnectionPart::CreateToken => RowAction::CreateToken,
        ConnectionPart::Disconnect if state.can_disconnect() => RowAction::Disconnect,
        ConnectionPart::Disconnect => RowAction::Nothing,
    };

    (ConnectionPart::ALL.into_iter())
        .map(|part| row("", "", Control::Note, action(part)))
        .collect()
}

/// День "ГГГГ-ММ-ДД".
fn day(text: &str) -> Option<(u16, u8, u8)> {
    let mut parts = text.splitn(3, '-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.get(..2)?.parse().ok()?;

    Some((year, month, day))
}

fn token_result(token: Option<&TokenStatus>) -> ConnectionResult {
    let (tone, text) = match token {
        None => (
            ConnectionTone::Checking,
            t(UiText::CheckingToken).to_owned(),
        ),
        Some(TokenStatus::Missing) => (ConnectionTone::Quiet, t(UiText::WithoutToken).to_owned()),
        Some(TokenStatus::Valid { until, .. }) => (
            ConnectionTone::Works,
            until.as_deref().and_then(day).map_or_else(
                || t(UiText::TokenWorks).to_owned(),
                |until| Phrase::TokenUntil(until).to_string(),
            ),
        ),
        Some(TokenStatus::Refused { .. }) => {
            (ConnectionTone::Fails, t(UiText::TokenRefused).to_owned())
        }
    };

    ConnectionResult {
        tone,
        text,
        detail: None,
    }
}

/// Раздел для показа. Его части - те же `rows`.
pub(super) fn view(state: &GitlabState) -> ConnectionsView {
    let value = |text: &str, is_placeholder| ConnectionValue {
        text: text.to_owned(),
        is_placeholder,
    };
    let mut view = ConnectionsView {
        lead: t(UiText::TokensNote).to_owned(),
        title: t(UiText::GitlabGroup).to_owned(),
        caption: t(UiText::GitlabNote).to_owned(),
        badge: None,
        ssh: None,
        address_label: t(UiText::GitlabAddress).to_owned(),
        address: value(t(UiText::NotSet), true),
        token_label: t(UiText::AccessToken).to_owned(),
        token: None,
        disconnect: None,
    };
    let Some(host) = state.host else {
        return view;
    };
    view.title = format!("{} · {host}", t(UiText::GitlabGroup));
    view.address = value(host, false);
    let name = host.split(':').next().unwrap_or(host);
    let command = format!("ssh -T git@{name}");
    let check = state.check;
    let detail = match check.and_then(|check| check.time) {
        Some((hour, minute)) => format!("{command} · {}", Phrase::CheckedAt(hour, minute)),
        None => command,
    };
    let (tone, text, badge) = match check.map(|check| &check.status.ssh) {
        None => (
            ConnectionTone::Checking,
            t(UiText::CheckingSsh).to_owned(),
            UiText::GitlabChecking,
        ),
        Some(Ok(user)) => (
            ConnectionTone::Works,
            Phrase::SshWorks(user).to_string(),
            UiText::GitlabConnected,
        ),
        Some(Err(error)) => (
            ConnectionTone::Fails,
            format!("{}: {error}", t(UiText::SshRefused)),
            UiText::GitlabUnreachable,
        ),
    };
    view.badge = Some((tone, t(badge).to_owned()));
    let ssh = ConnectionResult {
        tone,
        text,
        detail: Some(detail),
    };
    view.ssh = Some((ssh, t(UiText::CheckAgain).to_owned()));
    let token = check.map(|check| &check.status.token);
    let token_value = match token {
        Some(TokenStatus::Valid { mask, .. } | TokenStatus::Refused { mask }) => value(mask, false),
        Some(TokenStatus::Missing) | None => value("glpat-…", true),
    };
    view.token = Some(TokenView {
        value: token_value,
        hint: t(UiText::TokenHint).to_owned(),
        link: t(UiText::CreateToken).to_owned(),
        result: token_result(token),
    });
    view.disconnect = state
        .can_disconnect()
        .then(|| t(UiText::Disconnect).to_owned());

    view
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_gives_the_gitlab_host_but_not_github() {
        let host = |address| gitlab_of_origin(address);
        assert_eq!(
            host("git@git.amocrm.ru:core/core_backend.git"),
            Some("git.amocrm.ru".into())
        );
        assert_eq!(
            host("https://gitlab.com/group/project"),
            Some("gitlab.com".into())
        );
        assert_eq!(host("git@github.com:owner/repo.git"), None);
        assert_eq!(host(""), None);
    }

    #[test]
    fn last_day_of_the_token_is_read_from_its_date() {
        assert_eq!(day("2027-03-14"), Some((2027, 3, 14)));
        assert_eq!(day("2027-03-14T00:00:00Z"), Some((2027, 3, 14)));
        assert_eq!(day("никогда"), None);
    }
}
