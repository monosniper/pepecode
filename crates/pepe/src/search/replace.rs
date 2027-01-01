//! Замена по проекту. Работа в фоне составляет план по снимкам открытых текстов и файлам на диске;
//! затем тексты правит их владелец, а файлы пишет `Disk`.

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use pepe_core::{Command, Snapshot};
use pepe_lib::infra::failure::Failure;
use pepe_ui::text::{Phrase, UiText, t};

use super::{
    Search,
    msg::{ReplacePlan, SearchMsg, TextReplacements},
    open_texts,
};
use crate::{
    disk::msg::{DiskMsg, ReplaceSummary},
    exec::{
        ComponentId, Cx, Reply,
        view::{FileQuestion, Project, WorkRank},
        work::{Answer, CancelToken, Query, RequestSlot, WorkQueue},
    },
    popup::{
        Popup,
        msg::{PopupAnswer, PopupQuestion, PopupRequest, QuestionOption},
    },
    system::{Replacement, System},
    texts::{
        msg::TextsMsg,
        view::{Text, TextView},
    },
    vcs::view::OpenedRequest,
};

const REPLACE_PROJECT: RequestSlot = RequestSlot::new("swap");
const HIDDEN_QUESTION: RequestSlot = RequestSlot::new("swap hidden");

/// Составляет план замены: правки открытых текстов `open_texts` и список файлов на диске, в которых
/// есть что менять. Ошибка - файлы проекта не перечислены.
fn plan(
    system: &dyn System,
    replacement: Arc<Replacement>,
    open_texts: &HashMap<PathBuf, Snapshot>,
    is_excluded: &dyn Fn(&PathBuf) -> bool,
    token: &CancelToken,
) -> Result<ReplacePlan, Failure> {
    let (mut changed_files, mut text_replacements) = (Vec::new(), Vec::new());
    let files = system
        .list_project_files(&replacement.root, &replacement.scope, &|| token.is_needed())
        .map_err(|error| Failure::new(UiText::FilesNotListed, error))?;
    let is_truncated = files.is_truncated;
    let files = files
        .paths
        .into_iter()
        .map(|file| replacement.root.join(file));
    let (query, new_text) = replacement.query_and_replacement();
    for path in files.filter(|path| !is_excluded(path)) {
        if !token.is_needed() {
            break;
        }
        let Some(snapshot) = open_texts.get(&path) else {
            if system.has_matches(&path, &replacement) {
                changed_files.push(path);
            }
            continue;
        };
        let replacements = snapshot.replacements(query, new_text, || token.is_needed());
        if let Some(replacements) = replacements.filter(|replacements| !replacements.is_empty()) {
            let revision = snapshot.revision();
            text_replacements.push(TextReplacements {
                path,
                revision,
                replacements,
            });
        }
    }

    Ok(ReplacePlan {
        files: changed_files,
        texts: text_replacements,
        swap: replacement,
        is_truncated,
    })
}

impl Search {
    /// "Заменить все": заменяет во всех файлах области поиска, кроме снятых с замены. Пока идёт
    /// поиск или прежняя замена, список пуст, в маске ошибка или набранная директория ещё не
    /// выбрана, ничего не делает. Если файлы с тех пор сменились, замены нет, а найденное ищется
    /// заново: заменяется только то, что стоит в списке. Если список обрезан или поиск прошёл не все
    /// файлы, замена достанет и до тех, с которых флажок не снять: без согласия (`is_confirmed`) она
    /// только спрашивает.
    pub(super) fn replace_project(&mut self, is_confirmed: bool, cx: &mut Cx<Self>) {
        let Some((line, grep)) = self.grep() else {
            return;
        };
        if grep.is_searching || self.is_replacing || grep.lines.is_empty() {
            return;
        }
        if cx.read::<OpenedRequest>(&()).is_some() {
            return cx.refuse(UiText::RequestReadOnly);
        }
        let (Some(query), Some(replacement_field), Some(root), Ok(scope)) = (
            &line.query,
            &line.replacement_field,
            cx.read::<Project>(&()),
            grep.scope.scope(),
        ) else {
            return;
        };
        if grep.scope.has_unchosen_directory(root) {
            return;
        }
        if grep.is_outdated {
            self.search_project_again(cx);

            return cx.refuse(UiText::MatchesOutdated);
        }
        if !is_confirmed {
            let warning = match (grep.is_truncated, grep.is_incomplete) {
                (true, _) => Some(Phrase::ReplaceBeyondList(grep.lines.len()).to_string()),
                (false, true) => Some(t(UiText::ReplaceBeyondSearch).to_owned()),
                (false, false) => None,
            };
            if let Some(warning) = warning {
                return Self::ask_about_hidden(warning, cx);
            }
        }
        let replacement = Arc::new(Replacement {
            root: root.clone(),
            scope,
            query: query.clone(),
            new_text: replacement_field.text().to_owned(),
        });
        let excluded_files = grep.excluded_files.clone();
        let open_texts = open_texts(cx);
        let query = Query::cancellable(WorkQueue::Search, move |system, token| {
            plan(
                system,
                replacement,
                &open_texts,
                &|path| excluded_files.contains(path),
                token,
            )
        });
        cx.query(
            query
                .in_slot(REPLACE_PROJECT)
                .shown(UiText::WorkReplacing, WorkRank::Requested),
            SearchMsg::Planned,
        );
        self.is_replacing = true;
    }

    /// Спрашивает, заменять ли и там, куда не дошёл список; почему не дошёл, говорит `warning`.
    fn ask_about_hidden(warning: String, cx: &mut Cx<Self>) {
        const CANCEL: usize = 0;
        let question = PopupQuestion {
            title: t(UiText::ReplaceBeyondListTitle).into(),
            text: warning,
            options: vec![
                QuestionOption::new(t(UiText::Dismiss)),
                QuestionOption::danger(t(UiText::ReplaceAll)),
            ],
            primary: CANCEL,
            cancel: Some(CANCEL),
            warning: true,
            ..PopupQuestion::default()
        };
        cx.ask::<Popup>(
            PopupRequest::Question(question),
            HIDDEN_QUESTION,
            SearchMsg::ReplaceConfirmed,
        );
    }

    pub(super) fn replace_confirmed(&mut self, reply: &Reply<PopupAnswer>, cx: &mut Cx<Self>) {
        if let Reply::Answered(PopupAnswer::Button { option: 1, .. }) = reply {
            self.replace_project(true, cx);
        }
    }

    /// План готов. Тексты правятся, если не сменились с тех пор, файлы пишет `Disk`: он же сообщит
    /// общий итог.
    pub(super) fn plan_received(
        &mut self,
        answer: Answer<Result<ReplacePlan, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let plan = match answer {
            Answer::Fresh(plan) | Answer::Cached(plan) => plan,
            Answer::Failed => Err(UiText::InternalError.into()),
        };
        let plan = match plan {
            Ok(plan) => plan,
            Err(error) => {
                let summary = ReplaceSummary {
                    errors: vec![error],
                    ..ReplaceSummary::default()
                };
                cx.tell_notice(summary.notice(ComponentId::Search));

                return self.replace_finished(cx);
            }
        };
        let ReplacePlan {
            files,
            texts,
            swap,
            is_truncated,
        } = plan;
        let mut summary = ReplaceSummary {
            is_truncated,
            ..ReplaceSummary::default()
        };
        for TextReplacements {
            path,
            revision,
            replacements,
        } in texts
        {
            let current_revision = cx.read::<Text>(&path).map(TextView::revision);
            let has_question = cx
                .read::<FileQuestion>(&(ComponentId::Disk, path.clone()))
                .is_some();
            let reason = match current_revision == Some(revision) {
                false => Some(UiText::ChangedMeanwhile),
                true => has_question.then_some(UiText::EditNotEditable),
            };
            if let Some(reason) = reason {
                summary.errors.push(swap.failure(&path, reason.into()));
                continue;
            }
            summary.count += replacements.len();
            summary.files += 1;
            cx.send(TextsMsg::Edit {
                path,
                revision,
                command: Command::Replace(replacements),
                reveal: false,
            });
        }
        cx.send(DiskMsg::ReplaceInFiles {
            files,
            swap,
            done: summary,
        });
    }

    /// Замена кончилась: найденное устарело, и открытое окошко ищет заново.
    pub(super) fn replace_finished(&mut self, cx: &mut Cx<Self>) {
        self.is_replacing = false;
        self.mark_outdated(cx);
        if self.grep().is_some() {
            self.schedule_project_search(cx);
        }
    }
}
