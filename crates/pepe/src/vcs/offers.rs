//! Сообщения git, с которыми можно что-то сделать: отказ сервера, остановленное слияние, ссылка на
//! новый запрос, новые коммиты открытого. Здесь то, что делают их действия.

use pepe_lib::{
    infra::failure::Failure,
    vcs::{path::RepoPath, remote::RemoteRefusal, repository::Operation},
};
use pepe_ui::text::{UiText, Wording};

use super::{Vcs, msg::VcsMsg, view::abort_label};
use crate::{
    diffs::msg::DiffsMsg,
    exec::{
        ComponentId, Cx,
        work::{Query, WorkQueue},
    },
    status::msg::{Notice, NoticeAction, Origin, StatusMsg},
};

/// Что предлагает сообщение git.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Offer {
    /// Открыть страницу нового запроса на слияние.
    OpenLink(String),
    /// Скопировать команду, которая устраняет причину.
    CopyCommand(String),
    /// Слить ветку с сервера с этим именем и отправить снова.
    MergeAndPush(String),
    ShowServerCommits(String),
    ResolveConflicts(Vec<RepoPath>),
    Abort(Operation),
    /// Показать новые коммиты открытого запроса.
    RefreshRequest,
    /// Оставить открытый запрос прежним.
    KeepRequest,
}

impl Offer {
    fn action(&self) -> NoticeAction {
        let label = match self {
            Offer::OpenLink(_) => UiText::CreateRequest,
            Offer::CopyCommand(_) => UiText::Copy,
            Offer::MergeAndPush(_) => UiText::MergeAndPush,
            Offer::ShowServerCommits(_) => UiText::ShowServerCommits,
            Offer::ResolveConflicts(_) => UiText::ResolveConflicts,
            Offer::Abort(operation) => abort_label(*operation),
            Offer::RefreshRequest => UiText::Update,
            Offer::KeepRequest => UiText::KeepRequest,
        };
        let action = NoticeAction::new(label);
        // Список коммитов только показывают, а команду ещё исполнят: решение остаётся за
        // уведомлением.
        match self {
            Offer::CopyCommand(_) | Offer::ShowServerCommits(_) => action.keeping_notice(),
            _ => action,
        }
    }
}

/// Дело git с подписью `deed`.
pub(super) fn origin(deed: UiText) -> Origin {
    Origin::new(ComponentId::Vcs, deed)
}

/// Неудача `title` с выводом git `log`; причина названа, если её узнали.
pub(super) fn refused(title: UiText, refusal: RemoteRefusal, log: &str) -> Failure {
    let reason = match refusal {
        RemoteRefusal::Declined => Some(UiText::PushDeclined),
        RemoteRefusal::NoAccess => Some(UiText::NoServerAccess),
        RemoteRefusal::NoConnection => Some(UiText::NoServerConnection),
        RemoteRefusal::NoServer => Some(UiText::NoGitServer),
        RemoteRefusal::NewCommits | RemoteRefusal::Other => None,
    };
    let text = match reason {
        Some(reason) => Wording::from(title).because(reason),
        None => title.into(),
    };

    Failure::new(text, log)
}

impl Vcs {
    /// Показывает сообщение с действиями `offers`.
    pub(super) fn offer(&mut self, notice: Notice, offers: Vec<Offer>, cx: &mut Cx<Self>) {
        let actions = offers.iter().map(Offer::action).collect();
        self.offers.offer(&notice.origin, offers);
        cx.tell_notice(Notice { actions, ..notice });
    }

    /// Говорит о неудаче дела `deed`; подробности - вывод git.
    pub(super) fn tell_refusal(
        &self,
        deed: UiText,
        failure: impl Into<Failure>,
        cx: &mut Cx<Self>,
    ) {
        let notice = Notice::failure(origin(deed), failure);
        cx.tell_notice(notice.with_output_button(UiText::GitOutputButton));
    }

    /// Сообщения о деле `deed` больше не верны.
    pub(super) fn withdraw(&self, deed: UiText, cx: &mut Cx<Self>) {
        cx.send(StatusMsg::Withdraw(origin(deed)));
    }

    /// Выбрано действие с номером `action` в сообщении о деле `origin`.
    pub(super) fn offer_chosen(&mut self, origin: &Origin, action: usize, cx: &mut Cx<Self>) {
        match self.offers.chosen(origin, action) {
            // Уведомление закрылось само, а о коммитах помнит кнопка заголовка.
            None | Some(Offer::KeepRequest) => {}
            Some(Offer::OpenLink(address)) => {
                let query =
                    Query::new(WorkQueue::Programs, move |system| system.open_url(&address));
                cx.query(query, VcsMsg::LinkOpened);
            }
            Some(Offer::CopyCommand(command)) => cx.copy(command),
            Some(Offer::MergeAndPush(remote)) => self.start_server_merge(remote, true, cx),
            Some(Offer::ShowServerCommits(remote)) => self.ask_server_commits(remote, cx),
            Some(Offer::ResolveConflicts(files)) => {
                cx.send(DiffsMsg::Merge(files.into_iter().next()));
            }
            Some(Offer::Abort(_)) => self.ask_abort(cx),
            Some(Offer::RefreshRequest) => self.ask_refresh(cx),
        }
    }
}
