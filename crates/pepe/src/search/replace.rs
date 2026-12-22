//! Замена по проекту: что менять, решает работа по снимкам открытых текстов и файлам на диске;
//! тексты правит их владелец, файлы пишет `Disk`.

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use pepe_core::{Command, Snapshot};
use pepe_lib::infra::panics::NOTICE;
use pepe_ui::text::{UiText, t};

use super::{
    Search,
    msg::{ReplacePlan, SearchMsg, TextReplacements},
};
use crate::{
    disk::msg::{DiskMsg, ReplaceSummary},
    exec::{
        ComponentId, Cx,
        view::{FileQuestion, Project, WorkIndicator},
        work::{Answer, CancelToken, Query, RequestSlot, WorkQueue},
    },
    system::{Replacement, System},
    texts::{
        msg::TextsMsg,
        view::{Text, TextView},
    },
};

const REPLACE_PROJECT: RequestSlot = RequestSlot::new("swap");

/// Обходит проект: правки открытых текстов `open` и файлы, в которых есть что менять.
fn plan(
    system: &dyn System,
    swap: Arc<Replacement>,
    open: &HashMap<PathBuf, Snapshot>,
    skipped: &dyn Fn(&PathBuf) -> bool,
    wanted: &CancelToken,
) -> ReplacePlan {
    let (mut changed, mut texts) = (Vec::new(), Vec::new());
    let (files, _) = system.list_project_files(&swap.root, &|| wanted.is_needed());
    let files = files.into_iter().map(|file| swap.root.join(file));
    let (query, with) = swap.query_and_replacement();
    for path in files.filter(|path| !skipped(path)) {
        if !wanted.is_needed() {
            break;
        }
        let Some(snapshot) = open.get(&path) else {
            if system.has_matches(&path, &swap) {
                changed.push(path);
            }
            continue;
        };
        let replacements = snapshot.replacements(query, with, || wanted.is_needed());
        if let Some(replacements) = replacements.filter(|replacements| !replacements.is_empty()) {
            let revision = snapshot.revision();
            texts.push(TextReplacements {
                path,
                revision,
                replacements,
            });
        }
    }

    ReplacePlan {
        files: changed,
        texts,
        swap,
    }
}

impl Search {
    /// "Заменить все": во всех файлах проекта, кроме снятых с замены. Поиск идёт или список пуст -
    /// ничего.
    pub(super) fn replace_project(&mut self, cx: &mut Cx<Self>) {
        let Some((line, grep)) = self.grep() else {
            return;
        };
        if grep.busy || grep.lines.is_empty() {
            return;
        }
        let (Some(query), Some(with), Some(root)) = (
            &line.query,
            &line.replacement_field,
            cx.read::<Project>(&()),
        ) else {
            return;
        };
        let swap = Arc::new(Replacement {
            root: root.clone(),
            query: query.clone(),
            new_text: with.text().to_owned(),
        });
        let skipped = grep.excluded_files.clone();
        let open = cx.ids::<Text>().filter_map(|path| {
            let text = cx.read::<Text>(path)?;

            text.supported
                .then(|| (path.clone(), text.snapshot.clone()))
        });
        let open: HashMap<PathBuf, Snapshot> = open.collect();
        let query = Query::cancellable(WorkQueue::Search, move |system, wanted| {
            plan(system, swap, &open, &|path| skipped.contains(path), wanted)
        });
        cx.query(
            query
                .in_slot(REPLACE_PROJECT)
                .indicator(WorkIndicator::Replacing),
            SearchMsg::Planned,
        );
    }

    /// Что менять, известно: тексты правятся, если они с тех пор те же, файлы пишутся по одному;
    /// общий итог говорит `Disk`.
    pub(super) fn planned(&mut self, answer: Answer<ReplacePlan>, cx: &mut Cx<Self>) {
        let (Answer::Fresh(plan) | Answer::Cached(plan)) = answer else {
            let failed = vec![NOTICE.into()];
            let done = ReplaceSummary {
                failed,
                ..ReplaceSummary::default()
            };
            cx.send(done.status_message());

            return self.replace_finished(cx);
        };
        let ReplacePlan { files, texts, swap } = plan;
        let mut done = ReplaceSummary::default();
        for TextReplacements {
            path,
            revision,
            replacements,
        } in texts
        {
            let now = cx.read::<Text>(&path).map(TextView::revision);
            let held = cx
                .read::<FileQuestion>(&(ComponentId::Disk, path.clone()))
                .is_some();
            let why = match now == Some(revision) {
                false => Some(UiText::ChangedMeanwhile),
                true => held.then_some(UiText::EditNotEditable),
            };
            if let Some(why) = why {
                done.failed.push(swap.failure_message(&path, t(why)));
                continue;
            }
            done.count += replacements.len();
            done.files += 1;
            cx.send(TextsMsg::Edit {
                path,
                revision,
                command: Command::Replace(replacements),
                reveal: false,
            });
        }
        cx.send(DiskMsg::ReplaceInFiles { files, swap, done });
    }

    /// Замена кончилась: найденное устарело, открытое окошко ищет заново.
    pub(super) fn replace_finished(&mut self, cx: &mut Cx<Self>) {
        self.mark_outdated(cx);
        if self.grep().is_some() {
            self.schedule_project_search(cx);
        }
    }
}
