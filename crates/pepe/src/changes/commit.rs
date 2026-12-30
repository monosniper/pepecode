//! Коммит: сообщение и прошлые сообщения, отказ хука, дополнение и отмена последнего коммита.

use std::path::Path;

use pepe_lib::infra::{failure::Failure, process::LOCAL_TIMEOUT};
use pepe_ui::{
    draw::parts::Tone,
    git_status::GitStatus,
    text::{Phrase, UiText, shown, t},
};

use super::{
    Changes,
    msg::{ChangesMsg, CommitRequest, LastCommit, LastCommitPurpose, LastCommitRequest},
    tab::Part,
};
use crate::{
    exec::{
        ComponentId, Cx, Reply,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    popup::{
        Popup,
        msg::{PopupAnswer, PopupQuestion, PopupRequest, QuestionOption},
    },
    status::msg::{Notice, Origin, OutputAction, ShownOutput, StatusMsg},
    system::{ClipboardRead, System, UserResult},
    vcs::{
        Vcs,
        msg::{GitWrite, VcsMsg, WriteResult},
    },
};

const COMMIT: RequestSlot = RequestSlot::new("commit");
const LAST_COMMIT: RequestSlot = RequestSlot::new("last-commit");
const AMEND_QUESTION: RequestSlot = RequestSlot::new("amend-question");
const PAST_MESSAGES: RequestSlot = RequestSlot::new("past-messages");
const MERGE_MESSAGE: RequestSlot = RequestSlot::new("merge-message");

/// Сколько прошлых сообщений листают Alt+↑ и Alt+↓.
const MAX_PAST_MESSAGES: &str = "-n50";

/// Ключ задачи из имени ветки: `feature/DP-5820-отзыв` - `DP-5820`.
fn task_key(branch: &str) -> Option<&str> {
    let is_edge = |char: Option<char>| char.is_none_or(|char| !char.is_alphanumeric());
    let dashes = branch.match_indices('-').map(|(index, _)| index);

    dashes.into_iter().find_map(|dash| {
        let (name_before_dash, name_after_dash) = (&branch[..dash], &branch[dash + 1..]);
        let letters = name_before_dash.len()
            - name_before_dash
                .trim_end_matches(|char: char| char.is_ascii_uppercase() || char.is_ascii_digit())
                .len();
        let digits = name_after_dash.len()
            - name_after_dash
                .trim_start_matches(|char: char| char.is_ascii_digit())
                .len();
        let start = dash - letters;
        let end = dash + 1 + digits;
        let has_project = branch[start..dash].starts_with(|char: char| char.is_ascii_uppercase());
        let is_whole =
            is_edge(branch[..start].chars().next_back()) && is_edge(branch[end..].chars().next());

        (has_project && letters >= 2 && digits > 0 && is_whole).then(|| &branch[start..end])
    })
}

fn last_commit(system: &dyn System, root: &Path) -> Result<LastCommit, Failure> {
    let git = |arguments: &[&str]| system.git(root, arguments, LOCAL_TIMEOUT);
    let Ok(hash) = git(&["rev-parse", "--verify", "-q", "HEAD"]) else {
        return Err(UiText::NoCommitsYet.into());
    };
    let containing = [
        "for-each-ref",
        "--count=1",
        "--contains=HEAD",
        "refs/remotes",
    ];

    Ok(LastCommit {
        hash: hash.trim().to_owned(),
        message: git(&["log", "-1", "--format=%B"])?.trim_end().to_owned(),
        is_pushed: !git(&containing)?.trim().is_empty(),
        has_parent: git(&["rev-parse", "--verify", "-q", "HEAD~1"]).is_ok(),
    })
}

/// Отказал ли сам git, а не хук: свои отказы git подписывает.
fn is_refused_by_git(output: &str, log: &str) -> bool {
    let has_line = |start: &str| log.lines().any(|line| line.starts_with(start));

    has_line("fatal: ")
        || has_line("error: ")
        || output.contains("nothing to commit")
        || output.contains("no changes added to commit")
        || output.contains("nothing added to commit")
}

impl Changes {
    /// Почему сейчас нельзя закоммитить; `None` - можно.
    pub(super) fn commit_refusal(&self) -> Option<UiText> {
        let repository = self.repository.as_ref()?;
        let has_conflicts =
            (repository.entries.iter()).any(|entry| entry.unstaged == Some(GitStatus::Conflict));
        // Слияние, в котором решено всё в пользу своего, коммитится и без файлов в индексе.
        match () {
            () if has_conflicts => Some(UiText::ConflictsRemain),
            () if self.staged_count() == 0 && repository.operation.is_none() => {
                Some(UiText::NothingStaged)
            }
            () => None,
        }
    }

    /// Коммитит то, что в индексе, с набранным сообщением.
    pub(super) fn commit(&mut self, then_push: bool, cx: &mut Cx<Self>) {
        if let Some(refusal) = self.commit_refusal() {
            return cx.tell(UiText::WorkCommitting, refusal);
        }
        let Some(message) = self.written_message() else {
            self.focus_part(Part::Message, cx);

            return cx.refuse(UiText::NoCommitMessage);
        };
        let request = CommitRequest {
            message,
            then_push,
            ..CommitRequest::default()
        };
        self.commit_guarded(request, cx);
    }

    /// Набранное сообщение; одно подставленное начало сообщением не считается.
    fn written_message(&self) -> Option<String> {
        let message = self.tab.get(&()).map(|tab| &tab.message);
        let text = message.or(self.message.as_ref())?.text().trim();

        (!text.is_empty() && text != self.prefix.trim()).then(|| text.to_owned())
    }

    pub(super) fn start_commit(&mut self, request: CommitRequest, cx: &mut Cx<Self>) {
        let Some(root) = self.toplevel() else {
            return;
        };
        if std::mem::replace(&mut self.is_committing, true) {
            return;
        }
        let committed_request = request.clone();
        let write = GitWrite::new(move |system, _, observer| {
            let started_at = system.now();
            let mut arguments = vec!["commit", "-q"];
            arguments.extend(committed_request.amends.then_some("--amend"));
            arguments.extend(committed_request.without_hooks.then_some("--no-verify"));
            let input = match committed_request.message.is_empty() {
                true => {
                    arguments.push("--no-edit");
                    None
                }
                false => {
                    arguments.extend(["-F", "-"]);
                    Some(&*committed_request.message)
                }
            };
            let result = system.git_for_user(&root, &arguments, input, observer)?;

            Ok(match result {
                UserResult::Refused { output, log } if !is_refused_by_git(&output, &log) => {
                    // Место обычного вывода занимает время: хук пишет в сообщения об ошибках.
                    let seconds = system.now().duration_since(started_at).as_secs_f64();

                    UserResult::Refused {
                        output: format!("{seconds}"),
                        log: format!("{output}{log}"),
                    }
                }
                UserResult::Refused { output, log } => UserResult::Refused {
                    output: String::new(),
                    log: format!("{output}{log}"),
                },
                result => result,
            })
        });
        let write = write.shown_as(UiText::WorkCommitting);
        cx.ask::<Vcs>(write, COMMIT, move |reply| {
            ChangesMsg::Committed(request.clone(), reply)
        });
    }

    pub(super) fn handle_commit_result(
        &mut self,
        request: CommitRequest,
        reply: Reply<WriteResult>,
        cx: &mut Cx<Self>,
    ) {
        self.is_committing = false;
        let (seconds, log) = match reply {
            Reply::Answered(Ok(UserResult::Done { .. })) => {
                return self.commit_created(request, cx);
            }
            Reply::Answered(Ok(UserResult::Stopped)) => {
                return cx.tell(UiText::WorkCommitting, UiText::OperationStopped);
            }
            Reply::Answered(Ok(UserResult::Refused { output, log })) => {
                (output.parse::<f64>().ok(), log)
            }
            Reply::Answered(Err(error)) => {
                return cx.tell_failure(UiText::WorkCommitting, error.of(UiText::CommitFailed));
            }
            Reply::Withdrawn | Reply::ServiceReset => return,
        };
        let Some(seconds) = seconds else {
            let output = ShownOutput::new(UiText::CommitFailed, log);

            return cx.send(StatusMsg::ShowOutput(output));
        };
        self.refused_commit = Some(request);
        let action = |label, make_msg| OutputAction { label, make_msg };
        cx.send(StatusMsg::ShowOutput(ShownOutput {
            aside: Some(Phrase::Lasted(seconds).into()),
            note: Some(UiText::CommitKept),
            actions: vec![
                action(UiText::RepeatCommit, || {
                    ChangesMsg::RepeatCommit {
                        without_hooks: false,
                    }
                    .into()
                }),
                action(UiText::CommitWithoutHooks, || {
                    ChangesMsg::RepeatCommit {
                        without_hooks: true,
                    }
                    .into()
                }),
            ],
            ..ShownOutput::new(UiText::CommitRefusedByHook, log)
        }));
    }

    fn commit_created(&mut self, request: CommitRequest, cx: &mut Cx<Self>) {
        let subject = request.message.lines().next().unwrap_or_default();
        cx.tell_done(UiText::WorkCommitting, Phrase::Committed(shown(subject)));
        // Пока шёл коммит, сообщение могли начать заново: чужое не стирается.
        if self.written_message().as_deref() == Some(&*request.message) {
            self.set_message(self.prefix.clone(), cx);
        }
        if let Some(messages) = &mut self.past_messages
            && !request.message.is_empty()
        {
            messages.retain(|message| *message != request.message);
            messages.insert(0, request.message);
        }
        self.shown_past = None;
        if request.then_push {
            cx.send(VcsMsg::Push);
        }
    }

    /// Повторяет коммит, которому отказал хук; с `without_hooks` - один раз без хуков.
    pub(super) fn repeat_commit(&mut self, without_hooks: bool, cx: &mut Cx<Self>) {
        let Some(request) = self.refused_commit.take() else {
            return;
        };
        let message = match request.message.is_empty() {
            true => String::new(),
            false => self.written_message().unwrap_or(request.message),
        };
        let request = CommitRequest {
            message,
            without_hooks,
            ..request
        };
        self.start_commit(request, cx);
    }

    /// Спрашивает git о последнем коммите, чтобы дополнить его или отменить.
    /// Узнаёт о последнем коммите, чтобы сделать с ним `purpose`. С `expected_hash` речь только об
    /// этом коммите.
    pub(super) fn ask_last_commit(
        &self,
        purpose: LastCommitPurpose,
        expected_hash: Option<String>,
        cx: &mut Cx<Self>,
    ) {
        let Some(repository) = &self.repository else {
            return cx.refuse(UiText::NoRepository);
        };
        if repository.operation.is_some() {
            return cx.refuse(UiText::FinishOperation);
        }
        let root = repository.toplevel.clone();
        let query = Query::new(WorkQueue::Git, move |system| last_commit(system, &root));
        cx.query(query.in_slot(LAST_COMMIT), move |answer| {
            let request = LastCommitRequest {
                purpose,
                expected_hash: expected_hash.clone(),
            };

            ChangesMsg::LastCommit(request, answer)
        });
    }

    pub(super) fn last_commit_received(
        &mut self,
        request: LastCommitRequest,
        answer: Answer<Result<LastCommit, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let commit = match answer {
            Answer::Cached(Ok(commit)) | Answer::Fresh(Ok(commit)) => commit,
            Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) => {
                let origin = Origin::new(ComponentId::Changes, UiText::WorkCommitting);

                return cx.tell_notice(Notice {
                    tone: Tone::Plain,
                    ..Notice::failure(origin, error)
                });
            }
            Answer::Failed => return,
        };
        if (request.expected_hash).is_some_and(|expected_hash| expected_hash != commit.hash) {
            return cx.refuse(UiText::NotLastCommit);
        }
        match request.purpose {
            LastCommitPurpose::Amend if commit.is_pushed => {
                let question = PopupQuestion {
                    title: t(UiText::AmendTitle).into(),
                    text: t(UiText::AmendNote).into(),
                    options: vec![
                        QuestionOption::new(t(UiText::Dismiss)),
                        QuestionOption::danger(t(UiText::AmendButton)),
                    ],
                    primary: 0,
                    cancel: Some(0),
                    warning: true,
                    ..PopupQuestion::default()
                };
                cx.ask::<Popup>(
                    PopupRequest::Question(question),
                    AMEND_QUESTION,
                    move |reply| ChangesMsg::AmendAnswered(commit.clone(), reply),
                );
            }
            LastCommitPurpose::Amend => self.amend(cx),
            LastCommitPurpose::Undo if commit.is_pushed => {
                cx.refuse(UiText::CommitAlreadyPushed);
            }
            LastCommitPurpose::Undo => self.undo_commit(commit, cx),
        }
    }

    pub(super) fn amend_answered(
        &mut self,
        _: LastCommit,
        reply: Reply<PopupAnswer>,
        cx: &mut Cx<Self>,
    ) {
        if matches!(
            reply,
            Reply::Answered(PopupAnswer::Button { option: 1, .. })
        ) {
            self.amend(cx);
        }
    }

    /// Дополняет последний коммит тем, что в индексе. Без набранного сообщения остаётся прежнее.
    fn amend(&mut self, cx: &mut Cx<Self>) {
        let request = CommitRequest {
            message: self.written_message().unwrap_or_default(),
            amends: true,
            ..CommitRequest::default()
        };
        self.commit_guarded(request, cx);
    }

    /// Отменяет последний коммит: его правки остаются в индексе, а сообщение - в поле.
    fn undo_commit(&mut self, commit: LastCommit, cx: &mut Cx<Self>) {
        let Some(root) = self.toplevel() else {
            return;
        };
        let has_parent = commit.has_parent;
        let write = GitWrite::new(move |system, _, observer| {
            let arguments: &[&str] = match has_parent {
                true => &["reset", "--soft", "HEAD~1"],
                false => &["update-ref", "-d", "HEAD"],
            };

            system.git_for_user(&root, arguments, None, observer)
        });
        cx.ask::<Vcs>(write, COMMIT, move |reply| {
            ChangesMsg::Undone(commit.message.clone(), reply)
        });
    }

    pub(super) fn handle_undo_result(
        &mut self,
        message: String,
        reply: Reply<WriteResult>,
        cx: &mut Cx<Self>,
    ) {
        match reply {
            Reply::Answered(Ok(UserResult::Done { .. })) => {
                if self.written_message().is_none() {
                    self.set_message(message.clone(), cx);
                }
                if let Some(messages) = &mut self.past_messages {
                    messages.retain(|past_message| *past_message != message);
                }
                cx.tell_done(UiText::WorkCommitting, UiText::CommitUndone);
            }
            Reply::Answered(Ok(UserResult::Refused { log, .. })) => cx.tell_failure(
                UiText::WorkCommitting,
                Failure::new(UiText::CommitNotUndone, log),
            ),
            Reply::Answered(Err(error)) => {
                cx.tell_failure(UiText::WorkCommitting, error.of(UiText::CommitNotUndone));
            }
            Reply::Answered(Ok(UserResult::Stopped)) | Reply::Withdrawn | Reply::ServiceReset => {}
        }
    }

    pub(super) fn set_message(&mut self, text: String, cx: &mut Cx<Self>) {
        match self.tab.get(&()).is_some() {
            true => self.edit_message(cx, |message, _, _, _| message.set(text)),
            false => {
                let message = self
                    .message
                    .get_or_insert_with(|| crate::widget::text_box::TextBox::new(String::new()));
                message.set(text);
            }
        }
    }

    /// Открыта другая ветка: в пустое поле подставляется ключ её задачи.
    pub(super) fn branch_changed(&mut self, branch: &str, cx: &mut Cx<Self>) {
        let has_message = self.written_message().is_some();
        self.prefix = task_key(branch).map_or(String::new(), |key| format!("{key}: "));
        if !has_message {
            self.set_message(self.prefix.clone(), cx);
        }
    }

    /// Alt+↑ (`step` 1) показывает сообщение постарше, Alt+↓ (-1) - поновее, а за самым новым -
    /// то, что было набрано.
    pub(super) fn step_history(&mut self, step: isize, cx: &mut Cx<Self>) {
        let Some(messages) = &self.past_messages else {
            self.is_past_awaited = step > 0;
            return self.ask_past_messages(cx);
        };
        let shown_index = self.shown_past.as_ref().map(|(index, _)| *index);
        let next = match (shown_index, step > 0) {
            (None, true) => Some(0),
            (None, false) => return,
            (Some(index), true) => Some(index + 1),
            (Some(index), false) => index.checked_sub(1),
        };
        match next {
            Some(index) => {
                let Some(message) = messages.get(index).cloned() else {
                    return;
                };
                let draft = match self.shown_past.take() {
                    Some((_, draft)) => draft,
                    None => (self.tab.get(&()))
                        .map_or(String::new(), |tab| tab.message.text().to_owned()),
                };
                self.shown_past = Some((index, draft));
                self.set_message(message, cx);
            }
            None => {
                if let Some((_, draft)) = self.shown_past.take() {
                    self.set_message(draft, cx);
                }
            }
        }
    }

    fn ask_past_messages(&self, cx: &mut Cx<Self>) {
        let Some(root) = self.toplevel() else {
            return;
        };
        let query = Query::new(WorkQueue::Git, move |system| {
            let arguments = ["log", "--no-merges", MAX_PAST_MESSAGES, "--format=%B%x1e"];
            let output = system.git(&root, &arguments, LOCAL_TIMEOUT);
            let mut messages: Vec<String> = Vec::new();
            for message in output.unwrap_or_default().split('\x1e') {
                let message = message.trim();
                if !message.is_empty() && !messages.iter().any(|it| it == message) {
                    messages.push(message.to_owned());
                }
            }

            messages
        });
        cx.query(query.in_slot(PAST_MESSAGES), ChangesMsg::PastMessages);
    }

    pub(super) fn past_messages_received(&mut self, messages: Vec<String>, cx: &mut Cx<Self>) {
        self.past_messages = Some(messages);
        if std::mem::take(&mut self.is_past_awaited) {
            self.step_history(1, cx);
        }
    }

    /// Начатое слияние: в пустое поле подставляется сообщение, которое заготовил git.
    pub(super) fn ask_merge_message(&self, cx: &mut Cx<Self>) {
        let Some(repository) = &self.repository else {
            return;
        };
        if repository.operation.is_none() || self.written_message().is_some() {
            return;
        }
        let path = repository.git_dir.join("MERGE_MSG");
        let toplevel = repository.toplevel.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            let (buffer, _) = system.read(&path, None).ok()?;
            let text = buffer.snapshot().text();
            let mark = comment_mark(system, &toplevel);
            let lines = text.lines().filter(|line| !line.starts_with(&mark));
            let message = lines.collect::<Vec<_>>().join("\n");

            Some(message.trim().to_owned())
        });
        cx.query(query.in_slot(MERGE_MESSAGE), ChangesMsg::MergeMessage);
    }

    pub(super) fn merge_message_received(
        &mut self,
        answer: Answer<Option<String>>,
        cx: &mut Cx<Self>,
    ) {
        if let Answer::Cached(Some(message)) | Answer::Fresh(Some(message)) = answer
            && self.written_message().is_none()
            // Слияние могли закончить, пока файл читался.
            && self.repository.as_ref().is_some_and(|it| it.operation.is_some())
        {
            self.set_message(message, cx);
        }
    }

    pub(super) fn paste_clipboard(&mut self, clipboard: ClipboardRead, cx: &mut Cx<Self>) {
        match clipboard {
            Ok(Some(clip)) => {
                let text = clip.text.replace("\r\n", "\n").replace('\r', "\n");
                // Перевод строки в конце - от скопированной строки целиком, а не часть сообщения.
                let text = text.strip_suffix('\n').unwrap_or(&text);
                self.edit_message(cx, |message, _, _, _| message.insert(text));
            }
            Ok(None) => {}
            Err(error) => cx.tell_failure(UiText::Paste, error.of(UiText::Clipboard)),
        }
    }
}

/// Знак, с которого начинаются служебные строки в сообщениях репозитория `root`.
fn comment_mark(system: &dyn System, root: &Path) -> String {
    // Две настройки об одном: действует последняя названная.
    let arguments = ["config", "--get-regexp", "^core\\.comment(char|string)$"];
    let output = system.git(root, &arguments, LOCAL_TIMEOUT);
    let last_line = output.unwrap_or_default().lines().last().map(str::to_owned);
    let mark = last_line.and_then(|line| Some(line.split_once(' ')?.1.to_owned()));

    // Пока git сам не выбрал знак (`auto`), он пишет обычный.
    (mark.filter(|mark| !mark.is_empty() && mark != "auto")).unwrap_or_else(|| "#".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_key_is_taken_from_the_branch_name() {
        for (branch, key) in [
            ("feature/DP-5820", Some("DP-5820")),
            ("DP-5820-отзыв-токенов", Some("DP-5820")),
            ("fix/X2-7_b", Some("X2-7")),
            ("fix/X2-7", Some("X2-7")),
            ("feature/dp-5820", None),
            ("release-2026", None),
            ("UTF-8x", None),
            ("main", None),
        ] {
            assert_eq!(task_key(branch), key, "{branch}");
        }
    }

    #[test]
    fn refusals_of_git_are_not_taken_for_a_hook() {
        assert!(is_refused_by_git("", "fatal: unable to auto-detect email"));
        assert!(is_refused_by_git(
            "On branch a\nnothing to commit, working tree clean",
            ""
        ));
        assert!(!is_refused_by_git(
            "",
            "FILE: a.php\n 33 | ERROR | Expected"
        ));
    }
}
