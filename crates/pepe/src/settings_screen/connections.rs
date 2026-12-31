//! Раздел "Подключения": карточки сервера GitLab и GitHub. Узел GitLab берётся из настроек, а без
//! него - из адреса удалённого проекта.

use pepe_lib::{
    platform::{environment::Requirement, package_of},
    vcs::{connections::masked, git},
};
use pepe_ui::{
    draw::parts::{
        ConnectionPart, ConnectionResult, ConnectionTone, ConnectionValue, ConnectionsView,
        Control, GithubView, SettingRow, TokenNotice, TokenView,
    },
    text::{Phrase, UiText, Wording, shown, t},
};

use super::{
    msg::{GithubCheck, GitlabCheck},
    rows::{RowAction, row},
};
use crate::system::{GhLogin, TokenStatus};

/// Что известно о подключении к GitLab.
pub(super) struct GitlabState<'a> {
    pub(super) host: Option<&'a str>,
    /// Узел записан в настройках, а не взят из адреса удалённого.
    pub(super) is_stored: bool,
    /// Последняя проверка узла `host`; `None` - она ещё идёт.
    pub(super) check: Option<&'a GitlabCheck>,
    /// Набранный токен, который ещё не записан.
    pub(super) unsaved_token: Option<&'a str>,
    pub(super) notice: Option<TokenNotice>,
}

/// Установка программы связки ключей из карточки.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum KeyringInstall {
    Running,
    Failed(Wording),
    /// Поставить можно только из терминала: команда скопирована.
    InTerminal,
}

/// Чего не сделала связка ключей и почему.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum TokenError {
    NotSaved(Wording),
    NotForgotten(Wording),
}

/// Строка под полем токена: идущая установка, её отказ или нехватка программы связки ключей
/// (`lacking_program`) с кнопкой, а без них - отказ связки ключей (`error`).
pub(super) fn token_notice(
    install: Option<&KeyringInstall>,
    lacking_program: Option<&Requirement>,
    error: Option<&TokenError>,
) -> Option<TokenNotice> {
    let notice = |tone, text: String, button: Option<UiText>| TokenNotice {
        tone,
        text,
        button: button.map(|label| t(label).to_owned()),
    };
    let package = lacking_program.and_then(|program| package_of(&program.name));
    // Без пакета программу ставит сам пользователь.
    let fails = |text, button| notice(ConnectionTone::Fails, text, package.map(|_| button));

    Some(match (install, lacking_program) {
        (Some(KeyringInstall::Running), _) => notice(
            ConnectionTone::Checking,
            t(UiText::InstallRunning).to_owned(),
            None,
        ),
        (Some(KeyringInstall::Failed(error)), Some(program)) => fails(
            Wording::from(Phrase::PackageNotInstalled(shown(
                package.unwrap_or(&program.name),
            )))
            .because(error.clone())
            .to_string(),
            UiText::Repeat,
        ),
        (Some(KeyringInstall::InTerminal), Some(_)) => {
            fails(t(UiText::RunInTerminal).to_owned(), UiText::Repeat)
        }
        (_, Some(program)) => fails(
            Phrase::KeyringNeeds {
                program: shown(&program.name),
                install: shown(&program.install),
            }
            .to_string(),
            UiText::Install,
        ),
        (_, None) => notice(
            ConnectionTone::Fails,
            {
                let (text, reason) = match error? {
                    TokenError::NotSaved(reason) => (UiText::TokenNotSaved, reason),
                    TokenError::NotForgotten(reason) => (UiText::TokenNotForgotten, reason),
                };

                Wording::from(text).because(reason.clone()).to_string()
            },
            None,
        ),
    })
}

impl GitlabState<'_> {
    fn has_token(&self) -> bool {
        let token = self.check.map(|check| &check.status.token);

        matches!(
            token,
            Some(
                TokenStatus::Valid { .. }
                    | TokenStatus::Refused { .. }
                    | TokenStatus::Unchecked { .. }
            )
        )
    }

    /// Отключать есть что: записанный узел или токен.
    fn can_disconnect(&self) -> bool {
        self.host.is_some() && (self.is_stored || self.has_token())
    }
}

/// Узел GitLab из адреса удалённого; GitHub - не GitLab.
pub(super) fn gitlab_of_address(address: &str) -> Option<String> {
    let (host, _) = git::host_and_path(address)?;

    (host != "github.com").then(|| host.to_owned())
}

/// Строки раздела по номерам `ConnectionPart`: по ним ходит выбор и находится действие.
pub(super) fn rows(state: &GitlabState) -> Vec<SettingRow<RowAction>> {
    let action = |part| match part {
        ConnectionPart::CheckGithubAgain => RowAction::CheckGithub,
        ConnectionPart::Address => RowAction::Gitlab,
        _ if state.host.is_none() => RowAction::Nothing,
        ConnectionPart::CheckAgain => RowAction::CheckGitlab,
        ConnectionPart::Token => RowAction::GitlabToken,
        ConnectionPart::InstallKeyring
            if (state.notice.as_ref()).is_some_and(|notice| notice.button.is_some()) =>
        {
            RowAction::InstallKeyring
        }
        ConnectionPart::InstallKeyring => RowAction::Nothing,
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
        Some(TokenStatus::Valid { expiry_date, .. }) => (
            ConnectionTone::Works,
            expiry_date.as_deref().and_then(day).map_or_else(
                || t(UiText::TokenWorks).to_owned(),
                |expiry_date| Phrase::TokenUntil(expiry_date).to_string(),
            ),
        ),
        Some(TokenStatus::Refused { .. }) => {
            (ConnectionTone::Fails, t(UiText::TokenRefused).to_owned())
        }
        Some(TokenStatus::Unchecked { failure, .. }) => (
            ConnectionTone::Fails,
            Wording::from(UiText::TokenNotChecked)
                .because(failure.text.clone())
                .to_string(),
        ),
    };

    ConnectionResult {
        tone,
        text,
        detail: None,
    }
}

/// Плашка проверки ключа SSH на узле `name` и значок состояния карточки; `ssh` - ответ узла,
/// `None` - проверка идёт, `time` - когда она кончилась. Отказ по ключу отличается от узла, до
/// которого не достучались.
fn ssh_check(
    name: &str,
    ssh: Option<&Result<String, String>>,
    time: Option<(u8, u8)>,
) -> (ConnectionResult, (ConnectionTone, String)) {
    let command = format!("ssh -T git@{name}");
    let detail = match time {
        Some((hour, minute)) => format!("{command} · {}", Phrase::CheckedAt { hour, minute }),
        None => command,
    };
    let (tone, text, badge) = match ssh {
        None => (
            ConnectionTone::Checking,
            t(UiText::CheckingSsh).to_owned(),
            UiText::ConnectionChecking,
        ),
        Some(Ok(user)) => (
            ConnectionTone::Works,
            Phrase::SshWorks(shown(user)).to_string(),
            UiText::Connected,
        ),
        Some(Err(error)) => {
            let (text, badge) = match error.contains("Permission denied") {
                true => (UiText::SshRefused, UiText::NotConnected),
                false => (UiText::SshUnreachable, UiText::GitlabUnreachable),
            };

            (
                ConnectionTone::Fails,
                format!("{}: {error}", t(text)),
                badge,
            )
        }
    };
    let result = ConnectionResult {
        tone,
        text,
        detail: Some(detail),
    };

    (result, (tone, t(badge).to_owned()))
}

fn github_view(check: Option<&GithubCheck>) -> GithubView {
    let (ssh, time) = (check.map(|it| &it.status.ssh), check.and_then(|it| it.time));
    let (ssh, badge) = ssh_check("github.com", ssh, time);
    let (tone, text) = match check.map(|check| &check.status.gh) {
        None => (
            ConnectionTone::Checking,
            t(UiText::ConnectionChecking).to_owned(),
        ),
        Some(GhLogin::SignedIn(login)) => (
            ConnectionTone::Works,
            Phrase::GhSignedIn(shown(login)).to_string(),
        ),
        Some(GhLogin::SignedOut) => (ConnectionTone::Quiet, t(UiText::GhSignedOut).to_owned()),
        Some(GhLogin::NotInstalled) => {
            (ConnectionTone::Quiet, t(UiText::GhNotInstalled).to_owned())
        }
    };

    GithubView {
        title: t(UiText::GithubGroup).to_owned(),
        caption: t(UiText::GithubNote).to_owned(),
        badge,
        ssh: (ssh, t(UiText::CheckAgain).to_owned()),
        gh: ConnectionResult {
            tone,
            text,
            detail: None,
        },
    }
}

/// Раздел для показа. Его части - те же `rows`.
pub(super) fn view(state: &GitlabState, github: Option<&GithubCheck>) -> ConnectionsView {
    let value = |text: &str, is_placeholder| ConnectionValue {
        text: text.to_owned(),
        is_placeholder,
    };
    let mut view = ConnectionsView {
        intro: t(UiText::TokensNote).to_owned(),
        title: t(UiText::GitlabGroup).to_owned(),
        caption: t(UiText::GitlabNote).to_owned(),
        badge: None,
        ssh: None,
        address_label: t(UiText::GitlabAddress).to_owned(),
        address: value(t(UiText::NotSet), true),
        token_label: t(UiText::AccessToken).to_owned(),
        token: None,
        disconnect: None,
        github: github_view(github),
    };
    let Some(host) = state.host else {
        return view;
    };
    view.title = format!("{} · {host}", t(UiText::GitlabGroup));
    view.address = value(host, false);
    let name = host.split(':').next().unwrap_or(host);
    let check = state.check;
    let (ssh, time) = (check.map(|it| &it.status.ssh), check.and_then(|it| it.time));
    let (ssh, badge) = ssh_check(name, ssh, time);
    view.badge = Some(badge);
    view.ssh = Some((ssh, t(UiText::CheckAgain).to_owned()));
    let token = check.map(|check| &check.status.token);
    let token_value = match (state.unsaved_token, token) {
        // Набранное целиком видно только в поле, пока его правят.
        (Some(typed_token), _) => value(&masked(typed_token), false),
        (
            None,
            Some(
                TokenStatus::Valid { mask, .. }
                | TokenStatus::Refused { mask }
                | TokenStatus::Unchecked { mask, .. },
            ),
        ) => value(mask, false),
        (None, Some(TokenStatus::Missing) | None) => value("glpat-…", true),
    };
    view.token = Some(TokenView {
        value: token_value,
        notice: state.notice.clone(),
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
    fn address_gives_the_gitlab_host_but_not_github() {
        let host = |address| gitlab_of_address(address);
        assert_eq!(
            host("git@git.example.org:team/app.git"),
            Some("git.example.org".into())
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
